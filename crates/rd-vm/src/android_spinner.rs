use crate::err::{put_field_result, vm_error};
use crate::framework::{CONTEXT, TEXTVIEW};
use crate::{Engine, ObjRef, Throwable, Value, VmExit};
use rd_apk::axml::AttrValue;

pub(crate) const SPINNER: &str = "Landroid/widget/Spinner;";
pub(crate) const ARRAY_ADAPTER: &str = "Landroid/widget/ArrayAdapter;";
const FACTORY: &str = "(Landroid/content/Context;II)Landroid/widget/ArrayAdapter;";
const LIST: &str = "(Landroid/content/Context;ILjava/util/List;)V";
const ARRAY: &str = "(Landroid/content/Context;I[Ljava/lang/Object;)V";
const SET_ADAPTER: &str = "(Landroid/widget/SpinnerAdapter;)V";
const GET_ADAPTER: &str = "()Landroid/widget/SpinnerAdapter;";
const NPE: &str = "Ljava/lang/NullPointerException;";
const SET_LISTENER: &str = "(Landroid/widget/AdapterView$OnItemSelectedListener;)V";
const GET_LISTENER: &str = "()Landroid/widget/AdapterView$OnItemSelectedListener;";
const ADAPTER: &str = "rd_spinner_adapter";
const POSITION: &str = "rd_spinner_position";
const LISTENER: &str = "rd_spinner_listener";
const SELECTED: &str = "rd_spinner_selected_view";
const LAST: &str = "rd_spinner_last_position";
pub(crate) const MAX_PENDING: usize = 1_024;

fn init(
    vm: &mut Engine,
    adapter: ObjRef,
    ctx: ObjRef,
    layout: i32,
    data: ObjRef,
) -> Result<(), VmExit> {
    let class = vm.heap.class_of(ctx)?;
    if !vm.cp.is_subtype(class, CONTEXT) {
        return Err(Throwable::new("Ljava/lang/ClassCastException;", class).into());
    }
    for (field, value) in [
        ("mContext", Value::Obj(ctx)),
        ("mResource", Value::Int(layout)),
        ("mDropDownResource", Value::Int(layout)),
        ("mObjects", Value::Obj(data)),
    ] {
        put_field_result(vm.heap.put_field(adapter, field, value))?;
    }
    Ok(())
}

fn from_resource(vm: &mut Engine, ctx: ObjRef, id: u32, layout: i32) -> Result<ObjRef, VmExit> {
    let values = crate::xml_res::array_values(vm, &AttrValue::Reference(id))?;
    let Some(Value::Obj(data)) = values else {
        return Err(crate::android_res::not_found(id as i32));
    };
    let adapter = vm.new_object(ARRAY_ADAPTER)?;
    init(vm, adapter, ctx, layout, data)?;
    Ok(adapter)
}

pub(crate) fn create(vm: &mut Engine, sig: &str, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let (FACTORY, [ctx, id, layout]) = (sig, args) else {
        return Ok(None);
    };
    let Some(ctx) = ctx.as_ref()? else {
        return Err(Throwable::new(NPE, "context").into());
    };
    let id = id.as_int()? as u32;
    let adapter = from_resource(vm, ctx, id, layout.as_int()?)?;
    Ok(Some(Value::Obj(adapter)))
}

fn source(vm: &Engine, adapter: ObjRef) -> Result<ObjRef, VmExit> {
    let data = vm.heap.get_field(adapter, "mObjects")?;
    let Some(r) = data.as_ref()? else {
        return Err(Throwable::new(NPE, "objects").into());
    };
    Ok(r)
}

fn count(vm: &mut Engine, adapter: Option<ObjRef>) -> Result<i32, VmExit> {
    let adapter = match adapter {
        Some(r) => r,
        None => return Ok(0),
    };
    let data = source(vm, adapter)?;
    if let crate::heap::HeapObj::Array { elems, .. } = vm.heap.get(data)? {
        return Ok(elems.len() as i32);
    }
    let size = vm.invoke_instance(data, "size", "()I", &[])?;
    Ok(size.as_int()?)
}

fn item(vm: &mut Engine, adapter: ObjRef, pos: i32) -> Result<Value, VmExit> {
    let data = source(vm, adapter)?;
    if let crate::heap::HeapObj::Array { elems, .. } = vm.heap.get(data)? {
        return elems.get(pos as usize).cloned().ok_or_else(|| {
            Throwable::new("Ljava/lang/IndexOutOfBoundsException;", pos.to_string()).into()
        });
    }
    vm.invoke_instance(data, "get", "(I)Ljava/lang/Object;", &[Value::Int(pos)])
}

pub(crate) fn adapter(
    vm: &mut Engine,
    recv: ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    Ok(Some(match (name, sig, args) {
        ("<init>", LIST | ARRAY, [ctx, layout, objects]) => {
            let (Some(ctx), Some(data)) = (ctx.as_ref()?, objects.as_ref()?) else {
                return Err(Throwable::new(NPE, "ArrayAdapter").into());
            };
            let class = vm.heap.class_of(data)?;
            let expected = if sig == LIST {
                "Ljava/util/List;"
            } else {
                "[Ljava/lang/Object;"
            };
            if !vm.cp.is_subtype(class, expected) {
                return Err(Throwable::new("Ljava/lang/ClassCastException;", class).into());
            }
            init(vm, recv, ctx, layout.as_int()?, data)?;
            Value::Null
        }
        ("getContext", "()Landroid/content/Context;", []) => vm.heap.get_field(recv, "mContext")?,
        ("getCount", "()I", []) => Value::Int(count(vm, Some(recv))?),
        ("getItem", "(I)Ljava/lang/Object;", [pos]) => item(vm, recv, pos.as_int()?)?,
        ("getItemId", "(I)J", [pos]) => Value::Long(i64::from(pos.as_int()?)),
        ("isEmpty", "()Z", []) => Value::Int(i32::from(count(vm, Some(recv))? == 0)),
        ("setDropDownViewResource", "(I)V", [layout]) => {
            let value = Value::Int(layout.as_int()?);
            put_field_result(vm.heap.put_field(recv, "mDropDownResource", value))?;
            Value::Null
        }
        _ => return Ok(None),
    }))
}

fn get(vm: &Engine, view: ObjRef, key: &str) -> Value {
    vm.view_props
        .get(&(view, key.into()))
        .cloned()
        .unwrap_or(Value::Null)
}

fn put(vm: &mut Engine, view: ObjRef, key: &str, value: Value) {
    vm.view_props.insert((view, key.into()), value);
}

fn position(vm: &Engine, view: ObjRef) -> i32 {
    match get(vm, view, POSITION) {
        Value::Int(pos) => pos,
        _ => -1,
    }
}

fn schedule(vm: &mut Engine, view: ObjRef) -> Result<(), VmExit> {
    // 监听器可能依赖 onCreate 后续才绑定的控件。等主队列空闲时只投递最终选择。
    if get(vm, view, LISTENER) == Value::Null {
        return Ok(());
    }
    if get(vm, view, LAST) == get(vm, view, POSITION) {
        // 投递前改回原位置，立即撤销通知并释放队列持有的强引用。
        vm.fw.spinner_pending.retain(|&r| r != view);
        return Ok(());
    }
    if vm.fw.spinner_pending.contains(&view) {
        return Ok(());
    }
    if vm.fw.spinner_pending.len() >= MAX_PENDING {
        return Err(vm_error("LIMIT_EXCEEDED", "pending Spinner selections").into());
    }
    vm.fw.spinner_pending.push_back(view);
    Ok(())
}

fn select(vm: &mut Engine, view: ObjRef, adapter: Option<ObjRef>, pos: i32) -> Result<(), VmExit> {
    let size = count(vm, adapter)?;
    let pos = if (0..size).contains(&pos) { pos } else { -1 };
    let label = match adapter {
        Some(a) if pos >= 0 => match item(vm, a, pos)? {
            Value::Obj(r) => crate::intrinsics::object_to_string(vm, r)?,
            Value::Null => String::new(),
            _ => return Err(vm_error("INVALID_FORMAT", "expected Spinner text").into()),
        },
        _ => String::new(),
    };
    // 当前选项在宿主视图和回调视图各保留一份，不能让重复绑定放大大字符串。
    if label.len() > 16 * 1024 {
        return Err(vm_error("LIMIT_EXCEEDED", "Spinner label exceeds 16 KiB").into());
    }
    let selected = if pos >= 0 {
        let row = match get(vm, view, SELECTED) {
            Value::Obj(r) => r,
            _ => vm.new_object(TEXTVIEW)?,
        };
        vm.set_view_text(row, label.clone())?;
        Value::Obj(row)
    } else {
        Value::Null
    };
    let next = adapter.map_or(Value::Null, Value::Obj);
    if get(vm, view, ADAPTER) != next && pos >= 0 {
        put(vm, view, LAST, Value::Int(-1));
    }
    put(vm, view, ADAPTER, next);
    put(vm, view, POSITION, Value::Int(pos));
    put(vm, view, SELECTED, selected);
    vm.set_view_text(view, label)?;
    crate::view_layout::request_layout(vm, view);
    schedule(vm, view)
}

pub(crate) fn entries(
    vm: &mut Engine,
    view: ObjRef,
    ctx: Option<ObjRef>,
    id: u32,
) -> Result<(), VmExit> {
    let ctx = match ctx {
        Some(c) => c,
        None => vm.application_obj()?,
    };
    let adapter = from_resource(vm, ctx, id, 0x0109_0008)?;
    select(vm, view, Some(adapter), 0)
}

pub(crate) fn spinner(
    vm: &mut Engine,
    view: ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let current = get(vm, view, ADAPTER).as_ref()?;
    let pos = position(vm, view);
    Ok(Some(match (name, sig, args) {
        ("setAdapter", SET_ADAPTER | "(Landroid/widget/Adapter;)V", [v]) => {
            let adapter = v.as_ref()?;
            if let Some(a) = adapter {
                let class = vm.heap.class_of(a)?;
                if class != ARRAY_ADAPTER {
                    let msg = format!("Spinner adapter {class}");
                    return Err(crate::err::not_implemented(msg).into());
                }
            }
            select(vm, view, adapter, 0)?;
            Value::Null
        }
        ("getAdapter", GET_ADAPTER | "()Landroid/widget/Adapter;", []) => {
            current.map_or(Value::Null, Value::Obj)
        }
        ("getCount", "()I", []) => Value::Int(count(vm, current)?),
        ("setSelection", "(I)V", [index]) | ("setSelection", "(IZ)V", [index, _]) => {
            select(vm, view, current, index.as_int()?)?;
            Value::Null
        }
        ("getSelectedItemPosition", "()I", []) => Value::Int(pos),
        ("getSelectedItemId", "()J", []) if pos < 0 => Value::Long(i64::MIN),
        ("getSelectedItemId", "()J", []) => Value::Long(i64::from(pos)),
        ("getSelectedView", "()Landroid/view/View;", []) => get(vm, view, SELECTED),
        ("getSelectedItem", "()Ljava/lang/Object;", []) => match current {
            Some(a) if pos >= 0 => item(vm, a, pos)?,
            _ => Value::Null,
        },
        ("setOnItemSelectedListener", SET_LISTENER, [v]) => {
            let listener = v.as_ref()?;
            let current_listener = get(vm, view, LISTENER).as_ref()?;
            if current_listener != listener {
                put(vm, view, LISTENER, listener.map_or(Value::Null, Value::Obj));
                put(vm, view, LAST, Value::Int(-1));
                if listener.is_none() {
                    vm.fw.spinner_pending.retain(|&r| r != view);
                } else if pos >= 0 {
                    schedule(vm, view)?;
                }
            }
            Value::Null
        }
        ("getOnItemSelectedListener", GET_LISTENER, []) => get(vm, view, LISTENER),
        _ => return Ok(None),
    }))
}

pub(crate) fn deliver_next(vm: &mut Engine) -> Result<(), VmExit> {
    let Some(view) = vm.fw.spinner_pending.pop_front() else {
        return Ok(());
    };
    let Value::Obj(listener) = get(vm, view, LISTENER) else {
        return Ok(());
    };
    let pos = position(vm, view);
    if get(vm, view, LAST) == Value::Int(pos) {
        return Ok(());
    }
    // 先发布位置，避免回调里对同一项再次 setSelection 造成循环。
    put(vm, view, LAST, Value::Int(pos));
    if pos < 0 {
        let sig = "(Landroid/widget/AdapterView;)V";
        vm.invoke_instance(listener, "onNothingSelected", sig, &[Value::Obj(view)])?;
    } else {
        let sig = "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V";
        let args = [
            Value::Obj(view),
            get(vm, view, SELECTED),
            Value::Int(pos),
            Value::Long(i64::from(pos)),
        ];
        vm.invoke_instance(listener, "onItemSelected", sig, &args)?;
    }
    Ok(())
}
