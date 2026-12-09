use std::io::Read;

use boa_engine::{
    Context, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string,
    object::ObjectInitializer, property::Attribute,
};
use rd_apk::Apk;

const APK_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../golden/engines/react-native/js-spike.apk"
);
const GOLDEN_APK: &[u8] = include_bytes!("../../../golden/engines/react-native/js-spike.apk");
const GOLDEN_BUNDLE: &[u8] = include_bytes!("../fixtures/index.android.bundle");
const BUNDLE_PATH: &str = "assets/index.android.bundle";
const MAX_APK_BYTES: usize = 16 * 1024 * 1024;
const MAX_BUNDLE_BYTES: usize = 128 * 1024;
const MAX_INSTRUCTIONS: usize = 100_000;
const MAX_LOOP_ITERATIONS: u64 = 10_000;
const MAX_STACK_SIZE: usize = 1024;
const MAX_RECURSION: usize = 64;
const ENGINE_NAME: &str = "boa_engine 0.22.0";
const LIMITATIONS: &str = "synthetic text-bundle spike only; no React Native framework, Hermes bytecode, arbitrary APK bundles, or heap cap";

fn native_add(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let [left, right] = args else {
        return Err(JsNativeError::typ()
            .with_message("RustyDroidMath.add expects two numeric arguments")
            .into());
    };
    let (Some(left), Some(right)) = (left.as_number(), right.as_number()) else {
        return Err(JsNativeError::typ()
            .with_message("RustyDroidMath.add expects two numeric arguments")
            .into());
    };
    Ok(JsValue::new(left + right))
}

fn evaluate_bundle(bundle: &[u8]) -> Result<(f64, usize), String> {
    if bundle.len() > MAX_BUNDLE_BYTES {
        return Err(format!("bundle exceeds {MAX_BUNDLE_BYTES} bytes"));
    }
    std::str::from_utf8(bundle).map_err(|error| error.to_string())?;

    let mut context = Context::builder()
        .instructions_remaining(MAX_INSTRUCTIONS)
        .build()
        .map_err(|error| error.to_string())?;
    context
        .runtime_limits_mut()
        .set_loop_iteration_limit(MAX_LOOP_ITERATIONS);
    context
        .runtime_limits_mut()
        .set_stack_size_limit(MAX_STACK_SIZE);
    context
        .runtime_limits_mut()
        .set_recursion_limit(MAX_RECURSION);

    let math = ObjectInitializer::new(&mut context)
        .function(
            NativeFunction::from_fn_ptr(native_add),
            js_string!("add"),
            2,
        )
        .build();
    let modules = ObjectInitializer::new(&mut context)
        .property(js_string!("RustyDroidMath"), math, Attribute::all())
        .build();
    context
        .register_global_property(js_string!("NativeModules"), modules, Attribute::all())
        .map_err(|error| error.to_string())?;

    let instructions_before = context.instructions_remaining();
    let result = context
        .eval(Source::from_bytes(bundle))
        .map_err(|error| error.to_string())?;
    let result = result
        .as_number()
        .ok_or_else(|| "bundle result is not a number".to_string())?;
    let instructions_used = instructions_before - context.instructions_remaining();
    Ok((result, instructions_used))
}

fn evaluate_apk(bytes: &[u8]) -> Result<serde_json::Value, String> {
    if bytes.len() > MAX_APK_BYTES {
        return Err(format!("APK exceeds {MAX_APK_BYTES} bytes"));
    }
    // Boa's VM fuel does not bound native builtins or heap allocation.
    if bytes != GOLDEN_APK {
        return Err("only the checked-in synthetic APK fixture may be evaluated".to_string());
    }
    let apk = Apk::from_bytes(bytes.to_vec()).map_err(|error| error.to_string())?;
    let bundle = apk
        .zip
        .read(BUNDLE_PATH)
        .map_err(|error| error.to_string())?;
    if bundle != GOLDEN_BUNDLE {
        return Err("APK bundle does not match the checked-in text fixture".to_string());
    }
    let (result, instructions_used) = evaluate_bundle(&bundle)?;
    Ok(serde_json::json!({
        "engine": ENGINE_NAME,
        "bundle": BUNDLE_PATH,
        "bundle_bytes": bundle.len(),
        "js_instructions_used": instructions_used,
        "js_instruction_budget": MAX_INSTRUCTIONS,
        "result": result,
        "limitations": LIMITATIONS
    }))
}

fn main() {
    if let Err(error) = run() {
        eprintln!("rn-js-spike: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let path = APK_PATH;
    let file = std::fs::File::open(path).map_err(|error| format!("{path}: {error}"))?;
    let mut bytes = Vec::new();
    file.take((MAX_APK_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > MAX_APK_BYTES {
        return Err(format!("APK exceeds {MAX_APK_BYTES} bytes"));
    }
    let report = evaluate_apk(&bytes)?;
    println!(
        "{}",
        serde_json::to_string(&report).map_err(|error| error.to_string())?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apk_bundle_calls_a_host_module_and_returns_five() {
        let report = evaluate_apk(GOLDEN_APK).expect("text bundle executes");
        assert_eq!(report["result"], 5.0);
        assert_eq!(report["bundle"], BUNDLE_PATH);
        assert!(report["js_instructions_used"].as_u64().unwrap() > 0);
        assert!(report["bundle_bytes"].as_u64().unwrap() > 0);
    }

    #[test]
    fn js_execution_reports_positive_instruction_count() {
        let (result, instructions) = evaluate_bundle(GOLDEN_BUNDLE).unwrap();
        assert_eq!(result, 5.0);
        assert!(instructions > 0);
    }

    #[test]
    fn nonterminating_script_is_interrupted() {
        let error = evaluate_bundle(b"while (true) {} ").unwrap_err();
        assert!(!error.is_empty());
    }

    #[test]
    fn external_apk_is_rejected_before_parsing_or_evaluation() {
        let error = evaluate_apk(b"external APK").unwrap_err();
        assert!(error.contains("only the checked-in synthetic APK fixture"));

        let oversized = vec![0; MAX_APK_BYTES + 1];
        assert!(evaluate_apk(&oversized).unwrap_err().contains("exceeds"));
    }

    #[test]
    fn modified_fixture_is_rejected_before_evaluation() {
        let mut bytes = GOLDEN_APK.to_vec();
        let marker = b"index.android.bundle";
        let offset = bytes
            .windows(marker.len())
            .position(|bytes| bytes == marker)
            .unwrap();
        bytes[offset] ^= 1;
        let error = evaluate_apk(&bytes).unwrap_err();
        assert!(error.contains("only the checked-in synthetic APK fixture"));
    }

    #[test]
    fn native_bridge_computes_different_inputs() {
        let mut context = Context::default();
        let result = native_add(
            &JsValue::undefined(),
            &[JsValue::new(-17), JsValue::new(3)],
            &mut context,
        )
        .unwrap();
        assert_eq!(result.as_number(), Some(-14.0));
    }

    #[test]
    fn native_bridge_rejects_wrong_arity_and_non_numeric_arguments() {
        let mut context = Context::default();
        for args in [
            vec![JsValue::new(1)],
            vec![JsValue::from(js_string!("2")), JsValue::new(3)],
        ] {
            let error = native_add(&JsValue::undefined(), &args, &mut context).unwrap_err();
            assert!(error.to_string().contains("expects two numeric arguments"));
        }
    }

    #[test]
    fn recursive_script_is_interrupted() {
        assert!(evaluate_bundle(b"function f() { return f(); } f();").is_err());
    }

    #[test]
    fn execution_is_deterministic() {
        let first = evaluate_bundle(GOLDEN_BUNDLE).unwrap();
        let second = evaluate_bundle(GOLDEN_BUNDLE).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn oversized_bundle_is_rejected_before_evaluation() {
        let bundle = vec![b' '; MAX_BUNDLE_BYTES + 1];
        assert!(evaluate_bundle(&bundle).unwrap_err().contains("exceeds"));
    }
}
