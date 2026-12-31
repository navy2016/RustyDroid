//! Mark-sweep garbage collector for the app heap.
//!
//! Before this, the heap was an arena: nothing was ever freed, and a long
//! session hit the 256 MB budget (the main risk for the Moto E5 / 2 GB floor).
//!
//! Design (safe-point, non-moving, precise heap graph + conservative roots):
//! - **Safe points.** Interpreter frames publish ObjRef roots before calls
//!   and collection; host dispatch pins Rust temporaries across callbacks.
//!   Tool boundaries remain full safe points. See ADR 006 for generations.
//! - **Roots.** Every engine structure outside the heap (statics, the host
//!   framework state, looper queues, threads, choreographer, callbacks,
//!   native/JNI state, module side tables) is scanned *conservatively*: its
//!   `Debug` rendering is tokenized and every integer that is a valid `ObjRef`
//!   keeps that object alive. This is type-agnostic, so a reference stored in
//!   any of the ~40 host side tables cannot be missed; the cost is some
//!   over-retention (an `Int` that happens to equal a live id).
//! - **Host-object table is weak (ephemeron).** `fw.objects` holds the host
//!   half of host-backed objects (collections, views, bundles…). An entry is
//!   traced only when its key object is reachable, and purged when the key is
//!   freed — that is where most garbage lives.
//! - **Heap graph is precise.** Instance fields and array elements are traced
//!   through `Value::Obj`. `WeakReference`/`PhantomReference` (and app
//!   subclasses) do not keep their `referent` alive: it is cleared to null
//!   when nothing else reaches it. `SoftReference` stays strong.
//! - **Non-moving, slots recycled.** A freed slot becomes a tombstone
//!   instance of `Lrd/gc/Freed;` (contents dropped, bytes returned to the
//!   budget) and goes on the heap free list; allocation reuses it (LIFO)
//!   before growing, so the 2^20-slot cap bounds *live* objects, not
//!   allocations. Every side table keyed by `ObjRef` is either a root, an
//!   ephemeron, or purged at sweep, so a recycled slot inherits no state.
use crate::framework::HostObj;
use crate::heap::{HeapObj, ObjRef};
use crate::{Engine, Value};
use std::fmt::Write as _;

#[path = "gc_host_ephemerons.rs"]
mod host_ephemerons;

/// Class descriptor of a collected slot.
pub const FREED_CLASS: &str = "Lrd/gc/Freed;";

/// Cumulative and last-cycle collector statistics (reported by
/// `runtime_health`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct GcStats {
    pub collections: u64,
    pub minor_collections: u64,
    pub major_collections: u64,
    pub last_kind: &'static str,
    pub last_traced_objects: usize,
    pub last_live_objects: usize,
    pub last_freed_objects: usize,
    pub last_freed_bytes: usize,
    pub last_used_before: usize,
    pub last_used_after: usize,
    pub last_pause_ms: f64,
    /// WeakReference/PhantomReference referents cleared in the last cycle.
    pub last_cleared_weak: usize,
    /// WeakHashMap entries removed because their keys became unreachable.
    pub last_cleared_weak_keys: usize,
    pub total_freed_objects: u64,
    pub total_freed_bytes: u64,
}

/// Pushes every integer token of `s` that is a valid `ObjRef` (1..=n).
#[cfg(test)]
fn scan_refs(s: &str, n: usize, out: &mut Vec<ObjRef>) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let mut v: u64 = 0;
            while i < b.len() && b[i].is_ascii_digit() {
                v = v.saturating_mul(10).saturating_add(u64::from(b[i] - b'0'));
                i += 1;
            }
            if v >= 1 && v <= n as u64 {
                out.push(v as ObjRef);
            }
        } else {
            i += 1;
        }
    }
}

/// Tokenizes the exact conservative Debug byte stream without buffering it.
/// A numeric token may span any number of write_str/write_char calls. The
/// saturating arithmetic and emitted order match the original scan_refs.
struct RefScanner<F> {
    limit: u64,
    pending: u64,
    bytes: usize,
    emit: F,
}

impl<F: FnMut(ObjRef)> RefScanner<F> {
    fn new(n: usize, emit: F) -> Self {
        Self {
            limit: n as u64,
            pending: 0,
            bytes: 0,
            emit,
        }
    }

    fn flush(&mut self) {
        if self.pending >= 1 && self.pending <= self.limit {
            (self.emit)(self.pending as ObjRef);
        }
        self.pending = 0;
    }

    fn finish(mut self) -> usize {
        self.flush();
        self.bytes
    }
}

impl<F: FnMut(ObjRef)> std::fmt::Write for RefScanner<F> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes = self.bytes.saturating_add(s.len());
        let bytes = s.as_bytes();
        let mut i = 0;
        // Complete a token split across formatter writes. Empty writes must
        // not terminate it; a delimiter in this write must terminate it.
        if self.pending != 0 {
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                self.pending = self
                    .pending
                    .saturating_mul(10)
                    .saturating_add(u64::from(bytes[i] - b'0'));
                i += 1;
            }
            if i == bytes.len() {
                return Ok(());
            }
            self.flush();
        }
        // Most root text is non-numeric. Scan runs without resetting pending
        // or testing the ObjRef range once per non-digit byte.
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let mut value = 0u64;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    value = value
                        .saturating_mul(10)
                        .saturating_add(u64::from(bytes[i] - b'0'));
                    i += 1;
                }
                self.pending = value;
                if i < bytes.len() {
                    self.flush();
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }
}

struct Marker {
    marked: Vec<bool>,
    stack: Vec<ObjRef>,
}

impl Marker {
    fn push(&mut self, r: ObjRef) {
        let i = r as usize;
        if i >= 1 && i < self.marked.len() && !self.marked[i] {
            self.marked[i] = true;
            self.stack.push(r);
        }
    }
}

impl Engine {
    /// Conservative root rendering: every engine structure outside the heap,
    /// except the weak host-object table (traced per reachable key). A generic
    /// sink lets collection scan the identical Debug text without allocating it.
    fn write_gc_roots(&mut self, s: &mut impl std::fmt::Write) {
        // the parsed APK (zip, arsc, layouts) holds no heap refs: skip it.
        // Subsystem tables (`m8`, `m9`, `androidx`, `gms`) and `native` are
        // traced precisely as strong roots + ephemerons rather than through
        // `Debug` tokenization so scalar ints/IDs never false-pin heap slots.
        // Module side tables moved into `HostState` by ADR 024 (`annotations`,
        // `uri`, `spannable`, `random`, `regex`, `xml`, `io_chars`, `org_json`)
        // are keyed by weak `ObjRef` owners (traced via `gc_keys`/`gc_entry`
        // where values contain heap refs and purged in `gc_purge`); formatting
        // them here would pin every entry forever as a strong root.
        let objects = std::mem::take(&mut self.fw.objects);
        // 待投递的选择已按对象引用直接标记，跳过队列的 Debug 格式化和二次扫描。
        let spinner_pending = std::mem::take(&mut self.fw.spinner_pending);
        let sublists = std::mem::take(&mut self.fw.sublists);
        let resources = self.fw.resources.take();
        let m8 = std::mem::take(&mut self.fw.m8);
        #[cfg(feature = "advanced-components")]
        let m9 = std::mem::take(&mut self.fw.m9);
        let androidx = std::mem::take(&mut self.fw.androidx);
        let gms = std::mem::take(&mut self.fw.gms);
        let annotations = std::mem::take(&mut self.fw.annotations);
        let uri = std::mem::take(&mut self.fw.uri);
        let spannable = std::mem::take(&mut self.fw.spannable);
        let random = std::mem::take(&mut self.fw.random);
        let regex = std::mem::take(&mut self.fw.regex);
        let xml = std::mem::take(&mut self.fw.xml);
        let io_chars = std::mem::take(&mut self.fw.io_chars);
        let org_json = std::mem::take(&mut self.fw.org_json);
        let _ = write!(s, "{:?}", self.fw);
        self.fw.objects = objects;
        self.fw.spinner_pending = spinner_pending;
        self.fw.sublists = sublists;
        self.fw.resources = resources;
        self.fw.m8 = m8;
        #[cfg(feature = "advanced-components")]
        {
            self.fw.m9 = m9;
        }
        self.fw.androidx = androidx;
        self.fw.gms = gms;
        self.fw.annotations = annotations;
        self.fw.uri = uri;
        self.fw.spannable = spannable;
        self.fw.random = random;
        self.fw.regex = regex;
        self.fw.xml = xml;
        self.fw.io_chars = io_chars;
        self.fw.org_json = org_json;
        // #304 + ephemeron tables: `self.sparse`, `self.fw.sublists`,
        // `self.intent_meta`, `self.view_props`, `self.attach_listeners`,
        // `self.vto`/`self.vto_by_root`, `self.activity_results`, and
        // `self.back_dispatchers`/`self.back_callbacks` are deliberately NOT
        // rendered here. Formatting them as strong roots pins every transient
        // Intent, recycled View, List.subList, and finished Activity forever.
        // Instead they are traced precisely as ephemeron maps keyed by owner
        // ObjRef and purged on sweep.
        // SoundPool load completions (android_media.rs) hold their pool alive.
        let _ = write!(s, "|{:?}", self.pending_sound_loads);
        let _ = write!(
            s,
            "|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            self.statics,
            self.threads,
            self.pending_permission_results,
            self.window_decor,
            self.attached_views,
            self.window_attached,
            self.window_token,
        );
        let _ = write!(
            s,
            "|{:?}|{:?}|{:?}|{:?}",
            self.gfx.frame, self.frames, self.activity_callbacks, self.content,
        );
    }

    /// Full collection. Interpreter frames must have published roots; external
    /// Rust callers must store local references in engine state before calling.
    pub fn gc(&mut self) -> GcStats {
        if self.guest_gc_pending {
            // 只限制应用主动请求的频率，内存压力和宿主显式回收仍按原规则处理。
            const MIN_GUEST_GC_INTERVAL: u64 = 65_536;
            self.next_guest_gc_fuel = self.fuel_used.saturating_add(MIN_GUEST_GC_INTERVAL);
            self.guest_gc_pending = false;
        }
        self.collect_generation(false)
    }

    pub(crate) fn request_guest_gc(&mut self) {
        // 宿主分派期间可能还有未发布的引用，等解释器或工具边界的安全点再回收。
        if self.fuel_used >= self.next_guest_gc_fuel {
            self.guest_gc_pending = true;
        }
    }

    /// Young-only collection. Old heap writes are remembered; old host
    /// side states are scanned conservatively because they lack barriers.
    pub fn gc_minor(&mut self) -> GcStats {
        self.collect_generation(true)
    }

    fn collect_generation(&mut self, minor: bool) -> GcStats {
        let t0 = std::time::Instant::now();
        let n = self.heap.len();
        let used_before = self.heap.used();
        let mut m = Marker {
            marked: vec![false; n + 1],
            stack: Vec::new(),
        };
        if minor {
            for r in 1..=n as ObjRef {
                if !self.heap.is_young(r) {
                    m.marked[r as usize] = true;
                }
            }
            m.stack.extend(self.heap.remembered());
        }
        for r in self
            .gc_frames
            .iter()
            .flatten()
            .copied()
            .chain(self.heap.gc_pinned_roots())
            .chain(self.monitors.roots())
        {
            m.push(r);
        }
        // setText 可在展示期间更换字段，屏幕上的旧文本仍需独立存活到超时。
        self.toast = self.visible_toast();
        if let Some(toast) = self.toast {
            m.push(toast.owner);
            m.push(toast.text);
        }
        for &view in &self.fw.spinner_pending {
            m.push(view);
        }
        let mut cand = Vec::new();
        let root_len = {
            let mut scanner = RefScanner::new(n, |r| m.push(r));
            self.write_gc_roots(&mut scanner);
            scanner.finish()
        };
        host_ephemerons::collect_strong_roots(&self.fw, &mut cand);
        #[cfg(feature = "native")]
        if let Some(native) = &self.native {
            native.collect_gc_roots(&mut cand);
        }
        for r in cand.drain(..) {
            m.push(r);
        }
        // Root phase now includes tokenization, rather than only formatting.
        let t_roots = t0.elapsed();
        // objects with side state (host half, gfx object, module tables,
        // subsystem ephemeron maps): one bitmap built per cycle instead of
        // dozens of hash lookups per object.
        let mut side_keys: Vec<ObjRef> = Vec::new();
        let mut module_keys: Vec<ObjRef> = Vec::new();
        let mut ephem_keys: Vec<ObjRef> = Vec::new();
        crate::jregex::gc_keys(&self.fw.regex, &mut module_keys);
        crate::android_spannable::gc_keys(&self.fw.spannable, &mut module_keys);
        crate::jio_chars::gc_keys(&self.fw.io_chars, &mut module_keys);
        host_ephemerons::collect_ephemeron_keys(&self.fw, &mut ephem_keys);
        // #304: `Engine.sparse` (android.util.SparseArray) is an engine-level
        // ephemeron map: it lives outside `fw`, so `collect_ephemeron_keys`
        // cannot see it. Without this an unreachable SparseArray stays pinned
        // forever by has_side bit 4 (and a minor GC never re-scans it).
        ephem_keys.extend(self.sparse.keys().copied());
        ephem_keys.extend(self.fw.sublists.keys().copied());
        ephem_keys.extend(self.intent_meta.keys().copied());
        ephem_keys.extend(self.attach_listeners.keys().copied());
        ephem_keys.extend(self.vto.keys().copied());
        ephem_keys.extend(self.vto_by_root.keys().copied());
        ephem_keys.extend(self.activity_results.keys().copied());
        ephem_keys.extend(self.back_dispatchers.keys().copied());
        ephem_keys.extend(self.back_callbacks.keys().copied());
        // Group `view_props` object references by owner once per cycle so
        // tracing an owner is O(1) instead of scanning all view properties.
        let mut view_prop_refs: rustc_hash::FxHashMap<ObjRef, Vec<ObjRef>> = Default::default();
        for ((owner, _), val) in &self.view_props {
            if let Value::Obj(x) = val {
                view_prop_refs.entry(*owner).or_default().push(*x);
            }
        }
        ephem_keys.extend(view_prop_refs.keys().copied());
        side_keys.extend(self.fw.objects.keys().copied());
        side_keys.extend(self.gfx.objs.keys().copied());
        let mut has_side = vec![0u8; n + 1];
        for k in side_keys {
            if let Some(b) = has_side.get_mut(k as usize) {
                *b |= 1;
            }
        }
        for k in module_keys {
            if let Some(b) = has_side.get_mut(k as usize) {
                *b |= 2;
            }
        }
        for k in ephem_keys {
            if let Some(b) = has_side.get_mut(k as usize) {
                *b |= 4;
            }
        }
        if minor {
            // Old side-state writes can introduce young refs without touching
            // Heap::get_mut. Scan these owners each minor; no missing barrier.
            // Arena indices are already unique; no auxiliary HashSet needed.
            for r in 1..=n as ObjRef {
                if !self.heap.is_young(r) && has_side[r as usize] != 0 {
                    m.stack.push(r);
                }
            }
        }
        #[cfg(feature = "virtual-devices")]
        {
            let mut vdev_keys = Vec::new();
            self.fw.vdev.gc_keys(&mut vdev_keys);
            for k in vdev_keys {
                if let Some(b) = has_side.get_mut(k as usize) {
                    let was_zero = *b == 0;
                    *b |= 8;
                    if minor && was_zero && !self.heap.is_young(k) {
                        m.stack.push(k);
                    }
                }
            }
        }
        let mut traced_objects = 0;
        // weak references: (reference, referent) pairs whose referent is not
        // traced through the reference; cleared after marking if unreached
        let mut weak: Vec<(ObjRef, ObjRef)> = Vec::new();
        // Heap/class metadata is immutable throughout marking. Borrow the class
        // descriptor rather than allocating its clone for every reference.
        let mut is_weak_class: std::collections::HashMap<&str, bool> = Default::default();
        while let Some(r) = m.stack.pop() {
            traced_objects += 1;
            match self.heap.get(r) {
                Ok(HeapObj::Instance { class, fields }) => {
                    for (name, v) in fields {
                        if let Value::Obj(x) = v {
                            if &**name == "referent" {
                                let cp = &self.cp;
                                let weak_ref =
                                    *is_weak_class.entry(&**class).or_insert_with(|| {
                                        cp.is_subtype(class, "Ljava/lang/ref/WeakReference;")
                                            || cp.is_subtype(
                                                class,
                                                "Ljava/lang/ref/PhantomReference;",
                                            )
                                    });
                                if weak_ref {
                                    weak.push((r, *x));
                                    continue;
                                }
                            }
                            cand.push(*x);
                        }
                    }
                }
                Ok(HeapObj::Array { elems, .. }) => {
                    for v in elems {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                _ => {}
            }
            let side = has_side.get(r as usize).copied().unwrap_or(0);
            if side == 0 {
                for x in cand.drain(..) {
                    m.push(x);
                }
                continue;
            }
            // ephemeron: the host half of a reachable host-backed object
            match self.fw.objects.get(&r) {
                // precise fast path for the most common host halves (their
                // only fields are these values); everything else conservative
                Some(HostObj::List { elems }) | Some(HostObj::Iter { elems, .. }) => {
                    for v in elems {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                Some(HostObj::Stream { source, mappers }) => {
                    cand.push(*source);
                    cand.extend(mappers.iter().copied());
                }
                Some(HostObj::JoiningCollector { delimiter }) => cand.extend(*delimiter),
                Some(HostObj::Parcel { objects, .. }) => {
                    // Precise: the byte buffer must not be conservatively
                    // scanned (raw parcel bytes would look like object ids).
                    for v in objects {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                Some(HostObj::Map { entries }) => {
                    // java.util.WeakHashMap holds values strongly (a value
                    // pointing back to its key keeps the entry alive), but
                    // keys weakly. Null keys are permanent, just like Java.
                    let weak_keys = self
                        .heap
                        .class_of(r)
                        .map(|c| self.cp.is_subtype(c, "Ljava/util/WeakHashMap;"))
                        .unwrap_or(false);
                    for (k, v) in entries {
                        if !weak_keys {
                            if let Value::Obj(x) = k {
                                cand.push(*x);
                            }
                        }
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                Some(h) => {
                    let mut scanner = RefScanner::new(n, |x| cand.push(x));
                    let _ = write!(scanner, "{h:?}");
                    scanner.finish();
                }
                None => {}
            }
            // module side tables keyed by object (Matcher, Spannable, Reader…)
            #[cfg(feature = "virtual-devices")]
            if side & 8 != 0 {
                self.fw.vdev.gc_trace_entry(r, &mut cand);
            }
            if side & 2 != 0 {
                let mut scanner = RefScanner::new(n, |x| cand.push(x));
                crate::jregex::gc_entry(&self.fw.regex, r, &mut scanner);
                crate::android_spannable::gc_entry(&self.fw.spannable, r, &mut scanner);
                crate::jio_chars::gc_entry(&self.fw.io_chars, r, &mut scanner);
                scanner.finish();
            }
            if let Some(g) = self.gfx.objs.get(&r) {
                let mut scanner = RefScanner::new(n, |x| cand.push(x));
                let _ = write!(scanner, "{g:?}");
                scanner.finish();
            }
            if side & 4 != 0 {
                host_ephemerons::trace_ephemeron_owner(&self.fw, r, &mut cand);
                // #304: values of an engine-level SparseArray are ephemeron
                // referents: reachable only while the array itself is alive.
                if let Some(map) = self.sparse.get(&r) {
                    for v in map.values() {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                if let Some(&(parent, _, _)) = self.fw.sublists.get(&r) {
                    cand.push(parent);
                }
                if let Some(meta) = self.intent_meta.get(&r) {
                    let fields = [
                        &meta.action,
                        &meta.data,
                        &meta.mime,
                        &meta.package,
                        &meta.component_obj,
                        &meta.identifier,
                        &meta.selector,
                    ];
                    for v in fields.into_iter().flatten() {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                    for v in &meta.categories {
                        if let Value::Obj(x) = v {
                            cand.push(*x);
                        }
                    }
                }
                if let Some(refs) = view_prop_refs.get(&r) {
                    cand.extend(refs.iter().copied());
                }
                if let Some(listeners) = self.attach_listeners.get(&r) {
                    cand.extend(listeners.iter().copied());
                }
                if let Some(obs) = self.vto.get(&r) {
                    cand.extend(obs.listeners.iter().map(|(_, l)| *l));
                }
                if let Some(&obs) = self.vto_by_root.get(&r) {
                    cand.push(obs);
                }
                if let Some(&(_, Some(data))) = self.activity_results.get(&r) {
                    cand.push(data);
                }
                if let Some(&disp) = self.back_dispatchers.get(&r) {
                    cand.push(disp);
                }
                if let Some(cbs) = self.back_callbacks.get(&r) {
                    cand.extend(cbs.iter().map(|(_, cb)| *cb));
                }
            }
            for x in cand.drain(..) {
                m.push(x);
            }
        }
        // Release borrowed heap descriptors before weak-reference writes.
        drop(is_weak_class);
        // clear weak references whose referent only they kept alive (ART
        // semantics; SoftReference stays strong — cleared only under memory
        // pressure on Android). ReferenceQueue enqueue is not modelled.
        let mut cleared_weak = 0usize;
        for (wr, referent) in weak {
            if !m.marked.get(referent as usize).copied().unwrap_or(true) {
                let _ = self.heap.put_field(wr, "referent", Value::Null);
                cleared_weak += 1;
                // registered ReferenceQueue: enqueue on an intrusive list kept
                // in heap fields (`rd$head` / `rd$next`), traced like any field
                if let Value::Obj(q) = self.heap.get_field(wr, "queue").unwrap_or(Value::Null) {
                    let enq = self.heap.get_field(wr, "rd$enq").unwrap_or(Value::Null);
                    if !matches!(enq, Value::Int(1)) {
                        let head = self.heap.get_field(q, "rd$head").unwrap_or(Value::Null);
                        let _ = self.heap.put_field(wr, "rd$next", head);
                        let _ = self.heap.put_field(wr, "rd$enq", Value::Int(1));
                        let _ = self.heap.put_field(q, "rd$head", Value::Obj(wr));
                    }
                }
            }
        }
        let mut cleared_weak_keys = 0;
        for (r, host) in &mut self.fw.objects {
            // Only Map host halves contain weak keys. Other host variants
            // never entered the clearing body, so avoid resolving their class
            // hierarchy (especially every View in a large UI tree).
            let HostObj::Map { entries } = host else {
                continue;
            };
            if m.marked.get(*r as usize).copied().unwrap_or(false)
                && self
                    .heap
                    .class_of(*r)
                    .map(|c| self.cp.is_subtype(c, "Ljava/util/WeakHashMap;"))
                    .unwrap_or(false)
            {
                let before = entries.len();
                entries.retain(|(key, _)| match key {
                    Value::Obj(k) => m.marked.get(*k as usize).copied().unwrap_or(false),
                    _ => true,
                });
                cleared_weak_keys += before - entries.len();
            }
        }
        let t_mark = t0.elapsed();
        // sweep
        let mut freed = 0usize;
        let mut freed_bytes = 0usize;
        let mut live = 0usize;
        for (i, &is_marked) in m.marked.iter().enumerate().skip(1) {
            if is_marked {
                live += 1;
                continue;
            }
            if let Some(b) = self.heap.free_slot(i as ObjRef) {
                freed += 1;
                freed_bytes += b;
            }
        }
        // purge weak side tables of freed keys
        let marked = &m.marked;
        let alive = |r: &ObjRef| marked.get(*r as usize).copied().unwrap_or(true);
        self.fw.objects.retain(|r, _| alive(r));
        self.gfx.objs.retain(|r, _| alive(r));
        self.gfx.images.retain(|r, _| alive(r));
        self.bignums.retain(|r, _| alive(r));
        self.break_iters.retain(|r, _| alive(r));
        self.system_ui_visibility.retain(|r, _| alive(r));
        host_ephemerons::purge_dead(&mut self.fw, &alive);
        // #304 + ephemeron side tables: purge freed owner slots.
        self.sparse.retain(|r, _| alive(r));
        self.fw.sublists.retain(|r, _| alive(r));
        self.intent_meta.retain(|r, _| alive(r));
        self.view_props.retain(|(r, _), _| alive(r));
        self.attach_listeners.retain(|r, _| alive(r));
        self.vto.retain(|r, _| alive(r));
        self.vto_by_root.retain(|r, _| alive(r));
        self.activity_results.retain(|r, _| alive(r));
        self.tcp_sockets.retain(|r, _| alive(r));
        self.http_connections.retain(|r, _| alive(r));
        self.back_dispatchers.retain(|r, _| alive(r));
        self.back_callbacks.retain(|r, _| alive(r));
        #[cfg(feature = "native")]
        if let Some(native) = &mut self.native {
            cleared_weak += native.purge_dead_weak(&alive);
        }
        let alive_ref = |r: ObjRef| alive(&r);
        crate::jregex::gc_purge(&mut self.fw.regex, &alive_ref);
        crate::android_spannable::gc_purge(&mut self.fw.spannable, &alive_ref);
        crate::jio_chars::gc_purge(&mut self.fw.io_chars, &alive_ref);
        crate::org_json::gc_purge(&mut self.fw.org_json, &alive_ref);
        crate::xml_res::gc_purge(&mut self.fw.xml, &alive_ref);
        crate::jrandom::gc_purge(&mut self.fw.random, &alive_ref);
        crate::android_uri::gc_purge(&mut self.fw.uri, &alive_ref);
        crate::jannotations::gc_purge(&mut self.fw.annotations, &alive_ref);
        #[cfg(feature = "virtual-devices")]
        self.fw.vdev.gc_purge(&alive);
        if std::env::var_os("RD_GC_TRACE").is_some() {
            eprintln!(
                "[rd gc] roots {:?} ({} B text, {} candidates) mark {:?} total {:?}",
                t_roots,
                root_len,
                m.marked.iter().filter(|x| **x).count(),
                t_mark,
                t0.elapsed()
            );
        }
        self.heap.promote();
        self.gc_slots_after = self.heap.len() - self.heap.free_slots();
        let prev = self.gc_stats.clone();
        let stats = GcStats {
            collections: prev.collections + 1,
            minor_collections: prev.minor_collections + u64::from(minor),
            major_collections: prev.major_collections + u64::from(!minor),
            last_kind: if minor { "minor" } else { "major" },
            last_traced_objects: traced_objects,
            last_live_objects: live,
            last_freed_objects: freed,
            last_freed_bytes: freed_bytes,
            last_used_before: used_before,
            last_used_after: self.heap.used(),
            last_pause_ms: t0.elapsed().as_secs_f64() * 1000.0,
            last_cleared_weak: cleared_weak,
            last_cleared_weak_keys: cleared_weak_keys,
            total_freed_objects: prev.total_freed_objects + freed as u64,
            total_freed_bytes: prev.total_freed_bytes + freed_bytes as u64,
        };
        self.gc_stats = stats.clone();
        stats
    }

    /// 仅在安全点处理应用的回收请求或堆压力，`RD_GC=off` 同时禁用这两种触发方式。
    pub fn maybe_gc(&mut self) -> Option<GcStats> {
        if std::env::var("RD_GC")
            .map(|v| v == "off" || v == "0")
            .unwrap_or(false)
        {
            self.guest_gc_pending = false;
            return None;
        }
        if self.guest_gc_pending {
            return Some(self.gc());
        }
        if !self.gc_due() {
            return None;
        }
        let minor = self.gc_stats.collections % 8 != 7
            && self.heap.used() < self.heap.budget().saturating_mul(3) / 4
            && self.heap.len() - self.heap.free_slots() < crate::heap::MAX_OBJECTS * 3 / 4;
        let mut stats = self.collect_generation(minor);
        // A minor cannot reclaim old garbage. Escalate rather than repeatedly
        // returning a full heap to a caller that is about to allocate again.
        if minor && self.heap.used() >= self.heap.budget() / 2 {
            stats = self.gc();
        }
        Some(stats)
    }

    #[inline]
    pub(crate) fn gc_due(&self) -> bool {
        if self.guest_gc_pending {
            return true;
        }
        // ADR 034 C: caminho rápido, mesmo teste de `gc_due_slow` (lido antes).
        if !self.gc_frames.is_empty()
            && self.heap.used() <= self.gc_stats.last_used_after
            && self.heap.len() - self.heap.free_slots() <= self.gc_slots_after
        {
            return false;
        }
        self.gc_due_slow()
    }

    #[inline(never)]
    fn gc_due_slow(&self) -> bool {
        let slots = self.heap.len() - self.heap.free_slots();
        // A live/pinned heap may remain above a pressure watermark. Never
        // collect every interpreter instruction when the previous GC could
        // not reclaim it: require growth and use remaining-slot headroom.
        if !self.gc_frames.is_empty()
            && self.heap.used() <= self.gc_stats.last_used_after
            && slots <= self.gc_slots_after
        {
            return false;
        }
        let slot_limit = if self.gc_frames.is_empty() {
            crate::heap::MAX_OBJECTS * 3 / 4
        } else {
            (crate::heap::MAX_OBJECTS * 3 / 4).max(
                self.gc_slots_after
                    .saturating_add(((crate::heap::MAX_OBJECTS - self.gc_slots_after) / 2).max(1)),
            )
        };
        let base = self.gc_stats.last_used_after;
        let cap = if base < self.heap.budget() / 2 {
            self.heap.budget() / 2
        } else {
            base.saturating_add((self.heap.budget() - base) / 2)
        };
        let threshold = base
            .saturating_mul(2)
            .max(base.saturating_add(16 << 20))
            .min(cap);
        (self.heap.used() >= threshold || slots >= slot_limit)
            && !std::env::var("RD_GC")
                .map(|v| v == "off" || v == "0")
                .unwrap_or(false)
    }

    /// Protect allocations made by a Rust host dispatch while permitting a
    /// guest callback to collect its own allocations.
    pub(crate) fn with_host_roots<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let depth = self.heap.gc_scope_depth();
        self.heap.gc_host_enter(false);
        let out = f(self);
        self.heap.gc_host_restore(depth);
        out
    }

    pub(crate) fn publish_frame_roots(
        &mut self,
        regs: &[Value],
        result: &Value,
        exception: Option<ObjRef>,
    ) {
        if let Some(roots) = self.gc_frames.last_mut() {
            roots.clear();
            roots.extend(
                regs.iter()
                    .chain(std::iter::once(result))
                    .filter_map(|v| match v {
                        Value::Obj(r) => Some(*r),
                        _ => None,
                    }),
            );
            roots.extend(exception);
        }
    }

    /// Statistics of the collector so far.
    pub fn gc_stats(&self) -> &GcStats {
        &self.gc_stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streaming_collector_matches_legacy_root_and_graph_oracle_across_seeded_heaps() {
        for seed in 1..=64u64 {
            let mut state = seed.wrapping_mul(0x1234_5678_9abc_def1);
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let mut vm = Engine::new(vec![], Default::default());
            let mut refs = Vec::new();
            for i in 0..192 {
                let class = match i % 8 {
                    0 => "Ljava/lang/ref/WeakReference;",
                    1 => "Ljava/lang/ref/PhantomReference;",
                    2 => "Ljava/lang/ref/SoftReference;",
                    5 if i % 16 == 5 => "Ljava/util/WeakHashMap;",
                    5 => "Ljava/util/HashMap;",
                    _ => "LGraphNode;",
                };
                let r = if i % 8 == 3 {
                    vm.heap
                        .alloc_array(crate::heap::ElemKind::Obj, 2, "Ljava/lang/Object;")
                        .unwrap()
                } else {
                    vm.heap.alloc_instance(class.into(), vec![]).unwrap()
                };
                refs.push(r);
            }
            for (i, &r) in refs.iter().enumerate() {
                let left = refs[next() as usize % refs.len()];
                let right = refs[next() as usize % refs.len()];
                match i % 8 {
                    0..=2 => {
                        vm.heap.put_field(r, "referent", Value::Obj(left)).unwrap();
                        vm.heap.put_field(r, "strong", Value::Obj(right)).unwrap();
                    }
                    3 => vm
                        .heap
                        .array_elems_mut(r)
                        .unwrap()
                        .extend([Value::Obj(left), Value::Obj(right)]),
                    4 => {
                        vm.fw.objects.insert(
                            r,
                            HostObj::List {
                                elems: vec![Value::Obj(left), Value::Int(right as i32)],
                            },
                        );
                    }
                    5 => {
                        vm.fw.objects.insert(
                            r,
                            HostObj::Map {
                                entries: vec![
                                    (Value::Obj(left), Value::Obj(right)),
                                    (Value::Null, Value::Int(0)),
                                ],
                            },
                        );
                    }
                    6 => {
                        vm.fw.objects.insert(
                            r,
                            HostObj::Bundle {
                                map: vec![(format!("numeric{left}"), Value::Int(right as i32))],
                            },
                        );
                    }
                    _ => {
                        vm.heap.put_field(r, "child", Value::Obj(left)).unwrap();
                    }
                }
            }
            for i in 0..3 {
                vm.statics.insert(
                    ("LGraphRoots;".into(), format!("root{i}")),
                    Value::Obj(refs[next() as usize % refs.len()]),
                );
            }
            vm.statics.insert(
                ("LGraphRoots;".into(), "conservative scalar".into()),
                Value::Int(refs[next() as usize % refs.len()] as i32),
            );
            // Independent reference traversal: the original buffered tokenizer,
            // manual precise edges, conservative non-collection host halves,
            // and ephemeron/weak-key rules. No streaming scanner is used here.
            let n = vm.heap.len();
            let mut text = String::new();
            vm.write_gc_roots(&mut text);
            let mut stack = Vec::new();
            scan_refs(&text, n, &mut stack);
            let mut expected = vec![false; n + 1];
            while let Some(r) = stack.pop() {
                if r == 0 || r as usize > n || expected[r as usize] {
                    continue;
                }
                expected[r as usize] = true;
                match vm.heap.get(r).unwrap() {
                    HeapObj::Instance { class, fields } => {
                        for (name, value) in fields {
                            if &**name == "referent"
                                && matches!(
                                    &**class,
                                    "Ljava/lang/ref/WeakReference;"
                                        | "Ljava/lang/ref/PhantomReference;"
                                )
                            {
                                continue;
                            }
                            if let Value::Obj(child) = value {
                                stack.push(*child);
                            }
                        }
                    }
                    HeapObj::Array { elems, .. } => {
                        for value in elems {
                            if let Value::Obj(child) = value {
                                stack.push(*child);
                            }
                        }
                    }
                    HeapObj::Str(_) => {}
                }
                match vm.fw.objects.get(&r) {
                    Some(HostObj::List { elems }) | Some(HostObj::Iter { elems, .. }) => {
                        for value in elems {
                            if let Value::Obj(child) = value {
                                stack.push(*child);
                            }
                        }
                    }
                    Some(HostObj::Map { entries }) => {
                        for (key, value) in entries {
                            if vm.heap.class_of(r).unwrap() != "Ljava/util/WeakHashMap;" {
                                if let Value::Obj(child) = key {
                                    stack.push(*child);
                                }
                            }
                            if let Value::Obj(child) = value {
                                stack.push(*child);
                            }
                        }
                    }
                    Some(host) => scan_refs(&format!("{host:?}"), n, &mut stack),
                    None => {}
                }
            }
            let stats = vm.gc();
            assert_eq!(
                stats.last_live_objects,
                expected.iter().skip(1).filter(|v| **v).count(),
                "seed={seed}"
            );
            assert_eq!(
                stats.last_freed_objects,
                n - stats.last_live_objects,
                "seed={seed}"
            );
            for &r in &refs {
                assert_eq!(
                    vm.heap.class_of(r).unwrap() != FREED_CLASS,
                    expected[r as usize],
                    "seed={seed} object={r}"
                );
                if !expected[r as usize] {
                    assert!(!vm.fw.objects.contains_key(&r));
                    continue;
                }
                if matches!(
                    vm.heap.class_of(r).unwrap(),
                    "Ljava/lang/ref/WeakReference;" | "Ljava/lang/ref/PhantomReference;"
                ) {
                    if let Value::Obj(referent) = vm.heap.get_field(r, "referent").unwrap() {
                        assert!(expected[referent as usize]);
                    }
                }
                if vm.heap.class_of(r).unwrap() == "Ljava/util/WeakHashMap;" {
                    if let Some(HostObj::Map { entries }) = vm.fw.objects.get(&r) {
                        for (key, _) in entries {
                            if let Value::Obj(key) = key {
                                assert!(expected[*key as usize]);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn streaming_scanner_exhausts_short_tokens_and_all_write_partitions() {
        // Independent, non-saturating oracle: these short ASCII tokens fit in
        // u64. Existing tests separately cover Unicode and saturating overflow.
        // Enumerate every text over this alphabet, then every possible split
        // between its bytes, including empty formatter writes at every split.
        const ALPHABET: &[u8] = b"019|";
        for len in 0usize..=6 {
            for mut encoding in 0..ALPHABET.len().pow(len as u32) {
                let mut bytes = vec![0; len];
                for byte in &mut bytes {
                    *byte = ALPHABET[encoding % ALPHABET.len()];
                    encoding /= ALPHABET.len();
                }
                let text = std::str::from_utf8(&bytes).unwrap();
                for n in [0, 1, 9, 99, crate::heap::MAX_OBJECTS] {
                    let expected: Vec<ObjRef> = text
                        .split('|')
                        .filter_map(|token| token.parse::<u64>().ok())
                        .filter(|value| (1..=n as u64).contains(value))
                        .map(|value| value as ObjRef)
                        .collect();
                    for partitions in 0..(1usize << len.saturating_sub(1)) {
                        let mut actual = Vec::new();
                        let mut sink = RefScanner::new(n, |r| actual.push(r));
                        let mut start = 0;
                        for end in 1..len {
                            if partitions & (1 << (end - 1)) != 0 {
                                sink.write_str(&text[start..end]).unwrap();
                                sink.write_str("").unwrap();
                                start = end;
                            }
                        }
                        sink.write_str(&text[start..]).unwrap();
                        assert_eq!(sink.finish(), text.len());
                        assert_eq!(actual, expected, "n={n} text={text:?} splits={partitions}");
                    }
                }
            }
        }
    }

    #[test]
    fn streaming_scanner_matches_buffered_scanner_at_every_utf8_boundary() {
        let cases = [
            "",
            "0",
            "00000000001",
            "12",
            "1234",
            "-1 +2 3.4 5e6 0x7f8",
            "α12β345🌳٦٧٨9\n10\t11",
            "\\u{0012} \\\"34\\\"",
            "18446744073709551615 18446744073709551616 999999999999999999999999999999999999 2",
            "[Some(1), Obj(234), Int(-56), Long(0), {name: \"789\"}]",
        ];
        for n in [0, 1, 9, 255, 1024, crate::heap::MAX_OBJECTS, usize::MAX] {
            for text in cases {
                let mut expected = Vec::new();
                scan_refs(text, n, &mut expected);
                for cut in (0..=text.len()).filter(|i| text.is_char_boundary(*i)) {
                    let mut actual = Vec::new();
                    let mut sink = RefScanner::new(n, |r| actual.push(r));
                    sink.write_str(&text[..cut]).unwrap();
                    sink.write_str("").unwrap();
                    sink.write_str(&text[cut..]).unwrap();
                    assert_eq!(sink.finish(), text.len());
                    assert_eq!(actual, expected, "n={n} cut={cut} text={text:?}");
                }
                let mut actual = Vec::new();
                let mut sink = RefScanner::new(n, |r| actual.push(r));
                for c in text.chars() {
                    sink.write_char(c).unwrap();
                }
                assert_eq!(sink.finish(), text.len());
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn streaming_scanner_differential_random_chunks_and_overflow() {
        // Fixed seed: reproducible property-style differential coverage,
        // independent of formatting chunk boundaries or an extra dependency.
        let mut seed = 0x5eed_1234_2026_1020u64;
        fn next(seed: &mut u64) -> u64 {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            *seed
        }
        let pieces = [
            "0",
            "1",
            "9",
            "00000",
            "18446744073709551616",
            "9876543210",
            "|",
            "-",
            ".",
            "e",
            "α",
            "🌳",
            "٣",
            "\n",
            "\\u{12}",
            "Obj(",
        ];
        for _ in 0..2048 {
            let n = (next(&mut seed) as usize) & 0xffff;
            let mut text = String::new();
            for _ in 0..96 {
                text.push_str(pieces[(next(&mut seed) as usize) % pieces.len()]);
            }
            let mut expected = Vec::new();
            scan_refs(&text, n, &mut expected);
            let mut actual = Vec::new();
            let mut sink = RefScanner::new(n, |r| actual.push(r));
            let mut start = 0;
            while start < text.len() {
                let mut end = (start + 1 + (next(&mut seed) % 23) as usize).min(text.len());
                while !text.is_char_boundary(end) {
                    end += 1;
                }
                sink.write_str(&text[start..end]).unwrap();
                start = end;
            }
            assert_eq!(sink.finish(), text.len());
            assert_eq!(actual, expected, "n={n} text={text:?}");
        }
    }

    #[test]
    fn streaming_engine_roots_equal_buffered_roots_and_restore_host_tables() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..128 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        vm.statics
            .insert(("LRoot123;".into(), "field9".into()), Value::Obj(99));
        vm.statics.insert(
            ("LRoot;".into(), "184467440737095516160🌳".into()),
            Value::Long(123),
        );
        vm.fw.objects.insert(
            100,
            HostObj::Bundle {
                map: vec![("hidden124".into(), Value::Obj(127))],
            },
        );
        let before = format!("{:?}", vm.fw);
        let mut text = String::new();
        vm.write_gc_roots(&mut text);
        let mut expected = Vec::new();
        scan_refs(&text, vm.heap.len(), &mut expected);
        let mut actual = Vec::new();
        let mut scanner = RefScanner::new(vm.heap.len(), |r| actual.push(r));
        vm.write_gc_roots(&mut scanner);
        assert_eq!(scanner.finish(), text.len());
        assert_eq!(actual, expected);
        assert_eq!(format!("{:?}", vm.fw), before);
        // Weak host-object contents must not accidentally become strong roots.
        assert!(!actual.contains(&127));
    }

    #[test]
    fn active_executor_roots_pending_tasks_only_until_drain_ends() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..64 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        let executor = vm.heap.alloc_instance("LPool;".into(), vec![]).unwrap();
        let task = vm.heap.alloc_instance("LTask;".into(), vec![]).unwrap();
        vm.threads.executor_queues.insert(executor, [task].into());
        vm.gc();
        assert_eq!(vm.heap.class_of(executor).unwrap(), "LPool;");
        assert_eq!(vm.heap.class_of(task).unwrap(), "LTask;");
        vm.threads.executor_queues.remove(&executor);
        vm.gc();
        assert_eq!(vm.heap.class_of(executor).unwrap(), FREED_CLASS);
        assert_eq!(vm.heap.class_of(task).unwrap(), FREED_CLASS);
    }

    #[test]
    fn nested_host_scope_returns_stay_rooted_until_the_outer_callback_returns() {
        let mut vm = Engine::new(vec![], Default::default());
        // Avoid small ObjRef ids retained by conservative scalar roots.
        for _ in 0..64 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        vm.gc_frames.push(vec![]);
        let r = vm.with_host_roots(|vm| {
            let r = vm.with_host_roots(|vm| {
                vm.heap
                    .alloc_string("nested host temporary".into())
                    .unwrap()
            });
            vm.gc();
            assert_eq!(vm.heap.as_str(r).unwrap(), "nested host temporary");
            r
        });
        vm.gc_frames.pop();
        vm.gc();
        assert_eq!(
            vm.heap.class_of(r).unwrap(),
            FREED_CLASS,
            "pins must not leak after the enclosing callback ends"
        );
    }

    #[test]
    fn guest_gc_hints_resume_after_the_interval_even_without_heap_growth() {
        let mut vm = Engine::new(vec![], Default::default());
        vm.gc_frames.push(vec![]);
        assert!(!vm.gc_due());
        vm.request_guest_gc();
        vm.request_guest_gc();
        assert!(vm.gc_due());
        assert_eq!(vm.maybe_gc().unwrap().major_collections, 1);
        assert!(!vm.gc_due());
        vm.fuel_used = vm.next_guest_gc_fuel - 1;
        vm.reset_fuel_window();
        vm.request_guest_gc();
        assert!(!vm.gc_due());
        vm.fuel_used += 1;
        vm.request_guest_gc();
        assert!(vm.gc_due());
        assert_eq!(vm.gc().major_collections, 2);
        assert!(!vm.gc_due());
    }

    #[test]
    fn slot_pressure_does_not_recollect_unchanged_pinned_heap_each_instruction() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..crate::heap::MAX_OBJECTS * 3 / 4 + 8 {
            vm.heap.alloc_instance("LExisting;".into(), vec![]).unwrap();
        }
        let scope = vm.heap.gc_scope_depth();
        vm.heap.gc_host_enter(true);
        vm.gc_frames.push(vec![]);
        assert!(vm.gc_due());
        vm.maybe_gc().unwrap();
        assert!(!vm.gc_due());
        assert!(vm.maybe_gc().is_none());
        vm.heap.alloc_instance("LNew;".into(), vec![]).unwrap();
        assert!(!vm.gc_due(), "growth must reach the backed-off watermark");
        vm.gc_frames.pop();
        vm.heap.gc_scope_restore(scope);
        assert!(
            vm.gc_due(),
            "tool boundary can collect after host pins are released"
        );
        vm.gc();
        assert!(
            vm.heap.len() - vm.heap.free_slots() <= 16,
            "only conservative scalar roots may remain"
        );
    }

    #[test]
    fn host_temporary_from_guest_return_survives_another_guest_callback() {
        use rd_testsupport::vm::*;
        let mut b = DexBuilder::new();
        let c = b.class("LCaso;", "Ljava/lang/Object;");
        let ty = b.type_idx("[B");
        let mut make = op11n(0x12, 0, 1);
        make.extend(op22c(0x23, 1, 0, ty));
        make.extend(op11x(0x11, 1));
        b.direct(
            c,
            "make",
            "[B",
            vec![],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(2, 0, 0, make)),
        );
        let mut code = op11n(0x12, 0, 0);
        code.extend(op21s(0x13, 1, 100));
        code.extend(op21s(0x13, 2, 32767));
        let start = code.len();
        code.extend(op22c(0x23, 3, 2, ty));
        code.extend(op22b(0xd8, 0, 0, 1));
        let at = code.len();
        code.extend(op22t(0x34, 0, 1, start as i16 - at as i16));
        code.extend(op11x(0x0f, 0));
        b.direct(
            c,
            "run",
            "I",
            vec![],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(4, 0, 0, code)),
        );
        let dex = rd_dex::Dex::parse(b.finish()).unwrap();
        let mut vm = Engine::new(
            vec![dex],
            crate::VmConfig {
                heap_budget: 4 << 20,
                ..Default::default()
            },
        );
        // Simulate a suspended Java caller around an inline host callback.
        vm.gc_frames.push(vec![]);
        vm.with_host_roots(|vm| {
            let Value::Obj(r) = vm.invoke_static("LCaso;", "make", "()[B", &[]).unwrap() else {
                panic!()
            };
            vm.invoke_static("LCaso;", "run", "()I", &[]).unwrap();
            assert_eq!(vm.heap.as_array_elems(r).unwrap().0.len(), 1);
            assert!(vm.gc_stats.collections > 10);
        });
        vm.gc_frames.pop();
    }

    #[test]
    fn scan_finds_only_valid_refs() {
        let mut v = Vec::new();
        scan_refs("Obj(3) [7, 12] Int(0) x99 1000", 50, &mut v);
        assert_eq!(v, vec![3, 7, 12]);
    }

    #[test]
    fn host_module_tables_do_not_pin_unreachable_objects() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..64 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        let r_json = vm
            .heap
            .alloc_instance("Lorg/json/JSONObject;".into(), vec![])
            .unwrap();
        let r_rand = vm
            .heap
            .alloc_instance("Ljava/util/Random;".into(), vec![])
            .unwrap();
        let r_uri = vm
            .heap
            .alloc_instance("Landroid/net/Uri$Builder;".into(), vec![])
            .unwrap();
        let r_ann = vm
            .heap
            .alloc_instance("Ljava/lang/annotation/Annotation;".into(), vec![])
            .unwrap();
        let r_regex = vm
            .heap
            .alloc_instance("Ljava/util/regex/Matcher;".into(), vec![])
            .unwrap();
        let r_span = vm
            .heap
            .alloc_instance("Landroid/text/SpannableStringBuilder;".into(), vec![])
            .unwrap();
        let r_xml = vm
            .heap
            .alloc_instance("Landroid/content/res/TypedArray;".into(), vec![])
            .unwrap();

        let doc = serde_json::json!({"n": r_rand});
        vm.fw.org_json.docs.insert(r_json, doc);
        vm.fw.random.seeds.insert(r_rand, 12345);
        vm.fw.uri.builders.insert(r_uri, Default::default());
        vm.fw.annotations.instances.insert(r_ann);
        vm.fw.regex.matchers.insert(r_regex, Default::default());
        vm.fw.spannable.states.insert(r_span, Default::default());
        vm.fw.xml.arrays.insert(r_xml, Vec::new());

        vm.gc();

        for r in [r_json, r_rand, r_uri, r_ann, r_regex, r_span, r_xml] {
            assert_eq!(
                vm.heap.class_of(r).unwrap(),
                FREED_CLASS,
                "module side table must not pin ObjRef {r}"
            );
        }
        assert!(!vm.fw.org_json.docs.contains_key(&r_json));
        assert!(!vm.fw.random.seeds.contains_key(&r_rand));
        assert!(!vm.fw.uri.builders.contains_key(&r_uri));
        assert!(!vm.fw.annotations.instances.contains(&r_ann));
        assert!(!vm.fw.regex.matchers.contains_key(&r_regex));
        assert!(!vm.fw.spannable.states.contains_key(&r_span));
        assert!(!vm.fw.xml.arrays.contains_key(&r_xml));
    }

    #[test]
    fn png_pixels_are_released_with_the_bitmap() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..64 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        let image = rd_apk::png::Image {
            width: 1,
            height: 1,
            argb: vec![0xff00_ff00],
        };
        let bitmap = crate::graphics::png_bitmap(&mut vm, image).unwrap();
        let key = ("LHolder;".to_string(), "bitmap".to_string());
        vm.statics.insert(key.clone(), Value::Obj(bitmap));
        vm.gc();
        assert!(vm.gfx.images.contains_key(&bitmap));
        vm.statics.remove(&key);
        vm.gc();
        assert!(!vm.gfx.images.contains_key(&bitmap));
        assert!(!vm.gfx.objs.contains_key(&bitmap));
    }

    #[test]
    fn system_ui_visibility_is_purged_when_view_is_collected() {
        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..64 {
            vm.heap.alloc_instance("LPad;".into(), vec![]).unwrap();
        }
        let r_view = vm
            .heap
            .alloc_instance("Landroid/view/View;".into(), vec![])
            .unwrap();
        vm.system_ui_visibility.insert(r_view, 0x0000_1234);

        vm.gc();

        assert_eq!(vm.heap.class_of(r_view).unwrap(), FREED_CLASS);
        assert!(
            !vm.system_ui_visibility.contains_key(&r_view),
            "recycled ObjRef must not inherit stale system_ui_visibility"
        );
    }

    #[test]
    fn ephemeron_engine_tables_collect_dead_and_keep_live_referents() {
        fn alloc(vm: &mut Engine, cls: &str) -> ObjRef {
            vm.heap.alloc_instance(cls.into(), vec![]).unwrap()
        }
        fn alloc_str(vm: &mut Engine, s: &str) -> ObjRef {
            crate::intrinsics::alloc_string(vm, s.into()).unwrap()
        }

        let mut vm = Engine::new(vec![], Default::default());
        for _ in 0..64 {
            alloc(&mut vm, "LPad;");
        }
        // Unreachable entries in sublists, intent_meta, view_props, attach_listeners,
        // vto/vto_by_root, activity_results, back_dispatchers/back_callbacks.
        let dead_sub = alloc(&mut vm, "Ljava/util/ArrayList;");
        let dead_parent = alloc(&mut vm, "Ljava/util/ArrayList;");
        vm.fw.sublists.insert(dead_sub, (dead_parent, 0, 1));

        let dead_intent = alloc(&mut vm, "Landroid/content/Intent;");
        let dead_action = alloc_str(&mut vm, "dead.ACTION");
        vm.intent_meta.insert(
            dead_intent,
            crate::bundle::IntentMeta {
                action: Some(Value::Obj(dead_action)),
                ..Default::default()
            },
        );

        let dead_view = alloc(&mut vm, "Landroid/view/View;");
        let dead_tag = alloc_str(&mut vm, "dead_tag");
        let dead_listener = alloc(&mut vm, "LListener;");
        let tag_key = (dead_view, "tag".into());
        vm.view_props.insert(tag_key, Value::Obj(dead_tag));
        vm.attach_listeners.insert(dead_view, vec![dead_listener]);

        let dead_obs = alloc(&mut vm, "Landroid/view/ViewTreeObserver;");
        let dead_vto_l = alloc(&mut vm, "LVtoL;");
        vm.vto_by_root.insert(dead_view, dead_obs);
        vm.vto.insert(
            dead_obs,
            crate::vto::Observer {
                listeners: vec![("OnPreDrawListener".into(), dead_vto_l)],
                alive: true,
            },
        );

        let dead_act = alloc(&mut vm, "Landroid/app/Activity;");
        let dead_res_data = alloc(&mut vm, "Landroid/content/Intent;");
        let dead_disp = alloc(&mut vm, "LDisp;");
        let dead_cb = alloc(&mut vm, "LCb;");
        let dead_res = (-1, Some(dead_res_data));
        vm.activity_results.insert(dead_act, dead_res);
        vm.back_dispatchers.insert(dead_act, dead_disp);
        vm.back_callbacks.insert(dead_disp, vec![(1, dead_cb)]);

        // Reachable owners (pinned in statics) must keep their referents alive.
        let live_intent = alloc(&mut vm, "Landroid/content/Intent;");
        let live_action = alloc_str(&mut vm, "live.ACTION");
        vm.intent_meta.insert(
            live_intent,
            crate::bundle::IntentMeta {
                action: Some(Value::Obj(live_action)),
                ..Default::default()
            },
        );
        let k_intent = ("LKeep;".into(), "i".into());
        vm.statics.insert(k_intent, Value::Obj(live_intent));

        let live_sub = alloc(&mut vm, "Ljava/util/ArrayList;");
        let live_parent = alloc(&mut vm, "Ljava/util/ArrayList;");
        vm.fw.sublists.insert(live_sub, (live_parent, 0, 1));
        let k_sub = ("LKeep;".into(), "s".into());
        vm.statics.insert(k_sub, Value::Obj(live_sub));

        vm.gc();

        for r in [
            dead_sub,
            dead_parent,
            dead_intent,
            dead_action,
            dead_view,
            dead_tag,
            dead_listener,
            dead_obs,
            dead_vto_l,
            dead_act,
            dead_res_data,
            dead_disp,
            dead_cb,
        ] {
            assert_eq!(
                vm.heap.class_of(r).unwrap(),
                FREED_CLASS,
                "unreachable ephemeron object {r} must be collected"
            );
        }
        assert!(!vm.fw.sublists.contains_key(&dead_sub));
        assert!(!vm.intent_meta.contains_key(&dead_intent));
        assert!(!vm.view_props.contains_key(&(dead_view, "tag".into())));
        assert!(!vm.attach_listeners.contains_key(&dead_view));
        assert!(!vm.vto.contains_key(&dead_obs));
        assert!(!vm.vto_by_root.contains_key(&dead_view));
        assert!(!vm.activity_results.contains_key(&dead_act));
        assert!(!vm.back_dispatchers.contains_key(&dead_act));
        assert!(!vm.back_callbacks.contains_key(&dead_disp));

        // Live owners and their ephemeron referents must survive.
        assert_ne!(vm.heap.class_of(live_intent).unwrap(), FREED_CLASS);
        assert_ne!(vm.heap.class_of(live_action).unwrap(), FREED_CLASS);
        assert_ne!(vm.heap.class_of(live_sub).unwrap(), FREED_CLASS);
        assert_ne!(vm.heap.class_of(live_parent).unwrap(), FREED_CLASS);
    }
}
