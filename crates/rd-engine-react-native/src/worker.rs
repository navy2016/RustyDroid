use super::{error, validate_demo_bundle, Outcome, MAX_BUNDLE_BYTES, MAX_INSTRUCTIONS};
use boa_engine::{
    js_string, object::ObjectInitializer, property::Attribute, Context, JsNativeError, JsResult,
    JsValue, NativeFunction, Source,
};
use rd_apk::RdResult;
use std::cell::Cell;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

thread_local! {
    static HOST_CALLS: Cell<u64> = const { Cell::new(0) };
}
static WORKER_CALLS: AtomicU64 = AtomicU64::new(0);

fn native_add(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let [left, right] = args else {
        return Err(JsNativeError::typ()
            .with_message("add expects two numbers")
            .into());
    };
    let (Some(left), Some(right)) = (left.as_number(), right.as_number()) else {
        return Err(JsNativeError::typ()
            .with_message("add expects two numbers")
            .into());
    };
    HOST_CALLS.with(|calls| calls.set(calls.get() + 1));
    Ok(JsValue::new(left + right))
}

fn evaluate(bundle: &[u8]) -> RdResult<Outcome> {
    HOST_CALLS.with(|calls| calls.set(0));
    let mut context = Context::builder()
        .instructions_remaining(MAX_INSTRUCTIONS)
        .build()
        .map_err(|e| error("JS_EVALUATION_FAILED", e.to_string()))?;
    context
        .runtime_limits_mut()
        .set_loop_iteration_limit(10_000);
    context.runtime_limits_mut().set_stack_size_limit(1024);
    context.runtime_limits_mut().set_recursion_limit(64);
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
        .map_err(|e| error("JS_EVALUATION_FAILED", e.to_string()))?;
    let before = context.instructions_remaining();
    let result = context.eval(Source::from_bytes(bundle)).map_err(|e| {
        error(
            "JS_EVALUATION_FAILED",
            e.to_string().chars().take(512).collect::<String>(),
        )
    })?;
    let remaining = context.instructions_remaining();
    let js_instructions_used = before.saturating_sub(remaining) as u64;
    let result = result
        .as_number()
        .filter(|number| {
            number.is_finite()
                && number.fract() == 0.0
                && *number >= i32::MIN as f64
                && *number <= i32::MAX as f64
        })
        .ok_or_else(|| {
            error(
                "JS_INVALID_RETURN",
                "bundle must return a finite signed 32-bit integer",
            )
        })?;
    Ok(Outcome {
        value: result as i32,
        js_instructions_used,
        host_calls: HOST_CALLS.with(Cell::get),
    })
}

fn verify_limits() -> RdResult<()> {
    let limits = std::fs::read_to_string("/proc/self/limits")
        .map_err(|e| error("JS_WORKER_UNAVAILABLE", e.to_string()))?;
    for (name, maximum) in [
        ("Max address space", 536_870_912u64),
        ("Max cpu time", 3),
        ("Max stack size", 8_388_608),
        ("Max open files", 32),
        ("Max core file size", 0),
    ] {
        let values = limits
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or_else(|| error("JS_WORKER_UNAVAILABLE", "required process limit is missing"))?;
        let mut values = values.split_whitespace();
        for _ in 0..2 {
            let limit = values.next().and_then(|s| s.parse::<u64>().ok());
            if limit.is_none_or(|n| n > maximum) {
                return Err(error(
                    "JS_WORKER_UNAVAILABLE",
                    format!("{name} must be bounded before Boa starts"),
                ));
            }
        }
    }
    Ok(())
}

pub fn worker_main() -> RdResult<()> {
    let outcome = (|| {
        verify_limits()?;
        let mut bundle = Vec::new();
        std::io::stdin()
            .take((MAX_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bundle)
            .map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string()))?;
        validate_demo_bundle(&bundle)?;
        if WORKER_CALLS.fetch_add(1, Ordering::Relaxed) != 0 {
            return Err(error(
                "JS_WORKER_PROTOCOL",
                "worker accepts exactly one request per process",
            ));
        }
        evaluate(&bundle)
    })();
    let bytes =
        serde_json::to_vec(&outcome).map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string()))?;
    std::io::stdout()
        .write_all(&bytes)
        .map_err(|e| error("JS_WORKER_PROTOCOL", e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boa_executes_and_counts_host_calls_per_evaluation() {
        let first = evaluate(super::super::DEMO_BUNDLE).unwrap();
        assert_eq!(first.value, 5);
        assert_eq!(first.host_calls, 1);
        assert!(first.js_instructions_used > 0);
        assert_eq!(first, evaluate(super::super::DEMO_BUNDLE).unwrap());
        assert_eq!(evaluate(b"42").unwrap().host_calls, 0);
    }

    #[test]
    fn boa_rejects_nontermination_recursion_and_invalid_results() {
        for source in [
            b"while(true){}".as_slice(),
            b"function f(){return f()} f();",
            b"NaN",
            b"2147483648",
            b"'text'",
            b"1.5",
            b"NativeModules.RustyDroidMath.add('2', 3)",
        ] {
            assert!(evaluate(source).is_err());
        }
    }
}
