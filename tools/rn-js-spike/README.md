# Boa React Native JavaScript spike

This standalone crate records the M11 S2 option-A spike from [ADR 039](../../docs/adr/039-m11-s2-boa-spike.md). It is deliberately outside the Cargo workspace: `rd`, the VM, MCP, and the engine registry do not depend on Boa. Its committed `Cargo.lock` freezes all 144 resolved packages; `deny.toml` applies the same advisory, source, and license gates without inheriting unrelated workspace exceptions.

The checked-in APK container contains the text bundle at `assets/index.android.bundle`. Its manifest is copied from the existing synthetic WASM demo only to make a parseable APK container; this is not a React Native application. The bundle calls the fixed host function `NativeModules.RustyDroidMath.add(2, 3)`, and the test requires the result `5` with a positive Boa instruction count.

The fixture is regenerated deterministically with:

```sh
python3 tools/rn-js-spike/build_fixture.py
```

The runner has no user-supplied APK argument and accepts only the byte-identical checked-in fixture. This restriction is required because Boa's loop, stack, recursion, and instruction budgets do not impose a JavaScript heap cap or bound all native builtins. A separate RustyDroid integration uses a Linux `timeout` watchdog plus `/bin/sh` `ulimit` resource limits to execute only this exact project bundle from an ARM64-only demo APK; it does not require the optional `prlimit` executable. This enables the demo's Boa-to-DEX-to-JNI proof; it does not permit arbitrary APK bundles and is not a complete security sandbox or an implementation of the React Native reconciler, Expo, TurboModules, Fabric, or Hermes.

[GitHub Actions run 48261827691](https://github.com/navy2016/RustyDroid/actions/runs/48261827691) (commit `96a58b8`, Rust 1.100.1, Ubuntu x86_64) passed `cargo fmt`, `cargo deny`, 10 tests, Clippy, and the release build with the committed lockfile. The current workflow also checks Rust 1.97, the workspace MSRV. The fixture returned `5` after 14 Boa instructions; peak RSS was 11,608 KiB and release binary size was 15,350,456 bytes. The bundle SHA-256 is `acf3676c197190d863edcacc856afd14c0bc933bcec4b8483a9919ae6b4222e7`; the APK SHA-256 is `dc232449c4157f2972287461819f8c0f402dec5b763382c8621e41a1a5f0351d`. These measurements are from GitHub's runner, not the Moto E5, and do not satisfy the M11 React Native golden-flow DoD.
