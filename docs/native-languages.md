# Bounded native-language demos: C, C++, Rust, and source-JS

## What is implemented

The opt-in `native-engines` feature supplies executing `c-ndk`, `cpp-ndk`, and
`rust-ndk` registry adapters. They share the existing bounded Android DEX → JNI →
ELF → isolated Unicorn worker route; they are not new language interpreters.
MCP `launch.engine` explicitly prepares the VM through the same native adapter
parser. `native_state.selected_engine` identifies that selection. A filename or
ELF signature never identifies a source language or authorizes execution.

The other 25 registered adapters remain `NOT_IMPLEMENTED`. LANG features alone
still select contracts. Default advanced-components and the independent native
and JIT feature gates remain supported. Detection/listing is static and always
reports `execution_claimed=false`, even when an adapter is `AVAILABLE_BOUNDED`.
Only runtime evidence with positive machine-instruction counts claims execution.

## Source-built Android applications

`golden/native-languages/` contains three **project-owned demonstration apps**,
not third-party applications. The builder emits one APK per app containing
x86_64, arm64-v8a, and armeabi-v7a libraries, plus an ARM64-only APK variant.
Each variant has a real binary Android manifest, compiled resources, and the
same Java-to-DEX UI glue and JNI native core:

- **C:** Android NDK r27c clang, C11.
- **C++:** NDK r27c clang++, C++20 templates and `std::array` headers;
  exceptions and RTTI disabled, no dynamically linked C++ runtime.
- **Rust:** `rustc` Android targets, `no_std`, `panic=abort`, with the NDK linker;
  not an x86 Linux `.so` renamed as an Android library.

`digest(int,int)` consumes two signed integers as eight little-endian bytes,
using FNV-1a seeded by a language tag and returning the low 31 bits.
`nativeFlavor()` returns the language tag. There is **no Java implementation** of
these native methods or fallback arithmetic. The independent Python/Rust test
oracles are outside the APKs. Java provides the Android UI and component glue,
as in an ordinary JNI Android app; the native cores are the three languages
being demonstrated.

Each APK has inputs, compute/persisted result, notification, pinned shortcut,
detail activity, finish control, widget provider, accessibility service, input
method service, and notification listener. They are signed with a generated
**development-only** certificate; never use that key/password in production.

## Reproduce

Build prerequisites: Linux x86_64, JDK (`java`, `javac`, `keytool`), `aapt`,
`apksigner`, `zipalign`, `unzip`, Python 3, and Rust with these targets:

```sh
rustup target add x86_64-linux-android aarch64-linux-android armv7-linux-androideabi
python golden/native-languages/build.py --out /tmp/native-language-apks
python -m pip install unicorn==2.1.4
cargo build -p rd-cli --features native-engines
./target/debug/rd engine check rust-ndk --json
./target/debug/rd engine run rust-ndk /tmp/native-language-apks/native-rust.apk --json
```

The builder downloads SHA-256-pinned official platform 26, NDK r27c, and R8
8.5.35 inputs. It compiles with minSdk 26/targetSdk 34, verifies APK v2/v3
signatures with `apksigner`, and emits `provenance.json` containing source,
compiler, APK, library, and ELF-machine evidence. Downloads, private debug key,
classes, `.so` files, and APKs remain outside Git under cache/target/output.
The runtime's MSRV remains Rust 1.76; the builder records the actual compiler.

Run every MCP tool positively for each APK and each guest ABI:

```sh
for abi in x86_64 arm64-v8a armeabi-v7a; do
  python scripts/native-languages-mcp.py \
    --rd target/debug/rd --apks /tmp/native-language-apks \
    --out /tmp/native-language-evidence/$abi --abi $abi
done
python scripts/native-languages-mcp.py --rd target/debug/rd \
  --apks /tmp/native-language-apks \
  --out /tmp/native-language-evidence/arm64-auto --abi arm64-v8a \
  --auto-abi --smoke
```

This is a real newline-delimited JSON-RPC MCP stdio client, not direct handler
calls. It obtains the server's tool catalog, requires exactly 52 tools (the catalog of `rd mcp`, see docs/mcp-tools.md), checks
argument names/required fields, rejects unsuccessful assertions, and requires
**positive coverage of all 50 for every language/ABI**. Expected negative errors
are counted separately and cannot satisfy positive coverage. Outputs include
raw request/response JSONL, per-tool positive/negative counts, native instruction
counters/ABI, APK SHA-256, PNG screenshots, and machine-readable summaries.

The same builder emits `native-{c,cpp,rust}-arm64.apk` variants containing only
`lib/arm64-v8a/librdcalc.so`. The gate runs them with `RD_NATIVE_ABI` removed
through the registry adapter, public CLI, and a real MCP launch/compute smoke
flow. Each report must select `Arm64`, record positive native instructions, and
return the independent JNI result. Negative tests corrupt the sole ARM64 ELF and
request x86_64 for an ARM64-only APK; both must return typed errors without
success JSON or fallback output. These fixtures establish the ARM64-only path for
the documented demo subset, not general third-party APK compatibility.

The campaign independently checks signed integer extremes, input through
keyboard/IME/accessibility, actual compute callbacks and logs, screenshots,
service activation, widget bind/render/delete, notification post/click/cancel,
shortcut publication/launch, detail navigation, forced major GC while Main is
suspended, BACK restoration, another native computation after restoration,
warm launch with persisted result, finish, package clear/remove, permissions,
coverage, batching, and diagnostics. Unsupported engines, invalid arguments,
missing methods/views, and sandbox escape fail with typed errors. A failed
method lookup must not increment native instruction counts.

The public adapter parse/event/syscall contract has a separate real-APK gate:

```sh
RD_NATIVE_LANGUAGE_APKS=/tmp/native-language-apks \
  cargo test -p rd-engine-registry --features native-execution \
  --test native_execution -- --ignored --nocapture
```

Run it once per ABI using `RD_NATIVE_ABI`, or use the MCP matrix above. The
external-APK test is explicitly ignored by ordinary offline unit tests; the
availability/metadata tests and VM history/dispatch tests run without the SDK.

The gate also runs the public `engine run --json` CLI regression test for all
three languages on each ABI. It requires one clean JSON artifact on stdout,
guest output captured in `logs`, an executing native report, and the expected
UI text. Missing source APK fixtures fail the explicitly requested test rather
than silently skipping it. Ordinary unit tests independently cover invocation
validation at the unchanged 16 KiB payload and 16 signed-integer argument
boundaries, including malformed JSON, duplicate/unknown fields and overflow.

## MCP selection

After `install`, call:

```json
{"name":"launch","arguments":{"engine":"rust-ndk"}}
```

Use `c-ndk` or `cpp-ndk` for the other source-built packages. No selection means
the existing generic Android route. A warm launch preserves a selected backend
for the same running package; switching explicit backend rebuilds the process.
Unsupported adapters and builds without `native-engines` return
`NOT_IMPLEMENTED`; unknown IDs return `UNKNOWN_ENGINE`. They never fall back to
another language adapter. `native_state` is diagnostic; `invoke` performs method
calls. `runtime_health` with `gc=true` forces major collection.

## Runtime fixes supporting the proof

- D8-inherited Android method owners resolve through bounded/cycle-checked
  platform ancestors after DEX override resolution. Concrete View/TextView/
  Context handlers precede generic property storage, preserving IDs and text.
  Direct VM invocation shares that host ancestor resolver.
- Context navigation has bounded (64 suspended entries) single-task history,
  strong GC roots, lifecycle dispatch, focus/IME restoration, failed-launch
  recovery, and idempotent finish/BACK. Explicit MCP root relaunch replaces old
  history. Actual heap activity class drives MCP activity/health metadata.
- Snapshot and widget screenshots now use the VM Canvas embedded antialiased
  glyph atlas instead of checkerboard pseudo-text. They remain headless
  snapshots, not pixel-perfect Android theme rendering.
- CLI `native` forwards to the agent too. The previous missing forwarding could
  make an executing native VM appear disabled through MCP diagnostics.
- `engine run --json` captures app stdout instead of corrupting the JSON output;
  APK input is bounded to 256 MiB, including a growing-file read bound.
- Deliberately corrupted native payloads fail closed in all nine language/ABI
  combinations; a launch error cannot print success JSON or fallback output.

## Optional source-JS/ARM64 demo

The opt-in `react-native-engine` feature enables only the project-owned
source-bundle demonstration. The generated demos use `minSdkVersion 26` and
`targetSdkVersion 37`; this exercises API 37 manifest/permission gates but does
not extend the separate Android API surface inventory beyond API 36.
`golden/native-languages/build.py` emits
`react-native-arm64.apk` with `assets/index.android.bundle`, a DEX bridge class,
and a single `lib/arm64-v8a/librdcalc.so`. The JS worker runs in a separate
Linux process supervised by BusyBox-compatible `timeout` and `/bin/sh` `ulimit`
resource limits; the bridge calls Boa and
passes its return value through the DEX host method into the actual ARM64 JNI
library, then the Android model exposes the result in UI. This is not the React
Native reconciler/framework, Expo, Hermes, or support for arbitrary APKs or
bundles. `RLIMIT_AS` limits virtual address space, not resident memory; Linux
rlimits are not a complete sandbox.

Build and run its end-to-end gate together with the other demonstration APKs:

```sh
cargo build -p rd-cli --features native-engines,react-native-engine
bash golden/native-languages/gate.sh
```

The dedicated checks assert that Boa source-bundle evaluation and JNI execution
both report positive instruction counts, the expected text appears in UI, the
MCP `native_state` includes JS/host-call metrics, and modified bundles or a
forced non-ARM64 ABI fail closed. Evidence is written under
`target/native-languages/evidence/react-native/`.

## Source-built network APK gate

The same pinned Android build emits `network-open.apk`, `network-no-internet.apk`,
`network-strict.apk` and `network-configured.apk` from [the network probe source](../golden/network/java/MainActivity.java).
They share compiled Java/D8 bytecode but differ in manifest network permissions
and cleartext policy. The configured variant adds the APK's binary XML policy and
public localhost test CA. They are signed project-owned APKs, not third-party apps.

```sh
python3 scripts/http-mcp-smoke.py --rd target/debug/rd \
  --apks target/native-languages/apks --out target/network-evidence
```

The MCP stdio client installs and launches the app, edits its URL/payload fields,
taps its buttons, waits for the guest Thread/Handler result and checks the visible
text and PNG. A loopback server supplies a fresh random response and records
actual GET/POST bytes. The test includes chunked responses, same-origin redirects,
404 error bodies, missing `INTERNET`, manifest cleartext denial, and API 37 local
permission grant/revoke against a server on the host's private interface. The
`network-configured.apk` variant carries `networkSecurityConfig`, a public test CA
in `res/raw` and explicit localhost/IP domain rules. Its `res/xml-v31` policy
denies localhost cleartext where the default `res/xml` policy permits it; the
MCP matrix asserts that boundary at runtime SDK 30/31. It must also complete
trusted TLS GET/POST, reject the CA under an unconfigured APK, and reject a
hostname mismatch without sending HTTP. `networkPolicy()` checks global and per-host
cleartext decisions through DEX. The signing seed is intentionally public fixture
data; generated private keys stay in temporary directories and are never uploaded.
The public test CA is valid for three days, so a fresh artifact must be generated
for certificate validation rather than replaying it after expiry. These
certificates are isolated test fixtures, never system roots or production
credentials. The gate does not claim trusted HTTPS to arbitrary production hosts
or complete Android certificate-policy support; user roots, pinning, debug
overrides and certificate transparency remain unsupported.

Each runtime SDK 26–37 is queried from the app's DEX and exercised with targetSdk
37. This is a transport/permission matrix, not complete Android API coverage.
The CI repeats the signed APKs on native Alpine musl ARM64; only Python/OpenSSL
test-server tools are added inside that ephemeral CI container. Transcript,
request records, APK hashes and screenshots accompany the gate result.

## Explicit limits

This demonstrates **bounded real execution**, not universal C/C++/Rust Android
compatibility. It is not a complete Android OS, NDK/libc/JNI implementation,
complete STL/C++ exception runtime, Rust `std`/async runtime, arbitrary host
syscall bridge, or graphical GPU implementation. The Java UI/components run in
the project's headless Android model. Guest machine code runs in Unicorn on
this host, not on a physical Android phone. Task history is single-task and does
not implement all Android launch modes, tasks, process restoration, or services.
Actual hardware installation and device testing are separate from this gate.
The explicit native adapter launcher currently rejects activity aliases; use the
generic MCP route for those APKs. The M11 source-JS/ARM64 gate passed in GitHub
Actions run `48599901214` (commit `87cd3aa`, 2026-12-10), including the RN
APK/JNI/MCP positive path and fail-closed bundle/ABI negatives.

Source attribution comes from the committed source/build provenance, **not**
from guessing a language from ELF. A successful demonstration APK does not
establish compatibility with every third-party APK written in that language.
