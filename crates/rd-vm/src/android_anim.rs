// `android.animation.StateListAnimator`、`AnimatorSet`、`AnimatorSet$Builder` 与
// `View.*` 动画静态 `Property` 的宿主实现，复用已有 `Animator` / `ObjectAnimator` 模型。

use crate::engine::Engine;
use crate::err::VmExit;
use crate::heap::{ElemKind, ObjRef};
use crate::value::Value;

const ANIMATOR: &str = "Landroid/animation/Animator;";
const ANIMATOR_INFLATER: &str = "Landroid/animation/AnimatorInflater;";
const ANIMATOR_SET: &str = "Landroid/animation/AnimatorSet;";
const ANIMATOR_SET_BUILDER: &str = "Landroid/animation/AnimatorSet$Builder;";
const OBJECT_ANIMATOR: &str = "Landroid/animation/ObjectAnimator;";
const VALUE_ANIMATOR: &str = "Landroid/animation/ValueAnimator;";
const STATE_LIST_ANIMATOR: &str = "Landroid/animation/StateListAnimator;";
const VIEW: &str = "Landroid/view/View;";
const FLOAT_PROPERTY: &str = "Landroid/util/FloatProperty;";

fn put(vm: &mut Engine, r: ObjRef, field: &str, v: Value) -> Result<(), VmExit> {
    crate::err::put_field_result(vm.heap.put_field(r, field, v))
}

fn get(vm: &Engine, r: ObjRef, field: &str) -> Value {
    vm.heap.get_field(r, field).unwrap_or(Value::Null)
}

fn obj_arg(args: &[Value], index: usize) -> Option<ObjRef> {
    args.get(index).and_then(|v| v.as_ref().ok().flatten())
}

fn push_obj_list(vm: &mut Engine, recv: ObjRef, field: &str, item: ObjRef) -> Result<(), VmExit> {
    let mut items = read_obj_list(vm, recv, field);
    items.push(item);
    write_obj_list(vm, recv, field, &items)
}

fn read_obj_list(vm: &Engine, recv: ObjRef, field: &str) -> Vec<ObjRef> {
    let val = vm.heap.get_field(recv, field).ok();
    array_objs(vm, val.as_ref())
}

fn write_obj_list(
    vm: &mut Engine,
    recv: ObjRef,
    field: &str,
    items: &[ObjRef],
) -> Result<(), VmExit> {
    let arr = vm.heap.alloc_array(ElemKind::Obj, items.len(), ANIMATOR)?;
    let elems: Vec<Value> = items.iter().copied().map(Value::Obj).collect();
    *vm.heap.array_elems_mut(arr)? = elems;
    put(vm, recv, field, Value::Obj(arr))
}

fn array_objs(vm: &Engine, value: Option<&Value>) -> Vec<ObjRef> {
    let Some(Value::Obj(arr)) = value else {
        return Vec::new();
    };
    let Ok((elems, _)) = vm.heap.as_array_elems(*arr) else {
        return Vec::new();
    };
    elems
        .iter()
        .filter_map(|v| v.as_ref().ok().flatten())
        .collect()
}

fn collection_objs(vm: &mut Engine, value: Option<&Value>) -> Result<Vec<ObjRef>, VmExit> {
    let Some(Value::Obj(col)) = value else {
        return Ok(Vec::new());
    };
    let arr = vm.invoke_instance(*col, "toArray", "()[Ljava/lang/Object;", &[])?;
    Ok(array_objs(vm, Some(&arr)))
}

fn read_int_slice(vm: &Engine, value: Option<&Value>) -> Vec<i32> {
    let Some(Value::Obj(arr)) = value else {
        return Vec::new();
    };
    vm.heap
        .as_array_elems(*arr)
        .map(|(elems, _)| elems.iter().filter_map(|v| v.as_int().ok()).collect())
        .unwrap_or_default()
}

fn copy_int_array(vm: &mut Engine, values: &[i32]) -> Result<ObjRef, VmExit> {
    let arr = vm.heap.alloc_array(ElemKind::Int, values.len(), "[I")?;
    let elems: Vec<Value> = values.iter().copied().map(Value::Int).collect();
    *vm.heap.array_elems_mut(arr)? = elems;
    Ok(arr)
}

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class != ANIMATOR_INFLATER {
        return Ok(None);
    }
    let res_id = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0);
    match (name, sig) {
        (
            "loadStateListAnimator",
            "(Landroid/content/Context;I)Landroid/animation/StateListAnimator;",
        ) => Ok(Some(load_state_list_animator(vm, res_id)?)),
        ("loadAnimator", "(Landroid/content/Context;I)Landroid/animation/Animator;") => {
            Ok(Some(load_animator(vm, res_id)?))
        }
        _ => Ok(None),
    }
}

fn not_found_res(id: i32) -> VmExit {
    VmExit::Exception(crate::err::Throwable::new(
        "Landroid/content/res/Resources$NotFoundException;",
        format!("Animator resource ID #0x{id:08x}"),
    ))
}

fn read_animator_xml(vm: &Engine, res_id: i32) -> Result<rd_apk::axml::AxmlDocument, VmExit> {
    if res_id == 0 {
        return Err(not_found_res(res_id));
    }
    let path = vm
        .resolve_string(res_id as u32)
        .map_err(|_| not_found_res(res_id))?;
    if path.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return Err(not_found_res(res_id));
    }
    let bytes = vm
        .resources()
        .and_then(|apk| {
            apk.zip
                .read(&path)
                .map_err(|e| crate::err::vm_error("NOT_FOUND", format!("{path}: {e}")).into())
        })
        .map_err(|_| not_found_res(res_id))?;
    rd_apk::axml::parse(&bytes).map_err(|_| not_found_res(res_id))
}

fn state_spec_from_attrs(el: &rd_apk::axml::XmlElement) -> Vec<i32> {
    let mut state = Vec::new();
    for attr in el.attrs.iter().filter(|a| a.is_android()) {
        if !attr.name.starts_with("state_") {
            continue;
        }
        let Some(id) = attr.res_id.and_then(|raw| i32::try_from(raw).ok()) else {
            continue;
        };
        if let rd_apk::axml::AttrValue::Bool(on) = attr.value {
            state.push(if on { id } else { -id });
        }
    }
    state
}

fn attr_i64(vm: &Engine, el: &rd_apk::axml::XmlElement, name: &str) -> Option<i64> {
    use rd_apk::arsc::ResolvedValue;
    use rd_apk::axml::AttrValue;
    match &el.android_attr(name)?.value {
        AttrValue::Int(i) => Some(i64::from(*i)),
        AttrValue::Reference(id) => match crate::android_res::value_of(vm, *id as i32).ok()? {
            ResolvedValue::Integer(i) | ResolvedValue::Color(i) => Some(i64::from(i)),
            _ => None,
        },
        _ => None,
    }
}

fn attr_f32(vm: &Engine, el: &rd_apk::axml::XmlElement, name: &str) -> Option<f32> {
    use rd_apk::arsc::ResolvedValue;
    use rd_apk::axml::AttrValue;
    match &el.android_attr(name)?.value {
        AttrValue::Float(f) => Some(*f),
        AttrValue::Int(i) => Some(*i as f32),
        AttrValue::Dimension(v, unit) => {
            let rv = ResolvedValue::Dimension {
                value: *v,
                unit: *unit,
            };
            crate::android_res::dimension_px(vm, &rv, 0).ok()
        }
        AttrValue::Reference(id) => {
            let rv = crate::android_res::value_of(vm, *id as i32).ok()?;
            crate::android_res::dimension_px(vm, &rv, *id as i32).ok()
        }
        _ => None,
    }
}

fn inflate_animator_node(
    vm: &mut Engine,
    el: &rd_apk::axml::XmlElement,
    depth: u8,
) -> Result<ObjRef, VmExit> {
    if depth >= 8 {
        let set = vm.heap.alloc_instance(ANIMATOR_SET.to_string(), vec![])?;
        vm.invoke_instance(set, "<init>", "()V", &[])?;
        return Ok(set);
    }
    match el.name.as_str() {
        "set" => {
            let set = vm.heap.alloc_instance(ANIMATOR_SET.to_string(), vec![])?;
            vm.invoke_instance(set, "<init>", "()V", &[])?;
            let mut kids = Vec::new();
            for child in &el.children {
                if matches!(child.name.as_str(), "set" | "objectAnimator" | "animator") {
                    kids.push(inflate_animator_node(vm, child, depth + 1)?);
                }
            }
            if !kids.is_empty() {
                let arr = vm.heap.alloc_array(ElemKind::Obj, kids.len(), ANIMATOR)?;
                let elems: Vec<Value> = kids.into_iter().map(Value::Obj).collect();
                *vm.heap.array_elems_mut(arr)? = elems;
                let sig = "([Landroid/animation/Animator;)V";
                vm.invoke_instance(set, "playTogether", sig, &[Value::Obj(arr)])?;
            }
            Ok(set)
        }
        "objectAnimator" => {
            let cls = OBJECT_ANIMATOR.to_string();
            let oa = vm.heap.alloc_instance(cls, vec![])?;
            vm.invoke_instance(oa, "<init>", "()V", &[])?;
            if let Some(prop) = el.android_attr("propertyName") {
                let name = prop.text();
                if !name.is_empty() {
                    let s = crate::intrinsics::alloc_string(vm, name)?;
                    let sig = "(Ljava/lang/String;)V";
                    let _ = vm.invoke_instance(oa, "setPropertyName", sig, &[Value::Obj(s)]);
                }
            }
            if let Some(val) = attr_f32(vm, el, "valueTo") {
                let arr = vm.heap.alloc_array(ElemKind::Float, 1, "[F")?;
                *vm.heap.array_elems_mut(arr)? = vec![Value::Float(val)];
                let _ = vm.invoke_instance(oa, "setFloatValues", "([F)V", &[Value::Obj(arr)]);
            }
            if let Some(dur) = attr_i64(vm, el, "duration") {
                let sig = "(J)Landroid/animation/ObjectAnimator;";
                let _ = vm.invoke_instance(oa, "setDuration", sig, &[Value::Long(dur.max(0))]);
            }
            Ok(oa)
        }
        _ => {
            let va = vm.heap.alloc_instance(VALUE_ANIMATOR.to_string(), vec![])?;
            vm.invoke_instance(va, "<init>", "()V", &[])?;
            if let Some(dur) = attr_i64(vm, el, "duration") {
                let sig = "(J)Landroid/animation/ValueAnimator;";
                let _ = vm.invoke_instance(va, "setDuration", sig, &[Value::Long(dur.max(0))]);
            }
            Ok(va)
        }
    }
}

fn load_state_list_animator(vm: &mut Engine, res_id: i32) -> Result<Value, VmExit> {
    let doc = read_animator_xml(vm, res_id)?;
    if doc.root.name != "selector" {
        return Err(not_found_res(res_id));
    }
    let cls = STATE_LIST_ANIMATOR.to_string();
    let sla = vm.heap.alloc_instance(cls, vec![])?;
    vm.invoke_instance(sla, "<init>", "()V", &[])?;
    let add_sig = "([ILandroid/animation/Animator;)V";
    for item in doc.root.children.iter().filter(|c| c.name == "item") {
        let spec = state_spec_from_attrs(item);
        let spec_arr = copy_int_array(vm, &spec)?;
        let anim = if let Some(rd_apk::axml::AttrValue::Reference(id)) =
            item.android_attr("animation").map(|a| &a.value)
        {
            match load_animator(vm, *id as i32)? {
                Value::Obj(obj) => Some(obj),
                _ => None,
            }
        } else if let Some(child) = item
            .children
            .iter()
            .find(|c| matches!(c.name.as_str(), "set" | "objectAnimator" | "animator"))
        {
            Some(inflate_animator_node(vm, child, 0)?)
        } else {
            None
        };
        if let Some(anim) = anim {
            let args = [Value::Obj(spec_arr), Value::Obj(anim)];
            vm.invoke_instance(sla, "addState", add_sig, &args)?;
        }
    }
    Ok(Value::Obj(sla))
}

fn load_animator(vm: &mut Engine, res_id: i32) -> Result<Value, VmExit> {
    let doc = read_animator_xml(vm, res_id)?;
    let obj = inflate_animator_node(vm, &doc.root, 0)?;
    Ok(Value::Obj(obj))
}

// 缓存 `View.ALPHA`/`TRANSLATION_Z` 等只读静态 FloatProperty 单例，供 ObjectAnimator.ofFloat 复用。
pub(crate) fn host_static(
    vm: &mut Engine,
    owner: &str,
    field: &str,
) -> Result<Option<Value>, VmExit> {
    if owner != VIEW {
        return Ok(None);
    }
    let (prop_name, method_suffix) = match field {
        "ALPHA" => ("alpha", "Alpha"),
        "TRANSLATION_X" => ("translationX", "TranslationX"),
        "TRANSLATION_Y" => ("translationY", "TranslationY"),
        "TRANSLATION_Z" => ("translationZ", "TranslationZ"),
        "X" => ("x", "X"),
        "Y" => ("y", "Y"),
        "Z" => ("z", "Z"),
        "ROTATION" => ("rotation", "Rotation"),
        "ROTATION_X" => ("rotationX", "RotationX"),
        "ROTATION_Y" => ("rotationY", "RotationY"),
        "SCALE_X" => ("scaleX", "ScaleX"),
        "SCALE_Y" => ("scaleY", "ScaleY"),
        _ => return Ok(None),
    };
    let key = (VIEW.to_string(), field.to_string());
    if let Some(existing) = vm.statics.get(&key) {
        return Ok(Some(existing.clone()));
    }
    let prop = vm.heap.alloc_instance(FLOAT_PROPERTY.to_string(), vec![])?;
    let name_ref = crate::intrinsics::alloc_string(vm, prop_name.to_string())?;
    let init = "(Ljava/lang/String;)V";
    let init_args = [Value::Obj(name_ref)];
    vm.invoke_instance(prop, "<init>", init, &init_args)?;
    let suffix_ref = crate::intrinsics::alloc_string(vm, method_suffix.to_string())?;
    put(vm, prop, "rd_view_prop", Value::Obj(suffix_ref))?;
    let val = Value::Obj(prop);
    vm.statics.insert(key, val.clone());
    Ok(Some(val))
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let is = |cls: &str| mref_class == cls || vm.cp.is_subtype(recv_class, cls);
    if is(STATE_LIST_ANIMATOR) {
        return state_list_animator(vm, name, sig, recv, args);
    }
    if is(ANIMATOR_SET_BUILDER) {
        return animator_set_builder(vm, name, sig, recv, args);
    }
    if is(ANIMATOR_SET) {
        if let Some(v) = animator_set(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
        return crate::android_stub_surfaces::instance_intrinsic(
            vm, ANIMATOR, ANIMATOR, name, sig, recv, args,
        );
    }
    if is(FLOAT_PROPERTY) {
        if let Value::Obj(suffix_ref) = get(vm, recv, "rd_view_prop") {
            if let Ok(suffix) = vm.heap.as_str(suffix_ref) {
                let suffix = suffix.to_string();
                return view_float_property(vm, &suffix, name, sig, args);
            }
        }
    }
    Ok(None)
}

fn view_float_property(
    vm: &mut Engine,
    suffix: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig) {
        ("setValue", "(Ljava/lang/Object;F)V") => {
            if let Some(target) = obj_arg(args, 0) {
                let val = args.get(1).cloned().unwrap_or(Value::Float(0.0));
                let setter = format!("set{suffix}");
                let _ = vm.invoke_instance(target, &setter, "(F)V", &[val]);
            }
            Ok(Some(Value::Null))
        }
        ("get", "(Ljava/lang/Object;)Ljava/lang/Object;")
        | ("get", "(Ljava/lang/Object;)Ljava/lang/Float;") => {
            let value = if let Some(target) = obj_arg(args, 0) {
                let getter = format!("get{suffix}");
                vm.invoke_instance(target, &getter, "()F", &[])
                    .ok()
                    .and_then(|v| v.as_float().ok())
                    .unwrap_or(0.0)
            } else {
                0.0
            };
            let sig = "(F)Ljava/lang/Float;";
            let args = [Value::Float(value)];
            let boxed = vm.invoke_static("Ljava/lang/Float;", "valueOf", sig, &args)?;
            Ok(Some(boxed))
        }
        _ => Ok(None),
    }
}

fn state_list_animator(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let value = match (name, sig) {
        ("<init>", "()V") => {
            write_obj_list(vm, recv, "rd_sla_specs", &[])?;
            write_obj_list(vm, recv, "rd_sla_anims", &[])?;
            put(vm, recv, "rd_sla_target", Value::Null)?;
            put(vm, recv, "rd_sla_running", Value::Null)?;
            Value::Null
        }
        ("addState", "([ILandroid/animation/Animator;)V") => {
            let spec = read_int_slice(vm, args.first());
            let spec_arr = copy_int_array(vm, &spec)?;
            if let Some(anim) = obj_arg(args, 1) {
                push_obj_list(vm, recv, "rd_sla_specs", spec_arr)?;
                push_obj_list(vm, recv, "rd_sla_anims", anim)?;
            }
            Value::Null
        }
        ("setTarget", "(Landroid/view/View;)V") => {
            let target = args.first().cloned().unwrap_or(Value::Null);
            put(vm, recv, "rd_sla_target", target)?;
            Value::Null
        }
        ("setState", "([I)V") => {
            let state = read_int_slice(vm, args.first());
            let specs = read_obj_list(vm, recv, "rd_sla_specs");
            let anims = read_obj_list(vm, recv, "rd_sla_anims");
            let matched = specs
                .iter()
                .zip(anims.iter())
                .find_map(|(&spec_arr, &anim)| {
                    let spec = read_int_slice(vm, Some(&Value::Obj(spec_arr)));
                    crate::android_util::state_set_matches(&spec, &state).then_some(anim)
                });
            let next = matched.map_or(Value::Null, Value::Obj);
            put(vm, recv, "rd_sla_running", next)?;
            if let Some(anim) = matched {
                let target = get(vm, recv, "rd_sla_target");
                if !matches!(target, Value::Null) {
                    let sig = "(Ljava/lang/Object;)V";
                    let _ = vm.invoke_instance(anim, "setTarget", sig, &[target]);
                }
            }
            Value::Null
        }
        ("jumpToCurrentState", "()V") => {
            if let Value::Obj(anim) = get(vm, recv, "rd_sla_running") {
                let _ = vm.invoke_instance(anim, "end", "()V", &[]);
            }
            Value::Null
        }
        ("clone", "()Landroid/animation/StateListAnimator;")
        | ("clone", "()Ljava/lang/Object;") => {
            let cls = STATE_LIST_ANIMATOR.to_string();
            let copy = vm.heap.alloc_instance(cls, vec![])?;
            let specs = read_obj_list(vm, recv, "rd_sla_specs");
            let anims = read_obj_list(vm, recv, "rd_sla_anims");
            write_obj_list(vm, copy, "rd_sla_specs", &specs)?;
            write_obj_list(vm, copy, "rd_sla_anims", &anims)?;
            put(vm, copy, "rd_sla_target", Value::Null)?;
            put(vm, copy, "rd_sla_running", Value::Null)?;
            Value::Obj(copy)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn animator_set(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let value = match (name, sig) {
        ("<init>", "()V") => {
            crate::android_stub_surfaces::instance_intrinsic(
                vm, ANIMATOR, ANIMATOR, name, sig, recv, args,
            )?;
            write_obj_list(vm, recv, "rd_children", &[])?;
            put(vm, recv, "rd_duration", Value::Long(-1))?;
            put(vm, recv, "rd_start_delay", Value::Long(0))?;
            put(vm, recv, "rd_running", Value::Int(0))?;
            Value::Null
        }
        ("play", "(Landroid/animation/Animator;)Landroid/animation/AnimatorSet$Builder;") => {
            if let Some(anim) = obj_arg(args, 0) {
                push_obj_list(vm, recv, "rd_children", anim)?;
            }
            let cls = ANIMATOR_SET_BUILDER.to_string();
            let builder = vm.heap.alloc_instance(cls, vec![])?;
            put(vm, builder, "rd_set", Value::Obj(recv))?;
            Value::Obj(builder)
        }
        ("playTogether", "([Landroid/animation/Animator;)V")
        | ("playSequentially", "([Landroid/animation/Animator;)V") => {
            let items = array_objs(vm, args.first());
            let mut children = read_obj_list(vm, recv, "rd_children");
            children.extend(items);
            write_obj_list(vm, recv, "rd_children", &children)?;
            Value::Null
        }
        ("playTogether", "(Ljava/util/Collection;)V")
        | ("playSequentially", "(Ljava/util/List;)V") => {
            let items = collection_objs(vm, args.first())?;
            let mut children = read_obj_list(vm, recv, "rd_children");
            children.extend(items);
            write_obj_list(vm, recv, "rd_children", &children)?;
            Value::Null
        }
        ("getChildAnimations", "()Ljava/util/ArrayList;") => {
            let cls = "Ljava/util/ArrayList;".to_string();
            let list = vm.heap.alloc_instance(cls, vec![])?;
            let elems: Vec<Value> = read_obj_list(vm, recv, "rd_children")
                .into_iter()
                .map(Value::Obj)
                .collect();
            vm.fw
                .objects
                .insert(list, crate::framework::HostObj::List { elems });
            Value::Obj(list)
        }
        ("setDuration", "(J)Landroid/animation/AnimatorSet;")
        | ("setDuration", "(J)Landroid/animation/Animator;") => {
            let d = args.first().and_then(|v| v.as_long().ok()).unwrap_or(0);
            if d < 0 {
                return Err(VmExit::Exception(crate::err::Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "duration must be >= 0",
                )));
            }
            put(vm, recv, "rd_duration", Value::Long(d))?;
            Value::Obj(recv)
        }
        ("getDuration", "()J") => match get(vm, recv, "rd_duration") {
            Value::Long(v) => Value::Long(v),
            _ => Value::Long(-1),
        },
        ("setStartDelay", "(J)V") => {
            let d = args.first().and_then(|v| v.as_long().ok()).unwrap_or(0);
            put(vm, recv, "rd_start_delay", Value::Long(d.max(0)))?;
            Value::Null
        }
        ("getStartDelay", "()J") => match get(vm, recv, "rd_start_delay") {
            Value::Long(v) => Value::Long(v),
            _ => Value::Long(0),
        },
        ("setInterpolator", "(Landroid/animation/TimeInterpolator;)V") => {
            let interp = args.first().cloned().unwrap_or(Value::Null);
            put(vm, recv, "rd_interpolator", interp)?;
            Value::Null
        }
        ("getInterpolator", "()Landroid/animation/TimeInterpolator;") => {
            get(vm, recv, "rd_interpolator")
        }
        ("setTarget", "(Ljava/lang/Object;)V") => {
            let target = args.first().cloned().unwrap_or(Value::Null);
            let sig = "(Ljava/lang/Object;)V";
            let target_args = std::slice::from_ref(&target);
            for child in read_obj_list(vm, recv, "rd_children") {
                let _ = vm.invoke_instance(child, "setTarget", sig, target_args);
            }
            Value::Null
        }
        ("start", "()V") => {
            put(vm, recv, "rd_running", Value::Int(1))?;
            for child in read_obj_list(vm, recv, "rd_children") {
                let _ = vm.invoke_instance(child, "start", "()V", &[]);
            }
            Value::Null
        }
        ("end", "()V") | ("cancel", "()V") => {
            put(vm, recv, "rd_running", Value::Int(0))?;
            for child in read_obj_list(vm, recv, "rd_children") {
                let _ = vm.invoke_instance(child, name, "()V", &[]);
            }
            Value::Null
        }
        ("isRunning", "()Z") | ("isStarted", "()Z") => match get(vm, recv, "rd_running") {
            Value::Int(v) => Value::Int(i32::from(v != 0)),
            _ => Value::Int(0),
        },
        ("clone", "()Landroid/animation/AnimatorSet;")
        | ("clone", "()Landroid/animation/Animator;")
        | ("clone", "()Ljava/lang/Object;") => {
            let copy = vm.heap.alloc_instance(ANIMATOR_SET.to_string(), vec![])?;
            let children = read_obj_list(vm, recv, "rd_children");
            write_obj_list(vm, copy, "rd_children", &children)?;
            put(vm, copy, "rd_duration", get(vm, recv, "rd_duration"))?;
            put(vm, copy, "rd_start_delay", get(vm, recv, "rd_start_delay"))?;
            put(
                vm,
                copy,
                "rd_interpolator",
                get(vm, recv, "rd_interpolator"),
            )?;
            put(vm, copy, "rd_running", Value::Int(0))?;
            Value::Obj(copy)
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn animator_set_builder(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let value = match (name, sig) {
        ("with", "(Landroid/animation/Animator;)Landroid/animation/AnimatorSet$Builder;")
        | ("before", "(Landroid/animation/Animator;)Landroid/animation/AnimatorSet$Builder;")
        | ("after", "(Landroid/animation/Animator;)Landroid/animation/AnimatorSet$Builder;") => {
            if let (Value::Obj(set), Some(anim)) = (get(vm, recv, "rd_set"), obj_arg(args, 0)) {
                push_obj_list(vm, set, "rd_children", anim)?;
            }
            Value::Obj(recv)
        }
        ("after", "(J)Landroid/animation/AnimatorSet$Builder;") => Value::Obj(recv),
        _ => return Ok(None),
    };
    Ok(Some(value))
}
