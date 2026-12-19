use super::{enum_const, exc, mapped_clip, matrix_of, mul, ord, sc, tr, OpK, PaintS};
use crate::android_drawable::BITMAP_DRAWABLE;
use crate::framework::HostObj;
use crate::{Engine, ObjRef, Value, VmExit};

pub(crate) const IMAGE_VIEW: &str = "Landroid/widget/ImageView;";
pub(super) const SCALE_TYPE: &str = "Landroid/widget/ImageView$ScaleType;";
const DRAWABLE: &str = "rd_image_drawable";
const MATRIX: &str = "rd_image_matrix";
const SCALE: &str = "rd_image_scale";

fn prop(vm: &Engine, view: ObjRef, key: &str) -> Option<ObjRef> {
    match vm.view_props.get(&(view, key.into())) {
        Some(Value::Obj(r)) => Some(*r),
        _ => None,
    }
}

pub(crate) fn has_bitmap(vm: &Engine, view: ObjRef) -> bool {
    let class = vm.heap.class_of(view).unwrap_or("");
    vm.cp.is_subtype(class, IMAGE_VIEW) && prop(vm, view, DRAWABLE).is_some()
}

fn assign(vm: &mut Engine, view: ObjRef, drawable: Value) {
    if drawable == Value::Null {
        vm.view_props.remove(&(view, DRAWABLE.into()));
    } else {
        vm.view_props.insert((view, DRAWABLE.into()), drawable);
    }
    crate::view_layout::request_layout(vm, view);
}

pub(crate) fn instance(
    vm: &mut Engine,
    view: ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig, args) {
        ("setImageBitmap", "(Landroid/graphics/Bitmap;)V", [arg]) => {
            let drawable = if let Some(bm) = arg.as_ref()? {
                let Some(&super::G::Bitmap(w, h, _)) = vm.gfx.objs.get(&bm) else {
                    return Err(exc("Ljava/lang/ClassCastException;", "expected Bitmap"));
                };
                crate::android_res::bitmap_drawable(vm, bm, w, h)?
            } else {
                Value::Null
            };
            assign(vm, view, drawable);
        }
        ("setImageDrawable", "(Landroid/graphics/drawable/Drawable;)V", [arg]) => {
            if let Some(r) = arg.as_ref()? {
                if vm.heap.class_of(r)? != BITMAP_DRAWABLE
                    || !matches!(vm.heap.get_field(r, "rd_bitmap"), Ok(Value::Obj(_)))
                {
                    if has_bitmap(vm, view) {
                        assign(vm, view, Value::Null);
                    }
                    return Ok(None);
                }
                assign(vm, view, Value::Obj(r));
            } else if has_bitmap(vm, view) {
                assign(vm, view, Value::Null);
            } else {
                return Ok(None);
            }
        }
        ("setImageResource", "(I)V", [_]) if has_bitmap(vm, view) => {
            assign(vm, view, Value::Null);
            return Ok(None);
        }
        ("getDrawable", "()Landroid/graphics/drawable/Drawable;", []) => {
            let drawable = prop(vm, view, DRAWABLE);
            return Ok(Some(drawable.map_or(Value::Null, Value::Obj)));
        }
        ("setScaleType", "(Landroid/widget/ImageView$ScaleType;)V", [value]) => {
            let Some(r) = value.as_ref()? else {
                return Err(exc("Ljava/lang/NullPointerException;", "scaleType"));
            };
            vm.view_props.insert((view, SCALE.into()), Value::Obj(r));
            crate::view_layout::request_layout(vm, view);
        }
        ("getScaleType", "()Landroid/widget/ImageView$ScaleType;", []) => {
            return match prop(vm, view, SCALE) {
                Some(r) => Ok(Some(Value::Obj(r))),
                None => enum_const(vm, SCALE_TYPE, 3),
            };
        }
        ("setImageMatrix", "(Landroid/graphics/Matrix;)V", [arg]) => {
            // 应用可重复使用同一 Matrix，已设置的图像不能随调用方后续修改而变化。
            let m = matrix_of(vm, arg.as_ref()?);
            let target = image_matrix(vm, view)?;
            super::set_matrix(vm, target, m);
        }
        ("getImageMatrix", "()Landroid/graphics/Matrix;", []) => {
            return Ok(Some(Value::Obj(image_matrix(vm, view)?)));
        }
        ("onDraw", "(Landroid/graphics/Canvas;)V", [Value::Obj(canvas)]) => {
            draw(vm, view, *canvas)?;
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Null))
}

fn image_matrix(vm: &mut Engine, view: ObjRef) -> Result<ObjRef, VmExit> {
    if let Some(matrix) = prop(vm, view, MATRIX) {
        return Ok(matrix);
    }
    let matrix = super::new_identity_matrix(vm)?;
    vm.view_props
        .insert((view, MATRIX.into()), Value::Obj(matrix));
    Ok(matrix)
}

fn transform(vm: &Engine, view: ObjRef, w: f32, h: f32, bw: f32, bh: f32) -> super::M {
    let scale = match prop(vm, view, SCALE) {
        Some(r) => ord(vm, Some(&Value::Obj(r))),
        None => 3,
    };
    let (sx, sy) = (w / bw, h / bh);
    let s = match scale {
        0 => return matrix_of(vm, prop(vm, view, MATRIX)),
        1 => return sc(sx, sy),
        5 => 1.0,
        6 => sx.max(sy),
        7 => sx.min(sy).min(1.0),
        _ => sx.min(sy),
    };
    let align = match scale {
        2 => 0.0,
        4 => 1.0,
        _ => 0.5,
    };
    let origin = tr((w - bw * s) * align, (h - bh * s) * align);
    mul(&origin, &sc(s, s))
}

pub(crate) fn draw(vm: &mut Engine, view: ObjRef, canvas: ObjRef) -> Result<(), VmExit> {
    let Some(drawable) = prop(vm, view, DRAWABLE) else {
        return Ok(());
    };
    let Value::Obj(bitmap) = vm.heap.get_field(drawable, "rd_bitmap")? else {
        return Ok(());
    };
    let Some(&super::G::Bitmap(bw, bh, _)) = vm.gfx.objs.get(&bitmap) else {
        return Ok(());
    };
    let Some(HostObj::View { w, h, .. }) = vm.fw.get(view) else {
        return Ok(());
    };
    let (w, h) = (*w as f32, *h as f32);
    if w <= 0.0 || h <= 0.0 || bw <= 0 || bh <= 0 {
        return Ok(());
    }
    let (bw, bh) = (bw as f32, bh as f32);
    let matrix = transform(vm, view, w, h, bw, bh);
    // 只变换绘制命令的副本，避免影响 super.onDraw 返回后的应用绘制。
    let (target, mut state) = match vm.gfx.objs.get_mut(&canvas) {
        Some(super::G::Canvas(c)) => (c.target.clone(), *c.top()),
        _ => return Ok(()),
    };
    state.clip = mapped_clip(&state.m, w, h, state.clip);
    state.m = mul(&state.m, &matrix);
    let paint = super::snap(vm, &PaintS::default());
    let op = OpK::Bitmap(bitmap, [0.0, 0.0, bw, bh]);
    super::record_at(&mut vm.gfx, target, state, paint, op);
    Ok(())
}
