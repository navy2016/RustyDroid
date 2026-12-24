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
pub(crate) const BITMAP_DRAWABLE: &str = "Landroid/graphics/drawable/BitmapDrawable;";
pub(crate) const NINE_PATCH_DRAWABLE: &str = "Landroid/graphics/drawable/NinePatchDrawable;";
pub(crate) const INSET_DRAWABLE: &str = "Landroid/graphics/drawable/InsetDrawable;";
pub(crate) const LAYER_DRAWABLE: &str = "Landroid/graphics/drawable/LayerDrawable;";
const PKG: &str = "Landroid/graphics/drawable/";
const STATE_LIST: &str = "Landroid/graphics/drawable/StateListDrawable;";
const DRAWABLE_WRAPPER: &str = "Landroid/graphics/drawable/DrawableWrapper;";
const RIPPLE_DRAWABLE: &str = "Landroid/graphics/drawable/RippleDrawable;";
const LAYER_ID_MASK: i32 = 0x0102_002e;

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
        ("<init>", _) => {
            let class = vm.heap.class_of(recv).unwrap_or("").to_string();
            if !vm.cp.is_subtype(&class, STATE_LIST) {
                return Ok(None);
            }
            state_list_store(vm, recv, &[], &[])?;
            let empty_state = new_int_array(vm, &[])?;
            put(vm, recv, "rd_state", Value::Obj(empty_state))?;
            put(vm, recv, "rd_state_current", Value::Int(-1))?;
            put(vm, recv, "rd_alpha", Value::Int(255))?;
            put(vm, recv, "rd_visible", Value::Int(1))?;
            Ok(Some(Value::Null))
        }
        ("addState", "([ILandroid/graphics/drawable/Drawable;)V") => {
            let class = vm.heap.class_of(recv).unwrap_or("").to_string();
            if !vm.cp.is_subtype(&class, STATE_LIST) {
                return Ok(None);
            }
            let Some(Value::Obj(drawable)) = args.get(1) else {
                return Ok(Some(Value::Null));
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
        ("getCurrent", "()Landroid/graphics/drawable/Drawable;") => {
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
        ("getStateSet", "(I)[I") => {
            let index = int(args, 0);
            let Some(spec) = specs.get(index as usize) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("index={index}"),
                )));
            };
            Ok(Some(Value::Obj(new_int_array(vm, spec)?)))
        }
        ("getStateDrawable", "(I)Landroid/graphics/drawable/Drawable;") => {
            let index = int(args, 0);
            Ok(Some(
                children
                    .get(index as usize)
                    .copied()
                    .map(Value::Obj)
                    .unwrap_or(Value::Null),
            ))
        }
        ("findStateDrawableIndex" | "getStateDrawableIndex", "([I)I") => {
            let state = int_array(vm, args.first());
            let index = specs.iter().position(|spec| state_matches(spec, &state));
            Ok(Some(Value::Int(index.map_or(-1, |index| index as i32))))
        }
        ("isStateful", "()Z") => Ok(Some(Value::Int(1))),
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
            Ok(Some(Value::Int(i32::from(state_list_update(
                vm, recv, state,
            )?))))
        }
        ("setAlpha", "(I)V") => {
            let alpha = int(args, 0) & 0xFF;
            put(vm, recv, "rd_alpha", Value::Int(alpha))?;
            put(vm, recv, "rd_has_alpha", Value::Int(1))?;
            let current = geti(vm, recv, "rd_state_current", -1);
            if current >= 0 {
                if let Some(child) = children.get(current as usize) {
                    vm.invoke_instance(*child, "setAlpha", "(I)V", &[Value::Int(alpha)])?;
                }
            }
            Ok(Some(Value::Null))
        }
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            let index = geti(vm, recv, "rd_state_current", -1);
            if geti(vm, recv, "rd_visible", 1) != 0 && index >= 0 {
                if let Some(child) = children.get(index as usize) {
                    vm.invoke_instance(*child, "draw", "(Landroid/graphics/Canvas;)V", args)?;
                }
            }
            Ok(Some(Value::Null))
        }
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

fn layer_axis(start: i32, end: i32, size: i32, gravity: i32) -> (i32, i32) {
    if size < 0 || gravity == 7 {
        return (start, end);
    }
    let offset = match gravity {
        1 => (i64::from(end) - i64::from(start) - i64::from(size)) / 2,
        5 => i64::from(end) - i64::from(start) - i64::from(size),
        _ => 0,
    };
    let pos = (i64::from(start) + offset).clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    (pos, pos.saturating_add(size))
}

fn layer_child_padding(vm: &mut Engine, child: ObjRef) -> Result<[i32; 4], VmExit> {
    let rect = new_rect(vm, [0; 4])?;
    let has = vm
        .invoke_instance(
            child,
            "getPadding",
            "(Landroid/graphics/Rect;)Z",
            &[Value::Obj(rect)],
        )?
        .as_int()
        .unwrap_or(0);
    Ok(if has != 0 {
        read_rect(vm, rect)
    } else {
        [0; 4]
    })
}

fn layer_ids_vec(vm: &Engine, recv: ObjRef, len: usize) -> Vec<i32> {
    let mut ids = int_array(vm, vm.heap.get_field(recv, "rd_layer_ids").ok().as_ref());
    ids.resize(len, -1);
    ids
}

#[inline(never)]
fn layer_intrinsic_extent(
    vm: &mut Engine,
    recv: ObjRef,
    children: &[ObjRef],
    axis: usize,
) -> Result<i32, VmExit> {
    let nest = geti(vm, recv, "rd_padding_mode", 0) == 0;
    let (getter, size_field, lo_field, hi_field, pad_lo, pad_hi) = if axis == 0 {
        (
            "getIntrinsicWidth",
            "rd_layer_w",
            "rd_layer_l",
            "rd_layer_r",
            0,
            2,
        )
    } else {
        (
            "getIntrinsicHeight",
            "rd_layer_h",
            "rd_layer_t",
            "rd_layer_b",
            1,
            3,
        )
    };
    let mut best = -1i32;
    let mut pad_start = 0i32;
    let mut pad_end = 0i32;
    for &child in children {
        let explicit = geti(vm, child, size_field, -1);
        let extent = if explicit < 0 {
            vm.invoke_instance(child, getter, "()I", &[])?.as_int()?
        } else {
            explicit
        };
        if extent >= 0 {
            let total = extent
                .saturating_add(geti(vm, child, lo_field, 0))
                .saturating_add(geti(vm, child, hi_field, 0))
                .saturating_add(pad_start)
                .saturating_add(pad_end);
            best = best.max(total);
        }
        if nest {
            let pad = layer_child_padding(vm, child)?;
            pad_start = pad_start.saturating_add(pad[pad_lo]);
            pad_end = pad_end.saturating_add(pad[pad_hi]);
        }
    }
    Ok(best)
}

#[inline(never)]
fn update_layer_bounds(
    vm: &mut Engine,
    recv: ObjRef,
    children: &[ObjRef],
    b: [i32; 4],
) -> Result<(), VmExit> {
    let nest = geti(vm, recv, "rd_padding_mode", 0) == 0;
    let mut pad = [0i32; 4];
    for &child in children {
        let g = geti(vm, child, "rd_layer_gravity", 0);
        let (left, right) = layer_axis(
            b[0].saturating_add(geti(vm, child, "rd_layer_l", 0))
                .saturating_add(pad[0]),
            b[2].saturating_sub(geti(vm, child, "rd_layer_r", 0))
                .saturating_sub(pad[2]),
            geti(vm, child, "rd_layer_w", -1),
            g & 7,
        );
        let (top, bottom) = layer_axis(
            b[1].saturating_add(geti(vm, child, "rd_layer_t", 0))
                .saturating_add(pad[1]),
            b[3].saturating_sub(geti(vm, child, "rd_layer_b", 0))
                .saturating_sub(pad[3]),
            geti(vm, child, "rd_layer_h", -1),
            (g >> 4) & 7,
        );
        let rect = [left, top, right, bottom].map(Value::Int);
        vm.invoke_instance(child, "setBounds", "(IIII)V", &rect)?;
        if nest {
            let child_pad = layer_child_padding(vm, child)?;
            for i in 0..4 {
                pad[i] = pad[i].saturating_add(child_pad[i]);
            }
        }
    }
    Ok(())
}

#[inline(never)]
fn init_layer_storage(
    vm: &mut Engine,
    recv: ObjRef,
    layers: Vec<Value>,
    ids: &[i32],
    padding_mode: i32,
) -> Result<(), VmExit> {
    let array = vm
        .heap
        .alloc_array(
            ElemKind::Obj,
            layers.len(),
            "Landroid/graphics/drawable/Drawable;",
        )
        .map_err(crate::err::oom_throwable)?;
    *vm.heap.array_elems_mut(array)? = layers;
    let id_array = new_int_array(vm, ids)?;
    put(vm, recv, "rd_layers", Value::Obj(array))?;
    put(vm, recv, "rd_layer_ids", Value::Obj(id_array))?;
    put(vm, recv, "rd_padding_mode", Value::Int(padding_mode))?;
    put(vm, recv, "rd_alpha", Value::Int(255))?;
    put(vm, recv, "rd_visible", Value::Int(1))
}

#[inline(never)]
fn layer_list_dispatch(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    recv: ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let is_ripple = vm.cp.is_subtype(recv_class, RIPPLE_DRAWABLE);
    if name == "<init>" {
        let ripple_ctor =
            mref_class == RIPPLE_DRAWABLE || (is_ripple && mref_class != LAYER_DRAWABLE);
        if ripple_ctor {
            let color = match args.first() {
                Some(Value::Obj(c)) => Some(*c),
                _ => None,
            };
            if sig.starts_with("(Landroid/content/res/ColorStateList;") {
                match color {
                    Some(c) => put(vm, recv, "rd_csl", Value::Obj(c))?,
                    None => {
                        return Err(crate::android_sysservices::iae(
                            "RippleDrawable requires a non-null color",
                        ))
                    }
                }
            } else if let Some(c) = color {
                put(vm, recv, "rd_csl", Value::Obj(c))?;
            }
            put(vm, recv, "rd_radius", Value::Int(-1))?;
            let mut layers = Vec::new();
            let mut ids = Vec::new();
            if let Some(Value::Obj(content)) = args.get(1) {
                layers.push(Value::Obj(*content));
                ids.push(-1);
            }
            if let Some(Value::Obj(mask)) = args.get(2) {
                layers.push(Value::Obj(*mask));
                ids.push(LAYER_ID_MASK);
            }
            // AOSP RippleDrawable 默认使用 PADDING_MODE_STACK(1)。
            init_layer_storage(vm, recv, layers, &ids, 1)?;
            return Ok(Some(Value::Null));
        }
        if sig == "([Landroid/graphics/drawable/Drawable;)V" {
            let Some(Value::Obj(src)) = args.first() else {
                return Err(crate::android_sysservices::iae("layers must be non-null"));
            };
            let elems = vm.heap.as_array_elems(*src)?.0.to_vec();
            let ids = vec![-1; elems.len()];
            init_layer_storage(vm, recv, elems, &ids, 0)?;
            return Ok(Some(Value::Null));
        }
        init_layer_storage(vm, recv, Vec::new(), &[], 0)?;
        return Ok(Some(Value::Null));
    }
    let Ok(Value::Obj(array)) = vm.heap.get_field(recv, "rd_layers") else {
        return Ok(None);
    };
    let layers = vm.heap.as_array_elems(array)?.0.to_vec();
    match (name, sig) {
        ("getNumberOfLayers", "()I") => return Ok(Some(Value::Int(layers.len() as i32))),
        ("getDrawable", "(I)Landroid/graphics/drawable/Drawable;") => {
            let index = int(args, 0);
            let Some(child) = usize::try_from(index).ok().and_then(|i| layers.get(i)) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("index={index}"),
                )));
            };
            return Ok(Some(child.clone()));
        }
        ("getId", "(I)I") => {
            let index = int(args, 0);
            let ids = layer_ids_vec(vm, recv, layers.len());
            let Some(&id) = usize::try_from(index).ok().and_then(|i| ids.get(i)) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/IndexOutOfBoundsException;",
                    format!("index={index}"),
                )));
            };
            return Ok(Some(Value::Int(id)));
        }
        ("setId", "(II)V") => {
            let index = int(args, 0);
            let mut ids = layer_ids_vec(vm, recv, layers.len());
            let Some(slot) = usize::try_from(index).ok().and_then(|i| ids.get_mut(i)) else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("index={index}"),
                )));
            };
            *slot = int(args, 1);
            let id_array = new_int_array(vm, &ids)?;
            put(vm, recv, "rd_layer_ids", Value::Obj(id_array))?;
            return Ok(Some(Value::Null));
        }
        ("findDrawableByLayerId", "(I)Landroid/graphics/drawable/Drawable;") => {
            let target = int(args, 0);
            let ids = layer_ids_vec(vm, recv, layers.len());
            let found = ids
                .iter()
                .rposition(|&id| id == target)
                .and_then(|i| layers.get(i))
                .cloned()
                .unwrap_or(Value::Null);
            return Ok(Some(found));
        }
        ("getPaddingMode", "()I") => {
            return Ok(Some(Value::Int(geti(vm, recv, "rd_padding_mode", 0))));
        }
        ("setPaddingMode", "(I)V") => {
            put(vm, recv, "rd_padding_mode", Value::Int(int(args, 0)))?;
            return Ok(Some(Value::Null));
        }
        _ => {}
    }
    let children: Vec<ObjRef> = layers
        .iter()
        .filter_map(|v| v.as_ref().ok().flatten())
        .collect();
    match (name, sig) {
        ("getIntrinsicWidth", "()I") => {
            let w = layer_intrinsic_extent(vm, recv, &children, 0)?;
            Ok(Some(Value::Int(w)))
        }
        ("getIntrinsicHeight", "()I") => {
            let h = layer_intrinsic_extent(vm, recv, &children, 1)?;
            Ok(Some(Value::Int(h)))
        }
        ("getMinimumWidth", "()I") => {
            let w = layer_intrinsic_extent(vm, recv, &children, 0)?.max(0);
            Ok(Some(Value::Int(w)))
        }
        ("getMinimumHeight", "()I") => {
            let h = layer_intrinsic_extent(vm, recv, &children, 1)?.max(0);
            Ok(Some(Value::Int(h)))
        }
        ("getPadding", "(Landroid/graphics/Rect;)Z") => {
            let Some(Value::Obj(rect)) = args.first() else {
                return Ok(Some(Value::Int(0)));
            };
            let nest = geti(vm, recv, "rd_padding_mode", 0) == 0;
            let mut pad = [0i32; 4];
            for &child in &children {
                let cp = layer_child_padding(vm, child)?;
                for i in 0..4 {
                    pad[i] = if nest {
                        pad[i].saturating_add(cp[i])
                    } else {
                        pad[i].max(cp[i])
                    };
                }
            }
            write_rect(vm, *rect, pad)?;
            Ok(Some(Value::Int(i32::from(pad.iter().any(|&v| v != 0)))))
        }
        ("setBounds", "(IIII)V" | "(Landroid/graphics/Rect;)V") => {
            let b = if sig == "(IIII)V" {
                [int(args, 0), int(args, 1), int(args, 2), int(args, 3)]
            } else if let Some(Value::Obj(rect)) = args.first() {
                read_rect(vm, *rect)
            } else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "LayerDrawable.setBounds bounds is null",
                )));
            };
            set_bounds(vm, recv, b)?;
            update_layer_bounds(vm, recv, &children, b)?;
            Ok(Some(Value::Null))
        }
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            if geti(vm, recv, "rd_visible", 1) != 0 {
                let ids = layer_ids_vec(vm, recv, layers.len());
                for (i, val) in layers.iter().enumerate() {
                    if is_ripple && ids.get(i).copied() == Some(LAYER_ID_MASK) {
                        continue;
                    }
                    if let Ok(Some(child)) = val.as_ref() {
                        vm.invoke_instance(child, name, sig, args)?;
                    }
                }
            }
            Ok(Some(Value::Null))
        }
        ("setAlpha", "(I)V") => {
            for child in &children {
                vm.invoke_instance(*child, name, sig, args)?;
            }
            put(vm, recv, "rd_alpha", Value::Int(int(args, 0) & 0xff))?;
            Ok(Some(Value::Null))
        }
        ("getAlpha", "()I") => Ok(Some(Value::Int(geti(vm, recv, "rd_alpha", 255)))),
        ("setVisible", "(ZZ)Z") => {
            let visible = int(args, 0);
            let was = geti(vm, recv, "rd_visible", 1);
            put(vm, recv, "rd_visible", Value::Int(visible))?;
            let mut changed = was != visible;
            for &child in &children {
                changed |= vm.invoke_instance(child, name, sig, args)?.as_int()? != 0;
            }
            Ok(Some(Value::Int(i32::from(changed))))
        }
        ("isStateful", "()Z") => {
            if is_ripple {
                return Ok(Some(Value::Int(1)));
            }
            let mut stateful = false;
            for &child in &children {
                stateful |= vm.invoke_instance(child, name, sig, args)?.as_int()? != 0;
            }
            Ok(Some(Value::Int(i32::from(stateful))))
        }
        ("setState", "([I)Z") => {
            let previous = int_array(vm, vm.heap.get_field(recv, "rd_state").ok().as_ref());
            let next = int_array(vm, args.first());
            let mut changed = false;
            for &child in &children {
                changed |= vm.invoke_instance(child, name, sig, args)?.as_int()? != 0;
            }
            if let Some(state) = args.first() {
                put(vm, recv, "rd_state", state.clone())?;
            }
            if previous != next {
                if let Some(Value::Int(v)) =
                    crate::jcollections::guest_call(vm, recv, "onStateChange", "([I)Z", args)?
                {
                    changed |= v != 0;
                }
            }
            if changed {
                update_layer_bounds(vm, recv, &children, bounds(vm, recv))?;
            }
            Ok(Some(Value::Int(i32::from(changed))))
        }
        _ => Ok(None),
    }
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
    *vm.heap
        .array_elems_mut(spec_array)
        .map_err(|error| crate::err::vm_error("VM_TYPE_ERROR", error))? = rows;
    let child_array = vm
        .heap
        .alloc_array_zeroed(
            ElemKind::Obj,
            children.len(),
            "[Landroid/graphics/drawable/Drawable;",
        )
        .map_err(crate::err::oom_throwable)?;
    *vm.heap
        .array_elems_mut(child_array)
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
        if geti(vm, recv, "rd_has_alpha", 0) != 0 {
            let alpha = geti(vm, recv, "rd_alpha", 255);
            vm.invoke_instance(child, "setAlpha", "(I)V", &[Value::Int(alpha)])?;
        }
        matches!(
            vm.invoke_instance(child, "setState", "([I)Z", &[Value::Obj(state)])?,
            Value::Int(value) if value != 0
        )
    } else {
        false
    };
    Ok(selected != old || child_changed)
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
    if mref_class == LAYER_DRAWABLE || vm.cp.is_subtype(recv_class, LAYER_DRAWABLE) {
        if let Some(value) = layer_list_dispatch(vm, recv_class, mref_class, recv, name, sig, args)?
        {
            return Ok(Some(value));
        }
    }
    if mref_class == STATE_LIST || vm.cp.is_subtype(recv_class, STATE_LIST) {
        if let Some(value) = state_list_dispatch(vm, name, sig, recv, args)? {
            return Ok(Some(value));
        }
    }
    if kind.ends_with("/GradientDrawable;") {
        if let Some(v) = gradient_drawable(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
    }
    if mref_class == DRAWABLE_WRAPPER
        || mref_class == INSET_DRAWABLE
        || vm.cp.is_subtype(recv_class, DRAWABLE_WRAPPER)
    {
        if let Some(v) = drawable_wrapper(vm, kind, name, sig, recv, args)? {
            return Ok(Some(v));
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
            if previous == next {
                return Ok(Some(Value::Int(0)));
            }
            put(
                vm,
                recv,
                "rd_state",
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            crate::jcollections::guest_call(vm, recv, "onStateChange", "([I)Z", args)?
                .unwrap_or(Value::Int(0))
        }
        ("getState", _) => match vm.heap.get_field(recv, "rd_state") {
            Ok(Value::Obj(a)) => Value::Obj(a),
            _ => Value::Obj(new_int_array(vm, &[])?),
        },
        ("isStateful", _) => {
            Value::Int((kind == STATE_LIST || kind.ends_with("RippleDrawable;")) as i32)
        }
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
        ("getBitmap", "()Landroid/graphics/Bitmap;") if kind == BITMAP_DRAWABLE => {
            vm.heap.get_field(recv, "rd_bitmap").unwrap_or(Value::Null)
        }
        ("getIntrinsicWidth" | "getMinimumWidth", "()I")
            if kind == BITMAP_DRAWABLE || kind == NINE_PATCH_DRAWABLE =>
        {
            Value::Int(geti(vm, recv, "rd_iw", 0))
        }
        ("getIntrinsicHeight" | "getMinimumHeight", "()I")
            if kind == BITMAP_DRAWABLE || kind == NINE_PATCH_DRAWABLE =>
        {
            Value::Int(geti(vm, recv, "rd_ih", 0))
        }
        ("getIntrinsicWidth", _) if kind.ends_with("VectorDrawable;") => {
            Value::Int(geti(vm, recv, "rd_vw", -1))
        }
        ("getIntrinsicHeight", _) if kind.ends_with("VectorDrawable;") => {
            Value::Int(geti(vm, recv, "rd_vh", -1))
        }
        ("getIntrinsicWidth" | "getIntrinsicHeight", _) => Value::Int(-1),
        ("getMinimumWidth" | "getMinimumHeight", _) => Value::Int(0),
        ("getOpticalInsets", "()Landroid/graphics/Insets;") => {
            Value::Obj(crate::graphics::new_platform_insets(vm, [0; 4])?)
        }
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
        ("getPadding", "(Landroid/graphics/Rect;)Z") if kind == NINE_PATCH_DRAWABLE => {
            if let Some(rect) = obj(0) {
                let pad = [
                    geti(vm, recv, "rd_pad_l", 0),
                    geti(vm, recv, "rd_pad_t", 0),
                    geti(vm, recv, "rd_pad_r", 0),
                    geti(vm, recv, "rd_pad_b", 0),
                ];
                write_rect(vm, rect, pad)?;
                Value::Int(i32::from(pad.iter().any(|&v| v > 0)))
            } else {
                Value::Int(0)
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
        ("draw", "(Landroid/graphics/Canvas;)V")
            if kind == BITMAP_DRAWABLE || kind == NINE_PATCH_DRAWABLE =>
        {
            if geti(vm, recv, "rd_visible", 1) != 0 {
                let bitmap = vm.heap.get_field(recv, "rd_bitmap");
                if let (Some(canvas), Ok(Value::Obj(bm))) = (obj(0), bitmap) {
                    let rect = bounds(vm, recv);
                    let alpha = geti(vm, recv, "rd_alpha", 255) as u8;
                    let tint = match vm.heap.get_field(recv, "rd_setTint") {
                        Ok(Value::Int(color)) => Some(color as u32),
                        _ => None,
                    };
                    crate::graphics::draw_png(vm, canvas, bm, rect, alpha, tint);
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

// DrawableWrapper / InsetDrawable：将 bounds、绘制、可见性、透明度、状态、固有尺寸与 padding 委托给子 Drawable。
fn drawable_wrapper(
    vm: &mut Engine,
    kind: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let is_inset = kind == INSET_DRAWABLE;
    let wrapped = vm
        .heap
        .get_field(recv, "rd_wrapped")
        .ok()
        .and_then(|v| v.as_ref().ok().flatten());
    let insets = if is_inset {
        [
            geti(vm, recv, "rd_inset_l", 0),
            geti(vm, recv, "rd_inset_t", 0),
            geti(vm, recv, "rd_inset_r", 0),
            geti(vm, recv, "rd_inset_b", 0),
        ]
    } else {
        [0; 4]
    };
    let set_child_bounds = |vm: &mut Engine, child: ObjRef, b: [i32; 4]| -> Result<(), VmExit> {
        let inner = [
            b[0].saturating_add(insets[0]),
            b[1].saturating_add(insets[1]),
            b[2].saturating_sub(insets[2]),
            b[3].saturating_sub(insets[3]),
        ];
        vm.invoke_instance(child, "setBounds", "(IIII)V", &inner.map(Value::Int))?;
        Ok(())
    };
    match (name, sig) {
        ("<init>", _) => {
            put(vm, recv, "rd_alpha", Value::Int(255))?;
            put(vm, recv, "rd_visible", Value::Int(1))?;
            let child = args.first().cloned().unwrap_or(Value::Null);
            put(vm, recv, "rd_wrapped", child)?;
            if is_inset {
                let vals = if args.len() >= 5 {
                    [int(args, 1), int(args, 2), int(args, 3), int(args, 4)]
                } else if args.len() >= 2 {
                    [int(args, 1); 4]
                } else {
                    [0; 4]
                };
                let fields = ["rd_inset_l", "rd_inset_t", "rd_inset_r", "rd_inset_b"];
                for (f, v) in fields.iter().zip(vals) {
                    put(vm, recv, f, Value::Int(v))?;
                }
            }
            Ok(Some(Value::Null))
        }
        ("getDrawable", "()Landroid/graphics/drawable/Drawable;") => {
            Ok(Some(wrapped.map_or(Value::Null, Value::Obj)))
        }
        ("setDrawable", "(Landroid/graphics/drawable/Drawable;)V") => {
            let next = args.first().cloned().unwrap_or(Value::Null);
            put(vm, recv, "rd_wrapped", next)?;
            if let Some(Value::Obj(child)) = args.first() {
                set_child_bounds(vm, *child, bounds(vm, recv))?;
            }
            Ok(Some(Value::Null))
        }
        ("setBounds", "(IIII)V") | ("setBounds", "(Landroid/graphics/Rect;)V") => {
            let b = if sig == "(IIII)V" {
                [int(args, 0), int(args, 1), int(args, 2), int(args, 3)]
            } else if let Some(Value::Obj(rect)) = args.first() {
                read_rect(vm, *rect)
            } else {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "DrawableWrapper.setBounds bounds is null",
                )));
            };
            set_bounds(vm, recv, b)?;
            if let Some(child) = wrapped {
                set_child_bounds(vm, child, b)?;
            }
            Ok(Some(Value::Null))
        }
        ("draw", "(Landroid/graphics/Canvas;)V") => {
            if geti(vm, recv, "rd_visible", 1) != 0 {
                if let Some(child) = wrapped {
                    set_child_bounds(vm, child, bounds(vm, recv))?;
                    vm.invoke_instance(child, "draw", sig, args)?;
                }
            }
            Ok(Some(Value::Null))
        }
        ("getIntrinsicWidth", "()I") => {
            let Some(child) = wrapped else {
                return Ok(Some(Value::Int(-1)));
            };
            let w = vm
                .invoke_instance(child, name, sig, &[])?
                .as_int()
                .unwrap_or(-1);
            let total = if w < 0 {
                -1
            } else {
                w.saturating_add(insets[0]).saturating_add(insets[2])
            };
            Ok(Some(Value::Int(total)))
        }
        ("getIntrinsicHeight", "()I") => {
            let Some(child) = wrapped else {
                return Ok(Some(Value::Int(-1)));
            };
            let h = vm
                .invoke_instance(child, name, sig, &[])?
                .as_int()
                .unwrap_or(-1);
            let total = if h < 0 {
                -1
            } else {
                h.saturating_add(insets[1]).saturating_add(insets[3])
            };
            Ok(Some(Value::Int(total)))
        }
        ("getOpacity", "()I") => {
            if insets.iter().any(|&v| v > 0) {
                return Ok(Some(Value::Int(-3)));
            }
            let Some(child) = wrapped else {
                return Ok(Some(Value::Int(-3)));
            };
            Ok(Some(vm.invoke_instance(child, name, sig, &[])?))
        }
        ("getPadding", "(Landroid/graphics/Rect;)Z") => {
            let Some(Value::Obj(rect)) = args.first() else {
                return Ok(Some(Value::Int(0)));
            };
            let mut pad = [0; 4];
            let mut has = false;
            if let Some(child) = wrapped {
                let child_has = vm
                    .invoke_instance(child, name, sig, args)?
                    .as_int()
                    .unwrap_or(0);
                if child_has != 0 {
                    pad = read_rect(vm, *rect);
                    has = true;
                }
            }
            for (slot, &inset) in pad.iter_mut().zip(&insets) {
                *slot = slot.saturating_add(inset);
                if inset != 0 {
                    has = true;
                }
            }
            write_rect(vm, *rect, pad)?;
            Ok(Some(Value::Int(i32::from(has))))
        }
        ("setAlpha", "(I)V") => {
            put(vm, recv, "rd_alpha", Value::Int(int(args, 0) & 0xFF))?;
            if let Some(child) = wrapped {
                vm.invoke_instance(child, name, sig, args)?;
            }
            Ok(Some(Value::Null))
        }
        ("setVisible", "(ZZ)Z") => {
            let visible = int(args, 0);
            let was = geti(vm, recv, "rd_visible", 1);
            put(vm, recv, "rd_visible", Value::Int(visible))?;
            let child_changed = if let Some(child) = wrapped {
                vm.invoke_instance(child, name, sig, args)?
                    .as_int()
                    .unwrap_or(0)
                    != 0
            } else {
                false
            };
            Ok(Some(Value::Int(i32::from(was != visible || child_changed))))
        }
        ("setState", "([I)Z") => {
            put(
                vm,
                recv,
                "rd_state",
                args.first().cloned().unwrap_or(Value::Null),
            )?;
            let changed = if let Some(child) = wrapped {
                vm.invoke_instance(child, name, sig, args)?
                    .as_int()
                    .unwrap_or(0)
            } else {
                0
            };
            Ok(Some(Value::Int(changed)))
        }
        ("isStateful", "()Z") => {
            let Some(child) = wrapped else {
                return Ok(Some(Value::Int(0)));
            };
            Ok(Some(vm.invoke_instance(child, name, sig, &[])?))
        }
        _ => Ok(None),
    }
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

    #[test]
    fn inset_drawable_draws_child_inside_inset_bounds() {
        use crate::VmConfig;

        let mut vm = crate::engine::Engine::new(vec![], VmConfig::default());
        let child = vm
            .heap
            .alloc_instance("Landroid/graphics/drawable/ColorDrawable;".into(), vec![])
            .unwrap();
        let white = 0xffff_ffffu32 as i32;
        vm.invoke_instance(child, "<init>", "(I)V", &[Value::Int(white)])
            .unwrap();
        let inset = vm
            .heap
            .alloc_instance(INSET_DRAWABLE.into(), vec![])
            .unwrap();
        let init_sig = "(Landroid/graphics/drawable/Drawable;IIII)V";
        let init_args = [
            Value::Obj(child),
            Value::Int(10),
            Value::Int(6),
            Value::Int(10),
            Value::Int(6),
        ];
        vm.invoke_instance(inset, "<init>", init_sig, &init_args)
            .unwrap();
        let bounds = [0, 0, 100, 60].map(Value::Int);
        vm.invoke_instance(inset, "setBounds", "(IIII)V", &bounds)
            .unwrap();
        let canvas = vm.begin_frame_canvas(100, 60).unwrap();
        let draw_sig = "(Landroid/graphics/Canvas;)V";
        vm.invoke_instance(inset, "draw", draw_sig, &[Value::Obj(canvas)])
            .unwrap();
        vm.end_frame();
        let mut rgb = vec![0u8; 100 * 60 * 3];
        vm.rasterize_frame(&mut rgb, 100, 60);
        // 内缩留白边缘保持背景黑，内部中心填充白色。
        let edge = (2 * 100 + 2) * 3;
        let center = (30 * 100 + 50) * 3;
        assert_eq!(&rgb[edge..edge + 3], &[0, 0, 0]);
        assert_eq!(&rgb[center..center + 3], &[255, 255, 255]);
    }

    #[test]
    fn programmatic_layer_ripple_padding_and_nested_state_list_alpha() {
        use crate::VmConfig;

        let mut vm = crate::engine::Engine::new(vec![], VmConfig::default());
        let bg = vm
            .heap
            .alloc_instance("Landroid/graphics/drawable/ColorDrawable;".into(), vec![])
            .unwrap();
        vm.invoke_instance(bg, "<init>", "(I)V", &[Value::Int(0xFF11_2233u32 as i32)])
            .unwrap();
        let inset = vm
            .heap
            .alloc_instance(INSET_DRAWABLE.into(), vec![])
            .unwrap();
        vm.invoke_instance(
            inset,
            "<init>",
            "(Landroid/graphics/drawable/Drawable;IIII)V",
            &[
                Value::Obj(bg),
                Value::Int(8),
                Value::Int(4),
                Value::Int(8),
                Value::Int(4),
            ],
        )
        .unwrap();

        // 嵌套 StateListDrawable：父层 setAlpha(0) 必须传播并阻止当前子图绘制不透明像素。
        let state_color = vm
            .heap
            .alloc_instance("Landroid/graphics/drawable/ColorDrawable;".into(), vec![])
            .unwrap();
        vm.invoke_instance(
            state_color,
            "<init>",
            "(I)V",
            &[Value::Int(0xFFFF_0000u32 as i32)],
        )
        .unwrap();
        let sld = vm.heap.alloc_instance(STATE_LIST.into(), vec![]).unwrap();
        vm.invoke_instance(sld, "<init>", "()V", &[]).unwrap();
        let empty = new_int_array(&mut vm, &[]).unwrap();
        vm.invoke_instance(
            sld,
            "addState",
            "([ILandroid/graphics/drawable/Drawable;)V",
            &[Value::Obj(empty), Value::Obj(state_color)],
        )
        .unwrap();

        let arr = vm
            .heap
            .alloc_array(ElemKind::Obj, 2, "Landroid/graphics/drawable/Drawable;")
            .unwrap();
        *vm.heap.array_elems_mut(arr).unwrap() = vec![Value::Obj(inset), Value::Obj(sld)];
        let layer = vm
            .heap
            .alloc_instance(LAYER_DRAWABLE.into(), vec![])
            .unwrap();
        vm.invoke_instance(
            layer,
            "<init>",
            "([Landroid/graphics/drawable/Drawable;)V",
            &[Value::Obj(arr)],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_instance(layer, "getNumberOfLayers", "()I", &[])
                .unwrap(),
            Value::Int(2)
        );
        assert_eq!(
            vm.invoke_instance(
                layer,
                "getDrawable",
                "(I)Landroid/graphics/drawable/Drawable;",
                &[Value::Int(0)],
            )
            .unwrap(),
            Value::Obj(inset)
        );

        // PADDING_MODE_NEST 下，第二层应嵌套在第一层 InsetDrawable 的 (8, 4, 8, 4) 内边距中。
        vm.invoke_instance(
            layer,
            "setBounds",
            "(IIII)V",
            &[0, 0, 100, 60].map(Value::Int),
        )
        .unwrap();
        assert_eq!(bounds(&vm, sld), [8, 4, 92, 56]);

        vm.invoke_instance(layer, "setAlpha", "(I)V", &[Value::Int(0)])
            .unwrap();
        assert_eq!(
            vm.invoke_instance(state_color, "getAlpha", "()I", &[])
                .unwrap(),
            Value::Int(0)
        );

        // RippleDrawable(csl, content, mask) 需暴露 2 层及 mask ID，符合 MaterialButtonHelper。
        let csl = csl_new(&mut vm, vec![vec![]], vec![0xFF00_0000u32 as i32]).unwrap();
        let mask = vm
            .heap
            .alloc_instance("Landroid/graphics/drawable/ColorDrawable;".into(), vec![])
            .unwrap();
        vm.invoke_instance(mask, "<init>", "(I)V", &[Value::Int(-1)])
            .unwrap();
        let ripple = vm
            .heap
            .alloc_instance(RIPPLE_DRAWABLE.into(), vec![])
            .unwrap();
        let ripple_sig = concat!(
            "(Landroid/content/res/ColorStateList;",
            "Landroid/graphics/drawable/Drawable;",
            "Landroid/graphics/drawable/Drawable;)V",
        );
        vm.invoke_instance(
            ripple,
            "<init>",
            ripple_sig,
            &[Value::Obj(csl), Value::Obj(layer), Value::Obj(mask)],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_instance(ripple, "getNumberOfLayers", "()I", &[])
                .unwrap(),
            Value::Int(2)
        );
        assert_eq!(
            vm.invoke_instance(
                ripple,
                "getDrawable",
                "(I)Landroid/graphics/drawable/Drawable;",
                &[Value::Int(0)],
            )
            .unwrap(),
            Value::Obj(layer)
        );
        assert_eq!(
            vm.invoke_instance(
                ripple,
                "findDrawableByLayerId",
                "(I)Landroid/graphics/drawable/Drawable;",
                &[Value::Int(LAYER_ID_MASK)],
            )
            .unwrap(),
            Value::Obj(mask)
        );
    }
}
