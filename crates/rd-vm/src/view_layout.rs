//! View measure/layout/draw for app (DEX) views hosted in the window, plus
//! `View$MeasureSpec`, `ViewConfiguration`, `AnimationUtils` and `Trace`.
//!
//! **Measure and layout.**
//! - `View.measure(w, h)` calls the DEX `onMeasure` override when there is
//!   one. Otherwise it applies AOSP's default (`getDefaultSize`: the spec
//!   size).
//! - `setMeasuredDimension` stores the result; `getMeasuredWidth/Height`
//!   read it back.
//! - `View.layout(l, t, r, b)` stores the parent-relative frame
//!   (`getLeft`/`getTop`/…) and moves the host bounds to window coordinates
//!   (parent origin + l/t), so `view_tree`, hit-testing and screenshots agree.
//! - It calls `onSizeChanged` when the size changed, then `onLayout`.
//!
//! **Draw pass** (`Engine::draw_frame`). The host lays out its own views; for
//! each top-most DEX view in the content tree it runs `measure`/`layout` with
//! EXACTLY specs from the host bounds. It then records a transparent overlay
//! of each DEX view's `draw(Canvas)` (or `onDraw` + `dispatchDraw`) on a canvas
//! translated to the view's window origin. Host-only backgrounds/widgets stay
//! in the shared `rd-render::render_snapshot` base. The frame display list is
//! rasterized by `Engine::rasterize_frame` (graphics.rs).
//!
//! **ViewConfiguration** uses AOSP's dp constants scaled by the device density
//! (`android_res`). The timeouts are AOSP 14 values.

use crate::engine::Engine;
use crate::err::{Throwable, VmExit};
use crate::framework::HostObj;
use crate::graphics::image_view;
use crate::heap::ObjRef;
use crate::value::Value;

const EXACTLY: i32 = 0x4000_0000;
/// MeasureSpec.AT_MOST (`2 << 30`).
const AT_MOST: i32 = i32::MIN;
const VIEW_CONFIG: &str = "Landroid/view/ViewConfiguration;";
pub(crate) const CONTEXT_MENU_LISTENER_SIG: &str =
    "(Landroid/view/View$OnCreateContextMenuListener;)V";
const LAYOUT_INFLATER: &str = "Landroid/view/LayoutInflater;";
const WINDOW_INSETS: &str = "Landroid/view/WindowInsets;";
const STRICT_VM_POLICY: &str = "Landroid/os/StrictMode$VmPolicy;";
const STRICT_THREAD_POLICY: &str = "Landroid/os/StrictMode$ThreadPolicy;";
const SCROLLER: &str = "Landroid/widget/Scroller;";
const OVER_SCROLLER: &str = "Landroid/widget/OverScroller;";
const EDGE_EFFECT: &str = "Landroid/widget/EdgeEffect;";

/// The engine's `StrictMode.VmPolicy`/`ThreadPolicy` singleton: allocated on
/// first use and kept in `statics`, like the platform's per-process default.
fn strict_mode_policy(vm: &mut Engine, class: &str) -> Result<ObjRef, VmExit> {
    let key = (
        "Landroid/os/StrictMode;".to_string(),
        format!("rd_policy_singleton:{class}"),
    );
    if let Some(Value::Obj(r)) = vm.statics.get(&key) {
        return Ok(*r);
    }
    let r = vm.heap.alloc_instance(class.to_string(), Vec::new())?;
    vm.statics.insert(key, Value::Obj(r));
    Ok(r)
}

/// `View.getAutofillId()`: mint the view's `AutofillId` on first use and cache
/// it on the object, exactly like AOSP's `mAutofillId` (stable for the life of
/// the view). Works for host views and for DEX subclasses (`AndroidComposeView`)
/// because the cache lives in a heap field.
fn autofill_id_of(vm: &mut Engine, view: ObjRef) -> Result<Value, VmExit> {
    const FIELD: &str = "rd_autofill_id";
    if let Ok(Value::Obj(id)) = vm.heap.get_field(view, FIELD) {
        return Ok(Value::Obj(id));
    }
    let view_id = (view % i32::MAX as u32) as i32;
    let id = crate::android_stub_surfaces::new_view_autofill_id(vm, view_id)?;
    crate::err::put_field_result(vm.heap.put_field(view, FIELD, Value::Obj(id)))?;
    Ok(Value::Obj(id))
}
const LINEAR_INTERPOLATOR: &str = "Landroid/view/animation/LinearInterpolator;";
const DECELERATE_INTERPOLATOR: &str = "Landroid/view/animation/DecelerateInterpolator;";
const ACCELERATE_INTERPOLATOR: &str = "Landroid/view/animation/AccelerateInterpolator;";
const ACCELERATE_DECELERATE_INTERPOLATOR: &str =
    "Landroid/view/animation/AccelerateDecelerateInterpolator;";

pub(crate) fn density() -> f32 {
    std::env::var("RD_DENSITY_DPI")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(280.0)
        / 160.0
}
fn dp(x: f32) -> i32 {
    (x * density() + 0.5) as i32
}
fn int(v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Int(i)) => *i,
        _ => 0,
    }
}
fn bounds(vm: &Engine, v: ObjRef) -> Option<(i32, i32, i32, i32, Option<ObjRef>)> {
    match vm.fw.get(v) {
        Some(HostObj::View {
            x, y, w, h, parent, ..
        }) => Some((*x, *y, *w, *h, *parent)),
        _ => None,
    }
}
fn prop(vm: &Engine, v: ObjRef, k: &str) -> Option<i32> {
    match vm.view_props.get(&(v, k.to_string())) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    }
}
fn set_prop(vm: &mut Engine, v: ObjRef, k: &str, x: i32) {
    vm.view_props.insert((v, k.to_string()), Value::Int(x));
}

pub(crate) fn request_layout(vm: &mut Engine, recv: ObjRef) {
    // The measure cache is per view, so invalidate the entire ancestor path.
    let mut cur = Some(recv);
    for _ in 0..64 {
        let Some(v) = cur else { break };
        set_prop(vm, v, "rd_layout_requested", 1);
        cur = bounds(vm, v).and_then(|b| b.4);
    }
    vm.fw.traversal_pending = true;
}

/// `View.measure`: DEX `onMeasure` override or AOSP default.
pub(crate) fn measure(vm: &mut Engine, v: ObjRef, ws: i32, hs: i32) -> Result<(), VmExit> {
    // Android View.measure semantics (ADR 008 Stage 1b): same specs and no
    // pending requestLayout on this view -> the previous measured size is
    // still valid, skip onMeasure entirely. requestLayout bubbles the flag
    // to ancestors (see the requestLayout handler), so a changed child
    // re-measures its whole ancestor path, exactly like AOSP.
    if prop(vm, v, "rd_layout_requested").is_none()
        && prop(vm, v, "rd_wspec") == Some(ws)
        && prop(vm, v, "rd_hspec") == Some(hs)
        && prop(vm, v, "MeasuredWidth").is_some()
        && prop(vm, v, "MeasuredHeight").is_some()
    {
        return Ok(());
    }
    set_prop(vm, v, "rd_wspec", ws);
    set_prop(vm, v, "rd_hspec", hs);
    let measure_args = [Value::Int(ws), Value::Int(hs)];
    if crate::jcollections::guest_call(vm, v, "onMeasure", "(II)V", &measure_args)?.is_none() {
        // Platform containers such as FrameLayout and LinearLayout implement
        // onMeasure outside the APK DEX. Dispatch through the host framework
        // before falling back to View's getDefaultSize behavior.
        vm.invoke_instance(v, "onMeasure", "(II)V", &measure_args)?;
    }
    vm.view_props
        .remove(&(v, "rd_layout_requested".to_string()));
    Ok(())
}

/// `View.layout`: parent-relative frame + window-space host bounds.
pub(crate) fn layout(
    vm: &mut Engine,
    v: ObjRef,
    l: i32,
    t: i32,
    r: i32,
    b: i32,
) -> Result<(), VmExit> {
    let Some((_, _, ow, oh, parent)) = bounds(vm, v) else {
        return Ok(());
    };
    let (px, py) = parent
        .and_then(|p| bounds(vm, p))
        .map(|(x, y, ..)| (x, y))
        .unwrap_or((0, 0));
    let (nw, nh) = (r.saturating_sub(l).max(0), b.saturating_sub(t).max(0));
    // views laid out by the guest: window position = parent origin + frame
    let (ax, ay) = if prop(vm, v, "rd_host_root").is_some() {
        (l, t)
    } else {
        (px.saturating_add(l), py.saturating_add(t))
    };
    if let Some(HostObj::View { x, y, w, h, .. }) = vm.fw.objects.get_mut(&v) {
        *x = ax;
        *y = ay;
        *w = nw;
        *h = nh;
    }
    set_prop(vm, v, "rd_l", l);
    set_prop(vm, v, "rd_t", t);
    let changed = nw != ow || nh != oh || prop(vm, v, "rd_laid_out").is_none();
    set_prop(vm, v, "rd_laid_out", 1);
    if changed {
        crate::jcollections::guest_call(
            vm,
            v,
            "onSizeChanged",
            "(IIII)V",
            &[
                Value::Int(nw),
                Value::Int(nh),
                Value::Int(ow),
                Value::Int(oh),
            ],
        )?;
    }
    let layout_args = [
        Value::Int(changed as i32),
        Value::Int(l),
        Value::Int(t),
        Value::Int(r),
        Value::Int(b),
    ];
    if crate::jcollections::guest_call(vm, v, "onLayout", "(ZIIII)V", &layout_args)?.is_none() {
        // Platform containers lay out their children in native onLayout
        // methods that are not present in an APK's DEX files.
        vm.invoke_instance(v, "onLayout", "(ZIIII)V", &layout_args)?;
    }
    Ok(())
}

fn absolute_gravity(mut gravity: i32, layout_direction: i32) -> i32 {
    const RELATIVE_LAYOUT_DIRECTION: i32 = 0x0080_0000;
    const START: i32 = RELATIVE_LAYOUT_DIRECTION | 0x3;
    const END: i32 = RELATIVE_LAYOUT_DIRECTION | 0x5;
    const LEFT: i32 = 0x3;
    const RIGHT: i32 = 0x5;
    if gravity & RELATIVE_LAYOUT_DIRECTION != 0 {
        if gravity & START == START {
            gravity = (gravity & !START) | if layout_direction == 1 { RIGHT } else { LEFT };
        } else if gravity & END == END {
            gravity = (gravity & !END) | if layout_direction == 1 { LEFT } else { RIGHT };
        }
        gravity &= !RELATIVE_LAYOUT_DIRECTION;
    }
    gravity
}

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    // View.inflate(Context, @LayoutRes int, ViewGroup): equivale a
    // LayoutInflater.from(ctx).inflate(res, root); attachToRoot = (root != null).
    if class == "Landroid/view/View;" && name == "inflate" && args.len() == 3 {
        let context = match &args[0] {
            Value::Obj(c) => Some(*c),
            _ => None,
        };
        let resid = args[1].as_int()? as u32;
        let root = match &args[2] {
            Value::Obj(r) => Some(*r),
            _ => None,
        };
        let attach = root.is_some();
        let view =
            crate::inflate::inflate_resource_into_with_context(vm, resid, root, attach, context)?;
        return Ok(Some(Value::Obj(view)));
    }
    if class == "Landroid/view/Gravity;" && name == "getAbsoluteGravity" && args.len() == 2 {
        return Ok(Some(Value::Int(absolute_gravity(
            args[0].as_int()?,
            args[1].as_int()?,
        ))));
    }
    if class == "Landroid/view/Gravity;" && name == "apply" && args.len() == 6 {
        let gravity = absolute_gravity(args[0].as_int()?, args[5].as_int()?);
        let (width, height) = (args[1].as_int()?, args[2].as_int()?);
        let rect_obj = |value: &Value, label: &str| -> Result<ObjRef, VmExit> {
            value.as_ref()?.ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    format!("Gravity.apply {label} Rect == null"),
                ))
            })
        };
        let container = rect_obj(&args[3], "container")?;
        let out = rect_obj(&args[4], "outRect")?;
        let rect = |r: ObjRef, field: &str| {
            vm.heap
                .get_field(r, field)
                .ok()
                .and_then(|value| value.as_int().ok())
                .unwrap_or(0)
        };
        let (container_left, container_top, container_right, container_bottom) = (
            rect(container, "left"),
            rect(container, "top"),
            rect(container, "right"),
            rect(container, "bottom"),
        );
        let (left, right) = match gravity & 0x7 {
            0x7 => (container_left, container_right),
            0x1 => {
                let left = container_left.saturating_add(
                    container_right
                        .saturating_sub(container_left)
                        .saturating_sub(width)
                        / 2,
                );
                (left, left.saturating_add(width))
            }
            0x5 => (container_right.saturating_sub(width), container_right),
            _ => (container_left, container_left.saturating_add(width)),
        };
        let (top, bottom) = match gravity & 0x70 {
            0x70 => (container_top, container_bottom),
            0x10 => {
                let top = container_top.saturating_add(
                    container_bottom
                        .saturating_sub(container_top)
                        .saturating_sub(height)
                        / 2,
                );
                (top, top.saturating_add(height))
            }
            0x50 => (container_bottom.saturating_sub(height), container_bottom),
            _ => (container_top, container_top.saturating_add(height)),
        };
        for (field, value) in [
            ("left", left),
            ("top", top),
            ("right", right),
            ("bottom", bottom),
        ] {
            crate::err::put_field_result(vm.heap.put_field(out, field, Value::Int(value)))?;
        }
        return Ok(Some(Value::Null));
    }
    // D8 may keep the concrete ViewGroup subclass as the method-ref owner
    // for this inherited protected static helper (for example Toolbar).
    if name == "getChildMeasureSpec"
        && vm.cp.is_subtype(class, "Landroid/view/ViewGroup;")
        && args.len() == 3
    {
        let (spec, padding, child_dimension) =
            (args[0].as_int()?, args[1].as_int()?, args[2].as_int()?);
        return Ok(Some(Value::Int(crate::framework::child_measure_spec(
            spec,
            padding,
            child_dimension,
        ))));
    }
    if class == LAYOUT_INFLATER && name == "from" {
        let context = args
            .first()
            .ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "LayoutInflater.from(context): null context",
                ))
            })?
            .as_ref()?
            .ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "LayoutInflater.from(context): null context",
                ))
            })?;
        let service_name = crate::intrinsics::alloc_string(vm, "layout_inflater".to_string())?;
        let inflater = crate::m8::call_m8_instance(
            vm,
            "Landroid/content/Context;",
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            context,
            &[Value::Obj(service_name)],
        )?
        .ok_or_else(|| {
            crate::err::vm_error(
                "VM_TYPE_ERROR",
                "LayoutInflater.from: Context service shim returned no result",
            )
        })?;
        let Value::Obj(inflater) = inflater else {
            return Err(crate::err::vm_error(
                "VM_TYPE_ERROR",
                "LayoutInflater.from: layout_inflater service is not an object",
            )
            .into());
        };
        for field in ["mFactory", "mFactory2"] {
            if vm.heap.get_field(inflater, field).is_err() {
                crate::err::put_field_result(vm.heap.put_field(inflater, field, Value::Null))?;
            }
        }
        crate::err::put_field_result(vm.heap.put_field(inflater, "mContext", Value::Obj(context)))?;
        return Ok(Some(Value::Obj(inflater)));
    }
    let a = |i: usize| int(args.get(i));
    let is_view_class = vm.cp.is_subtype(class, "Landroid/view/View;");
    Ok(Some(match (class, name) {
        // WindowInsets.Type masks (AOSP constants, API 30+)
        ("Landroid/view/WindowInsets$Type;", t) => Value::Int(match t {
            "statusBars" => 1,
            "navigationBars" => 2,
            "captionBar" => 4,
            "ime" => 8,
            "systemGestures" => 16,
            "mandatorySystemGestures" => 32,
            "tappableElement" => 64,
            "displayCutout" => 128,
            "systemOverlays" => 256,
            "systemBars" => 1 | 2 | 4,
            _ => return Ok(None),
        }),
        ("Landroid/view/View$MeasureSpec;", "makeMeasureSpec" | "makeSafeMeasureSpec") => {
            Value::Int((a(0) & 0x3fff_ffff) | (a(1) & (0xC000_0000u32 as i32)))
        }
        ("Landroid/view/View$MeasureSpec;", "getMode") => {
            Value::Int(a(0) & (0xC000_0000u32 as i32))
        }
        ("Landroid/view/View$MeasureSpec;", "getSize") => Value::Int(a(0) & 0x3fff_ffff),
        (_, "resolveSize" | "resolveSizeAndState") if is_view_class => {
            let (size, spec) = (a(0), a(1));
            let (mode, ss) = (spec & (0xC000_0000u32 as i32), spec & 0x3fff_ffff);
            Value::Int(match mode {
                m if m == EXACTLY => ss,
                m if m == (0x8000_0000u32 as i32) => size.min(ss),
                _ => size,
            })
        }
        (_, "getDefaultSize") if is_view_class => {
            Value::Int(if a(1) & (0xC000_0000u32 as i32) == 0 {
                a(0)
            } else {
                a(1) & 0x3fff_ffff
            })
        }
        (_, "combineMeasuredStates") if is_view_class => Value::Int(a(0) | a(1)),
        (_, "generateViewId") if is_view_class => {
            let k = ("Lrd/View;".to_string(), "next_id".to_string());
            let raw = match vm.statics.get(&k) {
                Some(Value::Int(i)) if *i >= 1 => *i,
                _ => 1,
            };
            let n = if raw > 0x00ff_ffff { 1 } else { raw };
            let next = if n >= 0x00ff_ffff { 1 } else { n + 1 };
            vm.statics.insert(k, Value::Int(next));
            Value::Int(n)
        }
        (VIEW_CONFIG, "get") => {
            let k = ("Lrd/View;".to_string(), "view_configuration".to_string());
            if let Some(v) = vm.statics.get(&k) {
                v.clone()
            } else {
                let r = vm
                    .heap
                    .alloc_instance(VIEW_CONFIG.to_string(), Vec::new())?;
                vm.statics.insert(k, Value::Obj(r));
                Value::Obj(r)
            }
        }
        (VIEW_CONFIG, n) => match n {
            "getLongPressTimeout" => Value::Int(400),
            "getTapTimeout" => Value::Int(100),
            "getDoubleTapTimeout" => Value::Int(300),
            "getDoubleTapMinTime" => Value::Int(40),
            "getJumpTapTimeout" => Value::Int(500),
            "getKeyRepeatTimeout" => Value::Int(400),
            "getKeyRepeatDelay" => Value::Int(50),
            "getPressedStateDuration" => Value::Int(64),
            "getScrollBarFadeDuration" => Value::Int(250),
            "getScrollDefaultDelay" => Value::Int(300),
            "getZoomControlsTimeout" => Value::Long(3000),
            "getGlobalActionKeyTimeout" => Value::Long(500),
            "getMultiPressTimeout" => Value::Int(300),
            "getScrollFriction" => Value::Float(0.015),
            "getTouchSlop" => Value::Int(8),
            "getEdgeSlop" => Value::Int(12),
            "getMinimumFlingVelocity" => Value::Int(50),
            "getMaximumFlingVelocity" => Value::Int(8000),
            "getScrollBarSize" => Value::Int(4),
            "getFadingEdgeLength" => Value::Int(12),
            "getDefaultActionModeHideDuration" => Value::Long(2000),
            _ => return Ok(None),
        },
        ("Landroid/view/animation/AnimationUtils;", "currentAnimationTimeMillis") => {
            Value::Long(vm.fw.clock() as i64)
        }
        ("Landroid/view/animation/AnimationUtils;", "loadInterpolator") => {
            // Interpolator host: linear (identity). Apps use for animations;
            // headless VM has no animation loop, so identity is honest.
            let interp = vm
                .heap
                .alloc_instance(
                    "Landroid/view/animation/LinearInterpolator;".to_string(),
                    Vec::new(),
                )
                .map_err(crate::err::oom_throwable)?;
            Value::Obj(interp)
        }
        ("Landroid/os/Trace;", n) => match n {
            "isEnabled" => Value::Int(0),
            _ => Value::Null, // beginSection/endSection/async sections/counters: no tracer attached
        },
        // StrictMode is compiled into most apps but is off unless the app turns
        // it on. AOSP returns a real (default) policy object from the getters,
        // never null, and apps compare/round-trip them — returning null made
        // androidx.window's `getVmPolicy()` round-trip crash.
        ("Landroid/os/StrictMode;", "getVmPolicy") => {
            Value::Obj(strict_mode_policy(vm, STRICT_VM_POLICY)?)
        }
        ("Landroid/os/StrictMode;", "getThreadPolicy") => {
            Value::Obj(strict_mode_policy(vm, STRICT_THREAD_POLICY)?)
        }
        ("Landroid/os/StrictMode;", "setVmPolicy") => {
            if let Some(v @ Value::Obj(_)) = args.first() {
                vm.statics.insert(
                    (
                        "Landroid/os/StrictMode;".to_string(),
                        "rd_vm_policy".to_string(),
                    ),
                    v.clone(),
                );
            }
            Value::Null
        }
        ("Landroid/os/StrictMode;", "setThreadPolicy") => {
            if let Some(v @ Value::Obj(_)) = args.first() {
                vm.statics.insert(
                    (
                        "Landroid/os/StrictMode;".to_string(),
                        "rd_thread_policy".to_string(),
                    ),
                    v.clone(),
                );
            }
            Value::Null
        }
        // `noteSlowCall`/`noteDiskRead`/`noteNetwork`/… only report to the
        // active policy; with no policy enforcement in the virtual device they
        // are observations with no effect (AOSP does the same when disabled).
        ("Landroid/os/StrictMode;", n) if n.starts_with("note") => Value::Null,
        _ => return Ok(None),
    }))
}

/// The focused view if it is `v` or one of its descendants.
fn focus_within(vm: &Engine, v: ObjRef) -> Option<ObjRef> {
    let f = vm.fw.focused_view?;
    let mut cur = Some(f);
    for _ in 0..64 {
        let c = cur?;
        if c == v {
            return Some(f);
        }
        cur = match vm.fw.objects.get(&c) {
            Some(HostObj::View { parent, .. }) => *parent,
            _ => None,
        };
    }
    None
}

/// Moves window focus to `to` (None = clear), calling `onFocusChanged` on the
/// view losing focus and then on the one gaining it. Re-requesting the
/// current focus is a no-op (AOSP: `requestFocus` on a focused view returns
/// true without callbacks) — this also breaks callback re-entrancy.
fn move_focus(vm: &mut Engine, to: Option<ObjRef>, dir: i32) -> Result<(), VmExit> {
    const SIG: &str = "(ZILandroid/graphics/Rect;)V";
    let from = vm.fw.focused_view;
    if from == to {
        return Ok(());
    }
    vm.fw.focused_view = to;
    if let Some(old) = from {
        vm.invoke_instance(
            old,
            "onFocusChanged",
            SIG,
            &[Value::Int(0), Value::Int(dir), Value::Null],
        )?;
    }
    if let Some(new) = to {
        vm.invoke_instance(
            new,
            "onFocusChanged",
            SIG,
            &[Value::Int(1), Value::Int(dir), Value::Null],
        )?;
    }
    Ok(())
}

fn scroller_value(vm: &Engine, recv: ObjRef, field: &str, default: i32) -> i32 {
    match vm.view_props.get(&(recv, format!("rd_scroller_{field}"))) {
        Some(Value::Int(value)) => *value,
        _ => default,
    }
}

fn set_scroller_value(vm: &mut Engine, recv: ObjRef, field: &str, value: i32) {
    vm.view_props
        .insert((recv, format!("rd_scroller_{field}")), Value::Int(value));
}

fn scroller_intrinsic(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let arg = |i: usize| int(args.get(i));
    let get = |field: &str| scroller_value(vm, recv, field, 0);
    let set_position = |vm: &mut Engine, x: i32, y: i32| {
        set_scroller_value(vm, recv, "curr_x", x);
        set_scroller_value(vm, recv, "curr_y", y);
    };
    let value = match (name, sig) {
        ("<init>", _) => {
            for field in [
                "start_x", "start_y", "curr_x", "curr_y", "final_x", "final_y",
            ] {
                set_scroller_value(vm, recv, field, 0);
            }
            set_scroller_value(vm, recv, "finished", 1);
            Value::Null
        }
        ("isFinished", "()Z") => Value::Int(i32::from(get("finished") != 0)),
        ("isOverScrolled", "()Z") => Value::Int(0),
        ("getStartX", "()I") => Value::Int(get("start_x")),
        ("getStartY", "()I") => Value::Int(get("start_y")),
        ("getCurrX", "()I") => Value::Int(get("curr_x")),
        ("getCurrY", "()I") => Value::Int(get("curr_y")),
        ("getFinalX", "()I") => Value::Int(get("final_x")),
        ("getFinalY", "()I") => Value::Int(get("final_y")),
        ("getCurrVelocity", "()F") => Value::Float(0.0),
        ("getDuration" | "timePassed", "()I") => Value::Int(0),
        ("computeScrollOffset", "()Z") => {
            if get("finished") != 0 {
                Value::Int(0)
            } else {
                set_position(vm, get("final_x"), get("final_y"));
                set_scroller_value(vm, recv, "finished", 1);
                Value::Int(1)
            }
        }
        ("abortAnimation", "()V") => {
            set_position(vm, get("final_x"), get("final_y"));
            set_scroller_value(vm, recv, "finished", 1);
            Value::Null
        }
        ("forceFinished", "(Z)V") => {
            set_scroller_value(vm, recv, "finished", i32::from(arg(0) != 0));
            Value::Null
        }
        ("startScroll", _) if args.len() >= 4 => {
            let (x, y) = (arg(0), arg(1));
            set_scroller_value(vm, recv, "start_x", x);
            set_scroller_value(vm, recv, "start_y", y);
            set_position(vm, x, y);
            set_scroller_value(vm, recv, "final_x", x.saturating_add(arg(2)));
            set_scroller_value(vm, recv, "final_y", y.saturating_add(arg(3)));
            set_scroller_value(vm, recv, "finished", 0);
            Value::Null
        }
        ("fling", _) if args.len() >= 8 => {
            let (x, y) = (arg(0), arg(1));
            let min_x = arg(4);
            let max_x = arg(5);
            let min_y = arg(6);
            let max_y = arg(7);
            let final_x = x.saturating_add(arg(2) / 4).clamp(min_x, max_x);
            let final_y = y.saturating_add(arg(3) / 4).clamp(min_y, max_y);
            set_scroller_value(vm, recv, "start_x", x);
            set_scroller_value(vm, recv, "start_y", y);
            set_position(vm, x, y);
            set_scroller_value(vm, recv, "final_x", final_x);
            set_scroller_value(vm, recv, "final_y", final_y);
            set_scroller_value(
                vm,
                recv,
                "finished",
                i32::from(x == final_x && y == final_y),
            );
            Value::Null
        }
        ("springBack", _) if args.len() >= 6 => {
            let (x, y) = (arg(0), arg(1));
            let final_x = x.clamp(arg(2), arg(3));
            let final_y = y.clamp(arg(4), arg(5));
            set_scroller_value(vm, recv, "start_x", x);
            set_scroller_value(vm, recv, "start_y", y);
            set_position(vm, x, y);
            set_scroller_value(vm, recv, "final_x", final_x);
            set_scroller_value(vm, recv, "final_y", final_y);
            let changed = x != final_x || y != final_y;
            set_scroller_value(vm, recv, "finished", i32::from(!changed));
            Value::Int(i32::from(changed))
        }
        ("setFinalX", "(I)V") => {
            set_scroller_value(vm, recv, "final_x", arg(0));
            set_scroller_value(vm, recv, "finished", 0);
            Value::Null
        }
        ("setFinalY", "(I)V") => {
            set_scroller_value(vm, recv, "final_y", arg(0));
            set_scroller_value(vm, recv, "finished", 0);
            Value::Null
        }
        ("extendDuration" | "setFriction", _) => Value::Null,
        ("notifyHorizontalEdgeReached" | "notifyVerticalEdgeReached", _) => Value::Null,
        ("isScrollingInDirection", "(FF)Z") => Value::Int(0),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn interpolator_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let recognized = matches!(
        class,
        LINEAR_INTERPOLATOR
            | DECELERATE_INTERPOLATOR
            | ACCELERATE_INTERPOLATOR
            | ACCELERATE_DECELERATE_INTERPOLATOR
    );
    if !recognized {
        return Ok(None);
    }
    let factor_key = (recv, "rd_interpolator_factor".to_string());
    let factor = match vm.view_props.get(&factor_key) {
        Some(Value::Float(value)) => *value,
        _ => 1.0,
    };
    let arg_float = |index: usize| {
        args.get(index)
            .and_then(|value| value.as_float().ok())
            .unwrap_or(0.0)
    };
    match (name, sig) {
        ("<init>", _) => {
            if matches!(class, DECELERATE_INTERPOLATOR | ACCELERATE_INTERPOLATOR) {
                let value = if args.is_empty() { 1.0 } else { arg_float(0) };
                vm.view_props.insert(factor_key, Value::Float(value));
            }
            Ok(Some(Value::Null))
        }
        ("getInterpolation", "(F)F") => {
            let input = arg_float(0);
            let value = match class {
                LINEAR_INTERPOLATOR => input,
                DECELERATE_INTERPOLATOR => {
                    let inverse = 1.0 - input;
                    1.0 - if factor == 1.0 {
                        inverse * inverse
                    } else {
                        inverse.powf(2.0 * factor)
                    }
                }
                ACCELERATE_INTERPOLATOR => {
                    if factor == 1.0 {
                        input * input
                    } else {
                        input.powf(2.0 * factor)
                    }
                }
                _ => ((input + 1.0) * std::f32::consts::PI).cos() / 2.0 + 0.5,
            };
            Ok(Some(Value::Float(value)))
        }
        _ => Ok(None),
    }
}

fn edge_float(vm: &Engine, recv: ObjRef, field: &str, default: f32) -> f32 {
    match vm.view_props.get(&(recv, format!("rd_edge_{field}"))) {
        Some(Value::Float(value)) => *value,
        Some(Value::Int(value)) => *value as f32,
        _ => default,
    }
}

fn set_edge_float(vm: &mut Engine, recv: ObjRef, field: &str, value: f32) {
    vm.view_props
        .insert((recv, format!("rd_edge_{field}")), Value::Float(value));
}

fn edge_effect_intrinsic(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let distance = edge_float(vm, recv, "distance", 0.0);
    let f = |index: usize| {
        args.get(index)
            .and_then(|value| value.as_float().ok())
            .unwrap_or(0.0)
    };
    let i = |index: usize| int(args.get(index));
    let result = match (name, sig) {
        ("<init>", _) => {
            set_edge_float(vm, recv, "distance", 0.0);
            vm.view_props
                .insert((recv, "rd_edge_finished".to_string()), Value::Int(1));
            Value::Null
        }
        ("isFinished", "()Z") => Value::Int(i32::from(distance <= 0.0)),
        ("getDistance", "()F") => Value::Float(distance),
        ("onPull", "(F)V") | ("onPull", "(FF)V") => {
            let next = (distance + f(0).max(0.0)).clamp(0.0, 1.0);
            set_edge_float(vm, recv, "distance", next);
            vm.view_props.insert(
                (recv, "rd_edge_finished".to_string()),
                Value::Int(i32::from(next <= 0.0)),
            );
            Value::Null
        }
        ("onPullDistance", "(FF)F") => {
            let next = (distance + f(0)).clamp(0.0, 1.0);
            set_edge_float(vm, recv, "distance", next);
            vm.view_props.insert(
                (recv, "rd_edge_finished".to_string()),
                Value::Int(i32::from(next <= 0.0)),
            );
            Value::Float(next - distance)
        }
        ("onRelease" | "finish", "()V") => {
            set_edge_float(vm, recv, "distance", 0.0);
            vm.view_props
                .insert((recv, "rd_edge_finished".to_string()), Value::Int(1));
            Value::Null
        }
        ("onAbsorb", "(I)V") => {
            let next = if i(0) == 0 { 0.0 } else { 1.0 };
            set_edge_float(vm, recv, "distance", next);
            vm.view_props.insert(
                (recv, "rd_edge_finished".to_string()),
                Value::Int(i32::from(next <= 0.0)),
            );
            Value::Null
        }
        ("draw", "(Landroid/graphics/Canvas;)Z") => Value::Int(0),
        ("setSize", "(II)V") => {
            vm.view_props
                .insert((recv, "rd_edge_width".to_string()), Value::Int(i(0)));
            vm.view_props
                .insert((recv, "rd_edge_height".to_string()), Value::Int(i(1)));
            Value::Null
        }
        ("getMaxHeight", "()I") | ("getTargetHeight", "()I") => Value::Int(
            match vm.view_props.get(&(recv, "rd_edge_height".to_string())) {
                Some(Value::Int(value)) => *value,
                _ => 0,
            },
        ),
        ("setColor", "(I)V") => {
            vm.view_props
                .insert((recv, "rd_edge_color".to_string()), Value::Int(i(0)));
            Value::Null
        }
        ("getColor", "()I") => Value::Int(
            match vm.view_props.get(&(recv, "rd_edge_color".to_string())) {
                Some(Value::Int(value)) => *value,
                _ => 0,
            },
        ),
        ("setBlendMode", "(Landroid/graphics/BlendMode;)V") => Value::Null,
        _ => return Ok(None),
    };
    Ok(Some(result))
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if mref_class == SCROLLER || mref_class == OVER_SCROLLER {
        return scroller_intrinsic(vm, name, sig, recv, args);
    }
    if mref_class == crate::view_gesture::GESTURE_DETECTOR {
        return crate::view_gesture::instance_call(vm, name, sig, recv, args);
    }
    if mref_class == crate::view_scale_gesture::SCALE_GESTURE_DETECTOR {
        return crate::view_scale_gesture::instance_call(vm, name, sig, recv, args);
    }
    if mref_class == STRICT_VM_POLICY || mref_class == STRICT_THREAD_POLICY {
        // AOSP policies are value-less singletons: identity equality, the
        // object hash, and the platform `toString` shape.
        let v = match (name, sig) {
            ("equals", "(Ljava/lang/Object;)Z") => match args.first() {
                Some(Value::Obj(o)) => Value::Int(i32::from(*o == recv)),
                _ => Value::Int(0),
            },
            ("hashCode", "()I") => Value::Int(recv as i32),
            ("toString", "()Ljava/lang/String;") => {
                let n = if mref_class == STRICT_VM_POLICY {
                    "android.os.StrictMode.VmPolicy"
                } else {
                    "android.os.StrictMode.ThreadPolicy"
                };
                Value::Obj(crate::intrinsics::alloc_string(vm, n.to_string())?)
            }
            _ => return Ok(None),
        };
        return Ok(Some(v));
    }
    if matches!(
        mref_class,
        LINEAR_INTERPOLATOR
            | DECELERATE_INTERPOLATOR
            | ACCELERATE_INTERPOLATOR
            | ACCELERATE_DECELERATE_INTERPOLATOR
    ) {
        return interpolator_intrinsic(vm, mref_class, name, sig, recv, args);
    }
    if mref_class == EDGE_EFFECT {
        return edge_effect_intrinsic(vm, name, sig, recv, args);
    }
    if mref_class == WINDOW_INSETS {
        let value = match (name, sig) {
            ("<init>", _) => Value::Null,
            ("consumeDisplayCutout", "()Landroid/view/WindowInsets;")
            | ("consumeStableInsets", "()Landroid/view/WindowInsets;")
            | ("consumeSystemWindowInsets", "()Landroid/view/WindowInsets;") => Value::Obj(recv),
            ("getDisplayCutout", "()Landroid/view/DisplayCutout;") => Value::Null,
            ("getSystemGestureInsets", "()Landroid/graphics/Insets;")
            | ("getMandatorySystemGestureInsets", "()Landroid/graphics/Insets;")
            | ("getTappableElementInsets", "()Landroid/graphics/Insets;") => {
                Value::Obj(crate::graphics::new_platform_insets(vm, [0; 4])?)
            }
            ("getInsets", "(I)Landroid/graphics/Insets;")
            | ("getInsetsIgnoringVisibility", "(I)Landroid/graphics/Insets;") => {
                Value::Obj(crate::graphics::new_platform_insets(vm, [0; 4])?)
            }
            ("isVisible", "(I)Z") => Value::Int(0),
            ("getSystemWindowInsetLeft", "()I")
            | ("getSystemWindowInsetTop", "()I")
            | ("getSystemWindowInsetRight", "()I")
            | ("getSystemWindowInsetBottom", "()I")
            | ("getStableInsetLeft", "()I")
            | ("getStableInsetTop", "()I")
            | ("getStableInsetRight", "()I")
            | ("getStableInsetBottom", "()I") => Value::Int(0),
            ("hasSystemWindowInsets", "()Z")
            | ("hasStableInsets", "()Z")
            | ("isConsumed", "()Z")
            | ("isRound", "()Z") => Value::Int(0),
            _ => return Ok(None),
        };
        return Ok(Some(value));
    }
    if mref_class == crate::inflate::VIEW_STUB {
        return match (name, sig) {
            ("inflate", "()Landroid/view/View;") => view_stub_inflate(vm, recv),
            ("getInflatedId", "()I") => {
                Ok(Some(Value::Int(stub_int(vm, recv, "rd_stub_inflated_id"))))
            }
            ("getLayoutResource", "()I") => {
                Ok(Some(Value::Int(stub_int(vm, recv, "rd_stub_layout"))))
            }
            ("setInflatedId", "(I)V") | ("setLayoutResource", "(I)V") => {
                let field = if name == "setInflatedId" {
                    "rd_stub_inflated_id"
                } else {
                    "rd_stub_layout"
                };
                let id = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
                crate::err::put_field_result(vm.heap.put_field(recv, field, Value::Int(id)))?;
                Ok(Some(Value::Null))
            }
            _ => Ok(None),
        };
    }
    if mref_class == LAYOUT_INFLATER {
        return match (name, sig) {
            // `protected LayoutInflater(Context)`: subclasses (ex.: o
            // AsyncLayoutInflatePlus do Zoom) chamam isto via invoke-direct.
            ("<init>", "(Landroid/content/Context;)V") => {
                let context = match args.first() {
                    Some(Value::Obj(c)) => Value::Obj(*c),
                    _ => Value::Null,
                };
                crate::err::put_field_result(vm.heap.put_field(recv, "mContext", context))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory", Value::Null))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory2", Value::Null))?;
                Ok(Some(Value::Null))
            }
            // `protected LayoutInflater(LayoutInflater original, Context newContext)`:
            // copia os factories do original e usa o novo contexto.
            ("<init>", "(Landroid/view/LayoutInflater;Landroid/content/Context;)V") => {
                let original = match args.first() {
                    Some(Value::Obj(o)) => *o,
                    _ => {
                        return Err(VmExit::Exception(Throwable::new(
                            "Ljava/lang/NullPointerException;",
                            "LayoutInflater(original, context): original nulo",
                        )))
                    }
                };
                let context = match args.get(1) {
                    Some(Value::Obj(c)) => Value::Obj(*c),
                    _ => Value::Null,
                };
                let f1 = vm
                    .heap
                    .get_field(original, "mFactory")
                    .unwrap_or(Value::Null);
                let f2 = vm
                    .heap
                    .get_field(original, "mFactory2")
                    .unwrap_or(Value::Null);
                crate::err::put_field_result(vm.heap.put_field(recv, "mContext", context))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory", f1))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory2", f2))?;
                Ok(Some(Value::Null))
            }
            ("getFactory", "()Landroid/view/LayoutInflater$Factory;") => Ok(Some(
                vm.heap.get_field(recv, "mFactory").unwrap_or(Value::Null),
            )),
            ("getFactory2", "()Landroid/view/LayoutInflater$Factory2;") => Ok(Some(
                vm.heap.get_field(recv, "mFactory2").unwrap_or(Value::Null),
            )),
            ("setFactory", "(Landroid/view/LayoutInflater$Factory;)V") => {
                let factory = match args.first() {
                    Some(Value::Null | Value::Int(0)) | None => Value::Null,
                    Some(value) => value.clone(),
                };
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory", factory))?;
                Ok(Some(Value::Null))
            }
            ("setFactory2", "(Landroid/view/LayoutInflater$Factory2;)V") => {
                let factory = match args.first() {
                    Some(Value::Null | Value::Int(0)) | None => Value::Null,
                    Some(value) => value.clone(),
                };
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory", factory.clone()))?;
                crate::err::put_field_result(vm.heap.put_field(recv, "mFactory2", factory))?;
                Ok(Some(Value::Null))
            }
            ("getContext", "()Landroid/content/Context;") => Ok(Some(
                vm.heap.get_field(recv, "mContext").unwrap_or(Value::Null),
            )),
            ("cloneInContext", "(Landroid/content/Context;)Landroid/view/LayoutInflater;") => {
                let context = args
                    .first()
                    .ok_or_else(|| {
                        crate::err::vm_error("VM_TYPE_ERROR", "cloneInContext sem Context")
                    })?
                    .as_ref()
                    .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?
                    .ok_or_else(|| {
                        VmExit::Exception(Throwable::new(
                            "Ljava/lang/NullPointerException;",
                            "LayoutInflater.cloneInContext(context): null context",
                        ))
                    })?;
                let clone = vm
                    .heap
                    .alloc_instance(LAYOUT_INFLATER.to_string(), Vec::new())
                    .map_err(crate::err::oom_throwable)?;
                for (field, value) in [
                    (
                        "mFactory",
                        vm.heap.get_field(recv, "mFactory").unwrap_or(Value::Null),
                    ),
                    (
                        "mFactory2",
                        vm.heap.get_field(recv, "mFactory2").unwrap_or(Value::Null),
                    ),
                    ("mContext", Value::Obj(context)),
                ] {
                    crate::err::put_field_result(vm.heap.put_field(clone, field, value))?;
                }
                Ok(Some(Value::Obj(clone)))
            }
            ("inflate", "(ILandroid/view/ViewGroup;)Landroid/view/View;")
            | ("inflate", "(ILandroid/view/ViewGroup;Z)Landroid/view/View;") => {
                let resid = args
                    .first()
                    .ok_or_else(|| crate::err::vm_error("VM_TYPE_ERROR", "inflate sem resource"))?
                    .as_int()
                    .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?
                    as u32;
                let root = args
                    .get(1)
                    .ok_or_else(|| crate::err::vm_error("VM_TYPE_ERROR", "inflate sem root"))?
                    .as_ref()
                    .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?;
                let explicit_attach = sig == "(ILandroid/view/ViewGroup;Z)Landroid/view/View;";
                let attach = if explicit_attach {
                    args.get(2)
                        .ok_or_else(|| {
                            crate::err::vm_error("VM_TYPE_ERROR", "inflate sem attachToRoot")
                        })?
                        .as_int()
                        .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?
                        != 0
                } else {
                    root.is_some()
                };
                let context = vm
                    .heap
                    .get_field(recv, "mContext")
                    .ok()
                    .and_then(|value| value.as_ref().ok().flatten())
                    .or(vm.fw.current_activity);
                let view = crate::inflate::inflate_resource_into_with_context(
                    vm, resid, root, attach, context,
                )?;
                Ok(Some(Value::Obj(view)))
            }
            _ => Ok(None),
        };
    }
    if mref_class == VIEW_CONFIG {
        return Ok(Some(match name {
            "getScaledTouchSlop" => Value::Int(dp(8.0)),
            "getScaledPagingTouchSlop" | "getScaledWindowTouchSlop" => Value::Int(dp(16.0)),
            "getScaledDoubleTapSlop" => Value::Int(dp(100.0)),
            "getScaledMinimumFlingVelocity" => Value::Int(dp(50.0)),
            "getScaledMaximumFlingVelocity" => Value::Int(dp(8000.0)),
            "getScaledEdgeSlop" => Value::Int(dp(12.0)),
            "getScaledFadingEdgeLength" => Value::Int(dp(12.0)),
            "getScaledScrollBarSize" => Value::Int(dp(4.0)),
            "getScaledOverscrollDistance" => Value::Int(0),
            "getScaledOverflingDistance" => Value::Int(dp(6.0)),
            "getScaledHoverSlop" => Value::Int(dp(4.0)),
            "getScaledMinimumScalingSpan" => Value::Int(dp(170.0)),
            "getScaledHandwritingSlop" => Value::Int(dp(2.0)),
            "getScaledHandwritingGestureLineMargin" => Value::Int(dp(16.0)),
            "getScaledAmbiguousGestureMultiplier" => Value::Float(2.0),
            "getScaledHorizontalScrollFactor" | "getScaledVerticalScrollFactor" => {
                Value::Float(dp(64.0) as f32)
            }
            "getScaledMaximumDrawingCacheSize" => Value::Int(720 * 1440 * 4),
            "getScaledMinimumFlingVelocity2" => Value::Int(dp(50.0)),
            "hasPermanentMenuKey"
            | "isFadingMarqueeEnabled"
            | "shouldShowMenuShortcutsWhenKeyboardPresent" => Value::Int(0),
            _ if sig.ends_with(")I") => {
                // (inputDeviceId, axis, source) fling thresholds (API 34)
                Value::Int(if name.contains("Maximum") {
                    dp(8000.0)
                } else {
                    dp(50.0)
                })
            }
            _ => return Ok(None),
        }));
    }
    if mref_class == "Landroid/content/res/Configuration;" && name == "getLayoutDirection" {
        return Ok(Some(Value::Int(0))); // LTR
    }
    if !(mref_class.starts_with("Landroid/view/") || mref_class.starts_with("Landroid/widget/")) {
        return Ok(None);
    }
    let Some((x, y, w, h, _)) = bounds(vm, recv) else {
        // ViewParent.requestDisallowInterceptTouchEvent on a non-host parent
        return Ok(if name == "requestDisallowInterceptTouchEvent" {
            Some(Value::Null)
        } else {
            None
        });
    };
    let a = |i: usize| int(args.get(i));
    Ok(Some(match (name, sig) {
        // ── View hierarchy state (issue #228) ───────────────────────────────
        // Virtual entries: a DEX override of the very same method wins through
        // normal resolution (the resolve-gate returns None here); the host
        // default below mirrors AOSP. `dispatchSaveInstanceState` /
        // `dispatchRestoreInstanceState` host-default arms are also the
        // invoke-super landing via the inherited walk (framework.rs arms do
        // the same for the Landroid/ branch).
        ("saveHierarchyState", SIG_STATE_CONTAINER) => {
            let container = match args.first() {
                Some(Value::Obj(container)) => *container,
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "saveHierarchyState: container is null",
                    )))
                }
            };
            let recv_class = vm.heap.class_of(recv)?.to_string();
            if vm.cp.resolve_method(&recv_class, name, sig).is_some() {
                return Ok(None);
            }
            save_hierarchy_state(vm, recv, container)?;
            Value::Null
        }
        ("restoreHierarchyState", SIG_STATE_CONTAINER) => {
            let container = match args.first() {
                Some(Value::Obj(container)) => *container,
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "restoreHierarchyState: container is null",
                    )))
                }
            };
            let recv_class = vm.heap.class_of(recv)?.to_string();
            if vm.cp.resolve_method(&recv_class, name, sig).is_some() {
                return Ok(None);
            }
            restore_hierarchy_state(vm, recv, container)?;
            Value::Null
        }
        ("dispatchSaveInstanceState", SIG_STATE_CONTAINER) => {
            let container = match args.first() {
                Some(Value::Obj(container)) => *container,
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "dispatchSaveInstanceState: container is null",
                    )))
                }
            };
            let recv_class = vm.heap.class_of(recv)?.to_string();
            if vm.cp.resolve_method(&recv_class, name, sig).is_some() {
                return Ok(None);
            }
            dispatch_save_instance_state(vm, recv, container)?;
            Value::Null
        }
        ("dispatchRestoreInstanceState", SIG_STATE_CONTAINER) => {
            let container = match args.first() {
                Some(Value::Obj(container)) => *container,
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "dispatchRestoreInstanceState: container is null",
                    )))
                }
            };
            let recv_class = vm.heap.class_of(recv)?.to_string();
            if vm.cp.resolve_method(&recv_class, name, sig).is_some() {
                return Ok(None);
            }
            dispatch_restore_instance_state(vm, recv, container)?;
            Value::Null
        }
        ("measure", "(II)V") => {
            measure(vm, recv, a(0), a(1))?;
            Value::Null
        }
        ("layout", "(IIII)V") => {
            layout(vm, recv, a(0), a(1), a(2), a(3))?;
            Value::Null
        }
        ("setMeasuredDimension", "(II)V") => {
            set_prop(vm, recv, "MeasuredWidth", a(0) & 0x00ff_ffff);
            set_prop(vm, recv, "MeasuredHeight", a(1) & 0x00ff_ffff);
            Value::Null
        }
        ("getMeasuredWidth" | "getMeasuredWidthAndState", "()I") => {
            Value::Int(prop(vm, recv, "MeasuredWidth").unwrap_or(w))
        }
        ("getMeasuredHeight" | "getMeasuredHeightAndState", "()I") => {
            Value::Int(prop(vm, recv, "MeasuredHeight").unwrap_or(h))
        }
        ("getMeasuredState", "()I") => Value::Int(0),
        ("getRootWindowInsets", "()Landroid/view/WindowInsets;") => {
            if !vm.attached_views.contains(&recv) {
                Value::Null
            } else {
                let key = (
                    "Landroid/view/View;".to_string(),
                    "rd_empty_root_window_insets".to_string(),
                );
                let insets = match vm.statics.get(&key) {
                    Some(Value::Obj(insets)) => *insets,
                    _ => {
                        let insets = vm
                            .heap
                            .alloc_instance(WINDOW_INSETS.to_string(), Vec::new())?;
                        vm.statics.insert(key, Value::Obj(insets));
                        insets
                    }
                };
                Value::Obj(insets)
            }
        }
        (
            "dispatchApplyWindowInsets",
            "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
        ) => match args.first().cloned() {
            Some(Value::Obj(insets)) => vm.invoke_instance(
                recv,
                "onApplyWindowInsets",
                "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
                &[Value::Obj(insets)],
            )?,
            Some(Value::Null | Value::Int(0)) | None => Value::Null,
            Some(value) => value,
        },
        ("onApplyWindowInsets", "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;") => {
            args.first().cloned().unwrap_or(Value::Null)
        }
        (
            "computeSystemWindowInsets",
            "(Landroid/view/WindowInsets;Landroid/graphics/Rect;)Landroid/view/WindowInsets;",
        ) => {
            // The headless window currently supplies zero system insets. The
            // AOSP default reports those as local insets and consumes them;
            // WindowInsets.consumeSystemWindowInsets is modeled as identity.
            if let Some(Value::Obj(local)) = args.get(1) {
                for field in ["left", "top", "right", "bottom"] {
                    crate::err::put_field_result(vm.heap.put_field(*local, field, Value::Int(0)))?;
                }
            }
            match args.first() {
                Some(Value::Obj(insets)) => vm.invoke_instance(
                    *insets,
                    "consumeSystemWindowInsets",
                    "()Landroid/view/WindowInsets;",
                    &[],
                )?,
                Some(Value::Null | Value::Int(0)) | None => Value::Null,
                _ => Value::Null,
            }
        }
        ("setPaddingRelative", "(IIII)V") => {
            for (field, value) in [
                ("paddingStart", a(0)),
                ("paddingTop", a(1)),
                ("paddingEnd", a(2)),
                ("paddingBottom", a(3)),
                ("paddingLeft", a(0)), // headless device is LTR
                ("paddingRight", a(2)),
                ("paddingRelative", 1),
            ] {
                set_prop(vm, recv, field, value);
            }
            Value::Null
        }
        ("setPadding", "(IIII)V") => {
            for (field, value) in [
                ("paddingLeft", a(0)),
                ("paddingTop", a(1)),
                ("paddingRight", a(2)),
                ("paddingBottom", a(3)),
                ("paddingStart", a(0)),
                ("paddingEnd", a(2)),
                ("paddingRelative", 0),
            ] {
                set_prop(vm, recv, field, value);
            }
            Value::Null
        }
        ("getPaddingLeft", "()I") => Value::Int(prop(vm, recv, "paddingLeft").unwrap_or(0)),
        ("getPaddingTop", "()I") => Value::Int(prop(vm, recv, "paddingTop").unwrap_or(0)),
        ("getPaddingRight", "()I") => Value::Int(prop(vm, recv, "paddingRight").unwrap_or(0)),
        ("getPaddingBottom", "()I") => Value::Int(prop(vm, recv, "paddingBottom").unwrap_or(0)),
        ("getPaddingStart", "()I") => Value::Int(prop(vm, recv, "paddingStart").unwrap_or(0)),
        ("getPaddingEnd", "()I") => Value::Int(prop(vm, recv, "paddingEnd").unwrap_or(0)),
        ("isPaddingRelative", "()Z") => Value::Int(prop(vm, recv, "paddingRelative").unwrap_or(0)),
        ("setHorizontalScrollBarEnabled", "(Z)V") => {
            set_prop(vm, recv, "horizontalScrollBarEnabled", a(0));
            Value::Null
        }
        ("isHorizontalScrollBarEnabled", "()Z") => Value::Int(i32::from(
            prop(vm, recv, "horizontalScrollBarEnabled").unwrap_or(1) != 0,
        )),
        ("setVerticalScrollBarEnabled", "(Z)V") => {
            set_prop(vm, recv, "verticalScrollBarEnabled", a(0));
            Value::Null
        }
        ("isVerticalScrollBarEnabled", "()Z") => Value::Int(i32::from(
            prop(vm, recv, "verticalScrollBarEnabled").unwrap_or(1) != 0,
        )),
        ("setScrollbarFadingEnabled", "(Z)V") => {
            set_prop(vm, recv, "scrollbarFadingEnabled", a(0));
            Value::Null
        }
        ("isScrollbarFadingEnabled", "()Z") => Value::Int(i32::from(
            prop(vm, recv, "scrollbarFadingEnabled").unwrap_or(1) != 0,
        )),
        ("setScrollBarStyle", "(I)V") => {
            set_prop(vm, recv, "scrollBarStyle", a(0));
            Value::Null
        }
        ("getScrollBarStyle", "()I") => Value::Int(prop(vm, recv, "scrollBarStyle").unwrap_or(0)),
        ("getImportantForAccessibility", "()I") => {
            Value::Int(prop(vm, recv, "importantForAccessibility").unwrap_or(0))
        }
        ("getOutlineProvider", "()Landroid/view/ViewOutlineProvider;") => vm
            .view_props
            .get(&(recv, "outlineProvider".to_string()))
            .cloned()
            .unwrap_or(Value::Null),
        ("setOutlineProvider", "(Landroid/view/ViewOutlineProvider;)V") => {
            vm.view_props.insert(
                (recv, "outlineProvider".to_string()),
                args.first().cloned().unwrap_or(Value::Null),
            );
            Value::Null
        }
        ("getClipToOutline", "()Z") => {
            Value::Int(i32::from(prop(vm, recv, "clipToOutline").unwrap_or(0) != 0))
        }
        ("setClipToOutline", "(Z)V") => {
            set_prop(vm, recv, "clipToOutline", a(0));
            Value::Null
        }
        ("setImportantForAccessibility", "(I)V") => {
            set_prop(vm, recv, "importantForAccessibility", a(0));
            Value::Null
        }
        ("isLaidOut", "()Z") => {
            Value::Int(i32::from(prop(vm, recv, "rd_laid_out").unwrap_or(0) != 0))
        }
        ("requestLayout" | "forceLayout", "()V") => {
            request_layout(vm, recv);
            Value::Null
        }
        ("invalidate" | "postInvalidate" | "postInvalidateOnAnimation", _)
            if sig.ends_with(")V") =>
        {
            vm.fw.traversal_pending = true;
            Value::Null
        }
        // AOSP ViewGroup.drawChild: draw `child` on the parent's canvas,
        // translated to the child's parent-relative frame.
        ("drawChild", "(Landroid/graphics/Canvas;Landroid/view/View;J)Z") => {
            if let (Some(Value::Obj(c)), Some(Value::Obj(child))) = (args.first(), args.get(1)) {
                host_draw_child(vm, *c, *child)?;
            }
            Value::Int(0)
        }
        // AOSP: post-concat the ancestors' offsets (view transforms such as
        // rotation/scale are not modelled → pure window translation)
        ("transformMatrixToGlobal" | "transformMatrixToLocal", "(Landroid/graphics/Matrix;)V") => {
            if let Some(Value::Obj(m)) = args.first() {
                let s = if name == "transformMatrixToGlobal" {
                    1.0
                } else {
                    -1.0
                };
                vm.invoke_instance(
                    *m,
                    "postTranslate",
                    "(FF)Z",
                    &[Value::Float(s * x as f32), Value::Float(s * y as f32)],
                )?;
            }
            Value::Null
        }
        // View transforms (rotation/scale/translation properties) are not
        // modelled: the view matrix is the identity
        ("getMatrix" | "getInverseMatrix", "()Landroid/graphics/Matrix;") => {
            Value::Obj(crate::graphics::new_identity_matrix(vm)?)
        }
        ("hasIdentityMatrix", "()Z") => Value::Int(1),
        // View.post* — the attached view's handler is the main looper
        ("post" | "postOnAnimation", "(Ljava/lang/Runnable;)Z" | "(Ljava/lang/Runnable;)V") => {
            if let Some(Value::Obj(r)) = args.first() {
                view_post(vm, *r, 0)?;
            }
            if sig.ends_with('Z') {
                Value::Int(1)
            } else {
                Value::Null
            }
        }
        (
            "postDelayed" | "postOnAnimationDelayed",
            "(Ljava/lang/Runnable;J)Z" | "(Ljava/lang/Runnable;J)V",
        ) => {
            if let Some(Value::Obj(r)) = args.first() {
                let d = match args.get(1) {
                    Some(Value::Long(l)) => (*l).max(0) as u64,
                    Some(Value::Int(i)) => (*i).max(0) as u64,
                    _ => 0,
                };
                view_post(vm, *r, d)?;
            }
            if sig.ends_with('Z') {
                Value::Int(1)
            } else {
                Value::Null
            }
        }
        ("removeCallbacks", "(Ljava/lang/Runnable;)Z") => {
            if let Some(Value::Obj(r)) = args.first() {
                let r = *r;
                let looper = vm.main_looper_obj()?;
                if let Some(HostObj::Looper { queue }) = vm.fw.objects.get_mut(&looper) {
                    queue.retain(|e| e.is_message || e.runnable != r);
                }
            }
            Value::Int(1)
        }
        // API 33: the OnBackInvokedDispatcher of the view's window — the
        // dialog's for a view inside a dialog window, else the activity's
        ("findOnBackInvokedDispatcher", "()Landroid/window/OnBackInvokedDispatcher;") => {
            let mut root = recv;
            for _ in 0..512 {
                match bounds(vm, root) {
                    Some((_, _, _, _, Some(p))) => root = p,
                    _ => break,
                }
            }
            let owner = crate::m8::showing_dialog_roots(vm)
                .into_iter()
                .chain(
                    vm.fw
                        .m8
                        .dialogs
                        .keys()
                        .filter_map(|d| crate::m8::dialog_content(vm, *d).map(|c| (*d, c)))
                        .collect::<Vec<_>>(),
                )
                .find(|(_, c)| *c == root)
                .map(|(d, _)| d)
                .or(vm.fw.current_activity);
            match owner {
                Some(o) => crate::activity_extras::instance_intrinsic(
                    vm,
                    "Landroid/app/Activity;",
                    "getOnBackInvokedDispatcher",
                    "()Landroid/window/OnBackInvokedDispatcher;",
                    o,
                    &[],
                )?
                .unwrap_or(Value::Null),
                None => Value::Null,
            }
        }
        // Drawable.Callback (AOSP View implements it): scheduleDrawable
        // posts the drawable's frame runnable at uptime `when`; a view
        // redraws every frame here, so invalidate/unschedule need no state.
        ("scheduleDrawable", "(Landroid/graphics/drawable/Drawable;Ljava/lang/Runnable;J)V") => {
            if let Some(Value::Obj(r)) = args.get(1) {
                let when = match args.get(2) {
                    Some(Value::Long(l)) => (*l).max(0) as u64,
                    Some(Value::Int(i)) => (*i).max(0) as u64,
                    _ => 0,
                };
                view_post(vm, *r, when.saturating_sub(vm.fw.clock()))?;
            }
            Value::Null
        }
        ("unscheduleDrawable", "(Landroid/graphics/drawable/Drawable;Ljava/lang/Runnable;)V") => {
            if let Some(Value::Obj(r)) = args.get(1) {
                let r = *r;
                let looper = vm.main_looper_obj()?;
                if let Some(HostObj::Looper { queue }) = vm.fw.objects.get_mut(&looper) {
                    queue.retain(|e| e.is_message || e.runnable != r);
                }
            }
            Value::Null
        }
        (
            "unscheduleDrawable" | "invalidateDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
        ) => Value::Null,
        ("verifyDrawable", "(Landroid/graphics/drawable/Drawable;)Z") => Value::Int(0),
        // AOSP ViewGroup/View touch defaults (reached via `super.…`)
        ("dispatchTouchEvent", TOUCH_SIG) => match args.first() {
            Some(Value::Obj(ev)) => Value::Int(host_dispatch_touch(vm, recv, *ev)? as i32),
            _ => Value::Int(0),
        },
        ("onTouchEvent", TOUCH_SIG) if vm.is_seek_bar(recv) => match args.first() {
            Some(Value::Obj(ev)) => Value::Int(i32::from(seek_touch(vm, recv, *ev)?)),
            _ => Value::Int(0),
        },
        ("onTouchEvent" | "onInterceptTouchEvent", TOUCH_SIG) => Value::Int(0),
        // AOSP ViewGroup.dispatchDraw (reached via `super.dispatchDraw`):
        // draw each visible child in order through the (overridable)
        // `drawChild(Canvas, View, long)`.
        ("dispatchDraw", "(Landroid/graphics/Canvas;)V") => {
            if let Some(Value::Obj(c)) = args.first() {
                host_dispatch_draw(vm, recv, *c)?;
            }
            Value::Null
        }
        // AOSP View.draw(Canvas) called directly (e.g. Compose drawing its
        // RippleHostView): onDraw, then dispatchDraw (DEX override or the
        // ViewGroup default)
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            if let Some(Value::Obj(c)) = args.first() {
                let c = *c;
                draw_content(vm, recv, c)?;
                if crate::jcollections::guest_call(
                    vm,
                    recv,
                    "dispatchDraw",
                    "(Landroid/graphics/Canvas;)V",
                    &[Value::Obj(c)],
                )?
                .is_none()
                {
                    host_dispatch_draw(vm, recv, c)?;
                }
            }
            Value::Null
        }
        // move the frame without resizing (AOSP: no onSizeChanged/onLayout)
        ("offsetLeftAndRight", "(I)V") | ("offsetTopAndBottom", "(I)V") => {
            let d = a(0);
            let horiz = name == "offsetLeftAndRight";
            let key = if horiz { "rd_l" } else { "rd_t" };
            let cur = prop(vm, recv, key).unwrap_or(if horiz { x } else { y });
            set_prop(vm, recv, key, cur.saturating_add(d));
            if let Some(HostObj::View { x, y, .. }) = vm.fw.objects.get_mut(&recv) {
                if horiz {
                    *x = x.saturating_add(d);
                } else {
                    *y = y.saturating_add(d);
                }
            }
            Value::Null
        }
        ("setLeft" | "setTop" | "setRight" | "setBottom", "(I)V") => {
            let (l, t) = (
                prop(vm, recv, "rd_l").unwrap_or(x),
                prop(vm, recv, "rd_t").unwrap_or(y),
            );
            let (mut fl, mut ft, mut fr, mut fb) = (l, t, l.saturating_add(w), t.saturating_add(h));
            match name {
                "setLeft" => fl = a(0),
                "setTop" => ft = a(0),
                "setRight" => fr = a(0),
                _ => fb = a(0),
            }
            layout(vm, recv, fl, ft, fr, fb)?;
            Value::Null
        }
        ("getLeft", "()I") => Value::Int(prop(vm, recv, "rd_l").unwrap_or(x)),
        ("getTop", "()I") => Value::Int(prop(vm, recv, "rd_t").unwrap_or(y)),
        ("getRight", "()I") => Value::Int(prop(vm, recv, "rd_l").unwrap_or(x).saturating_add(w)),
        ("getBottom", "()I") => Value::Int(prop(vm, recv, "rd_t").unwrap_or(y).saturating_add(h)),
        ("getLocationInWindow" | "getLocationOnScreen", "([I)V") => {
            if let Some(Value::Obj(arr)) = args.first() {
                if let Ok(e) = vm.heap.array_elems_mut(*arr) {
                    if e.len() >= 2 {
                        e[0] = Value::Int(x);
                        e[1] = Value::Int(y);
                    }
                }
            }
            Value::Null
        }
        ("isLayoutRequested", "()Z") => {
            Value::Int(prop(vm, recv, "rd_layout_requested").is_some() as i32)
        }
        ("isInTouchMode", "()Z") => Value::Int(1),
        ("setFocusable", "(Z)V") => {
            set_prop(vm, recv, "focusable", a(0));
            Value::Null
        }
        ("isFocusable", "()Z") => {
            Value::Int(i32::from(prop(vm, recv, "focusable").unwrap_or(0) != 0))
        }
        ("setFocusableInTouchMode", "(Z)V") => {
            set_prop(vm, recv, "focusableInTouchMode", a(0));
            Value::Null
        }
        ("isFocusableInTouchMode", "()Z") => Value::Int(i32::from(
            prop(vm, recv, "focusableInTouchMode").unwrap_or(0) != 0,
        )),
        ("setDescendantFocusability", "(I)V") => {
            set_prop(vm, recv, "descendantFocusability", a(0));
            Value::Null
        }
        ("getDescendantFocusability", "()I") => {
            Value::Int(prop(vm, recv, "descendantFocusability").unwrap_or(0x0002_0000))
        }
        ("hasWindowFocus", "()Z") => Value::Int(vm.attached_views.contains(&recv) as i32),
        // single-focus model of the window (AOSP ViewRootImpl.mFocusedView):
        // requestFocus moves focus and notifies onFocusChanged (virtual —
        // Compose's AndroidComposeView / app views override it)
        ("requestFocus", "()Z" | "(I)Z" | "(ILandroid/graphics/Rect;)Z") => {
            let dir = if sig == "()Z" { 130 } else { a(0) }; // FOCUS_DOWN
            let vis = matches!(
                vm.fw.objects.get(&recv),
                Some(HostObj::View {
                    vis: crate::framework::Vis::Visible,
                    ..
                })
            );
            if !vis {
                Value::Int(0)
            } else {
                move_focus(vm, Some(recv), dir)?;
                Value::Int(1)
            }
        }
        ("clearFocus", "()V") => {
            if vm.fw.focused_view == Some(recv) {
                move_focus(vm, None, 0)?;
            }
            Value::Null
        }
        ("isFocused", "()Z") => Value::Int((vm.fw.focused_view == Some(recv)) as i32),
        ("hasFocus", "()Z") => Value::Int(focus_within(vm, recv).is_some() as i32),
        ("findFocus", "()Landroid/view/View;") => {
            focus_within(vm, recv).map_or(Value::Null, Value::Obj)
        }
        ("onFocusChanged", "(ZILandroid/graphics/Rect;)V") => Value::Null,
        ("isAccessibilityFocused", "()Z") => Value::Int(0),
        // no floating text-selection toolbar window on the headless device:
        // AOSP returns null when no window callback starts the mode
        ("startActionMode", _) => Value::Null,
        // no scrolling ancestor scrolls on the headless window (AOSP: false
        // when no parent consumed the request)
        (
            "requestRectangleOnScreen",
            "(Landroid/graphics/Rect;)Z" | "(Landroid/graphics/Rect;Z)Z",
        ) => Value::Int(0),
        ("findFocus", _) | ("focusSearch", _) => Value::Null,
        // AOSP assigns every View an AutofillId when it joins the window and
        // `View.getAutofillId()` never returns null there. Returning null made
        // Compose die on the first composition: `AndroidAutofill.<init>` does
        // `requireNotNull(view.autofillId)` (InlineClassHelperKt ->
        // "Required value was null."), which is what stopped the F-Droid
        // launcher screen before this. The id is stable per view, so it is
        // cached in the view's `rd_autofill_id` field (AOSP's `mAutofillId`).
        ("getAutofillId", "()Landroid/view/autofill/AutofillId;") => autofill_id_of(vm, recv)?,
        // no content-capture / translation service on the headless device
        (
            "getContentCaptureSession"
            | "getViewTranslationResponse"
            | "getRootSurfaceControl"
            | "getHandwritingDelegatorCallback",
            _,
        ) => Value::Null,
        (
            "isImportantForContentCapture"
            | "isImportantForAutofill"
            | "isAutofilled"
            | "isShowingLayoutBounds"
            | "isTemporarilyDetached"
            | "isInLayout",
            "()Z",
        ) => Value::Int(0),
        (
            "setImportantForContentCapture"
            | "setImportantForAutofill"
            | "setAutofillId"
            | "setContentCaptureSession"
            | "setHandwritingDelegatorCallback"
            | "setAutoHandwritingEnabled"
            | "setRevealOnFocusHint"
            | "setDefaultFocusHighlightEnabled"
            | "setFocusedByDefault"
            | "setKeyboardNavigationCluster"
            | "setAccessibilityPaneTitle"
            | "setScreenReaderFocusable"
            | "setAccessibilityHeading"
            | "setStateDescription"
            | "setSystemGestureExclusionRects"
            | "setPointerIcon"
            | "setTooltipText"
            | "setOnReceiveContentListener"
            | "setOnCapturedPointerListener",
            _,
        ) => Value::Null,
        ("setOnCreateContextMenuListener", CONTEXT_MENU_LISTENER_SIG) => {
            let [arg] = args else {
                return Err(crate::err::vm_error("INVALID_ARG", "expected one listener").into());
            };
            let key = (recv, "view:contextMenuListener".into());
            if let Some(listener) = arg.as_ref()? {
                vm.view_props.insert(key, Value::Obj(listener));
            } else {
                vm.view_props.remove(&key);
            }
            // Android 设置此监听器会启用长按，清空监听器也不会关闭长按。
            set_prop(vm, recv, "LongClickable", 1);
            Value::Null
        }
        ("setOnDragListener", _)
        | ("requestDisallowInterceptTouchEvent", _)
        | ("setOnHierarchyChangeListener", _) => Value::Null,
        (
            "dispatchKeyEventPreIme"
            | "dispatchGenericMotionEvent"
            | "dispatchCapturedPointerEvent",
            _,
        ) => Value::Int(0),
        ("generateDefaultLayoutParams", _) => {
            let class = vm.heap.class_of(recv)?;
            let relative = crate::framework::RELATIVE_LAYOUT;
            let frame = crate::framework::FRAMELAYOUT;
            let is_relative = vm.cp.is_subtype(class, relative);
            let is_frame = vm.cp.is_subtype(class, frame);
            let params = if is_relative {
                crate::window::RELATIVE_PARAMS
            } else if is_frame {
                "Landroid/widget/FrameLayout$LayoutParams;"
            } else {
                "Landroid/view/ViewGroup$LayoutParams;"
            };
            let size = if is_frame { -1 } else { -2 };
            let lp = vm.heap.alloc_instance(params.into(), Vec::new())?;
            crate::err::put_field_result(vm.heap.put_field(lp, "width", Value::Int(size)))?;
            crate::err::put_field_result(vm.heap.put_field(lp, "height", Value::Int(size)))?;
            Value::Obj(lp)
        }
        ("addViewInLayout", _) => {
            // ViewGroup.addViewInLayout(child, index, params[, preventRequestLayout])
            let prevent = args
                .get(3)
                .and_then(|v| v.as_int().ok())
                .map(|i| i != 0)
                .unwrap_or(false);
            crate::framework::host_add_view(vm, recv, sig, args, prevent)?;
            Value::Int(1)
        }
        _ => return Ok(None),
    }))
}

impl Engine {
    /// Host draw pass: measure/layout DEX views in the current window and
    /// record the frame display list. Returns the number of recorded ops.
    /// Recorded Java stack (`rd_trace`) of an exception exit, if any; used to
    /// report failures of host-driven passes (draw, layout) with their call site.
    pub fn exit_trace(&self, e: &VmExit) -> String {
        let VmExit::Exception(t) = e else {
            return String::new();
        };
        let Some(obj) = t.obj else {
            return String::new();
        };
        match self.heap.get_field(obj, "rd_trace") {
            Ok(Value::Obj(s)) => self.heap.as_str(s).map(str::to_string).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Lay the window out before input/inspection, as a device does after
    /// the first traversal: if any DEX root under the content view is still
    /// 0-sized (no frame has run yet), run one `draw_frame` pass.
    pub fn ensure_laid_out(&mut self) -> Result<(), VmExit> {
        let Some(activity) = self.fw.current_activity else {
            return Ok(());
        };
        let Some(content) = self.window_content_of(activity) else {
            return Ok(());
        };
        let mut collected = Vec::new();
        self.collect_dex_roots(content, &mut collected, 0);
        let mut roots = self.window_layout_roots(content, collected);
        roots.extend(
            crate::m8::showing_dialog_roots(self)
                .into_iter()
                .map(|(_, r)| r),
        );
        // A root needs the window pass when it has no size yet OR the window
        // pass never laid it out: eager `addView` layouts leave a stale
        // wrap-content size on the parent (see host_add_view) that must not
        // be mistaken for a laid-out window.
        let zero_size = roots
            .iter()
            .any(|r| matches!(bounds(self, *r), Some((_, _, w, h, _)) if w <= 0 || h <= 0));
        let needs_layout = roots.iter().any(|r| {
            let first = prop(self, *r, "rd_host_root").is_none();
            first || prop(self, *r, "rd_layout_requested").is_some()
        });
        if self.fw.in_traversal {
            return Ok(());
        }
        if zero_size {
            self.draw_frame()?;
        } else if needs_layout {
            // Window pass only: a frame would also advance the virtual clock
            // (vsync tick), which must not change for a size that is already set.
            self.fw.in_traversal = true;
            let laid = self.layout_pass();
            self.fw.in_traversal = false;
            laid?;
        }
        Ok(())
    }

    pub fn draw_frame(&mut self) -> Result<usize, VmExit> {
        let Some(activity) = self.fw.current_activity else {
            return Ok(0);
        };
        let Some(content) = self.window_content_of(activity) else {
            return Ok(0);
        };
        let (fw_, fh_) = self.viewport_px();
        // 1. measure/layout top-most DEX views
        let mut dex_roots = Vec::new();
        self.collect_dex_roots(content, &mut dex_roots, 0);
        // Host-only window: the host renderer already draws every view. An
        // overlay frame would only paint its background over that rendering
        // (blank screenshots) and cost a full-screen rasterization.
        let dialogs = crate::m8::showing_dialog_roots(self);
        if dex_roots.is_empty() && dialogs.is_empty() {
            let targets = self.window_layout_roots(content, dex_roots);
            if !targets.is_empty() {
                self.fw.in_traversal = true;
                let laid = self.layout_roots(&targets, &[]);
                self.fw.in_traversal = false;
                laid?;
            }
            self.gfx.frame.clear();
            self.gfx.frame_valid = false;
            return Ok(self.toast_ops().len());
        }
        // Fases do frame sob RD_LAUNCH_TRACE: fuel e tempo de cada uma.
        let phases = self.launch_trace.is_some();
        let (f0, t0) = (self.fuel_used, std::time::Instant::now());
        self.fw.in_traversal = true;
        let layout_targets = self.window_layout_roots(content, dex_roots.clone());
        let laid = self.layout_roots(&layout_targets, &dialogs);
        self.fw.in_traversal = false;
        laid?;
        let (f1, t1) = (self.fuel_used, t0.elapsed());
        // 2. let layout-triggered frame callbacks / posted work run
        let now = self.fw.clock();
        let _ = now;
        let _ = self.advance_clock(16);
        let (f2, t2) = (self.fuel_used, t0.elapsed());
        // A posted callback can show or dismiss a window during this vsync.
        // Record the current stack, not the one captured for measurement.
        let dialogs = crate::m8::showing_dialog_roots(self);
        let canvas = self.begin_frame_canvas(fw_, fh_)?;
        self.record_view(canvas, content, 0)?;
        for (_, root) in &dialogs {
            // FLAG_DIM_BEHIND (Material dialog backgroundDimAmount 0.32)
            self.frame_fill(canvas, 0.0, 0.0, fw_ as f32, fh_ as f32, 0x5200_0000);
            self.record_view(canvas, *root, 0)?;
        }
        let (f3, t3) = (self.fuel_used, t0.elapsed());
        self.end_frame();
        if phases {
            eprintln!(
                "[frame-phase] layout fuel={} {:.1}ms | clock fuel={} {:.1}ms | record fuel={} {:.1}ms | roots={} dialogs={}",
                f1 - f0,
                t1.as_secs_f64() * 1e3,
                f2 - f1,
                (t2 - t1).as_secs_f64() * 1e3,
                f3 - f2,
                (t3 - t2).as_secs_f64() * 1e3,
                dex_roots.len(),
                dialogs.len()
            );
        }
        Ok(self.frame_op_count())
    }

    /// One layout traversal (ViewRootImpl measure + layout) of the current
    /// activity window and every showing dialog window, without recording a
    /// frame. Run from `advance_clock` when a view requested a traversal.
    pub(crate) fn layout_pass(&mut self) -> Result<(), VmExit> {
        let Some(activity) = self.fw.current_activity else {
            return Ok(());
        };
        let Some(content) = self.window_content_of(activity) else {
            return Ok(());
        };
        let mut dex_roots = Vec::new();
        self.collect_dex_roots(content, &mut dex_roots, 0);
        let dialogs = crate::m8::showing_dialog_roots(self);
        let layout_targets = self.window_layout_roots(content, dex_roots);
        self.layout_roots(&layout_targets, &dialogs)
    }

    /// Roots measured/laid out for a window. A DEX view nested under a host
    /// container (LinearLayout/FrameLayout inflated from XML) must be measured
    /// by that container, or its `layout_weight`/margins never apply and the
    /// subtree keeps its wrap-content size. So when the window content is a
    /// host view and DEX views live beneath it, the content IS the root.
    /// A host RelativeLayout needs the same pass for sibling constraints.
    pub(crate) fn window_layout_roots(
        &self,
        content: ObjRef,
        dex_roots: Vec<ObjRef>,
    ) -> Vec<ObjRef> {
        if dex_roots.is_empty() {
            let class = self.heap.class_of(content).unwrap_or("");
            if class == crate::framework::RELATIVE_LAYOUT {
                return vec![content];
            }
            return dex_roots;
        }
        let content_is_dex = self
            .heap
            .class_of(content)
            .map(|c| self.cp.find_class(c).is_some())
            .unwrap_or(false);
        if !content_is_dex && matches!(self.fw.get(content), Some(HostObj::View { .. })) {
            return vec![content];
        }
        dex_roots
    }

    fn layout_roots(
        &mut self,
        dex_roots: &[ObjRef],
        dialogs: &[(ObjRef, ObjRef)],
    ) -> Result<(), VmExit> {
        let (fw_, fh_) = self.viewport_px();
        for v in dex_roots {
            let Some((x, y, w, h, _)) = bounds(self, *v) else {
                continue;
            };
            // A host window root the window pass has never laid out carries
            // only the eager addView wrap size: the window spec is the viewport.
            let host_window_root = prop(self, *v, "rd_host_root").is_none()
                && self
                    .heap
                    .class_of(*v)
                    .map(|c| self.cp.find_class(c).is_none())
                    .unwrap_or(false);
            let (w, h) = if host_window_root {
                (fw_, fh_)
            } else {
                (
                    if w > 0 {
                        w
                    } else {
                        fw_.saturating_sub(x).max(0)
                    },
                    if h > 0 {
                        h
                    } else {
                        fh_.saturating_sub(y).max(0)
                    },
                )
            };
            measure(
                self,
                *v,
                EXACTLY | (w.max(0) & 0x3fff_ffff),
                EXACTLY | (h.max(0) & 0x3fff_ffff),
            )?;
            set_prop(self, *v, "rd_host_root", 1);
            layout(self, *v, x, y, x.saturating_add(w), y.saturating_add(h))?;
        }
        // 1b. dialog windows above the activity (WindowManager z-order)
        for (dlg, root) in dialogs {
            self.layout_dialog_window(*dlg, *root)?;
        }
        Ok(())
    }

    /// Measure/lay out a dialog's window content as a floating window:
    /// the window LayoutParams size (MATCH_PARENT → screen, WRAP_CONTENT →
    /// AT_MOST screen, px → EXACTLY), centered on screen (Gravity.CENTER).
    fn layout_dialog_window(&mut self, dialog: ObjRef, root: ObjRef) -> Result<(), VmExit> {
        let (fw_, fh_) = self.viewport_px();
        let (lw, lh) = crate::m8::dialog_window_size(self, dialog);
        let spec = |want: i32, max: i32| match want {
            -1 => EXACTLY | max,
            w if w >= 0 => EXACTLY | w.min(max),
            _ => AT_MOST | max,
        };
        measure(self, root, spec(lw, fw_), spec(lh, fh_))?;
        let mw = (prop(self, root, "MeasuredWidth").unwrap_or(fw_) & 0x00ff_ffff).clamp(0, fw_);
        let mh = (prop(self, root, "MeasuredHeight").unwrap_or(fh_) & 0x00ff_ffff).clamp(0, fh_);
        let (x, y) = (fw_.saturating_sub(mw) / 2, fh_.saturating_sub(mh) / 2);
        if std::env::var("RD_TRACE_DRAW").is_ok() {
            let kids = match self.fw.get(root) {
                Some(HostObj::View { children, .. }) => children.len(),
                _ => 0,
            };
            eprintln!(
                "D/RustyDroid: dialog window {} spec=({lw},{lh}) measured={mw}x{mh} at ({x},{y}) children={kids}",
                self.heap.class_of(root).unwrap_or("?")
            );
        }
        set_prop(self, root, "rd_host_root", 1);
        layout(self, root, x, y, x.saturating_add(mw), y.saturating_add(mh))
    }

    pub(crate) fn collect_dex_roots(&self, v: ObjRef, out: &mut Vec<ObjRef>, depth: usize) {
        if depth > 256 {
            return;
        }
        let class = self.heap.class_of(v).unwrap_or("");
        if self.cp.find_class(class).is_some() || image_view::has_bitmap(self, v) {
            out.push(v);
            return;
        }
        if let Some(HostObj::View { children, .. }) = self.fw.get(v) {
            for &c in children {
                self.collect_dex_roots(c, out, depth + 1);
            }
        }
    }

    fn record_view(&mut self, canvas: ObjRef, v: ObjRef, depth: usize) -> Result<(), VmExit> {
        if depth > 256 {
            return Ok(());
        }
        let Some(HostObj::View {
            x,
            y,
            w,
            h,
            vis,
            children,
            ..
        }) = self.fw.get(v).cloned()
        else {
            return Ok(());
        };
        if vis != crate::framework::Vis::Visible {
            return Ok(());
        }
        let class = self.heap.class_of(v).unwrap_or("").to_string();
        if self.cp.find_class(&class).is_some() || image_view::has_bitmap(self, v) {
            let layer = self.transparent_layout(v);
            let before = self.gfx.frame.len();
            if layer {
                set_prop(self, v, "rd_layer_clear", 0);
            }
            let n = self.canvas_translate(canvas, x as f32, y as f32);
            let drew = crate::jcollections::guest_call(
                self,
                v,
                "draw",
                "(Landroid/graphics/Canvas;)V",
                &[Value::Obj(canvas)],
            )?
            .is_some();
            let mut dispatched = false;
            if !drew {
                draw_content(self, v, canvas)?;
                dispatched = crate::jcollections::guest_call(
                    self,
                    v,
                    "dispatchDraw",
                    "(Landroid/graphics/Canvas;)V",
                    &[Value::Obj(canvas)],
                )?
                .is_some();
            }
            self.canvas_restore_to(canvas, n);
            // 自绘内容和子控件分开核对；无法确认空白的前景不能让出点击。
            if layer && !dispatched && !drew && before == self.gfx.frame.len() {
                set_prop(self, v, "rd_layer_clear", 1);
            }
            // AOSP ViewGroup.dispatchDraw: without a DEX override the children
            // are drawn by the framework (e.g. ComposeView → AndroidComposeView).
            // Children translate to their own window origin.
            if !dispatched
                && self
                    .cp
                    .resolve_method(&class, "dispatchDraw", "(Landroid/graphics/Canvas;)V")
                    .is_none()
            {
                for c in children {
                    self.record_view(canvas, c, depth + 1)?;
                }
            }
            return Ok(());
        }
        let _ = (w, h);
        for c in children {
            self.record_view(canvas, c, depth + 1)?;
        }
        Ok(())
    }
}

fn draw_content(vm: &mut Engine, view: ObjRef, canvas: ObjRef) -> Result<(), VmExit> {
    // DEX 覆写自行决定是否调用 super.onDraw，不能在它返回后重复绘制底图。
    let sig = "(Landroid/graphics/Canvas;)V";
    let args = [Value::Obj(canvas)];
    if crate::jcollections::guest_call(vm, view, "onDraw", sig, &args)?.is_none() {
        image_view::draw(vm, view, canvas)?;
    }
    Ok(())
}

/// AOSP `ViewGroup.drawChild`: draw `child` on the parent's canvas,
/// translated to the child's parent-relative frame.
fn host_draw_child(vm: &mut Engine, c: ObjRef, child: ObjRef) -> Result<(), VmExit> {
    let visible = !matches!(
        vm.fw.get(child),
        Some(HostObj::View { vis, .. }) if *vis != crate::framework::Vis::Visible
    );
    if visible {
        let l = prop(vm, child, "rd_l").unwrap_or(0);
        let t = prop(vm, child, "rd_t").unwrap_or(0);
        let n = vm.canvas_translate(c, l as f32, t as f32);
        let drew = crate::jcollections::guest_call(
            vm,
            child,
            "draw",
            "(Landroid/graphics/Canvas;)V",
            &[Value::Obj(c)],
        )?
        .is_some();
        if !drew {
            draw_content(vm, child, c)?;
            crate::jcollections::guest_call(
                vm,
                child,
                "dispatchDraw",
                "(Landroid/graphics/Canvas;)V",
                &[Value::Obj(c)],
            )?;
        }
        vm.canvas_restore_to(c, n);
    }
    Ok(())
}

const TOUCH_SIG: &str = "(Landroid/view/MotionEvent;)Z";

fn truthy(v: Option<Value>) -> bool {
    matches!(v, Some(Value::Int(i)) if i != 0)
}

/// Maximum host-driven recursion depth for `dispatch_touch` / `host_dispatch_touch`
/// and `host_dispatch_draw` across nested ViewGroups.
const MAX_VIEW_DISPATCH_DEPTH: usize = 64;

#[derive(PartialEq, Eq)]
struct EditorTap {
    point: (i32, i32),
    path: Vec<ObjRef>,
    layers: Vec<ObjRef>,
}

impl EditorTap {
    fn route(vm: &mut Engine, editor: ObjRef, x: i32, y: i32) -> Option<Self> {
        if vm.heap.class_of(editor).ok()? != "Landroid/widget/EditText;"
            || !crate::m8::showing_dialog_roots(vm).is_empty()
        {
            return None;
        }
        let root = vm.window_content_of(vm.fw.current_activity?)?;
        let mut tap = Self {
            point: (x, y),
            path: Vec::new(),
            layers: Vec::new(),
        };
        // 按触摸分派的逆绘制顺序遍历；到达编辑框前退出的分支才是前景。
        let mut pending = vec![(root, 0)];
        while let Some((v, depth)) = pending.pop() {
            if depth >= MAX_VIEW_DISPATCH_DEPTH {
                return None;
            }
            let HostObj::View {
                x: vx,
                y: vy,
                w,
                h,
                vis,
                enabled,
                children,
                ..
            } = vm.fw.get(v)?
            else {
                return None;
            };
            if *vis != crate::framework::Vis::Visible
                || !crate::framework::point_in_view_bounds(x, y, (*vx, *vy, *w, *h))
            {
                continue;
            }
            let class = vm.heap.class_of(v).ok()?;
            if !*enabled
                || vm
                    .cp
                    .resolve_method(class, "dispatchTouchEvent", TOUCH_SIG)
                    .is_some()
            {
                return None;
            }
            for layer in tap.path.drain(depth..) {
                if !vm.passive_layer(layer) {
                    return None;
                }
                tap.layers.push(layer);
            }
            tap.path.push(v);
            if v == editor {
                let plain = children.is_empty() && vm.has_no_tap_handler(v);
                return (plain && !tap.layers.is_empty()).then_some(tap);
            }
            pending.extend(children.iter().map(|&child| (child, depth + 1)));
        }
        None
    }
}

impl Engine {
    pub fn tap_layered_editor(&mut self, editor: ObjRef, x: i32, y: i32) -> Result<bool, VmExit> {
        let point = self.tap_layered_editor_at_points(editor, &[(x, y)])?;
        Ok(point.is_some())
    }

    pub fn tap_layered_editor_at_points(
        &mut self,
        editor: ObjRef,
        points: &[(i32, i32)],
    ) -> Result<Option<(i32, i32)>, VmExit> {
        use crate::android_motion::{new_event, ACTION_DOWN, ACTION_UP};
        // 只有预检能换点；一旦发送 DOWN，即使被拦截也不能再发第二次。
        let Some(tap) = points
            .iter()
            .find_map(|&(x, y)| EditorTap::route(self, editor, x, y))
        else {
            return Ok(None);
        };
        if prop(self, editor, "rd_pressed") == Some(1) {
            return Ok(None);
        }
        let (x, y) = tap.point;
        let root = tap.path[0];
        let down = self.fw.clock() as i64;
        let result = (|| {
            for action in [ACTION_DOWN, ACTION_UP] {
                if action == ACTION_UP {
                    self.advance_clock(16)?;
                    if EditorTap::route(self, editor, x, y).as_ref() != Some(&tap)
                        || prop(self, editor, "rd_pressed") != Some(1)
                    {
                        return Ok(false);
                    }
                }
                let Some((rx, ry, ..)) = bounds(self, root) else {
                    return Ok(false);
                };
                let now = self.fw.clock() as i64;
                let ev = new_event(
                    self,
                    action,
                    x.saturating_sub(rx) as f32,
                    y.saturating_sub(ry) as f32,
                    rx as f32,
                    ry as f32,
                    down,
                    now,
                )?;
                if dispatch_touch_inner(self, root, ev, Some(&tap))? != Some(editor)
                    || (action == ACTION_DOWN && prop(self, editor, "rd_pressed") != Some(1))
                {
                    return Ok(false);
                }
            }
            Ok(self.fw.focused_view == Some(editor))
        })();
        if !matches!(result, Ok(true)) && prop(self, editor, "rd_pressed") == Some(1) {
            self.view_props.remove(&(editor, "rd_pressed".into()));
        }
        result.map(|focused| focused.then_some(tap.point))
    }
}

/// Delivers `ev` (in `v`'s local coordinates) to `v` the way
/// `ViewRootImpl` does: a DEX `dispatchTouchEvent` override runs first,
/// otherwise the AOSP ViewGroup/View logic below.
pub(crate) fn dispatch_touch(vm: &mut Engine, v: ObjRef, ev: ObjRef) -> Result<bool, VmExit> {
    Ok(dispatch_touch_inner(vm, v, ev, None)?.is_some())
}

fn dispatch_touch_inner(
    vm: &mut Engine,
    v: ObjRef,
    ev: ObjRef,
    tap: Option<&EditorTap>,
) -> Result<Option<ObjRef>, VmExit> {
    if vm.fw.view_dispatch_depth >= MAX_VIEW_DISPATCH_DEPTH {
        return Ok(None);
    }
    vm.fw.view_dispatch_depth += 1;
    let res = (|| {
        if let Some(r) = crate::jcollections::guest_call(
            vm,
            v,
            "dispatchTouchEvent",
            TOUCH_SIG,
            &[Value::Obj(ev)],
        )? {
            return Ok(truthy(Some(r)).then_some(v));
        }
        host_dispatch_touch_inner(vm, v, ev, tap)
    })();
    vm.fw.view_dispatch_depth = vm.fw.view_dispatch_depth.saturating_sub(1);
    res
}

/// AOSP ViewGroup.dispatchTouchEvent / View.dispatchTouchEvent (stateless):
/// `onInterceptTouchEvent`, then the visible children under the point in
/// reverse drawing order (event offset to the child's frame), then the
/// view's own `onTouchEvent`. Subsequent events are routed again by
/// position (no persistent touch target), which matches taps and
/// in-bounds gestures.
pub(crate) fn host_dispatch_touch(vm: &mut Engine, v: ObjRef, ev: ObjRef) -> Result<bool, VmExit> {
    if vm.fw.view_dispatch_depth >= MAX_VIEW_DISPATCH_DEPTH {
        return Ok(false);
    }
    vm.fw.view_dispatch_depth += 1;
    let res = host_dispatch_touch_inner(vm, v, ev, None);
    vm.fw.view_dispatch_depth = vm.fw.view_dispatch_depth.saturating_sub(1);
    Ok(res?.is_some())
}

fn host_dispatch_touch_inner(
    vm: &mut Engine,
    v: ObjRef,
    ev: ObjRef,
    tap: Option<&EditorTap>,
) -> Result<Option<ObjRef>, VmExit> {
    let Some(HostObj::View {
        x: px,
        y: py,
        children,
        ..
    }) = vm.fw.get(v).cloned()
    else {
        return Ok(None);
    };
    let intercepted = truthy(crate::jcollections::guest_call(
        vm,
        v,
        "onInterceptTouchEvent",
        TOUCH_SIG,
        &[Value::Obj(ev)],
    )?);
    if intercepted && tap.is_some() {
        return Ok(Some(v));
    }
    if !intercepted {
        let (ex, ey) = crate::android_motion::xy(vm, ev);
        for c in children.iter().rev() {
            let Some(HostObj::View {
                x: cx,
                y: cy,
                w,
                h,
                vis,
                ..
            }) = vm.fw.get(*c).cloned()
            else {
                continue;
            };
            if vis != crate::framework::Vis::Visible {
                continue;
            }
            let (l, t) = (
                (cx as i64 - px as i64) as f32,
                (cy as i64 - py as i64) as f32,
            );
            if ex < l || ey < t || ex >= l + w as f32 || ey >= t + h as f32 {
                continue;
            }
            if let Some(tap) = tap.filter(|tap| !tap.path.contains(c)) {
                if !tap.layers.contains(c) || !vm.passive_layer(*c) {
                    return Ok(Some(v));
                }
                // 已拒绝 DOWN 的前景兄弟不再接收 UP。
                let action = vm.heap.get_field(ev, "rd_action")?;
                if action == Value::Int(crate::android_motion::ACTION_UP) {
                    continue;
                }
            }
            let e2 = crate::android_motion::copy_event(vm, ev)?;
            crate::android_motion::offset(vm, e2, -l, -t)?;
            if let Some(owner) = dispatch_touch_inner(vm, *c, e2, tap)? {
                return Ok(Some(owner));
            }
        }
    }
    if let Some(tap) = tap {
        if tap.path.last() == Some(&v) {
            // 前景回调可能同步显示弹窗或替换目标；原快照不能授权新的接收者。
            let (x, y) = tap.point;
            if EditorTap::route(vm, v, x, y).as_ref() != Some(tap) {
                return Ok(None);
            }
        } else if !vm.passive_layer(v) {
            return Ok(Some(v));
        }
    }
    // AOSP View.dispatchTouchEvent calls OnTouchListener before onTouchEvent.
    if let Some(Value::Obj(listener)) = vm
        .view_props
        .get(&(v, crate::framework::VIEW_ON_TOUCH_LISTENER.to_string()))
        .cloned()
    {
        let handled = vm.invoke_instance(
            listener,
            "onTouch",
            "(Landroid/view/View;Landroid/view/MotionEvent;)Z",
            &[Value::Obj(v), Value::Obj(ev)],
        )?;
        if truthy(Some(handled)) {
            return Ok(Some(v));
        }
    }
    // AOSP View.onTouchEvent: a DEX override runs first; when none resolves
    // the framework default applies — a clickable view consumes the gesture
    // (PFLAG_PRESSED), performs the click on UP and returns true; a
    // non-clickable view returns false. Without this default the DOWN falls
    // through to the next view under the point: a full-screen sibling (e.g.
    // a ViewPager behind a TabLayout) steals the tap and the target view's
    // `performClick` (TabView → tab.select → setCurrentItem) never runs.
    if let Some(r) =
        crate::jcollections::guest_call(vm, v, "onTouchEvent", TOUCH_SIG, &[Value::Obj(ev)])?
    {
        return Ok(truthy(Some(r)).then_some(v));
    }
    Ok(view_on_touch_event_default(vm, v, ev)?.then_some(v))
}

fn seek_touch(vm: &mut Engine, v: ObjRef, ev: ObjRef) -> Result<bool, VmExit> {
    use crate::android_motion::{ACTION_DOWN, ACTION_MOVE, ACTION_UP};
    const ACTION_CANCEL: i32 = 3;
    const TRACKING: &str = "rd_seek_tracking";
    const SIG: &str = "(Landroid/widget/SeekBar;)V";

    let width = match vm.fw.get(v) {
        Some(HostObj::View {
            enabled: true, w, ..
        }) => *w,
        _ => {
            vm.view_props.remove(&(v, TRACKING.into()));
            return Ok(false);
        }
    };
    let action = vm.heap.get_field(ev, "rd_action")?.as_int()? & 0xff;
    if action == ACTION_DOWN {
        if let Some(listener) = vm.seek_listener(v) {
            vm.invoke_instance(listener, "onStartTrackingTouch", SIG, &[Value::Obj(v)])?;
        }
        set_prop(vm, v, TRACKING, 1);
    } else if prop(vm, v, TRACKING) != Some(1) {
        return Ok(false);
    }
    if matches!(action, ACTION_UP | ACTION_CANCEL) {
        vm.view_props.remove(&(v, TRACKING.into()));
    }
    if matches!(action, ACTION_DOWN | ACTION_MOVE | ACTION_UP) {
        let left = prop(vm, v, "paddingLeft").unwrap_or(0).max(0);
        let right = prop(vm, v, "paddingRight").unwrap_or(0).max(0);
        let track = width.saturating_sub(left).saturating_sub(right);
        let (x, _) = crate::android_motion::xy(vm, ev);
        if track > 0 && x.is_finite() {
            let pos = (x.round() as i32).saturating_sub(left).clamp(0, track);
            let track = i64::from(track);
            let mut p = crate::framework::Progress::read(vm, v);
            // 先按整像素定位，再用宽整数舍入，避免半格误差和 i32 跨度溢出。
            let range = i64::from(p.max) - i64::from(p.min);
            let delta = (i64::from(pos) * range + track / 2) / track;
            p.value = (i64::from(p.min) + delta) as i32;
            p.apply(vm, v, true)?;
        }
    }
    if matches!(action, ACTION_UP | ACTION_CANCEL) {
        if let Some(listener) = vm.seek_listener(v) {
            vm.invoke_instance(listener, "onStopTrackingTouch", SIG, &[Value::Obj(v)])?;
        }
    }
    Ok(true)
}

/// AOSP `View.onTouchEvent` default (the framework implementation reached
/// when no DEX override resolves): CLICKABLE views consume DOWN/UP/CANCEL
/// and run `performClick` on UP over an active press; others return false.
/// The pressed flag lives in the same view-prop store as the touch listener
/// (`rd_pressed`), keeping `HostObj::View` unchanged.
pub(crate) fn view_on_touch_event_default(
    vm: &mut Engine,
    v: ObjRef,
    ev: ObjRef,
) -> Result<bool, VmExit> {
    if vm.is_seek_bar(v) {
        return seek_touch(vm, v, ev);
    }
    let clickable = matches!(
        vm.fw.get(v),
        Some(HostObj::View {
            clickable: true,
            ..
        })
    );
    let editor = vm
        .cp
        .is_subtype(vm.heap.class_of(v)?, "Landroid/widget/EditText;");
    let enabled = matches!(vm.fw.get(v), Some(HostObj::View { enabled: true, .. }));
    if !clickable && !(editor && enabled) {
        return Ok(false);
    }
    let action = match vm.heap.get_field(ev, "rd_action") {
        Ok(Value::Int(a)) => a,
        _ => crate::android_motion::ACTION_DOWN,
    };
    match action {
        crate::android_motion::ACTION_DOWN => {
            set_prop(vm, v, "rd_pressed", 1);
            Ok(true)
        }
        crate::android_motion::ACTION_UP => {
            let pressed = prop(vm, v, "rd_pressed").unwrap_or(0);
            set_prop(vm, v, "rd_pressed", 0);
            if pressed != 0 && enabled {
                if editor {
                    move_focus(vm, Some(v), 0)?;
                    #[cfg(feature = "advanced-components")]
                    vm.m9_focus(v)?;
                }
                // AOSP performClickInternal: the DEX `performClick` override
                // runs first (Material TabView.select and friends); when none
                // exists the host listener dispatch plays View.performClick
                // (setOnClickListener / android:onClick).
                match crate::jcollections::guest_call(vm, v, "performClick", "()Z", &[])? {
                    Some(_) => {}
                    None => {
                        vm.dispatch_click(v)?;
                    }
                }
            }
            Ok(true)
        }
        // ACTION_CANCEL (3): an interrupted gesture releases the press.
        3 => {
            set_prop(vm, v, "rd_pressed", 0);
            Ok(true)
        }
        // MOVE and other actions stay consumed while the press is active.
        _ => Ok(true),
    }
}

/// `View.post*`: enqueue `r` on the main looper after `delay_ms`.
fn view_post(vm: &mut Engine, r: ObjRef, delay_ms: u64) -> Result<(), VmExit> {
    let looper = vm.main_looper_obj()?;
    let when_ms = vm.fw.clock().saturating_add(delay_ms);
    if let Some(HostObj::Looper { queue }) = vm.fw.objects.get_mut(&looper) {
        queue.push(crate::framework::QueuedMsg {
            when_ms,
            runnable: r,
            handler: None,
            is_message: false,
            token: None,
        });
    }
    Ok(())
}

// ── View hierarchy state (issue #228) ──────────────────────────────────────
// AOSP `View.saveHierarchyState`/`restoreHierarchyState` and the protected
// dispatch pair. `FragmentStateManager.saveViewState`/`restoreViewState`
// (androidx) drive exactly these: a `SparseArray<Parcelable>` keyed by
// `View.getId()` filled through the recursive
// `dispatchSaveInstanceState`/`dispatchRestoreInstanceState` walk, with the
// per-view state produced/consumed by the (overridable) virtual pair
// `onSaveInstanceState`/`onRestoreInstanceState`.
//
// Dispatch rules mirrored from AOSP:
// - DEX overrides win at every virtual point: `saveHierarchyState` calls
//   `dispatchSaveInstanceState` through `guest_call` first (a DEX override of
//   the dispatch — custom ViewGroups — takes over), and the View/ViewGroup
//   default asks each view for `onSaveInstanceState` the same way before
//   falling back to `AbsSavedState.EMPTY_STATE`.
// - `dispatchSaveInstanceState` itself is host-default-only here: the arm is
//   also the landing spot of `invoke-super` from DEX overrides, where
//   re-resolving the DEX method would loop. The virtual-entry gate lives in
//   `instance_intrinsic` (resolve-gate → DEX resolution wins).
// - A view stores state only when `mID != NO_ID` and `isSaveEnabled()`; a
//   child is walked only when `isSaveFromParentEnabled()` (AOSP
//   PARENT_SAVE_DISABLED).
const SIG_STATE_CONTAINER: &str = "(Landroid/util/SparseArray;)V";
const SIG_STATE_PARCELABLE: &str = "()Landroid/os/Parcelable;";
const NO_ID: i32 = -1;

fn view_id(vm: &Engine, v: ObjRef) -> i32 {
    match vm.fw.get(v) {
        Some(HostObj::View { id, .. }) => *id,
        _ => NO_ID,
    }
}

fn child_views(vm: &Engine, v: ObjRef) -> Vec<ObjRef> {
    match vm.fw.get(v) {
        Some(HostObj::View { children, .. }) => children.clone(),
        _ => Vec::new(),
    }
}

fn is_save_enabled(vm: &Engine, v: ObjRef) -> bool {
    match vm.view_props.get(&(v, "SaveEnabled".to_string())) {
        Some(Value::Int(i)) => *i != 0,
        _ => true,
    }
}

fn is_save_from_parent_enabled(vm: &Engine, v: ObjRef) -> bool {
    match vm.view_props.get(&(v, "SaveFromParentEnabled".to_string())) {
        Some(Value::Int(i)) => *i != 0,
        _ => true,
    }
}

/// `SparseArray.put(id, state)` on the guest container (the host storage is
/// the same `Engine::sparse` map `android_util` maintains).
fn state_container_put(
    vm: &mut Engine,
    container: ObjRef,
    id: i32,
    state: Value,
) -> Result<(), VmExit> {
    vm.sparse
        .entry(container)
        .or_default()
        .insert(id as i64, state);
    Ok(())
}

fn state_container_get(vm: &mut Engine, container: ObjRef, id: i32) -> Option<Value> {
    vm.sparse.get(&container)?.get(&(id as i64)).cloned()
}

/// AOSP `View.saveHierarchyState(SparseArray)`: virtual
/// `dispatchSaveInstanceState(container)` (DEX override first), then the
/// framework default walk.
pub(crate) fn save_hierarchy_state(
    vm: &mut Engine,
    v: ObjRef,
    container: ObjRef,
) -> Result<(), VmExit> {
    if crate::jcollections::guest_call(
        vm,
        v,
        "dispatchSaveInstanceState",
        SIG_STATE_CONTAINER,
        &[Value::Obj(container)],
    )?
    .is_none()
    {
        dispatch_save_instance_state(vm, v, container)?;
    }
    Ok(())
}

// ViewGroup's self-only dispatch bypasses the recursive walk but still calls
// the receiver's virtual onSaveInstanceState / onRestoreInstanceState.
pub(crate) fn save_self_only(vm: &mut Engine, v: ObjRef, container: ObjRef) -> Result<(), VmExit> {
    let id = view_id(vm, v);
    if id != NO_ID && is_save_enabled(vm, v) {
        let state = match crate::jcollections::guest_call(
            vm,
            v,
            "onSaveInstanceState",
            SIG_STATE_PARCELABLE,
            &[],
        )? {
            Some(state) => Some(state),
            None => Some(Value::Obj(crate::platform_base::empty_state(vm)?)),
        };
        if let Some(Value::Obj(state)) = state {
            state_container_put(vm, container, id, Value::Obj(state))?;
        }
    }
    Ok(())
}

pub(crate) fn dispatch_save_instance_state(
    vm: &mut Engine,
    v: ObjRef,
    container: ObjRef,
) -> Result<(), VmExit> {
    save_self_only(vm, v, container)?;
    for child in child_views(vm, v) {
        if !is_save_from_parent_enabled(vm, child) {
            continue;
        }
        if crate::jcollections::guest_call(
            vm,
            child,
            "dispatchSaveInstanceState",
            SIG_STATE_CONTAINER,
            &[Value::Obj(container)],
        )?
        .is_none()
        {
            dispatch_save_instance_state(vm, child, container)?;
        }
    }
    Ok(())
}

/// AOSP `View.restoreHierarchyState(SparseArray)`: virtual
/// `dispatchRestoreInstanceState(container)` (DEX override first).
pub(crate) fn restore_hierarchy_state(
    vm: &mut Engine,
    v: ObjRef,
    container: ObjRef,
) -> Result<(), VmExit> {
    if crate::jcollections::guest_call(
        vm,
        v,
        "dispatchRestoreInstanceState",
        SIG_STATE_CONTAINER,
        &[Value::Obj(container)],
    )?
    .is_none()
    {
        dispatch_restore_instance_state(vm, v, container)?;
    }
    Ok(())
}

pub(crate) fn restore_self_only(
    vm: &mut Engine,
    v: ObjRef,
    container: ObjRef,
) -> Result<(), VmExit> {
    let id = view_id(vm, v);
    if id != NO_ID {
        // AOSP: `Parcelable state = container.get(mID); if (state != null)`.
        // Uma entrada null (p.ex. put(id, null) vindo de um override DEX) não
        // dispara callback (ajuste do pre-audit 404-Agent).
        if let Some(Value::Obj(state)) = state_container_get(vm, container, id) {
            // AOSP View.onRestoreInstanceState ignores EMPTY_STATE; a DEX
            // override receives the Parcelable as-is.
            crate::jcollections::guest_call(
                vm,
                v,
                "onRestoreInstanceState",
                "(Landroid/os/Parcelable;)V",
                &[Value::Obj(state)],
            )?;
        }
    }
    Ok(())
}

pub(crate) fn dispatch_restore_instance_state(
    vm: &mut Engine,
    v: ObjRef,
    container: ObjRef,
) -> Result<(), VmExit> {
    restore_self_only(vm, v, container)?;
    for child in child_views(vm, v) {
        if !is_save_from_parent_enabled(vm, child) {
            continue;
        }
        if crate::jcollections::guest_call(
            vm,
            child,
            "dispatchRestoreInstanceState",
            SIG_STATE_CONTAINER,
            &[Value::Obj(container)],
        )?
        .is_none()
        {
            dispatch_restore_instance_state(vm, child, container)?;
        }
    }
    Ok(())
}

/// AOSP ViewGroup.dispatchDraw: each child in order through the
/// (overridable) `drawChild(Canvas, View, long)`.
fn host_dispatch_draw(vm: &mut Engine, recv: ObjRef, c: ObjRef) -> Result<(), VmExit> {
    if vm.fw.view_dispatch_depth >= MAX_VIEW_DISPATCH_DEPTH {
        return Ok(());
    }
    vm.fw.view_dispatch_depth += 1;
    let res = (|| {
        let kids = match vm.fw.get(recv) {
            Some(HostObj::View { children, .. }) => children.clone(),
            _ => Vec::new(),
        };
        for child in kids {
            let over = crate::jcollections::guest_call(
                vm,
                recv,
                "drawChild",
                "(Landroid/graphics/Canvas;Landroid/view/View;J)Z",
                &[Value::Obj(c), Value::Obj(child), Value::Long(0)],
            )?;
            if over.is_none() {
                host_draw_child(vm, c, child)?;
            }
        }
        Ok(())
    })();
    vm.fw.view_dispatch_depth = vm.fw.view_dispatch_depth.saturating_sub(1);
    res
}

fn stub_int(vm: &Engine, r: ObjRef, field: &str) -> i32 {
    match vm.heap.get_field(r, field) {
        Ok(Value::Int(i)) => i,
        _ => 0,
    }
}

/// `ViewStub.inflate()`: infla `android:layout` no lugar do stub, no mesmo
/// índice do pai, com o `LayoutParams` do stub e o `inflatedId` aplicado.
fn view_stub_inflate(vm: &mut Engine, stub: ObjRef) -> Result<Option<Value>, VmExit> {
    if stub_int(vm, stub, "rd_stub_done") == 1 {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/IllegalStateException;",
            "ViewStub already inflated.",
        )));
    }
    let parent = match vm.fw.get(stub) {
        Some(HostObj::View {
            parent: Some(p), ..
        }) => *p,
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/IllegalStateException;",
                "ViewStub must have a non null ViewGroup viewParent",
            )))
        }
    };
    let resid = stub_int(vm, stub, "rd_stub_layout");
    if resid == 0 {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/IllegalArgumentException;",
            "ViewStub must have a valid layoutResource",
        )));
    }
    let context = vm.fw.current_activity;
    let inflated =
        crate::inflate::inflate_resource_into_with_context(vm, resid as u32, None, false, context)?;
    if let Ok(params @ Value::Obj(_)) = vm.heap.get_field(stub, "mLayoutParams") {
        crate::err::put_field_result(vm.heap.put_field(inflated, "mLayoutParams", params))?;
    }
    let inflated_id = stub_int(vm, stub, "rd_stub_inflated_id");
    if inflated_id != 0 {
        if let Some(HostObj::View { id, .. }) = vm.fw.objects.get_mut(&inflated) {
            *id = inflated_id;
        }
    }
    // Troca na posição do stub: remove o stub e encaixa a view inflada no mesmo índice.
    let index = match vm.fw.get(parent) {
        Some(HostObj::View { children, .. }) => children.iter().position(|c| *c == stub),
        _ => None,
    };
    if let Some(HostObj::View { children, .. }) = vm.fw.objects.get_mut(&parent) {
        children.retain(|c| *c != stub);
    }
    if let Some(HostObj::View { parent: p, .. }) = vm.fw.objects.get_mut(&stub) {
        *p = None;
    }
    let index = index.map(|i| i as i32).unwrap_or(-1);
    crate::framework::attach_child_at(vm, parent, inflated, index)?;
    crate::err::put_field_result(vm.heap.put_field(stub, "rd_stub_done", Value::Int(1)))?;
    Ok(Some(Value::Obj(inflated)))
}
