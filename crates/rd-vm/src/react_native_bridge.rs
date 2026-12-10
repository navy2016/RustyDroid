use crate::{Engine, Value, VmExit};
use rd_engine_react_native::{read_demo_bundle, Outcome, BUNDLE_PATH, LIMITATIONS};

pub const BRIDGE_CLASS: &str = "Lio/rustydroid/reactnative/ReactNativeBridge;";
pub const EVALUATE_SIG: &str = "(Ljava/lang/String;)I";

#[derive(Default)]
pub(crate) struct BridgeState {
    pub(crate) enabled: bool,
    evaluations: u64,
    instructions: u64,
    host_calls: u64,
    last: Option<Outcome>,
}

fn exit(error: rd_apk::RdError) -> VmExit {
    VmExit::Error(crate::err::RdError {
        code: error.code,
        cause: error.cause,
        suggestion: error.suggestion,
        module_id: error.module_id,
    })
}

impl Engine {
    pub fn enable_react_native_bridge(&mut self) {
        self.react_native.enabled = true;
    }

    pub fn react_native_report(&self) -> serde_json::Value {
        serde_json::json!({
            "enabled": self.react_native.enabled,
            "engine": "boa_engine 0.22.0",
            "bridge": "io.rustydroid.reactnative.ReactNativeBridge",
            "bundle": BUNDLE_PATH,
            "evaluations": self.react_native.evaluations,
            "js_instructions_used": self.react_native.instructions,
            "host_calls": self.react_native.host_calls,
            "last": self.react_native.last,
            "isolation": "Linux timeout and shell-enforced rlimits; 512 MiB address space, 3 CPU seconds, 5 wall seconds, 8 MiB stack, 32 file descriptors, core dumps disabled; not a complete sandbox",
            "limitations": LIMITATIONS,
        })
    }
}

pub fn call_static(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class != BRIDGE_CLASS || name != "evaluate" || sig != EVALUATE_SIG {
        return Ok(None);
    }
    if !vm.react_native.enabled {
        return Err(exit(rd_engine_react_native::error(
            "NOT_IMPLEMENTED",
            "select the react-native adapter before calling its bridge",
        )));
    }
    let [Value::Obj(asset)] = args else {
        return Err(exit(rd_engine_react_native::error(
            "INVALID_ARG",
            "evaluate expects one asset String",
        )));
    };
    let asset = vm
        .heap
        .as_str(*asset)
        .map_err(|cause| exit(rd_engine_react_native::error("INVALID_ARG", cause)))?;
    if asset != "index.android.bundle" {
        return Err(exit(rd_engine_react_native::error(
            "INVALID_ARG",
            "evaluate only accepts index.android.bundle",
        )));
    }
    let bundle = read_demo_bundle(vm.resources()?).map_err(exit)?;
    let outcome = rd_engine_react_native::evaluate_demo(&bundle).map_err(exit)?;
    let value = outcome.value;
    vm.react_native.evaluations += 1;
    vm.react_native.instructions += outcome.js_instructions_used;
    vm.react_native.host_calls += outcome.host_calls;
    vm.react_native.last = Some(outcome);
    Ok(Some(Value::Int(value)))
}
