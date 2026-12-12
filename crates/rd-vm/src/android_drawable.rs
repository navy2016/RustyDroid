//! `android.graphics.drawable.Drawable` base behaviour, `ColorDrawable`,
//! `RippleDrawable` and `android.content.res.ColorStateList`.
//!
//! - **Drawable base.** It applies equally to DEX subclasses (e.g.
//!   Compose's `UnprojectedRipple extends RippleDrawable`). Covered:
//!   - bounds (`setBounds`/`getBounds`/`copyBounds`/`getDirtyBounds`);
//!   - `Callback` with `invalidateSelf` → `invalidateDrawable`;
//!   - visibility, state/level, alpha, tint and colour filter (recorded);
//!   - hotspot calls (accepted);
//!   - intrinsic size −1, opacity TRANSLUCENT, `mutate` → `this`.
//! - **ColorDrawable** fills its bounds when drawn.
//! - **RippleDrawable** keeps colour and radius. The transient ripple
//!   animation is not drawn, so the frame shows the resting state.
//! - **ColorStateList** stores `(states[][], colors[])`.
//!   `getColorForState` follows AOSP: the first entry whose required
//!   states are all present (negative ids must be absent) wins, falling
//!   back to the default colour.
//!
//! State lives in heap fields (`rd_l`, `rd_t`, `rd_r`, `rd_b`, `rd_alpha`,
//! `rd_color`, `rd_cb`, …).

use crate::engine::Engine;
use crate::err::VmExit;
use crate::heap::{ElemKind, ObjRef};
use crate::value::Value;

pub(crate) const CSL: &str = "Landroid/content/res/ColorStateList;";
const PKG: &str = "Landroid/graphics/drawable/";
const STATE_LIST: &str = "Landroid/graphics/drawable/StateListDrawable;";

fn put(vm: &mut Engine, r: ObjRef, f: &str, v: Value) -> Result<(), VmExit> {
    crate::err::put_field_result(vm.heap.put_field(r, f, v))
}

fn geti(vm: &Engine, r: ObjRef, f: &str, d: i32) -> i32 {
    match vm.heap.get_field(r, f) {
        Ok(Value::Int(i)) => i,
        _ => d,
    }
}

fn int(args: &[Value], i: usize) -> i32 {
    match args.get(i) {
        Some(Value::Int(v)) => *v,
        _ => 0,
    }
}

fn int_array(vm: &Engine, v: Option<&Value>) -> Vec<i32> {
    match v {
        Some(Value::Obj(a)) => vm
            .heap
            .as_array_elems(*a)
            .map(|(e, _)| {
                e.iter()
                    .filter_map(|x| match x {
                        Value::Int(i) => Some(*i),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn new_int_array(vm: &mut Engine, v: &[i32]) -> Result<ObjRef, VmExit> {
    let a = vm.heap.alloc_array(ElemKind::Int, v.len(), "I")?;
    *vm.heap.array_elems_mut(a)? = v.iter().map(|i| Value::Int(*i)).collect();
    Ok(a)
}

// ── ColorStateList ─────────────────────────────────────────────────────

pub(crate) fn csl_new(
    vm: &mut Engine,
    states: Vec<Vec<i32>>,
    colors: Vec<i32>,
) -> Result<ObjRef, VmExit> {
    let r = vm.heap.alloc_instance(CSL.to_string(), Vec::new())?;
    csl_set(vm, r, states, colors)?;
    Ok(r)
}

fn csl_set(
    vm: &mut Engine,
    r: ObjRef,
    states: Vec<Vec<i32>>,
    colors: Vec<i32>,
) -> Result<(), VmExit> {
    // flattened: rd_states = [n0, s.., n1, s.., …]
    let mut flat = Vec::new();
    for s in &states {
        flat.push(s.len() as i32);
        flat.extend_from_slice(s);
    }
    let fa = new_int_array(vm, &flat)?;
    let ca = new_int_array(vm, &colors)?;
    put(vm, r, "rd_states", Value::Obj(fa))?;
    put(vm, r, "rd_colors", Value::Obj(ca))
}

fn csl_get(vm: &Engine, r: ObjRef) -> (Vec<Vec<i32>>, Vec<i32>) {
    let flat = int_array(vm, vm.heap.get_field(r, "rd_states").ok().as_ref());
    let colors = int_array(vm, vm.heap.get_field(r, "rd_colors").ok().as_ref());
    let mut states = Vec::new();
    let mut i = 0;
    while i < flat.len() {
        let n = flat[i].max(0) as usize;
        states.push(flat[i + 1..(i + 1 + n).min(flat.len())].to_vec());
        i += 1 + n;
    }
    (states, colors)
}

/// AOSP `StateSet.stateSetMatches`.
fn state_matches(spec: &[i32], state: &[i32]) -> bool {
    crate::android_util::state_set_matches(spec, state)
}

fn csl_default(states: &[Vec<i32>], colors: &[i32]) -> i32 {
    // AOSP onColorsChanged: colors[0], overridden by the LAST empty
    // (wildcard) spec; an empty list defaults to Color.RED.
    states
        .iter()
        .rposition(|s| s.is_empty())
        .and_then(|i| colors.get(i).copied())
        .or_else(|| colors.first().copied())
        .unwrap_or(0xFFFF_0000u32 as i32)
}

fn color_state_list(
    vm: &mut Engine,
    name: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    Ok(Some(match name {
        "<init>" => {
            let rows: Vec<Vec<i32>> = match args.first() {
                Some(Value::Obj(a)) => {
                    let rows: Vec<Value> = vm
                        .heap
                        .as_array_elems(*a)
                        .map(|(e, _)| e.to_vec())
                        .unwrap_or_default();
                    rows.iter().map(|r| int_array(vm, Some(r))).collect()
                }
                _ => Vec::new(),
            };
            let colors = int_array(vm, args.get(1));
            csl_set(vm, recv, rows, colors)?;
            Value::Null
        }
        "getDefaultColor" => {
            let (s, c) = csl_get(vm, recv);
            Value::Int(csl_default(&s, &c))
        }
        "getColorForState" => {
            let state = int_array(vm, args.first());
            let (s, c) = csl_get(vm, recv);
            let hit = s
                .iter()
                .position(|spec| state_matches(spec, &state))
                .and_then(|i| c.get(i).copied());
            Value::Int(hit.unwrap_or_else(|| int(args, 1)))
        }
        "isStateful" => {
            let (s, _) = csl_get(vm, recv);
            Value::Int(s.iter().any(|x| !x.is_empty()) as i32)
        }
        "isOpaque" => {
            let (_, c) = csl_get(vm, recv);
            Value::Int(c.iter().all(|x| (*x as u32) >> 24 == 0xFF) as i32)
        }
        "withAlpha" => {
            let a = int(args, 0) as u32 & 0xFF;
            let (s, c) = csl_get(vm, recv);
            let c = c
                .iter()
                .map(|x| ((*x as u32 & 0x00FF_FFFF) | (a << 24)) as i32)
                .collect();
            Value::Obj(csl_new(vm, s, c)?)
        }
        "getChangingConfigurations" => Value::Int(0),
        "toString" => {
            let (_, c) = csl_get(vm, recv);
            Value::Obj(crate::intrinsics::alloc_string(
                vm,
                format!("ColorStateList{{mColors={c:?}}}"),
            )?)
        }
        _ => return Ok(None),
    }))
}

pub fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class == CSL && name == "valueOf" {
        let c = int(args, 0);
        return Ok(Some(Value::Obj(csl_new(vm, vec![vec![]], vec![c])?)));
    }
    Ok(None)
}

// ── Drawable family ────────────────────────────────────────────────────

/// True for a framework Drawable class name (host-implemented base).
fn is_drawable_class(c: &str) -> bool {
    c.starts_with(PKG) && !c.contains("Icon") && !c.starts_with(SHAPES)
}

/// `android.graphics.drawable.shapes.*` (`Shape`, `OvalShape`, …): geometry
/// objects, not drawables. Only their constructors are modelled.
const SHAPES: &str = "Landroid/graphics/drawable/shapes/";
const PAINT: &str = "Landroid/graphics/Paint;";

/// `ShapeDrawable.getPaint()`: one `Paint` per drawable, created on first use
/// through the real `Paint.<init>()`. The paint keeps colour and shadow state;
/// the shape itself is not rasterized (see `docs/compat-desvios.md`).
fn shape_paint(vm: &mut Engine, r: ObjRef) -> Result<ObjRef, VmExit> {
    if let Ok(Value::Obj(p)) = vm.heap.get_field(r, "rd_paint") {
        return Ok(p);
    }
    let p = vm.heap.alloc_instance(PAINT.into(), Vec::new())?;
    crate::graphics::instance_intrinsic(vm, PAINT, PAINT, "<init>", "()V", p, &[])?;
    put(vm, r, "rd_paint", Value::Obj(p))?;
    Ok(p)
}

fn state_list_dispatch(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let (specs, children) = state_list_entries(vm, recv);
    match (name, sig) {
        ("getStateDrawable", "(I)Landroid/graphics/drawable/Drawable;") => {
            let index = int(args, 0);
            let child = children
                .get(index.max(0) as usize)
                .copied()
                .filter(|_| index >= 0)
                .map(Value::Obj)
                .unwrap_or(Value::Null);
            Ok(Some(child))
        }
        ("getStateDrawableIndex", "([I)I") => {
            let state = int_array(vm, args.first());
            let index = specs
                .iter()
                .position(|spec| crate::android_util::state_set_matches(spec, &state));
            Ok(Some(Value::Int(index.map_or(-1, |index| index as i32))))
        }
        ("<init>", _) => {
            state_list_store(vm, recv, &[], &[])?;
            let empty_state = new_int_array(vm, &[])?;
            put(vm, recv, "rd_state", Value::Obj(empty_state))?;
            put(vm, recv, "rd_state_current", Value::Int(-1))?;
            put(vm, recv, "rd_alpha", Value::Int(255))?;
            put(vm, recv, "rd_visible", Value::Int(1))?;
            Ok(Some(Value::Null))
        }
        ("addState", "([ILandroid/graphics/drawable/Drawable;)V") => {
            if vm.heap.class_of(recv).ok() != Some(STATE_LIST) {
                return Ok(None);
            }
            let Some(Value::Obj(drawable)) = args.get(1) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "StateListDrawable.addState requires a non-null Drawable",
                )));
            };
            let mut specs = specs;
            let mut children = children;
            specs.push(int_array(vm, args.first()));
            children.push(*drawable);
            state_list_store(vm, recv, &specs, &children)?;
            let state = vm
                .heap
                .get_field(recv, "rd_state")
                .ok()
                .and_then(|value| value.as_ref().ok().flatten())
                .unwrap_or(new_int_array(vm, &[])?);
            let _ = state_list_update(vm, recv, state)?;
            Ok(Some(Value::Null))
        }
        ("setVisible", "(ZZ)Z") => {
            let visible = int(args, 0);
            let was = geti(vm, recv, "rd_visible", 1);
            put(vm, recv, "rd_visible", Value::Int(visible))?;
            let child_changed = if let Some(child) = children
                .get(geti(vm, recv, "rd_state_current", -1).max(0) as usize)
                .filter(|_| geti(vm, recv, "rd_state_current", -1) >= 0)
            {
                matches!(
                    vm.invoke_instance(
                        *child,
                        "setVisible",
                        "(ZZ)Z",
                        &[Value::Int(visible), args.get(1).cloned().unwrap_or(Value::Int(0))],
                    )?,
                    Value::Int(changed) if changed != 0
                )
            } else {
                false
            };
            Ok(Some(Value::Int(i32::from(was != visible || child_changed))))
        }
        ("getCurrent", "()Landroid/graphics/drawable/Drawable;") | ("getCurrent", _) => {
            let index = geti(vm, recv, "rd_state_current", -1);
            let current = if index >= 0 {
                children
                    .get(index as usize)
                    .copied()
                    .map(Value::Obj)
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            Ok(Some(current))
        }
        ("getStateCount", "()I") => Ok(Some(Value::Int(specs.len() as i32))),
        ("isStateful", "()Z") => Ok(Some(Value::Int(i32::from(
            specs.iter().any(|spec| !spec.is_empty()),
        )))),
        ("setState", "([I)Z") => {
            let state = match args.first() {
                Some(Value::Obj(state)) => *state,
                Some(Value::Null | Value::Int(0)) | None => new_int_array(vm, &[])?,
                _ => {
                    return Err(crate::err::vm_error(
                        "INVALID_ARG",
                        "StateListDrawable.setState expects an int array",
                    )
                    .into())
                }
            };
            Ok(Some(Value::Int(i32::from(state_list_update(vm, recv, state)?))))
        }
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            let index = geti(vm, recv, "rd_state_current", -1);
            if index >= 0 {
                if let Some(child) = children.get(index as usize) {
                    vm.invoke_instance(*child, "draw", "(Landroid/graphics/Canvas;)V", args)?;
                }
            }
            Ok(Some(Value::Null))
        }
        ("getConstantState", _) => Ok(Some(Value::Null)),
        ("setBounds", "(IIII)V") | ("setBounds", "(Landroid/graphics/Rect;)V") => {
            let bounds = if sig == "(IIII)V" {
                [int(args, 0), int(args, 1), int(args, 2), int(args, 3)]
            } else if let Some(Value::Obj(rect)) = args.first() {
                read_rect(vm, *rect)
            } else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "StateListDrawable.setBounds bounds is null",
                )));
            };
            set_bounds(vm, recv, bounds)?;
            let current = geti(vm, recv, "rd_state_current", -1);
            if current >= 0 {
                if let Some(child) = children.get(current as usize) {
                    vm.invoke_instance(*child, "setBounds", "(IIII)V", &bounds.map(Value::Int))?;
                }
            }
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

fn bounds(vm: &Engine, r: ObjRef) -> [i32; 4] {
    [
        geti(vm, r, "rd_l", 0),
        geti(vm, r, "rd_t", 0),
        geti(vm, r, "rd_r", 0),
        geti(vm, r, "rd_b", 0),
    ]
}

fn state_list_entries(vm: &Engine, recv: ObjRef) -> (Vec<Vec<i32>>, Vec<ObjRef>) {
    let specs = vm
        .heap
        .get_field(recv, "rd_state_specs")
        .ok()
        .and_then(|value| value.as_ref().ok().flatten())
        .and_then(|array| vm.heap.as_array_elems(array).ok())
        .map(|(rows, _)| rows.iter().map(|row| int_array(vm, Some(row))).collect())
        .unwrap_or_default();
    let children = vm
        .heap
        .get_field(recv, "rd_state_children")
        .ok()
        .and_then(|value| value.as_ref().ok().flatten())
        .and_then(|array| vm.heap.as_array_elems(array).ok())
        .map(|(values, _)| {
            values
                .iter()
                .filter_map(|value| value.as_ref().ok().flatten())
                .collect()
        })
        .unwrap_or_default();
    (specs, children)
}

fn state_list_store(
    vm: &mut Engine,
    recv: ObjRef,
    specs: &[Vec<i32>],
    children: &[ObjRef],
) -> Result<(), VmExit> {
    let spec_array = vm
        .heap
        .alloc_array_zeroed(ElemKind::Obj, specs.len(), "[[I")
        .map_err(crate::err::oom_throwable)?;
    let mut rows = Vec::with_capacity(specs.len());
    for spec in specs {
        rows.push(Value::Obj(new_int_array(vm, spec)?));
    }
    *vm.heap.array_elems_mut(spec_array)
        .map_err(|error| crate::err::vm_error("VM_TYPE_ERROR", error))? = rows;
    let child_array = vm
        .heap
        .alloc_array_zeroed(
            ElemKind::Obj,
            children.len(),
            "[Landroid/graphics/drawable/Drawable;",
        )
        .map_err(crate::err::oom_throwable)?;
    *vm.heap.array_elems_mut(child_array)
        .map_err(|error| crate::err::vm_error("VM_TYPE_ERROR", error))? =
        children.iter().copied().map(Value::Obj).collect();
    put(vm, recv, "rd_state_specs", Value::Obj(spec_array))?;
    put(vm, recv, "rd_state_children", Value::Obj(child_array))
}

fn state_list_update(vm: &mut Engine, recv: ObjRef, state: ObjRef) -> Result<bool, VmExit> {
    let state_values = int_array(vm, Some(&Value::Obj(state)));
    let (specs, children) = state_list_entries(vm, recv);
    let selected = specs
        .iter()
        .position(|spec| crate::android_util::state_set_matches(spec, &state_values))
        .filter(|index| *index < children.len())
        .map(|index| index as i32)
        .unwrap_or(-1);
    let old = geti(vm, recv, "rd_state_current", -1);
    put(vm, recv, "rd_state", Value::Obj(state))?;
    put(vm, recv, "rd_state_current", Value::Int(selected))?;
    let child_changed = if selected >= 0 {
        let child = children[selected as usize];
        let bounds = [
            geti(vm, recv, "rd_l", 0),
            geti(vm, recv, "rd_t", 0),
            geti(vm, recv, "rd_r", 0),
            geti(vm, recv, "rd_b", 0),
        ];
        vm.invoke_instance(child, "setBounds", "(IIII)V", &bounds.map(Value::Int))?;
        matches!(
            vm.invoke_instance(child, "setState", "([I)Z", &[Value::Obj(state)])?,
            Value::Int(value) if value != 0
        )
    } else {
        false
    };
    Ok(selected != old || child_changed)
}

fn state_list_drawable(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let handled = state_list_dispatch(vm, name, sig, recv, args)?;
    if handled.is_some() {
        return Ok(handled);
    }
    let (children, index) = (
        state_list_entries(vm, recv).1,
        geti(vm, recv, "rd_state_current", -1),
    );
    match (name, sig) {
        ("<init>", _) => {
            state_list_store(vm, recv, &[], &[])?;
            let empty_state = new_int_array(vm, &[])?;
            put(vm, recv, "rd_state", Value::Obj(empty_state))?;
            put(vm, recv, "rd_state_current", Value::Int(-1))?;
            put(vm, recv, "rd_alpha", Value::Int(255))?;
            put(vm, recv, "rd_visible", Value::Int(1))?;
            Ok(Some(Value::Null))
        }
        ("addState", "([ILandroid/graphics/drawable/Drawable;)V") => {
            let Some(Value::Obj(child)) = args.get(1) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "StateListDrawable.addState requires a non-null Drawable",
                )));
            };
            let (mut specs, mut children) = state_list_entries(vm, recv);
            specs.push(int_array(vm, args.first()));
            children.push(*child);
            state_list_store(vm, recv, &specs, &children)?;
            let state = vm
                .heap
                .get_field(recv, "rd_state")
                .ok()
                .and_then(|value| value.as_ref().ok().flatten())
                .unwrap_or(new_int_array(vm, &[])?);
            let _ = state_list_update(vm, recv, state)?;
            Ok(Some(Value::Null))
        }
        ("getStateCount", "()I") => {
            Ok(Some(Value::Int(state_list_entries(vm, recv).0.len() as i32)))
        }
        ("getStateSet", "(I)[I") => {
            let (specs, _) = state_list_entries(vm, recv);
            let index = int(args, 0);
            let Some(spec) = specs.get(index as usize).filter(|_| index >= 0) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/IndexOutOfBoundsException;",
                    format!("index={index}"),
                )));
            };
            Ok(Some(Value::Obj(new_int_array(vm, spec)?)))
        }
        ("getStateDrawable", "(I)Landroid/graphics/drawable/Drawable;") => {
            let child = children
                .get(int(args, 0).max(0) as usize)
                .copied()
                .filter(|_| int(args, 0) >= 0)
                .map(Value::Obj)
                .unwrap_or(Value::Null);
            Ok(Some(child))
        }
        ("getStateDrawableIndex", "([I)I") => {
            let state = int_array(vm, args.first());
            let index = specs
                .iter()
                .position(|spec| crate::android_util::state_set_matches(spec, &state));
            Ok(Some(Value::Int(index.map_or(-1, |index| index as i32))))
        }
        ("getCurrent", "()Landroid/graphics/drawable/Drawable;") => {
            let (_, children) = state_list_entries(vm, recv);
            let index = geti(vm, recv, "rd_state_current", -1);
            let current = if index >= 0 {
                children
                    .get(index as usize)
                    .copied()
                    .map(Value::Obj)
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            Ok(Some(current))
        }
        ("setBounds", "(IIII)V") => {
            let bounds = [int(args, 0), int(args, 1), int(args, 2), int(args, 3)];
            set_bounds(vm, recv, bounds)?;
            let index = geti(vm, recv, "rd_state_current", -1);
            if let Some(child) = (index >= 0)
                .then(|| children.get(index as usize).copied())
                .flatten()
            {
                vm.invoke_instance(child, "setBounds", "(IIII)V", &bounds.map(Value::Int))?;
            }
            Ok(Some(Value::Null))
        }
        ("setState", "([I)Z") => {
            let state = match args.first() {
                Some(Value::Obj(state)) => *state,
                Some(Value::Null | Value::Int(0)) | None => new_int_array(vm, &[])?,
                _ => {
                    return Err(crate::err::vm_error(
                        "INVALID_ARG",
                        "StateListDrawable.setState expects an int array",
                    )
                    .into())
                }
            };
            Ok(Some(Value::Int(i32::from(state_list_update(vm, recv, state)?))))
        }
        ("isStateful", "()Z") => {
            let (specs, _) = state_list_entries(vm, recv);
            Ok(Some(Value::Int(i32::from(
                specs.iter().any(|spec| !spec.is_empty()),
            ))))
        }
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            let (_, children) = state_list_entries(vm, recv);
            let index = geti(vm, recv, "rd_state_current", -1);
            if index >= 0 {
                if let Some(child) = children.get(index as usize) {
                    vm.invoke_instance(child, "draw", "(Landroid/graphics/Canvas;)V", args)?;
                }
            }
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

fn set_bounds(vm: &mut Engine, r: ObjRef, b: [i32; 4]) -> Result<bool, VmExit> {
    let changed = bounds(vm, r) != b;
    for (f, v) in ["rd_l", "rd_t", "rd_r", "rd_b"].iter().zip(b) {
        put(vm, r, f, Value::Int(v))?;
    }
    if changed {
        // AOSP: onBoundsChange (overridable)
        let rect = new_rect(vm, b)?;
        crate::jcollections::guest_call(
            vm,
            r,
            "onBoundsChange",
            "(Landroid/graphics/Rect;)V",
            &[Value::Obj(rect)],
        )?;
    }
    Ok(changed)
}

fn new_rect(vm: &mut Engine, b: [i32; 4]) -> Result<ObjRef, VmExit> {
    let r = vm
        .heap
        .alloc_instance("Landroid/graphics/Rect;".into(), Vec::new())?;
    write_rect(vm, r, b)?;
    Ok(r)
}

fn write_rect(vm: &mut Engine, r: ObjRef, b: [i32; 4]) -> Result<(), VmExit> {
    for (f, v) in ["left", "top", "right", "bottom"].iter().zip(b) {
        put(vm, r, f, Value::Int(v))?;
    }
    Ok(())
}

fn read_rect(vm: &Engine, r: ObjRef) -> [i32; 4] {
    ["left", "top", "right", "bottom"].map(|f| geti(vm, r, f, 0))
}

pub fn instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if recv_class == CSL || mref_class == CSL {
        return color_state_list(vm, name, recv, args);
    }
    if recv_class.starts_with(SHAPES) || mref_class.starts_with(SHAPES) {
        // Shape constructors are the only modelled members (no drawing).
        return Ok(match name {
            "<init>" => Some(Value::Null),
            _ => None,
        });
    }
    if !is_drawable_class(mref_class) && !is_drawable_class(recv_class) {
        return Ok(None);
    }
    let kind = if is_drawable_class(recv_class) {
        recv_class
    } else {
        mref_class
    };
    let obj = |i: usize| match args.get(i) {
        Some(Value::Obj(o)) => Some(*o),
        _ => None,
    };
    if kind.ends_with("/GradientDrawable;") {
        if let Some(v) = gradient_drawable(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
    }
    if kind == STATE_LIST {
        if let Some(value) = state_list_drawable(vm, name, sig, recv, args)? {
            return Ok(Some(value));
        }
    }
    Ok(Some(match (name, sig) {
        ("<init>", _) => {
            put(vm, recv, "rd_alpha", Value::Int(255))?;
            put(vm, recv, "rd_visible", Value::Int(1))?;
            if kind.ends_with("ColorDrawable;") {
                // rd_color mirrors mUseColor, rd_base mBaseColor.
                let c = Value::Int(int(args, 0));
                put(vm, recv, "rd_color", c.clone())?;
                put(vm, recv, "rd_base", c)?;
            }
            if kind.ends_with("ShapeDrawable;") {
                // ShapeDrawable(Shape) keeps its shape; ShapeDrawable() has none.
                if let Some(sh) = obj(0) {
                    put(vm, recv, "rd_shape", Value::Obj(sh))?;
                }
            }
            if kind.ends_with("RippleDrawable;") {
                if sig.starts_with("(Landroid/content/res/ColorStateList;") {
                    match obj(0) {
                        Some(c) => put(vm, recv, "rd_csl", Value::Obj(c))?,
                        None => {
                            return Err(crate::android_sysservices::iae(
                                "RippleDrawable requires a non-null color",
                            ))
                        }
                    }
                } else if let Some(c) = obj(0) {
                    put(vm, recv, "rd_csl", Value::Obj(c))?;
                }
                put(vm, recv, "rd_radius", Value::Int(-1))?;
            }
            Value::Null
        }
        ("getPaint", "()Landroid/graphics/Paint;") if kind.ends_with("ShapeDrawable;") => {
            Value::Obj(shape_paint(vm, recv)?)
        }
        ("getShape", "()Landroid/graphics/drawable/shapes/Shape;")
            if kind.ends_with("ShapeDrawable;") =>
        {
            vm.heap.get_field(recv, "rd_shape").unwrap_or(Value::Null)
        }
        ("setShape", "(Landroid/graphics/drawable/shapes/Shape;)V")
            if kind.ends_with("ShapeDrawable;") =>
        {
            put(
                vm,
                recv,
                "rd_shape",
                obj(0).map(Value::Obj).unwrap_or(Value::Null),
            )?;
            Value::Null
        }
        ("setBounds", "(IIII)V") => {
            set_bounds(
                vm,
                recv,
                [int(args, 0), int(args, 1), int(args, 2), int(args, 3)],
            )?;
            Value::Null
        }
        ("setBounds", _) => {
            if let Some(r) = obj(0) {
                let b = read_rect(vm, r);
                set_bounds(vm, recv, b)?;
            }
            Value::Null
        }
        ("getBounds" | "getDirtyBounds", _) | ("copyBounds", "()Landroid/graphics/Rect;") => {
            let b = bounds(vm, recv);
            Value::Obj(new_rect(vm, b)?)
        }
        ("copyBounds", _) => {
            if let Some(r) = obj(0) {
                let b = bounds(vm, recv);
                write_rect(vm, r, b)?;
            }
            Value::Null
        }
        ("setCallback", _) => {
            put(
                vm,
                recv,
                "rd_cb",
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            Value::Null
        }
        ("getCallback", _) => vm.heap.get_field(recv, "rd_cb").unwrap_or(Value::Null),
        ("invalidateSelf", _) => {
            if let Ok(Value::Obj(cb)) = vm.heap.get_field(recv, "rd_cb") {
                let _ = crate::jcollections::guest_call(
                    vm,
                    cb,
                    "invalidateDrawable",
                    "(Landroid/graphics/drawable/Drawable;)V",
                    &[Value::Obj(recv)],
                )?;
            }
            vm.gfx.frame_valid = false;
            Value::Null
        }
        ("scheduleSelf" | "unscheduleSelf", _) => Value::Null,
        ("setVisible", _) => {
            let was = geti(vm, recv, "rd_visible", 1);
            put(vm, recv, "rd_visible", Value::Int(int(args, 0)))?;
            Value::Int((was != int(args, 0)) as i32)
        }
        ("isVisible", _) => Value::Int(geti(vm, recv, "rd_visible", 1)),
        ("setState", _) => {
            let previous = int_array(vm, vm.heap.get_field(recv, "rd_state").ok().as_ref());
            let next = int_array(vm, args.first());
            let changed = previous != next;
            put(
                vm,
                recv,
                "rd_state",
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            Value::Int(i32::from(changed))
        }
        ("getState", _) => match vm.heap.get_field(recv, "rd_state") {
            Ok(Value::Obj(a)) => Value::Obj(a),
            _ => Value::Obj(new_int_array(vm, &[])?),
        },
        ("isStateful", _) => Value::Int(kind.ends_with("RippleDrawable;") as i32),
        ("isProjected", _) => Value::Int(0),
        ("setLevel", _) => {
            put(vm, recv, "rd_level", Value::Int(int(args, 0)))?;
            Value::Int(0)
        }
        ("getLevel", _) => Value::Int(geti(vm, recv, "rd_level", 0)),
        ("setAlpha", _) => {
            if kind.ends_with("ColorDrawable;") {
                // AOSP modulates mBaseColor's alpha into mUseColor:
                // alpha += alpha >> 7 (0..256), use = base * a >> 8.
                // Keep the whole calculation in Java's wrapping i32
                // arithmetic so out-of-contract values cannot panic.
                let a = int(args, 0);
                let a = a.wrapping_add(a >> 7);
                let base = geti(vm, recv, "rd_base", geti(vm, recv, "rd_color", 0)) as u32;
                let base_alpha = (base >> 24) as i32;
                let use_alpha = base_alpha.wrapping_mul(a) >> 8;
                let use_color = (base & 0x00FF_FFFF) | ((use_alpha as u32) << 24);
                put(vm, recv, "rd_color", Value::Int(use_color as i32))?;
            } else {
                put(vm, recv, "rd_alpha", Value::Int(int(args, 0) & 0xFF))?;
            }
            Value::Null
        }
        ("getAlpha", _) => {
            if kind.ends_with("ColorDrawable;") {
                // The combined (used) color's alpha, not the setter value.
                Value::Int((geti(vm, recv, "rd_color", 0) as u32 >> 24) as i32)
            } else {
                Value::Int(geti(vm, recv, "rd_alpha", 255))
            }
        }
        ("setColorFilter" | "setTintList" | "setTintMode" | "setTintBlendMode" | "setTint", _) => {
            put(
                vm,
                recv,
                &format!("rd_{name}"),
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            Value::Null
        }
        ("getColorFilter", _) => vm
            .heap
            .get_field(recv, "rd_setColorFilter")
            .unwrap_or(Value::Null),
        ("clearColorFilter", _) => {
            put(vm, recv, "rd_setColorFilter", Value::Null)?;
            Value::Null
        }
        (
            "setHotspot" | "setHotspotBounds" | "jumpToCurrentState" | "setDither"
            | "setFilterBitmap",
            _,
        ) => Value::Null,
        ("setAutoMirrored" | "setLayoutDirection", _) => {
            if sig.ends_with('Z') {
                Value::Int(0)
            } else {
                Value::Null
            }
        }
        ("isAutoMirrored", _) => Value::Int(0),
        ("getLayoutDirection", _) => Value::Int(0),
        ("getIntrinsicWidth", _) if kind.ends_with("VectorDrawable;") => {
            Value::Int(geti(vm, recv, "rd_vw", -1))
        }
        ("getIntrinsicHeight", _) if kind.ends_with("VectorDrawable;") => {
            Value::Int(geti(vm, recv, "rd_vh", -1))
        }
        ("getIntrinsicWidth" | "getIntrinsicHeight", _) => Value::Int(-1),
        ("getMinimumWidth" | "getMinimumHeight", _) => Value::Int(0),
        ("getOpacity", _) => {
            if kind.ends_with("ColorDrawable;") {
                if !matches!(
                    vm.heap.get_field(recv, "rd_setColorFilter"),
                    Ok(Value::Null)
                ) && vm.heap.get_field(recv, "rd_setColorFilter").is_ok()
                {
                    Value::Int(-3) // TRANSLUCENT behind a colour filter
                } else {
                    match geti(vm, recv, "rd_color", 0) as u32 >> 24 {
                        255 => Value::Int(-1), // PixelFormat.OPAQUE
                        0 => Value::Int(-2),   // PixelFormat.TRANSPARENT
                        _ => Value::Int(-3),
                    }
                }
            } else {
                Value::Int(-3) // PixelFormat.TRANSLUCENT
            }
        }
        ("getPadding", _) => Value::Int(0),
        ("getChangingConfigurations", _) => Value::Int(0),
        ("mutate", _) => Value::Obj(recv),
        ("getConstantState", _) => Value::Null,
        ("getCurrent", _) => Value::Obj(recv),
        // ColorDrawable
        ("getColor", _) => Value::Int(geti(vm, recv, "rd_color", 0)),
        ("setColor", "(I)V") => {
            let c = Value::Int(int(args, 0));
            put(vm, recv, "rd_color", c.clone())?;
            if kind.ends_with("ColorDrawable;") {
                put(vm, recv, "rd_base", c)?;
            }
            Value::Null
        }
        // RippleDrawable
        ("setColor", _) => {
            if kind.ends_with("RippleDrawable;") && obj(0).is_none() {
                return Err(crate::android_sysservices::iae("color cannot be null"));
            }
            put(
                vm,
                recv,
                "rd_csl",
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            Value::Null
        }
        ("setRadius", _) => {
            put(vm, recv, "rd_radius", Value::Int(int(args, 0)))?;
            Value::Null
        }
        ("getRadius", _) => Value::Int(geti(vm, recv, "rd_radius", -1)),
        // `VectorDrawable.draw(canvas)`: os paths já achatados são escalados do
        // viewport para `bounds` e viram ops de preenchimento. A origem é o
        // canto do bounds, como no AOSP (`bounds.left/top`).
        ("draw", _) if kind.ends_with("VectorDrawable;") => {
            if geti(vm, recv, "rd_visible", 1) != 0 {
                if let Some(canvas) = obj(0) {
                    crate::android_drawable::draw_vector(vm, recv, canvas)?;
                }
            }
            Value::Null
        }
        ("draw", _) => {
            if kind.ends_with("ColorDrawable;") && geti(vm, recv, "rd_visible", 1) != 0 {
                if let Some(c) = obj(0) {
                    let b = bounds(vm, recv);
                    let col = geti(vm, recv, "rd_color", 0) as u32;
                    let a = ((col >> 24) * geti(vm, recv, "rd_alpha", 255) as u32) / 255;
                    vm.frame_fill(
                        c,
                        b[0] as f32,
                        b[1] as f32,
                        (b[2] - b[0]) as f32,
                        (b[3] - b[1]) as f32,
                        (col & 0x00FF_FFFF) | (a << 24),
                    );
                }
            }
            Value::Null
        }
        _ => return Ok(None),
    }))
}

/// Emite os paths de um `VectorDrawable` no canvas, escalando do viewport para
/// `bounds`. Fora do `mod` de intrínsecos porque precisa de `frame_fill`-like
/// acesso ao `record`.
pub(crate) fn draw_vector(vm: &mut Engine, recv: ObjRef, canvas: ObjRef) -> Result<(), VmExit> {
    let Some(crate::graphics::G::Vector(spec)) = vm.gfx.objs.get(&recv).cloned() else {
        return Ok(());
    };
    let b = bounds(vm, recv);
    let (w, h) = ((b[2] - b[0]) as f32, (b[3] - b[1]) as f32);
    if w <= 0.0 || h <= 0.0 {
        return Ok(());
    }
    let (sx, sy) = spec.scale_to(w, h);
    let alpha = geti(vm, recv, "rd_alpha", 255) as f32 / 255.0;
    for path in &spec.paths {
        let scaled: Vec<Vec<(f32, f32)>> = path
            .polylines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|(x, y)| (b[0] as f32 + x * sx, b[1] as f32 + y * sy))
                    .collect()
            })
            .collect();
        if scaled.is_empty() {
            continue;
        }
        let (fill, stroke) = (path.fill, path.stroke);
        // Preenchimento
        if (fill >> 24) != 0 {
            vm.gfx_push_polygon(canvas, scaled.clone(), path.even_odd, modulate(fill, alpha));
        }
        // Contorno: o renderer não tem stroke de polilinha; o caminho é
        // desenhado com a cor do stroke só quando não há fill (ícones de
        // "linha" desenhados como forma cheia). Registrado em `rd_vgaps`.
        if let Some((color, _width)) = stroke {
            if (fill >> 24) == 0 && (color >> 24) != 0 {
                vm.gfx_push_polygon(canvas, scaled, path.even_odd, modulate(color, alpha));
            }
        }
    }
    Ok(())
}

const RADII: [&str; 4] = ["rd_rtl", "rd_rtr", "rd_rbr", "rd_rbl"];

fn getf(vm: &Engine, r: ObjRef, f: &str) -> f32 {
    match vm.heap.get_field(r, f) {
        Ok(Value::Float(v)) => v,
        Ok(Value::Int(v)) => v as f32,
        _ => 0.0,
    }
}

fn float(args: &[Value], i: usize) -> f32 {
    match args.get(i) {
        Some(Value::Float(v)) => *v,
        Some(Value::Int(v)) => *v as f32,
        _ => 0.0,
    }
}

/// Color argument that may be an `int` or a `ColorStateList` (default color).
fn color_arg(vm: &Engine, v: Option<&Value>) -> i32 {
    match v {
        Some(Value::Int(c)) => *c,
        Some(Value::Obj(csl)) => {
            let (states, colors) = csl_get(vm, *csl);
            csl_default(&states, &colors)
        }
        _ => 0,
    }
}

/// `GradientDrawable`: the programmatic half of `<shape>` (see
/// `shape_drawable.rs`). Geometry lives in `rd_gshape`, `rd_r{tl,tr,br,bl}`,
/// `rd_sw`/`rd_sc` (stroke) and `rd_iw`/`rd_ih` (`setSize`). Gradients are
/// drawn with their first color and recorded in `rd_ggaps`.
fn gradient_drawable(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::shape_drawable::{LINE, RING};
    Ok(Some(match (name, sig) {
        ("<init>", _) => {
            let first = match args.get(1) {
                Some(v @ Value::Obj(_)) => int_array(vm, Some(v)).first().copied(),
                _ => None,
            };
            for (f, v) in [
                ("rd_alpha", Value::Int(255)),
                ("rd_visible", Value::Int(1)),
                ("rd_color", Value::Int(first.unwrap_or(0))),
                ("rd_gshape", Value::Int(0)),
                ("rd_sw", Value::Int(0)),
                ("rd_sc", Value::Int(0)),
                ("rd_iw", Value::Int(-1)),
                ("rd_ih", Value::Int(-1)),
            ] {
                put(vm, recv, f, v)?;
            }
            for f in RADII {
                put(vm, recv, f, Value::Float(0.0))?;
            }
            if first.is_some() {
                gradient_gap(vm, recv)?;
            }
            Value::Null
        }
        ("setShape", "(I)V") => {
            put(vm, recv, "rd_gshape", Value::Int(int(args, 0)))?;
            Value::Null
        }
        ("getShape", "()I") => Value::Int(geti(vm, recv, "rd_gshape", 0)),
        ("setCornerRadius", "(F)V") => {
            let r = float(args, 0).max(0.0);
            for f in RADII {
                put(vm, recv, f, Value::Float(r))?;
            }
            Value::Null
        }
        ("getCornerRadius", "()F") => Value::Float(getf(vm, recv, RADII[0])),
        ("setCornerRadii", "([F)V") => {
            // 8 floats: (rx, ry) per corner, TL, TR, BR, BL. Elliptical
            // corners are drawn circular with the x radius.
            let radii: Vec<f32> = match args.first() {
                Some(Value::Obj(a)) => vm
                    .heap
                    .as_array_elems(*a)
                    .map(|(e, _)| {
                        e.iter()
                            .map(|x| match x {
                                Value::Float(f) => *f,
                                _ => 0.0,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            if !radii.is_empty() && radii.len() < 8 {
                return Err(crate::android_sysservices::iae("radii[] needs 8 values"));
            }
            for (i, f) in RADII.iter().enumerate() {
                let r = radii.get(i * 2).copied().unwrap_or(0.0).max(0.0);
                put(vm, recv, f, Value::Float(r))?;
            }
            Value::Null
        }
        ("setStroke", _) => {
            put(vm, recv, "rd_sw", Value::Int(int(args, 0).max(0)))?;
            let c = color_arg(vm, args.get(1));
            put(vm, recv, "rd_sc", Value::Int(c))?;
            Value::Null
        }
        ("setSize", "(II)V") => {
            put(vm, recv, "rd_iw", Value::Int(int(args, 0)))?;
            put(vm, recv, "rd_ih", Value::Int(int(args, 1)))?;
            Value::Null
        }
        ("getIntrinsicWidth", "()I") => Value::Int(geti(vm, recv, "rd_iw", -1)),
        ("getIntrinsicHeight", "()I") => Value::Int(geti(vm, recv, "rd_ih", -1)),
        ("setColor", "(Landroid/content/res/ColorStateList;)V") => {
            let c = color_arg(vm, args.first());
            put(vm, recv, "rd_color", Value::Int(c))?;
            Value::Null
        }
        ("getColor", "()Landroid/content/res/ColorStateList;") => {
            let c = geti(vm, recv, "rd_color", 0);
            Value::Obj(csl_new(vm, vec![vec![]], vec![c])?)
        }
        ("setColors", _) => {
            let colors = int_array(vm, args.first());
            put(
                vm,
                recv,
                "rd_color",
                Value::Int(colors.first().copied().unwrap_or(0)),
            )?;
            gradient_gap(vm, recv)?;
            Value::Null
        }
        (
            "setGradientType" | "setOrientation" | "setGradientRadius" | "setGradientCenter"
            | "setUseLevel" | "setInnerRadius" | "setThickness",
            _,
        ) => {
            gradient_gap(vm, recv)?;
            Value::Null
        }
        ("getGradientType", "()I") => Value::Int(0),
        ("getOpacity", "()I") => {
            let opaque = geti(vm, recv, "rd_gshape", 0) == 0
                && RADII.iter().all(|f| getf(vm, recv, f) == 0.0)
                && geti(vm, recv, "rd_sw", 0) == 0
                && (geti(vm, recv, "rd_color", 0) as u32 >> 24) == 255
                && geti(vm, recv, "rd_alpha", 255) == 255;
            Value::Int(if opaque { -1 } else { -3 })
        }
        ("draw", _) => {
            let shape = geti(vm, recv, "rd_gshape", 0);
            if geti(vm, recv, "rd_visible", 1) != 0 && shape != RING {
                if let Some(Value::Obj(canvas)) = args.first() {
                    draw_gradient(vm, recv, *canvas, shape == LINE);
                }
            }
            Value::Null
        }
        _ => return Ok(None),
    }))
}

fn gradient_gap(vm: &mut Engine, recv: ObjRef) -> Result<(), VmExit> {
    let s = crate::intrinsics::alloc_string(
        vm,
        "gradiente desenhado com a primeira cor (sem interpolação)".to_string(),
    )
    .map_err(|_| crate::err::vm_error("OOM", "string de gap"))?;
    put(vm, recv, "rd_ggaps", Value::Obj(s))
}

/// Fill then stroke, as AOSP `GradientDrawable.draw`: with a stroke, the shape
/// rect is inset by half the stroke width and the stroke is centered on it.
fn draw_gradient(vm: &mut Engine, recv: ObjRef, canvas: ObjRef, line: bool) {
    use crate::shape_drawable::outline;
    let b = bounds(vm, recv).map(|v| v as f32);
    let shape = geti(vm, recv, "rd_gshape", 0);
    let alpha = geti(vm, recv, "rd_alpha", 255) as f32 / 255.0;
    let fill = geti(vm, recv, "rd_color", 0) as u32;
    let sw = geti(vm, recv, "rd_sw", 0).max(0) as f32;
    let sc = geti(vm, recv, "rd_sc", 0) as u32;
    let has_stroke = sw > 0.0 && (sc >> 24) != 0;
    if line {
        // `shape="line"`: a horizontal stroke through the vertical center.
        if has_stroke {
            let y = (b[1] + b[3]) / 2.0;
            let pts = outline(0, b[0], y - sw / 2.0, b[2], y + sw / 2.0, [0.0; 4]);
            if !pts.is_empty() {
                vm.gfx_push_polygon(canvas, vec![pts], false, modulate(sc, alpha));
            }
        }
        return;
    }
    let radii = RADII.map(|f| getf(vm, recv, f));
    let half = if has_stroke { sw / 2.0 } else { 0.0 };
    if (fill >> 24) != 0 {
        let pts = outline(
            shape,
            b[0] + half,
            b[1] + half,
            b[2] - half,
            b[3] - half,
            radii,
        );
        if !pts.is_empty() {
            vm.gfx_push_polygon(canvas, vec![pts], false, modulate(fill, alpha));
        }
    }
    if has_stroke {
        let outer = outline(
            shape,
            b[0],
            b[1],
            b[2],
            b[3],
            radii.map(|r| if r > 0.0 { r + half } else { 0.0 }),
        );
        if outer.is_empty() {
            return;
        }
        let inner = outline(
            shape,
            b[0] + sw,
            b[1] + sw,
            b[2] - sw,
            b[3] - sw,
            radii.map(|r| (r - half).max(0.0)),
        );
        let mut ring = vec![outer];
        if !inner.is_empty() {
            ring.push(inner);
        }
        vm.gfx_push_polygon(canvas, ring, true, modulate(sc, alpha));
    }
}

fn modulate(color: u32, alpha: f32) -> u32 {
    let a = (((color >> 24) & 0xFF) as f32 * alpha) as u32;
    (color & 0x00FF_FFFF) | (a << 24)
}

#[cfg(test)]
mod tests {
    /// O `VectorDrawable` precisa emitir os paths **escalados do viewport para
    /// os bounds** — se a escala não for aplicada, todo ícone sai no tamanho
    /// errado (ou fora da tela) e nenhum golden screenshot bate.
    #[test]
    fn vector_drawable_emits_paths_scaled_to_bounds() {
        use crate::graphics::{OpK, G};
        use crate::vector_drawable::{VPath, VectorSpec};
        use crate::VmConfig;

        let mut vm = crate::engine::Engine::new(vec![], VmConfig::default());
        let spec = VectorSpec {
            viewport: (24.0, 24.0),
            intrinsic: (24.0, 24.0),
            paths: vec![VPath {
                polylines: vec![vec![(0.0, 0.0), (24.0, 0.0), (24.0, 24.0)]],
                fill: 0xFF00_FF00,
                stroke: None,
                even_odd: false,
            }],
            gaps: Vec::new(),
        };
        let d = vm
            .heap
            .alloc_instance("Landroid/graphics/drawable/VectorDrawable;".into(), vec![])
            .unwrap();
        for (f, v) in [
            ("rd_visible", Value::Int(1)),
            ("rd_alpha", Value::Int(255)),
            ("rd_vw", Value::Int(24)),
            ("rd_vh", Value::Int(24)),
        ] {
            vm.heap.put_field(d, f, v).unwrap();
        }
        vm.gfx.objs.insert(d, G::Vector(spec));
        let canvas = vm.begin_frame_canvas(720, 1440).unwrap();
        // bounds 48x48 em (10, 20) → escala 2x, origem (10, 20).
        vm.invoke_instance(
            d,
            "setBounds",
            "(IIII)V",
            &[
                Value::Int(10),
                Value::Int(20),
                Value::Int(58),
                Value::Int(68),
            ],
        )
        .unwrap();
        vm.invoke_instance(
            d,
            "draw",
            "(Landroid/graphics/Canvas;)V",
            &[Value::Obj(canvas)],
        )
        .unwrap();

        assert_eq!(vm.gfx.frame.len(), 1, "um path = uma op");
        let op = &vm.gfx.frame[0];
        assert_eq!(op.p.argb, 0xFF00_FF00, "cor do fill preservada");
        let OpK::Path(pts, even_odd) = &op.k else {
            panic!("esperava OpK::Path, veio {:?}", op.k);
        };
        assert!(!even_odd);
        assert_eq!(
            pts[0],
            vec![(10.0, 20.0), (58.0, 20.0), (58.0, 68.0)],
            "viewport 24 → bounds 48 com origem em (10,20)"
        );
    }

    use super::*;

    #[test]
    fn state_set_matching_follows_aosp() {
        let pressed = 0x0101_00a7;
        assert!(state_matches(&[pressed], &[pressed, 1]));
        assert!(!state_matches(&[pressed], &[1]));
        assert!(state_matches(&[-pressed], &[1]));
        assert!(state_matches(&[], &[]));
        assert_eq!(csl_default(&[vec![pressed], vec![]], &[1, 2]), 2);
    }
}
