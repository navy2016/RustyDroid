<p align="center">
  <img src="logo.png" alt="RustyDroid" width="180" />
</p>

<h1 align="center">🦀 RustyDroid</h1>

<p align="center">
  <strong>Rust 原生 Android 运行时：在 Linux 上以普通用户身份运行真实 APK。</strong><br/>
  无需宿主 root、整机虚拟机、KVM 或客户机内核。默认无界面，为 AI Agent 提供专用 MCP 模式。<br/><br/>
  <strong>Rust-native Android runtime for Linux · Rootless-first · Headless-first · MCP</strong><br/>
  Run real APKs without host root, a system VM, KVM or a guest kernel. Use the dedicated MCP mode for AI agents.<br/><br/>
  <em>Runtime Android em Rust — executa APKs reais no Linux.<br/>Sem VM. Sem KVM. Sem kernel convidado.</em>
</p>

<p align="center">
  <a href="https://github.com/navy2016/RustyDroid/actions/workflows/ci.yml"><img src="https://github.com/navy2016/RustyDroid/actions/workflows/ci.yml/badge.svg" alt="CI"/></a>
  <img src="https://img.shields.io/badge/spec-v2.1-8A2BE2" alt="Spec v2.1"/>
  <img src="https://img.shields.io/badge/floor-Motorola%20Moto%20E5-informational" alt="硬件基线 / Hardware floor: Motorola Moto E5"/>
  <img src="https://img.shields.io/badge/built%20with-AI%20assistance-FF6F00" alt="Built with AI assistance"/>
</p>

---

## 产品目标 / Product goal

RustyDroid 的目标是成为 Linux x86_64 和 Alpine Linux musl ARM64 上可靠的 Android 开发、自动化和验收工具。项目以 Moto E5（2 GB 内存）为硬件基线，重点验证 SDK 26–37。开发者和 AI Agent 可以通过 `rd mcp` 安装、启动和操作 APK，断言结果，并导出同一会话的界面帧和诊断记录。支持范围和验收标准见[路线图](docs/ROADMAP.md)。

RustyDroid aims to be a reliable Android development, automation and validation tool for Linux x86_64 and Alpine Linux musl ARM64. The Moto E5 (2 GB RAM) is the hardware floor, with validation focused on SDKs 26–37. Developers and AI agents can use `rd mcp` to install, launch and interact with APKs, assert outcomes and export frames and diagnostics from the same session. See the [roadmap](docs/ROADMAP.md) for scope and acceptance criteria.

**普通用户运行优先（Rootless-first）**：受支持的无界面场景允许普通用户运行 `rd mcp` 和可选的 JNI worker，无需 `sudo`、特权容器或 `/dev/kvm`；Linux x86_64 与 Alpine musl ARM64 双架构均已在 CI 中通过双进程 UID/`CapEff` 核验与不可写输出目录反例。构建和安装依赖所需的权限另计，详见[当前 CI 验证范围](docs/m9.md)。

**Rootless-first** means an ordinary user can run `rd mcp` and the optional JNI worker in supported headless scenarios without `sudo`, a privileged container or `/dev/kvm`; both Linux x86_64 and Alpine musl ARM64 now pass dual-process UID/`CapEff` checks and the unwritable-output negative test in CI. Build and dependency installation privileges are separate; see [current CI coverage](docs/m9.md).

## 运行原理与支持范围 / How it works and what it supports

RustyDroid 直接解析 APK，用 Rust 实现的 Dalvik VM 执行字节码。启用 `native` 后，隔离的 Unicorn 进程模拟目标 CPU，执行受支持的 JNI 原生库。项目仍在开发中，兼容性以[已验证的具体场景](docs/m9.md)为准。

RustyDroid parses APKs directly and runs bytecode in a Rust Dalvik VM. With `native` enabled, an isolated Unicorn worker emulates the target CPU to execute supported JNI libraries. Development is ongoing; compatibility claims apply to the [specific scenarios tested](docs/m9.md).

- 📦 **Parses** the APK (ZIP, binary `AndroidManifest.xml`, `resources.arsc`, `classes.dex`)
- **字节码执行**：默认使用解释器，可选实验性 Cranelift JIT。<br>**Bytecode execution:** The interpreter is the default; the experimental Cranelift JIT is optional.
- 🧩 **Implements** `android.*` framework APIs natively in Rust
- 🎨 **Renders** the UI in software: headless PNG via `tiny-skia` (anti-aliased paths) with `rustybuzz` text shaping over the bundled DejaVu Sans; bidi/RTL visual reordering (UAX #9) on both the snapshot and VM canvas paths (`drawText`/`drawTextRun`); no contextual shaping (Arabic forms) yet, not Android-fidelity (see [ADR 019](docs/adr/019-renderer-tiny-skia-pendente.md))
- 🤖 **Drives everything through MCP** — built for AI agents from day one

### Why it's different

| | Traditional emulator | **RustyDroid** |
|---|---|---|
| Needs KVM/VMX | ✅ required for speed | ❌ never |
| Guest OS in RAM | 2–4 GB | **0** (no guest OS) |
| Boot time | minutes | **seconds** (no boot at all) |
| 容器运行 / Container execution | 取决于配置 / Varies by setup | 普通用户，无需特权模式 / Rootless-first, no privileged mode |
| AI-agent control plane | adb, screen scraping | **MCP + 52 structured tools** + subscribable screen resources + live viewer (JSON-RPC próprio — ADR 001) |
| Perf baseline | modern desktop | **Motorola Moto E5 (2 GB RAM)** floor |

### 👀 Agents see the screen without screenshots

RustyDroid renders every frame itself, so it knows what is on screen *as
data*. `observe` returns the visible texts, tap targets and icons, derived
from the recorded display list and standard accessibility providers. Compose
`contentDescription` labels name icon-only targets too. Cached observations
cost under 1 ms in desktop runs; a fresh frame executes app drawing and
semantics and can take seconds during navigation. `tap_text "Continuar"`
taps by label. MCP resources `rustydroid://screen` (and `.txt`, `.png`) can
be subscribed to and push `notifications/resources/updated` on every real
change. For humans, `rd mcp --live 0.0.0.0:7878` serves a browser page with
the live frame and tap-target overlay. See [docs/mcp-observe.md](docs/mcp-observe.md).

### ♻️ Garbage-collected app heap

The app heap (default 256 MB budget) uses non-moving generational mark/sweep:
between MCP tools, in long waits, and **inside long Java calls**. Live-frame
roots, host-temporary protection and remembered old writes keep collection
safe; WeakHashMap keys are weak. `runtime_health` reports minor/major cycles,
weak-key clearing, heap peaks and pauses. Device budgets still need Moto E5
validation. See [docs/gc.md](docs/gc.md).

### ⚙️ Experimental Cranelift JIT

Cranelift is optional and **off by default**: build `rd-cli` with `--features
jit`, then set `RD_JIT=on`. Hot static integer/long/float/double methods
(including branches, loops, and primitive arrays with transactional write-back)
compile; everything else stays interpreted, with fuel enforcement unchanged.
This backend is tested on x86_64, not an ARMv7/Moto E5 JIT claim.
See [ADR 007](docs/adr/007-cranelift-leaf-jit.md).

## C/C++/Rust APKs and full MCP execution (opt-in)

`cargo build -p rd-cli --features native-engines` enables three real, bounded
source-language-selected native adapters. Source-built Android APKs, all 52 MCP
tools, x86_64/ARM64/ARMv7 matrices, and limitations are documented in
[Real native-language execution](docs/native-languages.md). These are genuine
project-owned Android demonstration APKs with native cores and Java UI glue,
not claims of universal NDK/Rust support or third-party APK compatibility.

## Reliable MCP automation and diagnostics

See [the automation guide](docs/mcp-automation.md) for structured host-view selectors, guarded taps, presence/absence waits, session diagnostics, incremental byte-exact log reads and typed error snapshots. The original tool definitions remain intact; the live catalog now has 52 tools.

### 🤖 Built with AI — heavily

> **This project is developed with heavy AI assistance** — specification, architecture,
> code and CI. Every change passes through review gates (tests, fuzzing, benchmarks)
> before landing. We believe in being transparent about it: **AI-assisted, human-directed.**

---

## 🗺️ Roadmap (M0 → M12)

| Phase | Delivers |
|---|---|
| **M0** | ✅ **DONE** — workspace + CI + APK inspector + permission engine (full Android permission matrix as data) |
| **M1** | **部分完成**：DEX 反汇编已与 baksmali 2.5.2 对比，24 小时模糊测试待完成。<br>**Partial:** DEX disassembly checked against baksmali 2.5.2; the 24-hour fuzz run is pending. |
| **M2** | ✅ **DONE** — minimal Dalvik interpreter: **150/150 golden vectors PASS vs real JVM execution** + real APK pure methods verified |
| **M3** | ✅ **DONE** — Essential framework: Activity lifecycle, Handler/Looper, LayoutInflater, Resources |
| **M4** | **部分完成**：支持软件渲染和 UI 树导出，至少 5 款真实 APK 的 Android 参考帧对比待完成。<br>**Partial:** Software rendering and UI tree export work; comparison against Android reference frames for at least five real APKs is pending. |
| **M5** | ✅ **DONE** — MCP agent v1 (`rd mcp`, JSON-RPC stdio, **30 tools** (hoje 52): pacote (install/list/remove/clear/launch), input (tap/swipe/type/key), observação (ui_tree/screenshot/logs), wait/wait_for + asserts, permissões, runtime_health, compat_gaps, batch idempotente, sandbox+caps de segurança, `--describe-tools` + docs geradas; the live catalog has since grown to **52 tools**) |
| **M6** | ✅ **DONE** — test executor: `rd test suite.json` (cenários JSON, exit codes, **JUnit XML**), compat matrix gerada do roadmap + suítes |
| **M7** | 🟡 **IN PROGRESS** — `rd perf` mede startup cold/warm + RSS no perfil moto-e5 com gate de CI sobre o app trivial (números emulados por fator de CPU); budgets da golden suite, medição em device real e gate de release ainda pendentes |
| **M8** | ✅ **DONE (v0.9.0)** — Real-world compat: RecyclerView (DEX adapter populate), Fragments (legacy+androidx), Dialogs, OkHttp shim (offline deterministic), SQLite/Room (in-memory), Services/broadcasts/deep links, WorkManager, stateful SharedPreferences — `crates/rd-vm/src/m8.rs`, ADR 003 |
| **M9** | **已实现限定范围**：支持小组件、输入法、无障碍、通知、快捷方式及隔离的 ELF/JNI 执行。[三 ABI 检查](docs/m9.md)验证特定调用，不代表通用 NDK 兼容。<br>**Implemented within scope:** Widgets, IME, accessibility, notifications, shortcuts and isolated ELF/JNI execution. The [three-ABI checks](docs/m9.md) verify specific calls, not general NDK compatibility. |
| **M10** | ✅ **DONE** — virtual devices programmable by the agent: camera, GPS, sensors, biometrics and the other M10 surfaces ([docs/m10.md](docs/m10.md), [ADR 011](docs/adr/011-m10-virtual-devices.md), #201) |
| **M11** | **进行中**：Binary Eye 编码、NewPipe 确认弹窗与 NetGuard 首次协议弹窗分别通过 [ARM64 原包验收](docs/m9.md)；WASM 仅支持子集，Boa 仅验证自有示例。<br>**In progress:** Binary Eye encoding, the NewPipe confirmation dialog and the NetGuard initial EULA dialog passed separate [ARM64 APK scenarios](docs/m9.md). WASM support is bounded; Boa was verified only with the project demo. |
| **M12** | **进行中**：统一验收记录与生成矩阵，完善自动发布、产物保留策略和 v1.0 验收条件。<br>**In progress:** Align validation records with generated matrices, automate releases, define artifact retention and complete the v1.0 checks. |

### 执行门槛与验证范围 / Execution floor and validation scope

**APK 执行门槛**：通用路径要求 `minSdkVersion 9`，9–25 为尽力支持。低于 9 的 APK 仍可用 `rd inspect` 检查，`rd app run` 和 MCP `install` 则返回 `BELOW_FLOOR`。`rd-engine-registry` 的原生适配器另要求 `minSdkVersion ≥ 26`（[ADR 016](docs/adr/016-api-floor-9.md)）。

**APK execution floor:** The general path requires `minSdkVersion 9`, with best-effort support for 9–25. Below 9, `rd inspect` still works, but `rd app run` and MCP `install` return `BELOW_FLOOR`. Native adapters in `rd-engine-registry` separately require `minSdkVersion ≥ 26` ([ADR 016](docs/adr/016-api-floor-9.md)).

**验证范围**：Moto E5 出厂系统为 API 26。公开 API 目录覆盖 26–36，`targetSdk` 行为开关和重点运行测试覆盖 26–37。API 37 仅部分实现；自有 APK 的 SDK 矩阵不代表每个第三方 APK 都通过了全部版本。

**Validation scope:** The Moto E5 shipped with API 26. The public API inventory spans 26–36. `targetSdk` behavior switches and selected runtime tests span 26–37. API 37 support is partial; the project’s own APK matrix does not establish third-party compatibility at every SDK level.

---

## 工具与验证示例 / Tools and validation examples

下方 `rd inspect` 示例使用 F-Droid 客户端 APK，展示的是静态检查结果。实际运行和交互需要单独验证。

The `rd inspect` example below shows static inspection of the F-Droid client APK. Execution and interaction require separate validation.

- ✅ `rd inspect <apk>` — full manifest decode: identity, SDKs + **API-floor check** (`BELOW_FLOOR`), features, all 4 component types + intent filters, resolved labels (chained resource refs), signing schemes v1/v2/v3, dex/native/asset inventory
- ✅ **Permission engine** over versioned data: **175 permissions** (12 dangerous groups, 15 special-access, 36 signature…), install → grant/deny/revoke state machine + static audit (`exported` without guard, debuggable, cleartext…)
- ✅ **Device profiles** incl. the contractual **`moto-e5` hardware floor** (RSS ≤ 1024 MB, app heap ≤ 256 MB, 25% single-thread)
- ✅ **Behavior switches** per targetSdk 26→37 (42 entries, PRF-07)
- ✅ Structured errors everywhere: `{code, cause, suggestion, module_id}` — never a silent failure (unimplemented modules answer `NOT_IMPLEMENTED`). **Exit codes (contrato público para agents): 0 ok · 1 erro · 2 NOT_IMPLEMENTED · 4 erro VM (`rd vm exec`) · 64 usage.**
- ✅ **`rd dex` (M1)** — 100% DEX parser (header/map/MUTF-8 strings/types/protos/fields/methods/classes/code/debug/annotations/call-sites/method-handles) + **smali disassembler validated against baksmali 2.5.2: 24.913 classes across 3 golden APKs, 100% identical instruction sequences** + fuzz targets for every binary parser (ZIP/AXML/ARSC/DEX)
- ✅ **`rd vm` (M2)** — minimal Dalvik interpreter over rd-dex: core opcodes with exact Java semantics (wrapping, saturating casts, NaN/Infinity, `MIN/-1` wrapping div), exceptions (try/catch on any instruction, platform exceptions materialized), strings/StringBuilder intrinsics, static fields + `<clinit>`, virtual dispatch through superclass chains, **heap arena capped at the moto-e5 floor (256 MB, typed `VM_OOM`)**, fuel + call-depth guards. **Golden harness `golden/vm/`: 150/150 vectors byte-identical to real JVM execution** (javac→D8→`rd vm exec --json` vs reflection runner). Real APK pure methods executed and hand-verified against smali (androidx ContainerHelpers/IntIntPair/ScatterMap)
- ✅ **`rd test` (M6)** — test executor: JSON suite de cenários → resumo humano + **JUnit XML** (`--junit`) + `--json`; contrato de saída `0` tudo passou · `1` houve falha · `64` suíte inválida/IO; cada cenário roda numa sessão de agente nova (isolamento). A compat-matrix (`docs/compat-matrix.md`) é gerada por `cargo xtask compat-report` a partir do ROADMAP + suítes em `tests/suites/` (formato: [`docs/suite-format.md`](docs/suite-format.md))
- **`rd perf`（M7）**：从启动到首帧测量冷、热启动，记录 CPU、峰值 RSS 和应用堆。`moto-e5` 配置在简单应用上要求估算冷启动时间低于 1,500 ms、RSS ≤ 1,024 MB、堆 ≤ 256 MB。宿主估算不能替代 Moto E5 实测。<br>**`rd perf` (M7):** Measures cold and warm starts through the first frame, CPU, peak RSS and app heap. On the trivial app, the `moto-e5` profile requires estimated cold startup below 1,500 ms, RSS ≤ 1,024 MB and heap ≤ 256 MB. Host estimates are not Moto E5 measurements.

```console
$ rd inspect golden-apks/org.fdroid.fdroid.apk
package            org.fdroid.fdroid  v2.0.2 (2000052)
label              F-Droid (resolved @0x7f110045)
SDK                min 24 · target 37 · compile 37
api floor          OK (≥ 9)
signing            v1, v2, v3
permissions (31 declaradas; tabela: 175 permissões)
  auto-granted: 14 · runtime-pending: 7 · special: 5 · denied-system: 0 · unknown: 0 · not requested: 3 · app-defined: 2
    (not requested = fora da janela do targetSdk: maxSdkVersion vencido ou since_api acima do alvo)
components (36: activity×10 · activity-alias×3 · provider×4 · receiver×9 · service×10)
```

APK de referência do bloco: **F-Droid 2.0.2** (`v2.0.2 · 2000052`), `sha256 19d51fad482239f6df6a99120e34513667e9a86d136dafdc4a211a68c3327b52` (verificado em 2026-11-11). `./golden-apks/fetch.sh` baixa o `F-Droid.apk` corrente do f-droid.org, que muda a cada release (em 2026-11-11 o índice já listava 2.0.3); para reproduzir o bloco, use o `org.fdroid.fdroid_2000052.apk` do repositório F-Droid. A versão 2.0.1 (`sha256 83d3fe522281c3cb89fce3bc05038f81b3c3b32c108536941f184c5f9bb53778`) dá as mesmas contagens. Bloco regenerado em **2026-10-12** a partir do binário desta árvore; `cargo test -p rd-cli --test readme_inspect` falha se o exemplo divergir da saída real (o teste é ignorado quando o APK golden não está presente).

Build it yourself: `cargo build -p rd-cli` → `./target/debug/rd inspect your.apk`.

APKs with duplicate ZIP entries (two `classes.dex`, for instance) are **accepted but flagged**: the inventory counts each name once and `inspect` prints a `zip duplicates` warning (plus a `zip_duplicates` key in `--json`); reads follow the first occurrence. Policy and rationale: [ADR 002](docs/adr/002-zip-duplicate-entries.md).

---

## 📦 Repository layout

```
rustydroid/
├── crates/
│   ├── rd-apk/        # ZIP (+ZIP64, CRC), AXML, resources.arsc, signatures, manifest model
│   ├── rd-dex/        # DEX 100% + disassembler + fuzz targets        (M1)
│   ├── rd-stub-tables/ # relocation-free static Android stub descriptor tables for rd-vm
│   ├── rd-vm/         # Dalvik VM in Rust (interpreter → Cranelift JIT) (M2)
│   ├── rd-jni/        # JNI mangling, descriptors, MUTF-8, ref frames + opt-in Cranelift JIT (M9)
│   ├── rd-ndk/        # ELF loader x86_64/AArch64/ARM + isolated worker (M9)
│   ├── rd-engine-registry/ # Appendix G: 28 records + static detection + feature-gated adapters
│   ├── rd-engine-wasm/ # pure-Rust WASM MVP decoder & executor (`wasm-engine` feature, M11)
│   ├── rd-framework/  # versioned framework data/engines: fd-permissions ✅, fd-devices ✅, fd-behavior ✅, fd-api-coverage ✅, fd-jetpack ✅, fd-gms ✅
│   ├── rd-render/     # headless software renderer + deterministic PNG encoder + UI dump (M4)
│   ├── rd-testsupport/ # fixtures determinísticos (DexBuilder/apkfix) para os testes dos crates
│   ├── rd-agent/      # MCP (JSON-RPC próprio, ADR 001 + multi-session ADR 023) + suite executor `rd test` (M6) + coverage · 52 tools · screen model, resources, live viewer
│   └── rd-cli/        # the `rd` binary: inspect / perm / device / behavior / api-coverage / jetpack / gms / engine / dex / vm / app / mcp / test / perf
├── data/              # permissions (175), devices (6), behavior-switches (42), engines (28), api-coverage (17 domains, 106 surfaces), jetpack (46 libraries), gms (21 services)
├── golden-apks/       # open-source APK test suite (download script, no binaries)
├── docs/              # ROADMAP.md, compat-matrix.md + api-coverage.md (generated by xtask), ADRs
└── xtask/             # cargo xtask sync-docs / check / compat-report / api-coverage-* (generated scoreboards & local CI checks)
```

## 🗂️ Appendix C — Android API surface registry

The `android.*` surface is versioned data in
[`data/api-coverage.toml`](data/api-coverage.toml): every Appendix C domain maps
package/class prefixes to the real implementing module and an honest status
(`supported` subset, `partial`, `stub`, or `not_implemented`). The current
registry snapshot has **106 surfaces in 17 domains**: 4 supported subsets
and 102 partial (0 stub, 0 not implemented). `partial` means a documented,
tested subset is modeled — **no** surface claims that the whole AOSP package
runs, and this is not execution coverage. The deep-audit series merged on
2026-10-25 ([#196](https://github.com/nadabgfccvd/RustyDroid/pull/196),
[#200](https://github.com/nadabgfccvd/RustyDroid/pull/200)) re-checked modeled
subsets against AOSP source and fixed real ordering/validation divergences.

```sh
rd api-coverage check --json
rd api-coverage show android.database.sqlite.SQLiteDatabase --json
rd api-coverage list --domain view-ui --status partial
```

MCP `get_api_usage` classifies an installed app's static DEX references against
the same registry (`api_coverage` in the result); `compat_gaps` includes its
domain/status summary, while `get_coverage` remains the dynamic execution
counter. Regenerate the human report and spec table with `cargo xtask sync-docs`
(or individually via `cargo xtask api-coverage-report`, `cargo xtask api-coverage-spec`
and `cargo xtask compat-report`); see the [generated API coverage report](docs/api-coverage.md)
and the [literal completion ledger](docs/appendix-c-literal-completion.md) for
the merged Rounds 1–10 checkpoints and what still blocks promoting any
`partial` package.

## 📚 Appendices D + E — Jetpack and Play Services registries

AndroidX/Jetpack libraries and Google Play Services/Firebase are versioned data
too ([ADR 012](docs/adr/012-appendix-d-e-registries.md)):

- **Jetpack**：[目录](data/jetpack.toml)按库记录 DEX 直通、宿主拦截或原生实现。宿主只拦截已列出的方法，包内存在某个库并不证明其功能完整。<br>**Jetpack:** The [catalog](data/jetpack.toml) records `dex-passthrough`, `host-shim` or `host-native` per library. Host shims intercept only listed methods; a bundled library is not proof of full support.
- **Play Services / Firebase**：[目录](data/gms.toml)中的 `partial` 仅表示可编程的本地模拟行为。`no-gms-honest` 模式不连接 Google 后端。<br>**Play Services / Firebase:** In the [catalog](data/gms.toml), `partial` refers only to programmable local shims. The `no-gms-honest` mode does not contact Google backends.

```sh
rd jetpack list --json
rd gms check --json
```

Generated reports: [docs/jetpack.md](docs/jetpack.md), [docs/gms.md](docs/gms.md);
ledger: [docs/appendix-d-e.md](docs/appendix-d-e.md). Regenerate with
`cargo xtask sync-docs` (or `cargo xtask jetpack-report` and `cargo xtask gms-report`).

## 🧩 Appendix G — engine registry (detection only)

All **28 languages/frameworks** are registered in [`data/engines.toml`](data/engines.toml).
The registry reports artifact/manifest evidence, module dependencies, feature
selection and the **actual** runtime status:

```sh
rd engine list --json
rd engine detect app.apk --json
rd engine check flutter --json  # exit 2: NOT_IMPLEMENTED(LANG-04)
rd inspect app.apk --json       # includes the same engines report
```

MCP `app_info` also includes `engines`, without launching the app or adding a new
tool. Shared DEX/ELF formats are **candidates**, not proof of Java/Kotlin/C/Rust;
framework **signatures** are name/manifest heuristics, not binary validation.
Hybrid APKs may match multiple engines. No assets/libraries are loaded or executed.

The catalog works with **no optional features**. Opt-in `lang-01`…`lang-12`
features select contracts/dependencies, **not runtime implementations**. Existing
DEX/Compose Android and opt-in three-ABI ELF/JNI routes remain partial; they are
not the registry adapters or full Android/NDK support. For M11 ([ADR 013](docs/adr/013-m11-engine-execution-strategy.md)),
WASM slice S1 (`rd-engine-wasm`, `wasm-engine`/`wasm-execution`, [docs/m11-wasm.md](docs/m11-wasm.md))
has landed, while Flutter, React Native, Mono and game-engine adapters remain
pending. Existing CLI/agent `advanced-components` defaults and opt-in
`native`/`jit` features are preserved.

See the [generated registry](docs/engine-registry.md),
[ADR 003](docs/adr/003-appendix-g-engine-registry.md) and
[current integration validation](docs/appendix-g-integration.md) and
[historical branch validation](docs/appendix-g-validation.md).
Regenerate all generated docs with `cargo xtask sync-docs` (or individually via
`cargo xtask engine-report`, `cargo xtask engine-spec` and
`cargo xtask compat-report`); tests reject catalog/spec/scoreboard drift.

---

## 📄 Full specification

Everything above is specified in detail in **[`RustyDroid.md`](./RustyDroid.md)** (v2.1):

- **~85 selectable modules** with installation checklist & presets
- **Complete Android permissions matrix** (protection levels, groups, roles, AppOps)
- **`android.*` API surface** mapped by domain + Jetpack/Play Services strategy
- **28 languages/engines** that can live inside an APK — and how each one runs
- **GitHub project plan**: CI/CD, governance, issue templates, release automation

## 🤝 Contributing

PRs and issues are welcome! Start with [`CONTRIBUTING.md`](./CONTRIBUTING.md).
**Found an API that doesn't work?** Open a `compat-gap` issue — it is designed to feed the compatibility scoreboard (`docs/compat-matrix.md` is generated by `cargo xtask compat-report` from the ROADMAP + test suites since M6; automatic issue→scoreboard ingestion is planned for a later milestone).

## 🔒 Security

See [`SECURITY.md`](./SECURITY.md).

---

<details>
<summary>🇧🇷 Sobre (PT-BR)</summary>

**RustyDroid** é uma "Wine para Android": em vez de emular um sistema Android inteiro
(lento sem KVM), ele parseia APKs diretamente e executa o bytecode Dalvik numa **VM
escrita em Rust**, com as APIs `android.*` implementadas nativamente, renderização por
software e um **modo dedicado a agentes de IA (MCP)** com 52 ferramentas estruturadas.

- **Piso de performance:** Motorola Moto E5 (Snapdragon 425, 2 GB RAM) — todos os
  budgets de performance são calibrados nele, não em emuladores modernos
  (`rd perf` mede startup e RSS contra esses orçamentos, com gate de CI)
- **Piso de API:** `minSdkVersion 9` para execução ([ADR 016](docs/adr/016-api-floor-9.md); API 9–25 best-effort T0, 26–36 superfície pública completa). Switches de comportamento cobrem targetSdk 26–37 (Android 17); o suporte de runtime API 37 segue parcial.
- **Testes de cenário:** `rd test suite.json` executa cenários JSON contra o
  agente e emite JUnit XML (M6)
- **Desenvolvido pesadamente com auxílio de IA** — especificação, código e CI, com
  revisão humana e gates de teste
- A especificação completa (v2.1) está em [`RustyDroid.md`](./RustyDroid.md)

</details>

---

<p align="center">
  <sub>🦀 RustyDroid — Android without Android. Made with 🤖 AI assistance + ☕ human review.</sub>
</p>

## 项目来源、产权与许可 / Origin, rights and licensing

[navy2016/RustyDroid](https://github.com/navy2016/RustyDroid) 由 `navy2016` 维护，派生自 [nadabgfccvd/RustyDroid](https://github.com/nadabgfccvd/RustyDroid)。Fork 不转移上游代码和历史贡献的版权。新增贡献的版权归各自作者。项目沿用 [MIT](./LICENSE-MIT) 或 [Apache-2.0](./LICENSE-APACHE) 双许可，使用者可任选其一。第三方 APK、依赖及商标的权利归各自权利人。

`navy2016` maintains [navy2016/RustyDroid](https://github.com/navy2016/RustyDroid), a fork of [nadabgfccvd/RustyDroid](https://github.com/nadabgfccvd/RustyDroid). The fork does not transfer copyright in upstream code or past contributions. Authors retain copyright in their new contributions. The project remains dual-licensed under your choice of [MIT](./LICENSE-MIT) or [Apache-2.0](./LICENSE-APACHE). Rights in third-party APKs, dependencies and trademarks remain with their respective holders.
