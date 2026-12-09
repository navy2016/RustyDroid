# Boa React Native JavaScript spike

This standalone crate records the M11 S2 option-A spike from [ADR 039](../../docs/adr/039-m11-s2-boa-spike.md). It is deliberately outside the Cargo workspace: `rd`, the VM, MCP, and the engine registry do not depend on Boa.

The checked-in APK container contains the text bundle at `assets/index.android.bundle`. Its manifest is copied from the existing synthetic WASM demo only to make a parseable APK container; this is not a React Native application. The bundle calls the fixed host function `NativeModules.RustyDroidMath.add(2, 3)`, and the test requires the result `5` with a positive Boa instruction count.

The fixture is regenerated deterministically with:

```sh
python3 tools/rn-js-spike/build_fixture.py
```

The runner has no user-supplied APK argument and accepts only the byte-identical checked-in fixture. This restriction is required because Boa's loop, stack, recursion, and instruction budgets do not impose a JavaScript heap cap or bound all native builtins. An OS-isolated worker with memory and time limits requires a separate architecture decision before evaluating arbitrary APK bundles.

The CI workflow measures the fixture bundle SHA-256, Boa instruction count, observed peak RSS, and release binary size. Those measurements are from GitHub's runner, not the Moto E5, and they do not satisfy the M11 React Native golden-flow DoD. On the first run the isolated lockfile is uploaded as an artifact and CI asks for it to be committed; subsequent runs use `--locked` throughout.
