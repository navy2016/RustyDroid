#!/usr/bin/env bash
# Rebuild genuine Android APKs, then prove the 3-ABI MCP matrix plus ARM64-only auto-selection.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
OUT="${RD_NATIVE_LANGUAGE_OUT:-$ROOT/target/native-languages/apks}"
EVIDENCE="${RD_NATIVE_LANGUAGE_EVIDENCE:-$ROOT/target/native-languages/evidence}"
python golden/native-languages/build.py --out "$OUT"
cargo build -p rd-cli --features native-engines,jit --locked
RD_NETWORK_SECURITY_APK="$OUT/network-configured.apk" \
  cargo test -p rd-vm --lib jnet::security::tests --locked -- --nocapture
python scripts/http-mcp-smoke.py --rd "$ROOT/target/debug/rd" \
  --apks "$OUT" --out "$EVIDENCE/network"
for abi in x86_64 arm64-v8a armeabi-v7a; do
  RD_NATIVE_ABI="$abi" RD_NATIVE_LANGUAGE_APKS="$OUT" \
    cargo test -p rd-engine-registry --features native-execution --locked \
    --test native_execution real_source_apks_parse_launch_invoke_syscall_and_fail_closed \
    -- --ignored --exact --nocapture
  # The public CLI must emit one JSON artifact with guest stdout captured inside it.
  RD_NATIVE_ABI="$abi" RD_NATIVE_LANGUAGE_APKS="$OUT" \
    cargo test -p rd-cli --features native-engines,jit --locked \
    --test engine_cli source_native_cli_run_keeps_stdout_json_and_captures_guest_logs \
    -- --ignored --exact --nocapture
  for jit in off on; do
    python scripts/native-languages-mcp.py --rd "$ROOT/target/debug/rd" \
      --apks "$OUT" --out "$EVIDENCE/$jit/$abi" --abi "$abi" --jit "$jit"
  done
done
python scripts/native-languages-mcp.py --rd "$ROOT/target/debug/rd" \
  --apks "$OUT" --out "$EVIDENCE/arm64-auto" --abi arm64-v8a \
  --auto-abi --smoke --jit off

env -u RD_NATIVE_ABI RD_NATIVE_LANGUAGE_APKS="$OUT" \
  cargo test -p rd-engine-registry --features native-execution --locked \
  --test native_execution arm64_only_apks_auto_select_arm64_and_execute_real_jni_calls \
  -- --ignored --nocapture
env -u RD_NATIVE_ABI RD_NATIVE_LANGUAGE_APKS="$OUT" \
  cargo test -p rd-cli --features native-engines,jit --locked \
  --test engine_cli arm64_only_cli_runs_without_forced_guest_abi \
  -- --ignored --nocapture

python scripts/native-languages-negative.py --rd "$ROOT/target/debug/rd" \
  --apks "$OUT" --out "$EVIDENCE/negative"
cargo build -p rd-cli --features native-engines,react-native-engine,jit --locked
env -u RD_NATIVE_ABI RD_NATIVE_LANGUAGE_APKS="$OUT" RD_JS_WORKER="$ROOT/target/debug/rd" \
  cargo test -p rd-engine-registry --features react-native-execution --locked \
  --test react_native_execution react_native_demo_executes_boa_then_aarch64_jni_and_reports_the_ui_result \
  -- --ignored --exact --nocapture
RD_NATIVE_LANGUAGE_APKS="$OUT" env -u RD_NATIVE_ABI \
  cargo test -p rd-cli --features native-engines,react-native-engine,jit --locked \
  --test react_native_cli react_native_arm64_cli_runs_without_forcing_the_guest_abi \
  -- --ignored --exact --nocapture
RD_NATIVE_LANGUAGE_APKS="$OUT" RD_NATIVE_ABI=x86_64 \
  cargo test -p rd-cli --features native-engines,react-native-engine,jit --locked \
  --test react_native_cli react_native_rejects_forced_non_arm64_abi -- --ignored --exact --nocapture
python scripts/native-languages-mcp.py --rd "$ROOT/target/debug/rd" \
  --apks "$OUT" --out "$EVIDENCE/react-native/mcp" \
  --abi arm64-v8a --auto-abi --smoke --react-native-demo --jit off
python scripts/react-native-negative.py --rd "$ROOT/target/debug/rd" \
  --apk "$OUT/react-native-arm64.apk" --out "$EVIDENCE/react-native/negative"
python scripts/react-native-negative.py --rd "$ROOT/target/debug/rd" \
  --apk "$OUT/react-native-arm64.apk" --forced-abi armeabi-v7a \
  --out "$EVIDENCE/react-native/negative-armv7a"
python scripts/react-native-mcp-smoke.py --rd "$ROOT/target/debug/rd" \
  --apk "$OUT/react-native-arm64.apk" --out "$EVIDENCE/react-native/mcp-tools"
