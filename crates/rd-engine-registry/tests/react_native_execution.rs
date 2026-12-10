#![cfg(feature = "react-native-execution")]
//! End-to-end M11 source-JS bridge plus the project's real AArch64 JNI APK.
use rd_engine_registry::{Artifact, EngineAdapter, EngineEvent, Registry, RuntimeStatus};
use std::path::PathBuf;

fn digest(tag: u32, left: i32, right: i32) -> i32 {
    let mut hash = 2166136261u32 ^ tag;
    for byte in left.to_le_bytes().into_iter().chain(right.to_le_bytes()) {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
    }
    (hash & 0x7fff_ffff) as i32
}

#[test]
#[ignore = "requires target/debug/rd, the source-built ARM64 demo APK and Unicorn"]
fn react_native_demo_executes_boa_then_aarch64_jni_and_reports_the_ui_result() {
    assert!(std::env::var_os("RD_NATIVE_ABI").is_none());
    let root = PathBuf::from(
        std::env::var_os("RD_NATIVE_LANGUAGE_APKS")
            .expect("set RD_NATIVE_LANGUAGE_APKS to the source-built APK directory"),
    );
    let bytes = std::fs::read(root.join("react-native-arm64.apk")).unwrap();
    let apk = rd_apk::Apk::from_bytes(bytes.clone()).unwrap();
    assert_eq!(apk.abis, vec!["arm64-v8a".to_string()]);
    assert_eq!(apk.manifest.min_sdk, 26);
    assert_eq!(apk.manifest.target_sdk, 37);
    assert_eq!(apk.assets, vec!["assets/index.android.bundle"]);

    let registry = Registry::embedded().unwrap();
    let descriptor = registry.get("react-native").unwrap();
    assert_eq!(descriptor.runtime_status, RuntimeStatus::PartialReactNative);
    assert!(rd_engine_registry::react_native_execution_available(
        "react-native"
    ));
    assert_eq!(
        registry.info(descriptor).unwrap().registry_adapter_status,
        "AVAILABLE_BOUNDED"
    );
    let adapter = registry.adapter("react-native").unwrap();
    let mut process = adapter
        .parse(Artifact {
            name: "react-native-arm64.apk",
            bytes: &bytes,
        })
        .unwrap();
    adapter
        .event(
            &mut process,
            EngineEvent {
                name: "launch",
                payload: &[],
            },
        )
        .unwrap();

    let report = process.report().unwrap();
    assert_eq!(report["engine"], "react-native");
    assert_eq!(report["execution_claimed"], true);
    assert_eq!(report["native"]["abi"], "Arm64");
    assert!(report["native"]["instructions"].as_u64().unwrap() > 0);
    assert!(report["native"]["missing_imports"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(report["react_native"]["enabled"], true);
    assert_eq!(report["react_native"]["evaluations"], 1);
    assert!(
        report["react_native"]["js_instructions_used"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(report["react_native"]["host_calls"], 1);
    assert_eq!(report["react_native"]["last"]["value"], 5);
    let expected = format!("Result: {}", digest(1, 5, 0));
    assert!(report["ui"]
        .as_str()
        .unwrap()
        .contains("React Native native workbench"));
    assert!(report["ui"].as_str().unwrap().contains(&expected));
}
