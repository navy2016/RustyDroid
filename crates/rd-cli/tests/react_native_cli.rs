#![cfg(feature = "react-native-engine")]

use std::path::PathBuf;
use std::process::Command;

fn digest(tag: u32, left: i32, right: i32) -> i32 {
    let mut hash = 2166136261u32 ^ tag;
    for byte in left.to_le_bytes().into_iter().chain(right.to_le_bytes()) {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16777619);
    }
    (hash & 0x7fff_ffff) as i32
}

#[test]
#[ignore = "requires target/debug/rd, the source-built ARM64 demo APK and Unicorn"]
fn react_native_arm64_cli_runs_without_forcing_the_guest_abi() {
    assert!(std::env::var_os("RD_NATIVE_ABI").is_none());
    let root = PathBuf::from(
        std::env::var_os("RD_NATIVE_LANGUAGE_APKS")
            .expect("set RD_NATIVE_LANGUAGE_APKS to source-built APK directory"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rd"))
        .env_remove("RD_NATIVE_ABI")
        .env_remove("RD_JS_WORKER")
        .args(["engine", "run", "react-native"])
        .arg(root.join("react-native-arm64.apk"))
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["execution_claimed"], true);
    assert_eq!(report["native"]["abi"], "Arm64");
    assert!(report["native"]["instructions"].as_u64().unwrap() > 0);
    assert_eq!(report["react_native"]["evaluations"], 1);
    assert!(
        report["react_native"]["js_instructions_used"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(report["react_native"]["host_calls"], 1);
    assert!(report["ui"]
        .as_str()
        .unwrap()
        .contains(&format!("Result: {}", digest(1, 5, 0))));
    assert!(report["logs"].as_str().unwrap().contains("Native result="));
}

#[test]
#[ignore = "requires target/debug/rd, the source-built ARM64 demo APK and Unicorn"]
fn react_native_rejects_forced_non_arm64_abi() {
    let root = PathBuf::from(
        std::env::var_os("RD_NATIVE_LANGUAGE_APKS")
            .expect("set RD_NATIVE_LANGUAGE_APKS to source-built APK directory"),
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rd"))
        .env("RD_NATIVE_ABI", "x86_64")
        .env_remove("RD_JS_WORKER")
        .args(["engine", "run", "react-native"])
        .arg(root.join("react-native-arm64.apk"))
        .arg("--json")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "JAVA_EXCEPTION");
    assert!(error["cause"]
        .as_str()
        .unwrap()
        .contains("ARM64-only React Native demo"));
}
