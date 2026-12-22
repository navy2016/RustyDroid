// `android.os.AsyncTask` 与 `AsyncTask$Status` 的宿主实现。
// 在无界面单线程 VM 中按 AOSP 顺序同步驱动 onPreExecute -> doInBackground -> onPostExecute/onCancelled。

use crate::engine::Engine;
use crate::err::{Throwable, VmExit};
use crate::heap::ObjRef;
use crate::value::Value;

pub(crate) const ASYNC_TASK: &str = "Landroid/os/AsyncTask;";
pub(crate) const ASYNC_TASK_STATUS: &str = "Landroid/os/AsyncTask$Status;";

const STATUS_PENDING: i32 = 0;
const STATUS_RUNNING: i32 = 1;
const STATUS_FINISHED: i32 = 2;

fn put(vm: &mut Engine, r: ObjRef, field: &str, v: Value) -> Result<(), VmExit> {
    crate::err::put_field_result(vm.heap.put_field(r, field, v))
}

fn geti(vm: &Engine, r: ObjRef, field: &str, default: i32) -> i32 {
    match vm.heap.get_field(r, field) {
        Ok(Value::Int(v)) => v,
        _ => default,
    }
}

fn status_enum(vm: &mut Engine, ordinal: i32) -> Result<Value, VmExit> {
    let name = match ordinal {
        STATUS_PENDING => "PENDING",
        STATUS_RUNNING => "RUNNING",
        _ => "FINISHED",
    };
    let key = (ASYNC_TASK_STATUS.to_string(), name.to_string());
    if let Some(existing) = vm.statics.get(&key) {
        return Ok(existing.clone());
    }
    let obj = vm
        .heap
        .alloc_instance(ASYNC_TASK_STATUS.to_string(), Vec::new())?;
    let name_ref = crate::intrinsics::alloc_string(vm, name.to_string())?;
    put(vm, obj, "name", Value::Obj(name_ref))?;
    put(vm, obj, "ordinal", Value::Int(ordinal))?;
    let value = Value::Obj(obj);
    vm.statics.insert(key, value.clone());
    Ok(value)
}

fn inline_executor(vm: &mut Engine, field: &str) -> Result<Value, VmExit> {
    let key = (ASYNC_TASK.to_string(), field.to_string());
    if let Some(existing) = vm.statics.get(&key) {
        return Ok(existing.clone());
    }
    let exec = vm.invoke_static(
        "Ljava/util/concurrent/Executors;",
        "newSingleThreadExecutor",
        "()Ljava/util/concurrent/ExecutorService;",
        &[],
    )?;
    vm.statics.insert(key, exec.clone());
    Ok(exec)
}

pub(crate) fn host_static(
    vm: &mut Engine,
    owner: &str,
    field: &str,
) -> Result<Option<Value>, VmExit> {
    if owner == ASYNC_TASK && matches!(field, "THREAD_POOL_EXECUTOR" | "SERIAL_EXECUTOR") {
        return Ok(Some(inline_executor(vm, field)?));
    }
    if owner == ASYNC_TASK_STATUS {
        let ordinal = match field {
            "PENDING" => STATUS_PENDING,
            "RUNNING" => STATUS_RUNNING,
            "FINISHED" => STATUS_FINISHED,
            _ => return Ok(None),
        };
        return Ok(Some(status_enum(vm, ordinal)?));
    }
    Ok(None)
}

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class == ASYNC_TASK && name == "execute" && sig == "(Ljava/lang/Runnable;)V" {
        if let Some(Value::Obj(r)) = args.first() {
            vm.invoke_instance(*r, "run", "()V", &[])?;
        }
        return Ok(Some(Value::Null));
    }
    Ok(None)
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
    let is_task = mref_class == ASYNC_TASK || vm.cp.is_subtype(recv_class, ASYNC_TASK);
    if !is_task {
        return Ok(None);
    }
    let value = match (name, sig) {
        ("<init>", "()V")
        | ("<init>", "(Landroid/os/Handler;)V")
        | ("<init>", "(Landroid/os/Looper;)V") => {
            put(vm, recv, "rd_async_status", Value::Int(STATUS_PENDING))?;
            put(vm, recv, "rd_async_cancelled", Value::Int(0))?;
            put(vm, recv, "rd_async_result", Value::Null)?;
            Value::Null
        }
        ("getStatus", "()Landroid/os/AsyncTask$Status;") => {
            let ordinal = geti(vm, recv, "rd_async_status", STATUS_PENDING);
            status_enum(vm, ordinal)?
        }
        ("isCancelled", "()Z") => {
            let cancelled = geti(vm, recv, "rd_async_cancelled", 0) != 0;
            Value::Int(i32::from(cancelled))
        }
        ("cancel", "(Z)Z") => {
            let already = geti(vm, recv, "rd_async_cancelled", 0) != 0;
            let finished = geti(vm, recv, "rd_async_status", STATUS_PENDING) == STATUS_FINISHED;
            if already || finished {
                Value::Int(0)
            } else {
                put(vm, recv, "rd_async_cancelled", Value::Int(1))?;
                Value::Int(1)
            }
        }
        ("execute", "([Ljava/lang/Object;)Landroid/os/AsyncTask;") => {
            let params = args.first().cloned().unwrap_or(Value::Null);
            run_task(vm, recv, params)?
        }
        (
            "executeOnExecutor",
            "(Ljava/util/concurrent/Executor;[Ljava/lang/Object;)Landroid/os/AsyncTask;",
        ) => {
            let params = args.get(1).cloned().unwrap_or(Value::Null);
            run_task(vm, recv, params)?
        }
        ("publishProgress", "([Ljava/lang/Object;)V") => {
            if geti(vm, recv, "rd_async_cancelled", 0) == 0 {
                let values = args.first().cloned().unwrap_or(Value::Null);
                let prog_sig = "([Ljava/lang/Object;)V";
                let _ = invoke_optional(vm, recv, "onProgressUpdate", prog_sig, &[values])?;
            }
            Value::Null
        }
        ("get", "()Ljava/lang/Object;")
        | ("get", "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;") => vm
            .heap
            .get_field(recv, "rd_async_result")
            .unwrap_or(Value::Null),
        ("onPreExecute", "()V")
        | ("onPostExecute", "(Ljava/lang/Object;)V")
        | ("onProgressUpdate", "([Ljava/lang/Object;)V")
        | ("onCancelled", "()V") => Value::Null,
        ("onCancelled", "(Ljava/lang/Object;)V") => {
            let _ = invoke_optional(vm, recv, "onCancelled", "()V", &[])?;
            Value::Null
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn invoke_optional(
    vm: &mut Engine,
    recv: ObjRef,
    method: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let cls = vm.heap.class_of(recv)?.to_string();
    if vm.cp.resolve_method(&cls, method, sig).is_none() {
        return Ok(None);
    }
    Ok(Some(vm.invoke_instance(recv, method, sig, args)?))
}

fn run_task(vm: &mut Engine, recv: ObjRef, params: Value) -> Result<Value, VmExit> {
    let status = geti(vm, recv, "rd_async_status", STATUS_PENDING);
    if status != STATUS_PENDING {
        let msg = if status == STATUS_RUNNING {
            "Cannot execute task: the task is already running."
        } else {
            "Cannot execute task: the task has already been executed."
        };
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/IllegalStateException;",
            msg,
        )));
    }
    put(vm, recv, "rd_async_status", Value::Int(STATUS_RUNNING))?;
    let _ = invoke_optional(vm, recv, "onPreExecute", "()V", &[])?;
    let result = if geti(vm, recv, "rd_async_cancelled", 0) != 0 {
        Value::Null
    } else {
        vm.invoke_instance(
            recv,
            "doInBackground",
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            &[params],
        )?
    };
    put(vm, recv, "rd_async_result", result.clone())?;
    put(vm, recv, "rd_async_status", Value::Int(STATUS_FINISHED))?;
    if geti(vm, recv, "rd_async_cancelled", 0) != 0 {
        if invoke_optional(
            vm,
            recv,
            "onCancelled",
            "(Ljava/lang/Object;)V",
            std::slice::from_ref(&result),
        )?
        .is_none()
        {
            let _ = invoke_optional(vm, recv, "onCancelled", "()V", &[])?;
        }
    } else {
        let _ = invoke_optional(
            vm,
            recv,
            "onPostExecute",
            "(Ljava/lang/Object;)V",
            &[result],
        )?;
    }
    Ok(Value::Obj(recv))
}
