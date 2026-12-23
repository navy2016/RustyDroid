<p align="center">
  <img src="logo.png" alt="RustyDroid" width="180" />
</p>

<h1 align="center">🦀 RustyDroid (English Guide)</h1>

<p align="center">
  <strong>Rust 原生 Android 运行时：在 Linux 上以普通用户身份检查和运行受支持的 APK。</strong><br/>
  无需宿主 root、整机虚拟机、KVM 或客户机内核。默认无界面，为 AI Agent 提供专用 MCP 模式。<br/><br/>
  <strong>Rust-native Android runtime for Linux · Rootless-first · Headless-first · MCP</strong><br/>
  Inspect and run supported APKs without host root, a system VM, KVM or a guest kernel. Use the dedicated MCP mode for AI agents.<br/><br/>
  <em>🇧🇷 Bilingual main README: <a href="./README.md">README.md</a> · Master specification: <a href="./RustyDroid.md">RustyDroid.md</a></em>
</p>

<p align="center">
  <a href="https://github.com/navy2016/RustyDroid/actions/workflows/ci.yml"><img src="https://github.com/navy2016/RustyDroid/actions/workflows/ci.yml/badge.svg" alt="CI"/></a>
  <img src="https://img.shields.io/badge/MSRV-1.97.0-orange" alt="MSRV 1.97.0"/>
  <img src="https://img.shields.io/badge/floor-Motorola%20Moto%20E5-informational" alt="Floor: Motorola Moto E5"/>
</p>

---

## 产品目标与验证进度 / Product goal and validation status

RustyDroid 面向 Linux x86_64 和 Alpine Linux musl ARM64，目标是让开发者和 AI Agent 能重复执行 Android 测试、断言结果并诊断失败。Binary Eye 编码、NewPipe 确认弹窗与 NetGuard 首次协议弹窗分别在一次冷启动和同一 MCP 进程、会话中验证了界面交互、原生执行和结果帧。详见[场景记录](./docs/m9.md)和[路线图](./docs/ROADMAP.md)。

RustyDroid targets Linux x86_64 and Alpine Linux musl ARM64 so developers and AI agents can reproduce Android tests, assert outcomes and diagnose failures. Binary Eye encoding, the NewPipe confirmation dialog and the NetGuard initial EULA dialog each demonstrated UI interaction, native execution and result frames in a single cold launch, MCP process and session. See the [scenario results](./docs/m9.md) and [roadmap](./docs/ROADMAP.md).

## 1. Overview

**RustyDroid** is a clean-room, Rust-native Android application runtime ("Wine
for Android") built from day one for headless automation and AI agents:

- **Direct APK & DEX parsing (`rd-apk`, `rd-dex`):** Bounds-checked parsers for
  ZIP/ZIP64, binary `AndroidManifest.xml` (AXML), `resources.arsc` (ARSC),
  v1/v2/v3 APK signatures, and Dalvik `classes*.dex` (validated against
  `baksmali 2.5.2`).
- **Deterministic Dalvik VM & Android Framework (`rd-vm`, `rd-framework`):**
  Pure-Rust bytecode execution with generational mark/sweep GC
  ([`docs/gc.md`](./docs/gc.md)), optional Cranelift integer JIT
  ([ADR 007](./docs/adr/007-cranelift-leaf-jit.md)), `Activity`/`Fragment`
  lifecycles, `LayoutInflater`, `RecyclerView`, `SharedPreferences`, offline
  `OkHttp`, `SQLite`/`Room`, notifications, IME, widgets, accessibility, and
  programmable virtual devices ([`docs/m10.md`](./docs/m10.md)).
- **Isolated Native `.so` Execution (`rd-ndk`):** Opt-in `--features native`
  loads `x86_64`, `arm64-v8a`, and `armeabi-v7a` ELF shared libraries inside an
  isolated Unicorn subprocess worker ([`docs/m9.md`](./docs/m9.md),
  [`docs/native-languages.md`](./docs/native-languages.md)) — guest native code
  never runs directly on the host CPU.
- **软件渲染（`rd-render`）**：使用 `tiny-skia` 和 `rustybuzz` 无界面渲染并导出可复现的 PNG 和结构化 UI 树（[ADR 019](docs/adr/019-renderer-tiny-skia-pendente.md)）。<br>**Software rendering (`rd-render`):** Headless rendering with `tiny-skia` and `rustybuzz`, reproducible PNG output and structured UI trees ([ADR 019](docs/adr/019-renderer-tiny-skia-pendente.md)).
- **AI-Agent Control Plane (`rd-agent`):** Zero-dependency JSON-RPC 2.0 MCP
  server (`rd mcp`) exposing **52 structured tools**, subscribable
  `rustydroid://screen` resources, semantic screen observation without
  screenshots ([`docs/mcp-observe.md`](./docs/mcp-observe.md)), and a `--live`
  browser inspector.

## 2. Core Contracts

| Contract | Value / Rule |
|---|---|
| **Rootless-first** | 普通用户可运行 `rd mcp` 和可选的 JNI worker，无需 `sudo` 或特权容器；Linux x86_64 与 Alpine musl ARM64 双架构已在 CI 中通过双进程 UID/`CapEff` 与不可写目录反例验收（构建权限另计）。<br>Ordinary users can run `rd mcp` and the optional JNI worker without `sudo` or a privileged container; both Linux x86_64 and Alpine musl ARM64 pass dual-process UID/`CapEff` and unwritable-output checks in CI (build privileges are separate). [CI 验证 / CI validation](./docs/m9.md) |
| **执行门槛 / Execution floor** | 通用 APK 执行要求 `minSdkVersion 9`，9–25 为尽力支持。`rd-engine-registry` 的原生适配器另要求 `minSdkVersion ≥ 26`。<br>General APK execution requires `minSdkVersion 9`, with best-effort support for 9–25. Native adapters in `rd-engine-registry` separately require `minSdkVersion ≥ 26`. [ADR 016](./docs/adr/016-api-floor-9.md) |
| **验证范围 / Validation scope** | Moto E5 出厂系统为 API 26。公开 API 目录覆盖 26–36，`targetSdk` 行为开关和重点运行测试覆盖 26–37。API 37 仅部分实现。<br>The Moto E5 shipped with API 26. The public API inventory spans 26–36. `targetSdk` behavior switches and selected runtime tests span 26–37. API 37 support is partial. |
| **Hardware floor** | **Motorola Moto E5** (`data/devices.toml`: 1024 MB RSS cap (ADR 015), 256 MB app heap cap, 0.25× CPU factor, 720×1440 @ 280 dpi) |
| **Error discipline (Law 1)** | Structured `RdError { code, cause, suggestion, module_id }` everywhere; unmodeled surfaces return `NOT_IMPLEMENTED` |
| **Determinism (Law 4)** | Fuel budgets, virtual clock, deterministic GC, reproducible PNG frames |
| **Memory safety** | `unsafe_code = "forbid"` across the workspace except audited boundaries in `rd-ndk` and `rd-jni` |
| **Rust MSRV** | **1.97.0** (`cargo check --workspace --all-features --locked`) |

## 3. Quickstart

```console
# Build the CLI (default features include M9/M10 components)
cargo build --release -p rd-cli

# Inspect an APK's manifest, permissions, signing, and engine signatures
./target/release/rd inspect path/to/app.apk

# Run an APK headlessly and dump UI state
./target/release/rd app run path/to/app.apk

# Execute a JSON scenario test suite and emit JUnit XML
./target/release/rd test tests/suites/contract-no-app.json --junit report.xml

# Benchmark startup & memory against the Moto E5 floor
./target/release/rd perf path/to/app.apk --json

# Launch the MCP server (with optional live browser viewer)
./target/release/rd mcp --live 127.0.0.1:7878
```

### Optional Cargo Features on `rd-cli`

- `--features jit` — Enables the Cranelift integer JIT backend (activate at
  runtime with `RD_JIT=on`; see [ADR 007](./docs/adr/007-cranelift-leaf-jit.md)).
- `--features native` — Enables isolated Unicorn execution for guest JNI `.so`
  libraries ([`docs/m9.md`](./docs/m9.md)).
- `--features native-engines` — Enables bounded C/C++/Rust demonstration engine
  adapters ([`docs/native-languages.md`](./docs/native-languages.md)).
- `--features wasm-engine` — Enables the pure-Rust WebAssembly MVP bridge
  ([`docs/m11-wasm.md`](./docs/m11-wasm.md)).

## 4. Workspace Architecture

| Crate / Tool | Responsibility |
|---|---|
| `crates/rd-apk` | ZIP/ZIP64, `PagedZip`, binary AXML, ARSC, v1/v2/v3 signing, manifest & permissions |
| `crates/rd-dex` | Complete DEX 035–041 parser + `baksmali`-faithful `smali` disassembler |
| `crates/rd-framework` | Versioned Android tables: permissions, devices (`moto-e5`), behavior switches, API/Jetpack/GMS catalogs |
| `crates/rd-stub-tables` | Relocation-free static Android stub descriptor tables extracted from `rd-vm` for faster incremental builds |
| `crates/rd-vm` | Dalvik VM, generational GC, Android/`androidx`/M8/M9/M10 host surfaces |
| `crates/rd-jni` | Narrow JNI descriptors and optional Cranelift JIT compilation (`jit` feature) |
| `crates/rd-ndk` | ELF32/64 loader + isolated Unicorn subprocess bridge (`native` feature) |
| `crates/rd-render` | Headless software renderer (`tiny-skia` + `rustybuzz` shaping) & deterministic PNG encoder |
| `crates/rd-engine-registry` | Appendix G 28-engine catalog, signature detector, and feature-gated contracts |
| `crates/rd-engine-wasm` | Pure-Rust WebAssembly MVP decoder & sandboxed executor (`wasm-engine` feature) |
| `crates/rd-agent` | 52-tool JSON-RPC 2.0 MCP server (with ADR 023 multi-session support), `observe`, screen resources, `--live` viewer |
| `crates/rd-cli` | `rd` command-line binary (`inspect`, `dex`, `vm`, `app`, `mcp`, `test`, `perf`, `device`, `engine`, `jetpack`, `gms`) |
| `crates/rd-testsupport` | Deterministic synthetic APK, DEX, AXML, ARSC, and ELF builders for tests |
| `xtask` | Scoreboard & spec generator (`cargo xtask sync-docs`) and local CI runner (`cargo xtask check`) |

## 5. Generated Scoreboards & Documentation

生成矩阵汇总里程碑、测试套件和版本化目录。它不能代替原包的执行记录。

The generated matrix summarizes milestones, test suites and versioned catalogs. It does not replace execution records from original APKs.

- **Official Compatibility Matrix:** [`docs/compat-matrix.md`](./docs/compat-matrix.md)
- **Milestone Roadmap (M0–M12):** [`docs/ROADMAP.md`](./docs/ROADMAP.md)
- **Android `android.*` Surface (Appendix C):** [`docs/api-coverage.md`](./docs/api-coverage.md)
- **AndroidX / Jetpack Catalog (Appendix D):** [`docs/jetpack.md`](./docs/jetpack.md)
- **Google Play Services / Firebase "No-GMS" Mode (Appendix E):** [`docs/gms.md`](./docs/gms.md)
- **28 Language & Engine Registry (Appendix G):** [`docs/engine-registry.md`](./docs/engine-registry.md)
- **mdBook Index:** [`docs/SUMMARY.md`](./docs/SUMMARY.md) · [`docs/index.md`](./docs/index.md)

## 6. Community, Governance & Security

- **Contributing Guide:** [`CONTRIBUTING.md`](./CONTRIBUTING.md)
- **Code of Conduct:** [`CODE_OF_CONDUCT.md`](./CODE_OF_CONDUCT.md)
- **上游治理与发布规则 / Upstream governance and release policy:** [`GOVERNANCE.md`](./GOVERNANCE.md)。本仓库的审查请求按 [CODEOWNERS](./.github/CODEOWNERS) 路由。<br>Review requests for this repository follow [CODEOWNERS](./.github/CODEOWNERS).
- **Support & Issue Triage:** [`SUPPORT.md`](./SUPPORT.md)
- **Security Policy (Private Reporting):** [`SECURITY.md`](./SECURITY.md)
- **Changelog:** [`CHANGELOG.md`](./CHANGELOG.md)
