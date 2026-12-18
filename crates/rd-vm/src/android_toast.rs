use crate::err::{oom_throwable, put_field_result};
use crate::{Engine, ObjRef, Throwable, Value, VmExit};

pub(crate) const TOAST: &str = "Landroid/widget/Toast;";
const RESOURCE: &str = "(Landroid/content/Context;II)Landroid/widget/Toast;";
const CS: &str = "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;";
const TEXT: &str = "mText";
const DURATION: &str = "mDuration";
const NPE: &str = "Ljava/lang/NullPointerException;";

#[derive(Clone, Copy)]
pub(crate) struct Showing {
    pub(crate) owner: ObjRef,
    pub(crate) text: ObjRef,
    until_ms: u64,
}

impl Engine {
    pub(crate) fn visible_toast(&self) -> Option<Showing> {
        self.toast.filter(|t| self.fw.clock() < t.until_ms)
    }
}

fn text_arg(vm: &mut Engine, arg: &Value, resource: bool) -> Result<Value, VmExit> {
    if resource {
        let text = crate::android_res::string_res(vm, arg.as_int()?)?;
        return crate::intrinsics::alloc_string(vm, text).map(Value::Obj);
    }
    let Some(r) = arg.as_ref()? else {
        return Ok(Value::Null);
    };
    let class = vm.heap.class_of(r)?;
    if !vm.cp.is_subtype(class, "Ljava/lang/CharSequence;") {
        return Err(Throwable::new("Ljava/lang/ClassCastException;", class).into());
    }
    Ok(Value::Obj(r))
}

pub(crate) fn make_text(
    vm: &mut Engine,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let [context, text, duration] = args else {
        return Ok(None);
    };
    if !matches!(sig, RESOURCE | CS) {
        return Ok(None);
    }
    let ctx = context
        .as_ref()?
        .ok_or_else(|| Throwable::new(NPE, "context"))?;
    let class = vm.heap.class_of(ctx)?;
    if !vm.cp.is_subtype(class, crate::framework::CONTEXT) {
        return Err(Throwable::new("Ljava/lang/ClassCastException;", class).into());
    }
    let fields = vec![
        (TEXT.into(), text_arg(vm, text, sig == RESOURCE)?),
        (DURATION.into(), Value::Int(duration.as_int()?)),
    ];
    let toast = vm
        .heap
        .alloc_instance(TOAST.into(), fields)
        .map_err(oom_throwable)?;
    Ok(Some(Value::Obj(toast)))
}

fn show(vm: &mut Engine, owner: ObjRef) -> Result<(), VmExit> {
    // 可变 CharSequence 在展示时取快照，后续重绘不能再次执行应用的 toString。
    let text = match vm.heap.get_field(owner, TEXT)?.as_ref()? {
        Some(r) if vm.heap.as_str(r).is_ok() => r,
        Some(r) => {
            let value = vm.invoke_instance(r, "toString", "()Ljava/lang/String;", &[])?;
            let s = value
                .as_ref()?
                .ok_or_else(|| Throwable::new(NPE, "toString"))?;
            vm.heap.as_str(s)?;
            s
        }
        None if vm.runtime_sdk < 30 || vm.target_sdk < 30 => {
            crate::intrinsics::alloc_string(vm, String::new())?
        }
        None => {
            return Err(Throwable::new(
                "Ljava/lang/IllegalStateException;",
                "You must either set a text or a view",
            )
            .into())
        }
    };
    let duration = vm.heap.get_field(owner, DURATION)?.as_int()?;
    let ms = if duration == 1 { 3_500 } else { 2_000 };
    // 单窗口模型只保留最近一次展示。旧实例的 cancel 不能撤掉新的提示。
    vm.toast = Some(Showing {
        owner,
        text,
        until_ms: vm.fw.clock().saturating_add(ms),
    });
    Ok(())
}

pub(crate) fn instance(
    vm: &mut Engine,
    recv: ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig, args) {
        ("show", "()V", []) => show(vm, recv)?,
        ("cancel", "()V", []) => {
            let _ = vm.toast.take_if(|t| t.owner == recv);
        }
        ("getDuration", "()I", []) => return Ok(Some(vm.heap.get_field(recv, DURATION)?)),
        ("setDuration", "(I)V", [v]) => {
            let duration = Value::Int(v.as_int()?);
            put_field_result(vm.heap.put_field(recv, DURATION, duration))?;
        }
        ("setText", "(I)V" | "(Ljava/lang/CharSequence;)V", [v]) => {
            let text = text_arg(vm, v, sig == "(I)V")?;
            put_field_result(vm.heap.put_field(recv, TEXT, text))?;
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Null))
}
