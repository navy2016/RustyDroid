# ROADMAP — RustyDroid

> Espelho executável da PARTE 4 da spec (`RustyDroid.md`). Status real, não aspiração.
> **Regra:** cada fase termina com código funcional + testes verdes + docs atualizadas.

## 验收依据 / Validation criteria

第三方 ARM64 APK 的每个验收场景都要固定原包 SHA-256、提交和 CI 运行。在一次冷启动、同一个 `rd mcp` 进程和会话中，记录非纯色首帧、真实交互、ARM64 Guest 指令正增量、执行库和交互结果。累计计数只取差值；未采样不等于零。不能拼接不同入口、启动或工作流的结果，也不能用静态检测或独立 JNI 探针代替应用执行。

Pin the original APK’s SHA-256, commit and CI run for each third-party ARM64 scenario. In one cold launch, one `rd mcp` process and one session, record a non-solid first frame, real interaction, a positive ARM64 guest instruction delta, the executing library and the outcome. Take differences between cumulative counters; a missing sample is not zero. Do not combine entry points, launches or workflows, or substitute static detection or a standalone JNI probe for app execution.

### 普通用户运行验收 / Rootless-first acceptance criteria

**P0 至 v1.0 的必验项**：在 Linux x86_64 和 Alpine Linux musl ARM64 上分别记录 `rd mcp` 与 JNI worker 的有效 UID 和 Linux capabilities。要求有效 UID 非零、有效 capabilities 为空，且不提供 `/dev/kvm`。以普通用户完成冷启动、首帧、交互、结果断言和证据导出。临时目录及输出目录必须可由该用户写入。

**Required from P0 through v1.0:** On Linux x86_64 and Alpine Linux musl ARM64, record the effective UID and Linux capabilities of both `rd mcp` and the JNI worker. Require a nonzero effective UID, no effective capabilities and no `/dev/kvm`. Complete cold launch, first frame, interaction, result assertions and evidence export as that user, with writable temporary and output directories.

**反例**：指定不可写的输出目录，验证操作明确失败，不自动提权或改写其他目录。缺少权限记录的场景不得标为已通过 Rootless 验收。当前 CI 的验证范围见 [M9](m9.md)。

**Negative case:** Use an unwritable output directory and verify that the operation fails explicitly without escalating privileges or writing elsewhere. A scenario without privilege records cannot count as a Rootless pass. See [M9](m9.md) for current CI coverage.

## Status atual

下表记录各里程碑按原定范围交付的内容，[兼容矩阵](compat-matrix.md)从中生成阶段摘要。M9 的三 ABI 检查验证特定 JNI 调用；第三方应用的完整交互另见 [ARM64 场景记录](m9.md)。

The table tracks each milestone against its original scope and supplies the phase summary in the [compatibility matrix](compat-matrix.md). M9 checks specific JNI calls across three ABIs. See the separate [ARM64 scenarios](m9.md) for end-to-end interactions in third-party apps.

**Regra de status:** "concluído" só quando o DoD é reproduzível a partir do repositório e executado no CI ou em uma campanha documentada. Código presente, benchmark local não repetível ou uma nota no worklog não bastam, isoladamente. Fase com código presente mas DoD incompleto = ⚠️ **parcial**, com a lacuna explícita.

| Fase | Entrega central | DoD (done quando…) | Status |
|---|---|---|---|
| **M0** | Workspace + CI + rd-apk + permissions.toml + devices.toml (moto-e5) + behavior-switches.toml + motor de permissões | inspect de APK real imprime componentes/permissões/features completos; CI verde | ✅ **implementado (2026-10)** |
| M1 | rd-dex 100% + disassembler | idêntico ao baksmali em 3 APKs; fuzz 24h sem crash | ⚠️ **parcial** — fuzz 24 h nunca executado; comparador não versionado |
| M2 | VM Dalvik mínima | métodos puros de APK real retornam valores corretos | ✅ **implementado (2026-10)** |
| M3 | Framework essencial | app trivial (activity+botão+texto) roda headless ponta a ponta | ✅ **implementado (2026-10, rounds 1+2)** |
| M4 | Render+dump | tiny-skia desenha; screenshot correto; get_ui_tree com ids certos | ⚠️ **parcial** — `tiny-skia` + shaping `rustybuzz` ativos (ADR 019 aceito, 2026-11-02); golden de regressão (trivial-app); bidi UAX #9 nos dois caminhos (snapshot #539 + Canvas da VM `drawText`/`drawTextRun` com espelhamento L4, 2026-11); qualificadores `night`/`ldrtl` e de tela `sw`/`w`/`h` dp + buckets de tamanho casam (2026-11-23); faltam golden de ≥5 APKs reais com referência Android; F-Droid ainda não sobe (ver abaixo) |
| M5 | Agente MCP v1 (30 tools + controles) | LLM instala, navega e assera estado só com as tools | ✅ (provas e2e usam APK sintético, não APK real do corpus) |
| M6 | Executor de testes | suíte JSON → JUnit XML; compat-matrix automatizada | ✅ **implementado (2026-10)** |
| M7 | Performance + gate piso E5 | startup < 2 s app trivial; suíte golden passa nos budgets moto-e5 | 🟡 **parcial** — `rd perf` + gate de CI no app trivial; gate golden rodando no CI e no workflow de release como **evidência contínua** (primftpd pinned, 2026-11-23, `golden-apks/perf-gate.sh`); bloqueante pendente de decisão de orçamento do dono p/ APKs reais (1500 ms do ADR 008 foi calibrado no trivial; primftpd no runner: p50 1398 / máx 1504) e da medição em Moto E5 real |
| M8 | Compat real | app OSS médio navega funcional; v0.9 | ✅ **implementado (2026-10)** |
| M9 | Componentes avançados + NDK | 5 APKs com .so rodando; widgets/IME/notificações ok | ✅ **implementado e revisado (2026-10)** — 5 APKs reais × 3 ABIs com chamadas JNI verificadas; aprovação humana registrada em 2026-10-21 |
| M10 | Dispositivos virtuais | câmera/GPS/biometria programáveis pelo agente | ✅ **implementado (2026-10-25)** — [docs/m10.md](m10.md), [ADR 011](adr/011-m10-virtual-devices.md), PR #201. Viewport em paisagem: `Engine::viewport_px()` é a fonte única para layout, decor da janela, screenshots e `ScreenModel` (#252, PR #456) |
| M11 | Engines | WASM → RN → Mono → Flutter (ordem do [ADR 013](adr/013-m11-engine-execution-strategy.md)): 1 app de cada em golden flow | 🟡 **parcial (S1 núcleo + S1b bridge em VM + S1c registro/CLI `rd engine run wasm`, 2026-11)** — interpretador i32/i64 + validador + limites + fuzz em `rd-engine-wasm` ([docs/m11-wasm.md](m11-wasm.md)) + bridge `io.rustydroid.wasm.WasmBridge` atrás da feature `wasm-engine` de `rd-vm`, com golden de VM (ciclo de vida de `Activity`) e APK de demonstração em `golden/engines/wasm/` (o `TextView` mostra `add(2, 3) = 5` via bridge, `wasm_demo_golden`). suíte `rd test golden/engines/wasm/suite.json` PASS no CI. S1c: adaptador `wasm` no registro atrás da feature `wasm-execution` (`partial_wasm`; `rd engine check wasm` = AVAILABLE_BOUNDED, `rd engine run wasm <apk>` executa o APK de demonstração e mostra `5`). Pendente: S2 React Native completo. Fatia parcial option-A (Boa 0.22 atrás de worker Linux `timeout` + `/bin/sh` `ulimit`, feature `react-native-engine`, DEX bridge e demo source-JS + JNI AArch64) passou o gate de APK/Unicorn/MCP no CI run `48599901214` (commit `87cd3aa`, 2026-12-10): worker/Clippy/supply-chain, build do APK, bridge Boa→DEX→JNI→UI, matrices MCP e negativos de bundle/ABI. O gate verifica apenas a APK própria e bundle byte-identical; não inclui reconciler RN, Expo/TurboModules/Fabric nem Hermes HBC, e não prova compatibilidade geral de APKs. Ver [ADR 020](adr/020-m11-s2-react-native.md) e [ADR 039](adr/039-m11-s2-boa-spike.md). Não há medição Moto E5. S2 React Native completo, S3 Mono e S4 Flutter (golden flow de 1 app real de cada) continuam pendentes. |
| M12 | Ecossistema GH | docs site, compat-matrix viva, releases; v1.0 | 🟡 **parcial (2026-11-10)** — site mdBook publicado em <https://nadabgfccvd.github.io/RustyDroid/> (Pages legacy sobre `gh-pages`, preservando `dev/bench`), índice de ADRs gerado e com gate de sincronia, **compat-matrix viva publicada** (`docs/compat-live.md` + badge, do artefato da última run noturna); faltam releases automáticas no gh-pages e v1.0 |

## 当前实测与后续路线 / Current results and next steps

在 `592dd1c`（CI `51211618698`，15/15 全部通过）的 Alpine Linux musl ARM64 作业中，Binary Eye 编码、NewPipe 确认弹窗和 NetGuard 首次协议弹窗分别通过独立场景，累计执行 5,568,962、5,111,939 和 276 条 ARM64 Guest 指令。七包默认脚本中，Termux（MaterialComponents 主题校验）与 VoiceSmith（Compose `ComponentCallbacks` 类型转换）仍在冷启动阶段失败。下列目标不代表已通过验收。

In the Alpine Linux musl ARM64 job at `592dd1c` (CI `51211618698`, 15/15 passing), Binary Eye encoding, the NewPipe confirmation dialog and the NetGuard initial EULA dialog passed separate scenarios with 5,568,962, 5,111,939 and 276 ARM64 guest instructions respectively. In the seven-APK default script, Termux (MaterialComponents theme check) and VoiceSmith (Compose `ComponentCallbacks` cast) still fail during cold launch. The following items are goals, not completed checks.

| 阶段 / Phase | 验收目标 / Acceptance criteria |
|---|---|
| P0 | 把每项结论关联到提交、CI 运行、APK 摘要和可回放的请求、响应及帧。<br>Link each claim to a commit, CI run, APK digest and replayable requests, responses and frames. |
| M7 | 分开报告 CI 估算和 Moto E5 实测。重复测量启动时间、RSS、堆、GC 和原生指令消耗，取得实机数据后再判断是否达标。<br>Report CI estimates separately from Moto E5 measurements. Repeat startup, RSS, heap, GC and native instruction measurements on hardware before claiming compliance. |
| M8 | 优先补齐 `resources.arsc` 与系统资源、矢量图、主题与颜色、Room/SQLite 驱动，以及 Activity、Fragment、Window 和服务生命周期。每项修复都要有原包或最小复现样例和负例。<br>Prioritize `resources.arsc` and system resources, vector drawables, themes and colors, Room/SQLite drivers, and Activity, Fragment, Window and service lifecycles. Require a real APK or minimal reproducer plus negative coverage for each fix. |
| M9 | 保持单次 JNI 默认 5,000,000 条指令，仅在独立编码步骤显式设置 `RD_NATIVE_CALL_FUEL=6000000`。核验 VM 剩余预算、超时、内存、W^X、SVC 拒绝和缺失导入。<br>Keep the default at 5,000,000 instructions per JNI call. Set `RD_NATIVE_CALL_FUEL=6000000` only in the separate encoding step. Check remaining VM fuel, timeouts, memory, W^X, SVC rejection and missing imports. |
| M10 | 每种虚拟设备都要有明确的输入协议、确定性状态转换、正反测试，以及在同一会话中验证的快照与恢复。<br>Require an input protocol, deterministic state transitions, positive and negative tests, and same-session snapshot and restore checks for each virtual device. |
| M11 | 将 Binary Eye、NewPipe 和 NetGuard 独立场景纳入 ARM64 核心回归集，继续推进 Binary Eye 条码解码闭环以及 VoiceSmith、Termux 等原包阻塞。语言引擎单独用真实开源 APK 验收；WASM 子集和 Boa 自有示例不能证明通用 React Native/Hermes、Mono 或 Flutter 兼容。<br>Keep the Binary Eye, NewPipe and NetGuard standalone scenarios in the Tier-1 ARM64 suite, and advance Binary Eye barcode decoding plus remaining real-APK launch blockers such as VoiceSmith and Termux. Validate each language engine separately with a real open-source APK. The WASM subset and project-owned Boa demo do not establish general React Native/Hermes, Mono or Flutter support. |
| M12 | v1.0 前稳定 CLI 退出码和 MCP 工具结构，版本化兼容配置，统一证据导出与生成矩阵，完善自动发布、变更记录和产物保留策略。要求 Tier-1 场景通过、明确 Moto E5 实测结论，并确保失败可诊断。<br>Before v1.0, stabilize CLI exit codes and MCP tool schemas, version compatibility profiles, align exported evidence with generated matrices, and finalize automated releases, changelogs and artifact retention. Require passing Tier-1 scenarios, a Moto E5 hardware verdict and diagnosable failures. |

## ✅ Apêndice G — registro e detecção completos (2026-10-14)

**Escopo aprovado: registro/detecção, não execução de engines.** As capacidades parciais de M9 e a
seleção de runtimes no spec/manifest permanecem inalterados.

- `data/engines.toml` + `rd-engine-registry`: 28 IDs estáveis, 12 módulos,
  dependências e estratégias; schema validado e status de runtime honesto.
- Detecção por nomes ZIP canônicos/classes/metadata do manifest; `signature`,
  `candidate`, `not_detected`; APK híbrido mantém múltiplos resultados.
  Não extrai/descomprime assets, não valida payload, não consulta rede e não
  executa libs/bytecode. DEX/ELF não atribuem linguagem de origem.
- Features opt-in `lang-01`…`lang-12`, transitivas e propagadas por CLI/MCP;
  build mínimo conserva o catálogo, sem novas dependências de runtime nativo.
- `EngineAdapter::parse`/`event`/`syscall`: 28 adaptadores indisponíveis retornam
  `NOT_IMPLEMENTED(LANG-xx)`, mesmo com feature. Nenhum processo fictício.
- `rd engine list|detect|check`, campo `engines` de `inspect --json` e MCP
  `app_info`; overrides de catálogo explícitos falham sem fallback silencioso.
- 28 fixtures golden de **detecção**, testes de contratos/paths/limites/híbridos,
  CLI/MCP, drift e feature isolation. Integração OSS explícita via `RD_TEST_APK`.
- Tabela do Apêndice G, [registro gerado](engine-registry.md) e compat-matrix
  saem da mesma fonte (`cargo xtask engine-spec|engine-report|compat-report`).

**DoD entregue:** todos os 28 registros consultáveis e testados; toda rota ausente
responde erro tipado. **DoD de execução NÃO entregue:** cada engine futura precisa
crate/adaptador real, golden flow de APK OSS e gate Moto E5 (ADR 003).

## O que o M0 entregou (verificado em APK real: F-Droid 2.0.1; reverificado em 2026-11-01 com F-Droid 2.0.2 — `rd inspect` sai com 0 e imprime componentes, permissões, features e SDK)

- **Workspace Cargo** com 9 crates + xtask, dependências só apontam para baixo,
  MSRV 1.76, perfil release calibrado para hardware fraco.
- **rd-apk**: leitor ZIP próprio (STORED/DEFLATE/ZIP64, CRC-32 verificado),
  parser AXML completo (string pools UTF-8/16, resource map, typed values,
  dimensões/frações), parser ARSC mínimo-correto (config default, referências
  encadeadas), detecção de assinatura v1/v2/v3/v3.1, modelo tipado do manifest
  (Apêndice F: 4 componentes + aliases + providers + queries + features +
  meta-data + instrumentação) com árvore crua preservada (Lei 2).
- **Motor de permissões** (`fd-permissions`): dado versionado com 175 permissões
  (43 dangerous/12 grupos, 15 specials, 78 normais puras + 15 com flag special = 93 normal-level, 36 signature, 3 internal) +
  13 roles + 7 appops; estado instalável/mutável (grant/deny/revoke) e auditoria
  estática (exported sem guarda, debuggable, cleartext, desconhecidas).
- **fd-devices**: 6 perfis de device; `moto-e5` é o piso contratual (1024 MB RSS /
  256 MB heap / 25% single-thread / Adreno 308 fill-rate).
- **fd-behavior**: 42 comutadores targetSdk 26→37 (PRF-07), consultáveis por target.
- **CLI `rd`**: `inspect` (humano + `--json`), `perm list|info|audit`,
  `device list|show`, `behavior --target`, `dex` (contrato `NOT_IMPLEMENTED`
  funcionando com exit code 2). Dados resolvidos de `--data` > `RD_DATA_DIR` >
  `./data` > embutido no binário.
- **CI**: fmt + clippy `-D warnings` + test + MSRV 1.76 + smoke do binário.
- **Fixture GH-05**: `golden-apks/fetch.sh` baixa APKs OSS (nunca commitados).

## ⚠️ M1 parcial — rd-dex (2026-10)

> **Auditoria (2026-10):** o DoD do M1 exige fuzz 24 h sem crash e comparação versionada com baksmali. A campanha de 24 h nunca foi executada. Até lá, M1 é ⚠️ parcial.
> **Smoke de fuzz (2026-11-03):** `scripts/fuzz-campaign.sh` recusou rodar os 5 targets em paralelo (RAM disponível 1,35 GB; o script pede 1 worker por target). Rodei os targets em sequência com `cargo +nightly fuzz run <t> -- -max_total_time=90 -rss_limit_mb=1024`: `apk_full` 2.273.145 execuções, `zip` 2.590.518, `axml` 250.033, `arsc` 80.440, `dex` 3.128.108. Pico de RSS 365–525 MB. **0 crashes, 0 artefatos.** Isso é smoke de 7,5 min no total, não a campanha de 24 h, que segue pendente.
> **Campanha longa de fuzz (2026-11-03, bloco 4):** 5 targets em sequência, 900 s cada (`/home/user/logs/fuzz-long.sh`, ~75 min). Todos saíram com rc=0, 0 crashes, 0 artefatos, ~72 M execuções (apk_full 45,6 M; zip 4,9 M; axml 0,28 M; arsc 0,76 M; dex 21,6 M). Pico de RSS ≤ 539 MB. Isto **não** é a campanha de 24 h do M1; ela continua pendente.
>
> **Campanha curta de fuzz (2026-11-03, bloco 9):** 5 targets em sequência, 300 s cada (`/home/user/logs/fuzz-s3.sh`, cargo-fuzz 0.13.2 fixado em `--locked`, nightly). Todos saíram com rc=0, 0 crashes, 0 artefatos. Execuções: apk_full 27,3 M; zip 25,9 M; axml 37,2 M; arsc 22,7 M; dex 7,8 M (≈121 M no total). Pico de RSS ≤ 549 MB. Somada à campanha do bloco 4, são ≈193 M execuções em ≈100 min. Isto **ainda não** é a campanha de 24 h do M1; ela segue pendente.
> **2026-11-02:** comparação versionada em `scripts/dex_baksmali_diff.py` (baksmali 2.5.2 fixado por SHA-256), rodada no nightly-compat sobre os 3 APKs golden. Resultado: **idêntico nos 3 APKs** (ver item 2). Dois defeitos reais do `rd dex disasm` foram encontrados e corrigidos pelo comparador: formato 32x decodificado com 2 code units em vez de 3 (`move/16`, `move-wide/16`, `move-object/16`, que desalinhava o resto do método) e a faixa de `iput-short` (0x5f) fora da faixa de campo.

1. ✅ Parser DEX 100% (header, maps, strings MUTF-8, types, protos, fields,
   methods, classes, code items, debug info, annotations, call sites,
   method handles) — **45.643 classes dos 3 APKs golden renderizam sem
   falha (0 pulos)**.
2. ✅ Disassembler smali fiel (alvo baksmali 2.5.2): comparação versionada
   em `scripts/dex_baksmali_diff.py`. Resultado com o binário de 2026-11-02:
   - F-Droid 2.0.x: 24.528 classes, 129.151 métodos — 100% idênticos (opcodes e operandos);
   - NewPipe: 10.671 classes, 65.538 métodos — 100% idênticos;
   - Tasks: 25.595 classes, 102.218 métodos — 100% idênticos.
   Total: 60.794 classes e 296.907 métodos, 0 divergências em classes ou métodos.
3. ✅ Fuzz targets (`cargo-fuzz`): `zip`, `axml`, `arsc`, `apk_full`, `dex`;
   CI compila os targets em nightly (execução 24h fora do CI — ver
   `docs/FUZZING.md`).
4. Gate de saída: idêntico ao baksmali nos 3 APKs ✅ (comparador versionado,
   rodando no nightly-compat); fuzz 24h sem crash —
   smoke local limpo, campanha 24h pendente de runner dedicado (não bloqueia
   M2; parsers são fuzz-hardened por construção, Lei nº 1).

## ✅ M2 concluído — rd-vm (2026-10)

1. ✅ Interpretador Dalvik mínimo: dispatch por OPCODE EXATO (tabela canônica
   validada vs baksmali no M1) — move/const/return, aritmética int/long/float/
   double com semântica Java exata (wrapping, saturação, NaN, div por zero →
   ArithmeticException), shifts (contador int mesmo em long — pego em APK
   real), branches/switch (packed+sparse via payload), arrays com bounds,
   iget/iput/sget/sput, new-instance/new-array, invocações
   static/direct/virtual/super com resolução por superclasse, try/catch de
   exceções em QUALQUER instrução, strings (const-string, hashCode spec,
   concat, StringBuilder) e exceções de plataforma materializadas.
2. ✅ Arena heap do piso moto-e5: heap ≤ 256 MB (PRF-06) + teto de 1M objetos;
   OOM é erro tipado `VM_OOM` (Lei 1); arena-por-execução = o "GC" contratual
   do M2. Fuel anti-loop (200M default) e profundidade máxima de pilha.
3. ✅ Critério de saída — **150/150 golden vectors PASS vs execução real**:
   pipeline `golden/vm/` compila casos Java (javac no CI / ecj local), dexa
   com D8 `--min-api 26` e compara `rd vm exec --json` contra a execução
   real na JVM (GoldenRunner via reflexão) — resultado byte-a-byte igual
   (inclusive Float/Double.toString, MIN/-1 wrapping, NaN/Infinity).
4. ✅ Métodos puros de APK real executados e verificados à mão contra o smali:
   `ContainerHelpersKt.idealByteArraySize` (116/20/1048564),
   `idealLongArraySize` (cadeia invoke-static → 126), `IntIntPair.getFirst-impl`
   (empacotamento Kotlin: 1), `ScatterMapKt.loadedCapacity` (9).
5. CLI: `rd vm exec <apk|dex> --class --method --sig [--args] [--json]
   [--fuel/--depth/--heap-mb]` — contrato JSON {status: ok|exception|error}.

## ✅ M3 concluído — framework essencial (2026-10, rounds 1+2)

**Round 1 — núcleo host:**

1. ✅ Activity/Window/View/TextView/Button/LinearLayout/FrameLayout headless como
   classes HOST (`rd-vm::framework`) — estado fora do heap Dalvik, dispatch
   igual ao dos intrinsics.
2. ✅ Handler/Looper/Message com clock virtual determinístico (post/postDelayed
   \+ `advance_clock`); single-thread = UI thread.
3. ✅ Lifecycle (onCreate/onStart/onResume/onPause) dirigido por `launch_app`;
   navegação via `Intent(Context, Class)` + `startActivity` (const-class host).
4. ✅ Touch simulado: hit-test top-down + dispatch de onClick via resolução DEX.
5. ✅ CLI `rd app run` com script do agente (`tap X,Y` · `wait MS` · `dump`) e
   dump textual da árvore (seed do UI dump do M4).
6. ✅ Critério de saída ATINGIDO: app trivial (activity+botão+texto) roda
   ponta a ponta e responde a toques simulados (testes de integração M3).

**Round 2 (M3.2) — LayoutInflater de layout XML real:**

1. ✅ `setContentView(I)` funcional: resid → `@layout/key` (ARSC
   `resolve_name`) → `res/layout/key.xml` (ZIP, fallback configs) →
   `axml::parse` (rd-apk) → árvore de views host recursiva.
2. ✅ Resources injetados na Engine (`Engine::set_resources(Apk)`); o CLI
   `rd app run` abre o APK UMA vez (dex + arsc + layouts do mesmo `Apk`,
   antes lia o zip 3×); `getPackageName` vem do manifest.
3. ✅ Atributos aplicados: `id` (resid → findViewById + dump `@id/nome`),
   `text` (string ou `@string/x` via ARSC), `orientation`,
   `visibility` (0/1/2), `enabled`, `onClick` (método na ACTIVITY),
   `layout_height` de folha com dimensão (dp/sp/px → px, DENSITY 2.0 =
   viewport 360dp); attrs não modelados ignorados com log (RD_FW_DEBUG);
   tags sem host (ImageView/…) falham TIPADAS (INFLATE).
4. ✅ Hierarquia Android BUILTIN no classpath (`builtin_hierarchy`): APKs
   reais não definem android.* no DEX — is_subtype(View/Activity/…) resolve
   sem DEX; dispatch host funciona para views infladas.
5. ✅ `setText(int resId)` + `Activity.getString(I)` resolvem no arsc;
   **bug latente do `findViewById` corrigido** (guard exigia Obj em args[0]
   e devolvia Null SEMPRE — sem cobertura até o M3.2).
6. ✅ Fixtures determinísticos byte a byte (`crates/rd-testsupport/src/apkfix.rs`): ZIP
   STORED + string pool UTF-16 + AXML + ARSC gerados em Rust (sem fixture
   binário commitado); 6 testes de integração M3.2 (inclui DoD XML+toque e
   erros tipados). 187 testes no workspace, clippy limpo, fmt ok, MSRV 1.76 ok.

Na sequência do M3 (M4): render + UI dump rico (`get_ui_tree` com ids
certos); configs específicas (land/locale/density) selecionáveis.

## ⚠️ M4 parcial (2026-10) — rd-render

> **Estado em 2026-11-05 (fim da rodada end-to-end):** continuam abertos
> **três** gaps, e M4 segue ⚠️ parcial:
>
> 1. **Referência Android (≥5 APKs):** não há aparelho nem emulador neste
>    ambiente. A VM não expõe extensões de virtualização (`vmx`/`svm`), então
>    não existe `/dev/kvm` e o emulador x86 não sobe; `modprobe` não existe.
>    Precisa de referências (screenshots + `uiautomator dump`) de um aparelho
>    real ou de um host com KVM.
> 2. **Goldens de regressão de APKs reais:** hoje renderizam 3 (trivial-app
>    fixture; Comprix 1.6.0 — onboarding; F-Droid — só a tela
>    "Fetching app repositories…"). NewPipe e Markor param em `res/hq.xml`
>    (drawable de vetor, NOT_IMPLEMENTED). Os IDs de Calculadora/Clock do
>    Simple Mobile (`com.simplemobiletools.*`) e `org.billthefarmer.clock`
>    retornaram 404 no F-Droid e não entraram.
> 3. **F-Droid sobe só até a primeira tela.** O sync de repositórios
>    (okhttp `ConnectionSpec`) e o Room (driver SQLite do host, precisa de ADR)
>    seguem como bloqueios.
>
> Feito nesta rodada: Round 2 (#538) e bidi (#539).

> **Atualização (2026-11-02, ADR 019 aceito):** o snapshot agora pinta com `tiny-skia` (caminhos anti-aliased) e shapa o texto com `rustybuzz` sobre DejaVu Sans embutida (`crates/rd-render/assets/`). O bidi/RTL (UAX #9) chegou ao snapshot no #539 e à Canvas da VM (`drawText`/`drawTextRun`, com espelhamento L4) em 2026-11; segue sem fidelidade Roboto/Skia. O golden `golden/screens/trivial-app.png` é de regressão, não de referência Android.

1. ✅ **`get_ui_tree` com ids certos**: `Engine::view_tree()` estruturada
   (class/resource-id `package:id/nome`/text/bounds/visibility/enabled/
   clickable/children) + `rd-render::uiautomator_xml` no formato do
   `uiautomator dump` real (GONE excluído, INVISIBLE com bounds — issue #46).
2. ✅ **Screenshot correto**: software renderer determinístico (framebuffer
   RGB 720×1440) + painter por classe/estado (contêiner/texto/botão/borda de
   clickable; INVISIBLE não pinta a subárvore) + encoder PNG sem
   dependências (zlib STORED + crc32/adler32 próprios). Texto com atlas
   DejaVu Sans com shaping `rustybuzz` e raster `tiny-skia` (M4 de 2026-11-02, ADR 019). O atlas de `rd-vm` continua só para a Canvas da VM — agora com reordenação visual UAX #9 e espelhamento L4 (2026-11); o Android real usa skia.

   **NewPipe (2026-11-03, atualização):** `Collections.binarySearch` (PR #506),
   o hierarquia de `InflateException` (#506), o *field hiding* do heap (#506), o
   `TypedArray.getTextArray` sobre arrays do ARSC (#507) e as fábricas
   `javax.net.SocketFactory` (#509) destravaram a cadeia inteira de preferências
   do `App.onCreate`: WorkManager/Room, inflate de `res/xml`, `PreferenceManager`.
   Em seguida veio o `sun.misc.Unsafe`: os intrínsecos liam seus operandos um
   índice acima, então **todo `put` gravava um default e todo CAS respondia
   `false`** — o `ConcurrentHashMap.initTable()` do okhttp girava em falso até
   queimar o fuel dentro do `App.onCreate` (a queima era silenciosa: `VM_FUEL`
   só no fim, ~20 min de CPU). Corrigido, com o modelo de elementos de array
   (`arrayBaseOffset`/`arrayIndexScale`), em `crates/rd-vm/tests/unsafe_cas.rs`.
   Na sequência, `java.util.ResourceBundle.getBundle(String, Locale)`
   (`resbundle.rs`): o `PrettyTime` localiza suas unidades por *class-based
   bundle* (`Resources_pt extends ListResourceBundle`), e os bundles passaram a
   resolver candidato por locale, `getContents()` e `getString`/`containsKey`.
   Com isso o `App.onCreate` do NewPipe executa ~236 métodos DEX (preferências,
   WorkManager, Room, okhttp, PrettyTime), passou pelo canal de notificação
   (o literal nulo do DEX, `Int(0)`, não era aceito pelos setters — corrigido)
   e pelo `EnumSet.of`. O `NoClassDefFoundError: Lj$/util/stream/d7;` (JLS
   12.4.2) foi rastreado com `RD_TRACE_CLINIT=1` até a causa real —
   `java.util.EnumMap` sem modelo — e caiu junto. O endpoint agora é
   `android.webkit.CookieManager.getInstance()` (NewPipe grava cookies do
   YouTube antes de qualquer tela) — modelado em `webkit_cookies.rs`, com
   parse/seleção de cookie por RFC 6265 e 7 testes. Depois dele veio
   `Boolean.getBoolean` (propriedade de sistema) e, **marco desta rodada, o
   `App.onCreate` do NewPipe passou a terminar**: a execução agora entra em
   `org.schabi.newpipe.MainActivity` e para em
   `Context.getDrawable(I)`. Esse ponto foi fechado em parte: cor vira
   `ColorDrawable` e arquivo vira gap estruturado com o caminho resolvido
   (`res/hq.xml`), então o endpoint atual é **rasterizar drawable de vetor** —
   o próximo passo natural é o renderizador de vetores (ADR antes de código).
   Cada um desses passos tem teste próprio
   (`collections_binary_search.rs`, `field_hiding.rs`, `collections_completion.rs`,
   `jnet_socket_factory.rs`) e o e2e `crates/rd-cli/tests/newpipe_oncreate_e2e.rs`
   fixa que os gaps fechados não voltam.
   **F-Droid (`rd app shot golden-apks/org.fdroid.fdroid.apk`) ainda não sobe.** Achados: (a) `SharedPreferencesImpl` não era subtipo de `SharedPreferences` (corrigido nesta rodada, `classpath::builtin_hierarchy`, com teste); (b) próximo bloqueio: `ExceptionInInitializerError` em `okhttp3.ConnectionSpec$Builder.cipherSuites` (\"no cipher suites for cleartext connections\") durante o `<clinit>` de `ConnectionSpec`. O smali mostra o `cipherSuites(String...)` lançando incondicionalmente quando `tls=false`, então o defeito pode estar no caminho de chamada da VM. Não investigado até o fim. NewPipe: `Collections.binarySearch` fora do escopo do M2. Tasks: `entry …` (IO). Por isso o golden usa o fixture `trivial` em vez de um APK real.
  **Atualização (2026-11-03):** o caminho do WorkManager foi destravado em parte (PR #492). O `Room` agora instancia `<DB>_Impl`, e o guard de main thread passa porque `currentThread`/`myLooper` são worker-aware dentro de tasks de Executor inline (teste `executor_inline_task_has_no_looper_outside_main_thread`, que falha com a correção desfeita). O próximo bloqueio é `lateinit property connectionManager has not been initialized` em `RoomDatabase`: o VM não executa `RoomDatabase.init(DatabaseConfiguration)`, e o runtime do Room usado pelo F-Droid (2.8, `RoomConnectionManager` sobre `androidx.sqlite.SQLiteConnection`) precisa de um driver SQLite de host. Escolher esse driver é uma decisão de arquitetura: ADR antes de código.
3. ✅ **CLI**: `rd app dump <apk>` (uiautomator XML | `--text` | `--json`) e
   `rd app shot <apk> --out FILE.png`; ações de script `xml` e `shot FILE`.
4. ✅ Testes e2e contra fixture real: ids/bounds/clickable/text na árvore;
   pixels do PNG (TextView branco / Button cinza / borda / fundo); PNG
   determinístico (mesmo input → mesmos bytes); dump escape XML.
   Round 2 do M4 (issue #47) — ✅ **feito (#538, 2026-11-05)**: seleção de
   recursos por device-config (locale → orientação → densidade → SDK) em
   `rd-apk::arsc` (`DeviceConfig`, `resolve_*_for`), com o dispositivo do VM
   (`Engine::resource_device_config`). Fora dele: qualificadores de tela
   (smallestWidth), `night`, `ldrtl`. **Atualização (2026-11-23):**
   `night`/`notnight` (uiMode@29, bits 0x30) e `ldrtl`/`ldltr`
   (screenLayout@28, bits 0xC0) agora casam, na posição de precedência do
   AOSP (direção do layout entre locale e orientação; night depois da
   orientação); o `Engine::resource_device_config` alimenta night pelo
   `dark_mode` do UiModeManager (`setNightMode` agora troca os recursos
   `values-night` do app) e a direção derivada do locale (idiomas RTL
   habilitam `values-ldrtl`, como o Android por padrão). **Round 3
   (2026-11-23):** qualificadores de tela — `swNNNdp`/`wNNNdp`/`hNNNdp`
   (smallestScreenWidthDp@30, screenWidthDp@32, screenHeightDp@34) e buckets
   `small`/`normal`/`large`/`xlarge` (screenLayout@28, bits 0x0F) com a
   semântica "pelo menos" (a MAIOR entrada que cabe no dispositivo vence); o
   `Engine` deriva sw/w/h do viewport ativo (`viewport_px`/densidade) e o
   bucket pelos cortes modernos (<600 normal · ≥600 large · ≥720 xlarge).
   Restam: aspect (`long`/`notlong`), round e o tipo do uiMode.

   Bidi — ✅ **feito (#539, 2026-11-05)**: `text_in_box` shapeia por segmento
   visual UAX #9 (`unicode-bidi`). Alinhamento RTL de layout fica fora.
   **Atualização (2026-11):** a Canvas da VM (`drawText`/`drawTextRun` sobre o
   atlas, `rd-vm/src/bidi.rs`) também reordena por UAX #9, honra o `isRtl`
   explícito do `drawTextRun` e espelha pares direcionais (regra L4) nesse
   caminho. **Correção (2026-11-23):** o espelhamento de pares em RTL também
   já funcionava no snapshot — o `rustybuzz` aplica a regra L4 durante o
   shaping (`rotate_chars`, tabela `unicode_bidi_mirroring` Unicode 16,
   quando a fonte tem o glifo); a nota anterior ("espelhamento … ficam
   fora") estava errada. Os dois caminhos cobrem UAX #9 + L4. Resta aberto:
   alinhamento RTL de layout (gravity START/END).

## ✅ M6 concluído — executor de testes (2026-10)

1. ✅ **`rd test <suite.json>`** (TST-01): suíte JSON → resumo humano + **JUnit XML**
   (`--junit`) + `--json`. Exit: `0` tudo passou · `1` houve falha · `64` suíte inválida/IO.
   Formato e regras em [`suite-format.md`](suite-format.md).
2. ✅ **Núcleo em `rd-agent::suite`**: validação antes de executar (`INVALID_SUITE`),
   uma sessão de agente nova por cenário (isolamento), parada na primeira falha,
   `expect: "ok"` ou `"error:CODIGO"` (código estável exato).
3. ✅ **Asserção reprovada conta como falha.** As tools `assert_*` e `wait_for` respondem
   sucesso na chamada com `"ok": false`/`"found": false`; o executor trata isso como falha.
   Sem essa regra, toda asserção errada passaria em verde (achado do próprio teste e2e).
4. ✅ **compat-matrix automatizada** (`cargo xtask compat-report`):
   - status das fases lido de `docs/ROADMAP.md` (a lista fixa estava defasada: M4/M5 aparecia ⬜);
   - guarda de drift: crate nova em `crates/` sem linha na tabela quebra o relatório;
   - seção "Suítes automatizadas" gerada a partir de `tests/suites/*.json`.
5. ✅ **CI**: o job Rust roda `rd test tests/suites/contract-no-app.json` (sem APK) e
   gera o JUnit XML. O job de docs continua exigindo o placar sincronizado.
6. Testes: +12 unitários em `rd-agent::suite`, +4 e2e do binário (`rd-cli/tests/test_cli.rs`:
   passa+JUnit, asserção errada → exit 1, suíte inválida → 64, arquivo ausente → 64),
   +4 do `xtask` (fases do ROADMAP, guarda de crates, contagem de suítes).

**Fora do M6:** nada pendente — todos os adiamentos foram entregues
(get_api_usage, timeout por passo, retries/hooks AG-07 e get_coverage abaixo).

## ✅ Adiados do M6 concluídos

### `get_api_usage` (AG-09, metade estática)

1. ✅ **Tool MCP `get_api_usage [--package]`**: análise ESTÁTICA dos DEX do app
   instalado — tipos `android.*` referenciados (`method_ids`/`field_ids`/
   superclass/interfaces), métodos por classe e contagem por domínio
   (`android.app`, `android.view`, …). Sem app/package → erro tipado.
2. ✅ Escopo honesto no resultado (`analysis: "static-dex-references"`): é o
   que o app REFERENCIA, não coverage de execução — a metade dinâmica veio
   na sequência (`get_coverage`, abaixo).
3. Testes: unidade do scan (rd-agent::api_usage) + tool MCP (fixture:
   Activity/setContentView presentes; NO_APP e PACKAGE_NOT_INSTALLED tipados).
4. Catálogo: 30 → 31 tools (README, `--describe-tools`, `docs/mcp-tools.md`
   regenerada; testes do issue #74 travam a convergência).

### Timeout por passo no executor de suítes

1. ✅ Campo opcional `timeout_ms` (inteiro > 0) por passo da suíte: orçamento
   de wall-clock. É MEDIÇÃO, não preempção: a chamada completa e o executor
   reprova o passo com o código estável `STEP_TIMEOUT` se o teto estourar
   (vale mesmo com `expect: "error:…"`); passos seguintes são pulados.
2. ✅ Validação antes de executar: `timeout_ms` ausente = sem teto; `0`,
   negativo ou não numérico → `INVALID_SUITE` (exit 64).
3. ✅ `docs/suite-format.md` (campo + regra 7) e módulo `rd-agent::suite`
   documentados; testes de parse + execução com APK real (estouro falha e
   pula o resto; orçamento folgado passa).

### `run_scenario` com retries e hooks (AG-07)

1. ✅ **Hooks por cenário**: `setup` (roda antes dos passos; falha aborta o
   cenário — passos e teardown viram `SKIP`) e `teardown` (roda depois dos
   passos MESMO se falharem — limpeza garantida, best-effort; falha no
   teardown reprova o cenário). Mesma gramática de passo (`expect`,
   `timeout_ms`, `retries`); JUnit marca a fase (`[setup 0]`, `[teardown 1]`).
2. ✅ **Retries por passo**: `retries: N` (inteiro ≥ 0, padrão 0) = N
   tentativas extras após falha (erro inesperado, asserção ou `STEP_TIMEOUT`);
   a primeira que passa encerra; tempo = soma das tentativas; log da última;
   `attempts` anotado no JUnit.
3. ✅ Validação antes de executar: `retries` negativo/fracionário/texto e
   hooks que não são listas → `INVALID_SUITE` (exit 64).
4. ✅ Docs: `docs/suite-format.md` (campos, exemplo, regras 8-9) e módulo
   `rd-agent::suite`; 8 testes novos (parse, ordem dos hooks, teardown após
   falha, setup abortando, retries, curto-circuito, JUnit).

### `get_coverage` (AG-09, metade dinâmica)

1. ✅ **Instrumentação no interpretador (rd-vm)**: `Engine::call` é o funil
   único de todo corpo DEX executado — registra `(dex_idx, method_idx)` num
   conjunto de cobertura; `coverage_snapshot()` enumera o classpath e devolve
   totais por classe. Denominador honesto: só métodos com corpo
   (`code_off != 0`); abstract/native e classes host (framework/intrinsics)
   ficam fora.
2. ✅ **Tool MCP `get_coverage`** (32ª tool): exige app lançado
   (`NOT_RUNNING` senão); responde `{package, analysis:
   "method-entry-instrumentation", classes_total, methods_total,
   methods_executed, coverage_pct, classes[]}`. A contagem é do processo
   atual — relançar o app zera (arena-por-execução, M2).
3. ✅ Testes: rd-vm (snapshot conta corpos executados; abstract fora do
   denominador) + MCP (NO_APP→NOT_RUNNING, instalado sem launch→NOT_RUNNING,
   app lançado→onCreate/`<clinit>` contabilizados, pct coerente).
4. ✅ Catálogo: 31 → 32 tools (README, docs/mcp-tools.md regenerada, asserts
   de contagem).

## 🟡 M7 em andamento — passo 1: gate de performance (2026-10)

1. ✅ **`rd perf <apk> [--device moto-e5] [--runs N] [--json]`** (PRF-06):
   mede `launch → primeiro frame` (frame = render do view tree via `screenshot`)
   em dois regimes — **cold** (`AgentSession` nova por execução; registro do APK
   fora do cronômetro) e **warm** (relançamento na mesma sessão). CPU por thread
   via `/proc/self/task/*/schedstat`; RSS de pico via `VmHWM`. Exit `0` orçamentos
   ok · `1` orçamento falhou ou erro de execução (`PERF_FAILED`).
2. ✅ **Orçamentos do perfil `moto-e5`** (Apêndice A2): startup cold emulado
   `< 2000 ms` (DoD do M7) · RSS de pico `≤ 1024 MB` (ADR 015) (falha fechado fora do
   Linux) · heap do app `≤ 256 MB` (marca d'água da arena da VM,
   `runtime_health.heap_peak_bytes`, lida fora do cronômetro).
3. ✅ **Gate de CI**: `crates/rd-cli/tests/perf_cli.rs` roda o binário sobre o
   APK do fixture e exige `pass: true` — primeiro gate de performance bloqueante.
4. ✅ `rd-testsupport::trivial_app`: builder do app trivial movido de
   `mcp_cli.rs` para fixture compartilhado (MCP e perf usam os mesmos bytes).
5. Medição local (host de desenvolvimento, 3 execuções): cold p50 ≈ 1244 ms
   emulados, máximo ≈ 1510 ms; RSS de pico ≈ 27 MB. Tempo emulado =
   `host_ms / cpu_single_thread_factor` (moto-e5 = 0.25 ⇒ ×4) — **estimativa**:
   o fator não modela cache, IO, GPU nem o quota de 1 core.
6. ✅ **Regime warm real**: `tool_launch` reutiliza o processo (Engine) quando
   o package já está em execução — sem re-parse do DEX (`ensure_initialized`
   idempotente, `<clinit>` não repete); o resultado do launch traz `warm`.
   install/clear/remove continuam matando o processo (launch seguinte é frio).

7. ✅ **Medição do heap do app**: `rd-vm::Heap` acompanha a marca d'água
   (`peak()`, maior `used` observado); o `runtime_health` expõe
   `heap_peak_bytes`; o `rd perf` lê o pico após o primeiro frame (fora do
   cronômetro), reporta `app_heap_peak_mb` e avalia o orçamento
   `app_heap_peak ≤ ram_app_heap_mb` (falha fechado se não medido).

**Pendente para fechar o M7 (DoD):** ~~gate golden~~ — **evidência contínua no
CI e na release (2026-11-23)**: `golden-apks/perf-gate.sh` roda `rd perf` no
primftpd 8.2 (pinned por versionCode + SHA-256, cache em
`golden-apks/cache/`) contra os budgets moto-e5, no job `golden-perf` do CI e
no `release.yml` (`RD_BIN` mede o binário all-features da tag; tags
anteriores ao script pulam com notice). **Bloqueante exige decisão do dono**:
o orçamento de startup de 1500 ms (ADR 008 Stage 5) foi calibrado no app
trivial (p50 ~1330); o primftpd real no runner compartilhado mede p50 1398 /
máx 1504 ms — dentro do ruído daquele orçamento. Opções: orçamento por APK,
o DoD de 2000 ms para APKs reais, ou semântica p50. Medições: sandbox local
cold máx 1294/1500 ms · RSS 90/1024 MB · heap 3,5/256 MB; runner CI cold
[1504, 1398, 1350] ms · warm [412, 407, 409] ms (estimativas emuladas).
Resta também: medição em Moto E5 real.

## 🔎 M8 sondagem — compat real, primeiro app (2026-10)

Sondagem com APK real dentro do piso (sem commit de binário — GH-05;
`golden-apks/fetch.sh org.primftpd`):

- **App**: `org.primftpd` 8.2 (primitive ftpd, OSS) — minSdk 26 (**piso OK**),
  target/compile 36, 11 MB, 5 DEX, 21 componentes, Kotlin/AndroidX, assinatura
  v1+v2+v3.
- ✅ **`rd inspect`**: completo (componentes, permissões 5 auto/2 runtime/1
  special, features, LAUNCHER `MainTabsActivity` + alias leanback).
- ✅ **`install` via MCP**: registrado na sessão com classificação de
  permissões correta.
- ✅ **`AtomicReference` host (entregue nesta rodada)**: o launch parava em
  `AtomicReference.<init>(Object)` NOT_FOUND; agora `<init>/get/set/getAndSet/
  compareAndSet/weakCompareAndSet/compareAndExchange` são intrínsecos (estado
  em campo de heap; CAS por identidade de referência; VM single-threaded ⇒
  CAS exato). Verificado no app real: o gap seguinte mudou.
- ✅ **Coleções `java.util` host (entregue nesta rodada)**: o gap seguinte
  era `java.util.WeakHashMap.<init>()V`. Agora `HashMap`/`WeakHashMap`
  (put/get/remove/containsKey/containsValue/size/isEmpty/clear + ctors) e
  `ArrayList`/`LinkedList` (add/add(i)/get/set/remove(i)/remove(obj)/
  contains/indexOf/size/isEmpty/clear) são intrínsecos com estado em
  `HostObj::Map/List`. Igualdade Java nas chaves/elementos: String por
  conteúdo, boxes por valor, senão identidade (equals de usuário NÃO é
  consultado — limitação documentada). Sem GC na arena ⇒ WeakHashMap ≡
  HashMap. Sem iteradores/entrySet/keySet ainda — catálogo `compat_gaps`
  atualizado para `partial`.
- ✅ **`java.lang.Enum` host (entregue nesta rodada)**: terceiro gap do
  launch (`ExceptionInInitializerError` → `Enum.<init>(String,int)`).
  `<init>`/`name`/`ordinal`/`toString` (default = name) são intrínsecos com
  estado nos campos de heap `name`/`ordinal`. Dispatch pela classe DECLARANTE
  do method ref (`call_instance_intrinsic_mref`): a super-chamada `Enum.*`
  cai no host, mas o construtor da classe de enum do app (código DEX) NÃO é
  sequestrado; `toString` só é default quando ninguém na cadeia DEX o
  declara. `values()`/`valueOf()` são estáticos sintéticos do app — rodam
  normal no interpretador.
- ✅ **Família `java.lang.ref` host (entregue nesta rodada)**: quarto gap do
  launch (`WeakReference.<init>(Object)`). `WeakReference`/`SoftReference`:
  `<init>()V`/`(Object)V`/`(Object,ReferenceQueue)V` (fila ignorada),
  `get`/`clear` — estado no campo de heap `referent`; dispatch pela classe
  declarante do method ref (super-chamada de subclasse cai no host; construtor
  da subclasse segue para o DEX) e `get`/`clear` só sem declaração na cadeia
  DEX (override de usuário vence). `ReferenceQueue`: `poll`/`remove` →
  `null` (sem GC nada é enfileirado; na JVM real `remove()` bloqueia — aqui a
  fila está permanentemente vazia, resposta honesta). Sem GC na arena ⇒
  referent vive até `clear()` (limitação documentada, mesma política do
  WeakHashMap).
- ✅ **`AtomicReferenceFieldUpdater` host (entregue nesta rodada)**: quinto
  gap (`newUpdater(Class,Class,String)` — antes `NOT_IMPLEMENTED` tipado do
  catch-all `Ljava/`). `newUpdater` captura o NOME do campo (classes são
  ignoradas: sem access check; `volatile` não se aplica a VM single-thread)
  e devolve updater host; `get`/`set`/`getAndSet`/`compareAndSet`/
  `weakCompareAndSet` operam via `get_field`/`put_field` no alvo (CAS por
  identidade de referência; alvo null → NPE materializado).
- ✅ **`java.util.concurrent` host (entregue nesta rodada)**: sexto gap
  (`CopyOnWriteArraySet.<init>`). `CopyOnWriteArraySet` vira Set host
  (mesmo estado `List`, add DEDUPLICA por igualdade Java e devolve false
  se já presente); `CopyOnWriteArrayList` ≡ `ArrayList`. VM single-threaded
  ⇒ cópia-em-escrita é irrelevante. **Bug real corrigido no caminho**:
  `check-cast COWSet → java/util/Set` estourava `ClassCastException` — as
  tabelas `builtin_hierarchy`/`builtin_interfaces` do `is_subtype` não
  conheciam as classes host do M8 (coleções/atomic/ref/Enum); agora têm
  cadeias de classe e closures de interface completas (List/Set →
  Collection → Iterable etc.).
- ✅ **`LinkedHashMap` host (entregue nesta rodada)**: sétimo gap
  (`<init>()V`) — entra na guarda do Map (métodos essenciais ≡ HashMap;
  ordem de iteração NÃO garantida, documentado) e na hierarquia
  (`LinkedHashMap <: HashMap <: AbstractMap`, iface `Map`). Com isso o
  launch real atravessa TODO o grupo java.util que era gap.
- ✅ **`android.os.SystemClock` host (entregue nesta rodada)**: oitavo gap
  (`uptimeMillis()J`) — família nova (framework Android). Relógio é o
  **virtual determinístico** da VM (`HostState.clock_ms`, o mesmo que
  alimenta `postDelayed`/`advance_clock`): `uptimeMillis`,
  `elapsedRealtime`, `elapsedRealtimeNanos` (×1e6) e
  `currentThreadTimeMillis` leem o clock; `sleep(J)V` o **avança e drena o
  Looper** (callbacks agendados disparam — consistente com o contrato do
  tempo da VM; nada de tempo de parede ⇒ testes reprodutíveis).
- ✅ **`AtomicInteger` host (entregue nesta rodada)**: nono gap
  (`<init>()V`). Mesmo padrão do `AtomicReference` (campo de heap `value`):
  `<init>()V`/`(I)V`, `get`/`set`/`getAndSet`, `compareAndSet`/
  `weakCompareAndSet` (exatos — VM single-threaded),
  `incrementAndGet`/`decrementAndGet`/`getAndIncrement`/`getAndDecrement`/
  `addAndGet`/`getAndAdd` com overflow **wrapping** (semântica Java),
  conversões `Number` (`intValue`/`longValue`/`floatValue`/`doubleValue`) e
  `toString`; hierarquia `AtomicInteger <: Number <: Object` + `Serializable`.
- ✅ **`Executors`/`ExecutorService` host (entregue nesta rodada)**: décimo
  gap (`newFixedThreadPool(I,ThreadFactory)`). VM é single-threaded ⇒
  substituto honesto: `newFixedThreadPool`/`newSingleThreadExecutor`/
  `newCachedThreadPool` (com/sem ThreadFactory — ambos ignorados, como o
  tamanho do pool) devolvem executor host que roda `Runnable`/`Callable`
  **inline/síncrono** (determinístico; `execute`, `submit` ×3 sobrecargas);
  `submit` devolve `Future` **já completado** (`get`/`get(J,TimeUnit)`/
  `isDone`=true/`isCancelled`=false/`cancel`=false); `shutdown`/
  `shutdownNow` (lista vazia — nada pendente)/`isShutdown`/`isTerminated`.
  Desvio documentado: exceções do Runnable **propagam imediatamente** (em
  Java seriam capturadas no Future). `ExecutorService <: Executor` na
  hierarquia builtin.
- ✅ **`Looper.getThread`/`Thread` host (entregue nesta rodada)**: décimo
  primeiro gap. VM single-threaded ⇒ UMA thread sintética **"main"** (lazy,
  como o Looper): `Looper.getThread()` (framework) e
  `Thread.currentThread()` (intrinsics) devolvem sempre a mesma referência;
  `getName`="main", `getId`=1L, `threadId`=1, `isDaemon`=false,
  `isAlive`=true, `setName` ignorado, `toString`="Thread[main,1,main]";
  `Thread.sleep(J)V`/`(JI)V` avançam o relógio virtual (≡ SystemClock.sleep;
  ms<0 ignorado), `yield()` é no-op. Hierarquia: `Thread <: Object` +
  implements `Runnable`. `start()`/`interrupt()` seguem fora (não sondados).
- ✅ **`Enum.compareTo` + herança por enums do app (entregue nesta rodada)**:
  décimo segundo gap (`Lifecycle$State.compareTo(Ljava/lang/Enum;)I` — enum
  do APP/DEX herda métodos do `Enum` host, que não tem DEX ⇒ resolução
  falhava quando o method ref declara a SUBCLASSE). Fallback por subtipagem:
  `recv <: Enum` e ninguém na cadeia DEX declara `(name,sig)` → intrínseco
  host (`name`/`ordinal`/`toString`/`compareTo`); override de usuário vence
  (resolve `Some`). `compareTo` = diferença de ordinais com `wrapping_sub`
  (comportamento documentado da JDK); `compareTo(null)` → NPE materializado.
- ✅ **Views + iteradores host (entregue nesta rodada)**: décimo terceiro gap
  (`LinkedHashMap.entrySet`). `entrySet`/`keySet`/`values` devolvem view
  **snapshot** (classe `HashSet` host com cadeia `AbstractSet`; em Java a
  view é viva — desvio documentado) em **ordem de inserção** (estado Map é
  `Vec`); `Map.Entry` host com `getKey`/`getValue`/`setValue` (devolve o
  anterior; não propaga ao Map). `iterator()` para List/Set/views →
  `Iterator` host (`HostObj::Iter`, cursor sobre snapshot): `hasNext`/`next`
  (`NoSuchElementException` quando esgota)/`remove`
  (`UnsupportedOperationException`).
- ✅ **Bug pré-existente corrigido no caminho (achado pelo app real)**:
  `builtin_hierarchy` apontava a cadeia de `Activity` para
  `Ljava/content/Context;` — **typo** de `Landroid/content/Context;` sem
  cobertura de teste até o primftpd exigir check-cast
  `MainTabsActivity → Context` (CCE espúrio). Corrigido + teste
  `android_activity_is_android_context`.
- ✅ **`Collections.synchronized*` (entregue nesta rodada)**: décimo quarto
  gap (`synchronizedMap(Map)`). VM single-threaded ⇒ sincronização é no-op:
  o wrapper devolve a PRÓPRIA coleção (identidade) — `synchronizedMap`/
  `SortedMap`/`List`/`Set`/`SortedSet`/`Collection`; null → NPE
  materializado. `unmodifiable*`/`empty*`/`singleton*` seguem fora (não
  sondados — sem especulação).
- ✅ **`ArrayDeque` host (entregue nesta rodada)**: décimo quinto gap
  (`<init>()V`). Deque sobre o estado `List` (frente = índice 0):
  `addFirst`/`addLast`/`offerFirst`/`offerLast`/`push`/`pop`/`add`/`offer`,
  `removeFirst`/`removeLast`/`pollFirst`/`pollLast`/`getFirst`/`getLast`/
  `peekFirst`/`peekLast`, `remove`/`removeFirstOccurrence`/
  `removeLastOccurrence`, `contains`/`size`/`isEmpty`/`clear` + `iterator`
  (frente→fundo). Semântica JDK: **null rejeitado** (NPE); vazio em
  get/remove/pop → `NoSuchElementException`; poll/peek → null. Hierarquia:
  `ArrayDeque <: AbstractCollection` + `Deque`/`Queue`/`Collection`/
  `Iterable`.
- ✅ **`Object.getClass` + `Class` host (entregue nesta rodada)**: décimo
  sexto gap (`MainTabsActivity.getClass()`). `getClass` é **final** ⇒
  captura irrestrita é correta; devolve o objeto `Class` **canônico** por
  descritor (lazy, identidade estável — `a.getClass() == a.getClass()`).
  Estado: campo de heap `class_name` (descritor). Métodos: `getName`
  (descritor → binário: `Lcom/x/Y;` → `com.x.Y`; arrays mantêm `[I`),
  `getSimpleName` (descarta pacote e classe externa: `La/b/C$D;` → `D`),
  `toString` (`class <nome>`); guarda defensiva: só sem declaração DEX.
- ✅ **`ConcurrentHashMap` host (entregue nesta rodada)**: décimo sétimo gap
  (`<init>()V`). Single-threaded ⇒ mesmo estado/métodos do HashMap host
  (guarda estendida; entrySet/views funcionam). Hierarquia JDK correta:
  **não** estende `HashMap` (`AbstractMap` direto) + interfaces
  `Map`/`ConcurrentMap`/`Cloneable`/`Serializable`.
- ✅ **`LinkedBlockingQueue` host (entregue nesta rodada)**: décimo oitavo
  gap (`<init>()V`). FIFO unbounded sobre o estado `List` (capacidade
  ignorada — default da JDK; `remainingCapacity` = `Integer.MAX_VALUE`):
  `offer`/`add`/`put`/`poll()`/`peek`/`element`/`remove`/`contains`/`size`/
  `isEmpty`/`clear`; null rejeitado (NPE, como na JDK). **Bloqueantes
  fail-fast** (substituto honesto): `take`/`poll(J,TimeUnit)` com fila vazia
  → `IllegalStateException` materializado — bloquear sem outra thread seria
  deadlock; falha visível > pendurar. Hierarquia: `AbstractQueue →
  AbstractCollection` + `BlockingQueue`/`Queue`/`Collection`/`Serializable`.
- ✅ **`ThreadLocal`/`InheritableThreadLocal` host (entregue nesta rodada)**:
  décimo nono e vigésimo gaps (`<init>()V` de ambos). Single-threaded ⇒ um
  valor por instância (campos de heap `tl_value`+`tl_set`): `get` chama
  `initialValue()` via resolução DEX na primeira leitura e memoiza (como na
  JDK); `set`/`remove`; `<init>` só quando o mref declara a classe host
  (ctor de subclasse segue o DEX); get/set/remove por subtipagem e só sem
  declaração DEX (override vence). `InheritableThreadLocal` comporta-se
  igual (herdar entre threads não se aplica). `withInitial(Supplier)` fora
  (não sondado).
- ✅ **`System.getProperty` host (entregue nesta rodada)**: vigésimo primeiro
  gap. Tabela de propriedades coerente com a VM (os.name=Linux,
  os.arch=arm64-v8a, line.separator=LF real, file/path.separator,
  java.io.tmpdir, user.dir/language/region/timezone, java.vm.*,
  file.encoding=UTF-8, http.agent…); chave desconhecida → **null**
  (semântica JDK); variante `(key, def)` devolve **def**; key null → NPE
  materializado. `getProperties()` (Properties completo) fora — não sondado.
- ✅ **`Class.getClassLoader` host (entregue nesta rodada)**: vigésimo
  segundo gap. ClassLoader **canônico por VM** (lazy, identidade estável —
  qualquer classe devolve o mesmo objeto; runtime single-classloader, a
  distinção bootstrap=null do Java não se aplica). `ClassLoader <: Object`.
  `loadClass` fora (não sondado).
- ✅ **`System.getSecurityManager` (entregue nesta rodada)**: vigésimo
  terceiro gap. Android não tem SecurityManager (deprecated na JDK; APIs de
  segurança são no-op) ⇒ sempre **null** — semântica correta, uma linha.
- ✅ **`java.util.ServiceLoader` host (entregue nesta rodada)**: vigésimo
  quarto gap. `load(Class)` e `load(Class,ClassLoader)` criam um loader que
  implementa `Iterable`; `iterator()` devolve um `Iterator` **vazio**. A VM
  ainda não varre `META-INF/services` do APK, portanto não inventa providers:
  `hasNext()` é falso e `next()` materializa `NoSuchElementException`. `service`
  null preserva `NullPointerException`; `ClassLoader` null (bootstrap) é aceito.
- ✅ **`java.util.LinkedHashSet` host (entregue nesta rodada)**: vigésimo
  quinto gap. `<init>()`, `add`/`remove`/`contains`/`size`/`isEmpty`/`clear` e
  `iterator()` reutilizam o Set host; o `Vec` preserva a ordem de inserção e
  remover+re-adicionar desloca o elemento para o fim. A hierarquia real
  `LinkedHashSet → HashSet → AbstractSet` e interfaces Set/Collection/Iterable
  são conhecidas pelo classpath. Construtores com capacity/Collection seguem
  fora até uma sondagem exigir.
- ✅ **`ClassLoader.getResources(String)` + `java.util.Enumeration` host
  (entregue nesta rodada)**: vigésimo sexto gap. `getResources` nunca devolve
  null (contrato JDK): retorna uma `Enumeration` host **vazia** — o runtime
  ainda não enumera entries do APK como recursos de classpath e não varre
  `META-INF/services`, logo não inventa recursos. `name` null materializa NPE
  (`Objects.requireNonNull` da JDK 9+). A `Enumeration` reutiliza o cursor do
  Iterator host com os nomes legados: `hasMoreElements()` é falso e
  `nextElement()` materializa `NoSuchElementException`.
- ✅ **`ArrayList.<init>(Ljava/util/Collection;)V` host (entregue nesta
  rodada)**: vigésimo sétimo gap. A cópia é um **snapshot** dos elementos na
  ordem do iterador da fonte host (ArrayList admite duplicatas — dedup fica a
  cargo da fonte; depois da cópia não há aliasing: mutar a fonte não toca a
  lista). Fonte null materializa NPE (`c.toArray()` na JDK); coleção do app
  sem estado host recebe erro tipado `VM_TYPE_ERROR` em vez de cópia
  silenciosamente vazia/errada. O mesmo construtor vale para
  `LinkedList`/`CopyOnWriteArrayList` via o helper compartilhado.
- ✅ **`LinkedBlockingQueue.drainTo` host (entregue nesta rodada)**: vigésimo
  oitavo gap. `drainTo(Collection)` e `drainTo(Collection,int)` drenam até
  `maxElements` (ou tudo) **na ordem FIFO** para o destino, respeitando a
  semântica de `add` dele (Set deduplica — como na JDK, que chama `c.add(e)`);
  o retorno conta os **retirados** da fila. Contratos JDK honrados: destino
  null → NPE, `drainTo(this)` → `IllegalArgumentException`, `maxElements`
  ≤ 0 → 0. Destino fora da superfície de Collection host (coleção do app) →
  `VM_TYPE_ERROR` tipado em vez de perda silenciosa; destino host ganha
  lazy-init como os demais intrínsecos.
- ✅ **`Activity.getFragmentManager()` host (entregue nesta rodada)**: vigésimo
  nono gap e o **primeiro em `android.app`** — o app completou o bootstrap
  `java.util` e entrou no framework. Devolve o `FragmentManager` **canônico**
  por VM (lazy, identidade estável — mesmo objeto em chamadas repetidas, como
  no Android real por Activity; o runtime executa uma activity por vez).
  O estado de fragments (back stack/transações) ainda não existe: métodos do
  FM seguem sendo sondados um a um.
- ✅ **`FragmentManager.findFragmentByTag`/`findFragmentById` host (entregue
  nesta rodada)**: trigésimo gap. Enquanto não há transações committadas, a
  resposta é **`null`** — contrato Android para fragment não encontrado (tag
  null também devolve null, como na `FragmentManagerImpl`). Nada de
  `NOT_IMPLEMENTED` para o caso vazio.
- ✅ **`FragmentManager.beginTransaction` + `FragmentTransaction` host
  (entregue nesta rodada)**: trigésimo primeiro gap. `beginTransaction()`
  devolve uma transação nova por chamada; `add`/`replace`/`remove` são
  fluentes e gravam **ops pendentes**; `commit`/`commitAllowingStateLoss`
  aplicam no registro de fragments da VM — com validação **antes** de mutar
  (nada de aplicação parcial: `Add` de fragment já registrada →
  `IllegalStateException`; 2º commit ou uso pós-commit → ISE; fragment null →
  NPE — a AOSP dereferencia a fragment). `commit` devolve id opaco `0` (sem
  back stack/animations/lifecycle DEX no host — documentado). A partir daí
  `findFragmentByTag`/`findFragmentById` consultam o registro (a última
  registrada vence; `containerViewId` 0 = sem container, nunca casa).
- ✅ **`Fragment.<init>()V` host (entregue nesta rodada)**: trigésimo segundo
  gap. A classe de fragment do app chama o ctor do super via `invokespecial`;
  o host não tem estado de construção, então é no-op — mesmo padrão de
  `Activity`/`Application`/`Context`. `Fragment <: Object` na hierarquia.
- ✅ **`FragmentManager.executePendingTransactions()` host (entregue nesta
  rodada)**: trigésimo terceiro gap. No host o `commit` aplica
  **sincronamente** — não existe fila pendente, logo a resposta honesta é
  `false` (AOSP: "nothing was executed"). Nunca `NOT_IMPLEMENTED`.
- ✅ **`array.clone()` host (entregue nesta rodada)**: trigésimo quarto gap.
  Arrays são `Cloneable` (JLS 10.7) e o clone é **shallow copy**: novo objeto
  com o mesmo descritor/`ElemKind` e as mesmas referências de elementos
  (mutação estrutural no clone não toca o original). Cobre o rastro clássico
  de `values()`/`$VALUES.clone()` de enums — ex.:
  `[Landroidx/lifecycle/Lifecycle$Event;->clone()`. Na mesma rodada,
  correção de semântica relacionada: `Enum.clone()` materializa
  `CloneNotSupportedException` capturável (é `final` na JDK/libcore e sempre
  lança — nunca copia).
- ✅ **Observabilidade: stack trace Java opt-in (entregue nesta rodada) —
  `VmConfig::exception_trace` + `rd app run --trace`**. Exceções Java não
  capturadas anotam `\n  at classe->metodo(proto)` por frame ao desempilhar
  (estilo JVM, innermost-first). Default OFF: nenhuma saída existente muda
  (golden vectors seguem byte-idênticos; `rd vm exec` intocado). Resultado
  real: o NPE pós-bootstrap do `org.primftpd` foi localizado em
  `androidx.fragment.app.FragmentManager.dispatchCreate()V` ←
  `FragmentController` ← `FragmentActivity.onCreate` ←
  `MainTabsActivity.onCreate` — ou seja, o app usa **androidx FragmentActivity**
  e o call site do receiver null já está identificado.
- ✅ **Semântica DEX de invokes corrigida (rodada seguinte, 36º/37º gaps) —
  tipos de bug mais profundos que os gaps declarativos de API:**  
  (1) **`invoke-super` começava a busca em `super(mref.class)`** — semântica
  DEX correta: inicia na **super da classe que declara o frame** (Dalvik).
  No launch isso pulava `androidx/activity/ComponentActivity.onCreate` inteiro
  → `dispatchOnContextAvailable` nunca rodava → `attachHost` nunca rodava →
  `mNonConfig` null → o NPE acima. `Engine::call` agora calcula
  `frame_super` do `ClassDef` do frame e o interp o usa como ponto de
  partida.  
  (2) **Variantes `/range` de invoke-virtual (0x74) e invoke-direct (0x76)
  estavam TROCADAS**: `invoke-virtual/range` despachava NÃO-virtualmente
  (classe declarada) e `invoke-direct/range` despachava VIRTUALMENTE —
  fazendo o ctor Kotlin de lambda `FunctionReferenceImpl.<init> →
  super(2, receiver, …)` (objeto de `OnBackPressedDispatcher.addCallback`)
  re-executar o próprio `<init>` em **recursão infinita** (VM_STACK_OVERFLOW
  a 512; abort nativo com pilha padrão). Máscaras corrigidas conforme o spec
  Dalvik (0x70/0x76 = direct).  
  (3) **`<init>()V` de coleções abstratas host no-op** (37º): classe DEX
  estendendo Diretamente `java.util.AbstractList` e cia. chama `super()` via
  invoke-direct; antes caía em NOT_FOUND (tipos de classe host sem bucket
  java.util triviais). Testes: 3 regressões em `vm_exec`
  (super-do-frame, range-direct/virtual, subclasse-DEX-de-AbstractList).
  Resultado real: o launch sai do NPE e do overflow e para no próximo gap
  **`Activity.getApplication()`** (NOT_FOUND tipado, sem exception).
- ✅ **`Activity.getApplication()`/`Context.getApplicationContext()` → Application
  canônica por VM (entregue nesta rodada, 38º/39º gaps reais)**: o launch cria a
  Application do `android:name` do manifest (com fallback DEFAULT do AOSP — classe
  ausente no DEX → `Landroid/app/Application;`), roda `<init>`/`onCreate` DEX dela
  ANTES do da activity e devolve SEMPRE a mesma instância; mref pela classe do app
  (ex.: `MainTabsActivity`) coberto em `call_instance_intrinsic_mref` e mref
  `Landroid/...` no framework. Wiring: CLI `app run` e MCP `tool_launch` injetam
  o descritor do manifest (`set_application_class`). Teste: ordem
  Application.onCreate(41)→Activity.onCreate(42); canônica; contexto ≡ aplicação.
- ✅ **Cadeia `java.util.Collections` do `LogController` (entregue nesta rodada,
  40º–43º gaps reais):** `unmodifiableMap`/`unmodifiableSet`/`singletonList` host —
  views imutáveis de SNAPSHOT em classes-marcadoras do JDK
  (`Collections$UnmodifiableMap/$UnmodifiableSet/$SingletonList`): leituras
  delegam (get/size/contains/…); mutações → `UnsupportedOperationException`
  tipada como na JDK; null → NPE; coleção do app sem estado host →
  `VM_TYPE_ERROR` tipado (não itera/instancia surpresa); `HashSet.<init>(Collection)`
  com snapshot dedup na ordem do iterador. Desvio documentado: snapshot ≠ view
  live (as mutações da fonte após a criação não refletem — já o regime de
  synchronized*); instanciador de provider usa ctor acessível sem classe pai implícita.
- ✅ **`SharedPreferences` padrão host (entregue nesta rodada, 44º gap real):**
  `PreferenceManager.getDefaultSharedPreferences(Context)` devolve o objeto
  canônico `Landroid/content/SharedPreferencesImpl;` (AOSP) — prefs começam
  VAZIAS e não persistem em arquivo nesta milestone (getXxx → default da
  chamada; contains → false; key null → NPE do AOSP). `edit()/apply/commit`
  seguem fora (falta tipada na sondagem seguinte se o app escrever prefs).
- ✅ **Descoberta real de `ServiceLoader` via `META-INF/services` (entregue
  nesta rodada, 45º gap real — slf4j 2.x do primftpd):** `load(Class
  [,ClassLoader])` lê `META-INF/services/<nome binário>` do APK anexado
  (formato JDK: `#` comenta; linhas vazias puladas) e guarda os providers no
  estado host; `iterator()` INSTANCIA cada provider via DEX
  (`<clinit>`+`<init>()V`, helper `new_dex_instance`) no snapshot do Iter
  (eager — desvio de preguiça do JDK documentado) e devolve iterador real;
  provider ausente dos dex → `ServiceConfigurationError` tipado (JLS), sem
  skip silencioso; sem APK/sem arquivo → loader vazio (contrato, como antes).
  Resultado real da sondagem: `findServiceProviders` roda DEX, providers
  seriam descobertos se o APK embarcasse os services — o APK golden NÃO tem
  `META-INF/services` (o gradle strip dos packagingOptions) e a única factory
  disponível cai no fallback NOP do slf4j; `LogController.setActiveConfig`
  upstream casta `(LoggerContext)` INCONDICIONALMENTE → `ClassCastException`
  tipada, idêntica ao que um dispositivo real entrega com esse APK (cadeia do
  launch encerrada com comportamento fiel).
- ⬜ **Legacy gap (postergado — superseded pela cadeia androidX resolvida acima):** o
  `ClassLoader.getResources(String) → Enumeration<URL>` abaixo pertence a probe anterior
  (SLF4J/LG já passou — o launch agora roda o onCreate inteiro). Reavaliar quando a
  sequência real exigir SPI/classpath enumeration de novo.
- ⬜ **Próximo gap (re-sondado): `ClassLoader.getResources(String) →
  Enumeration<URL>`** — próximo `NOT_FOUND` após LinkedHashSet
  (`getResources("org/slf4j/impl/StaticLoggerBinder.class")` do
  LoggerFactory.findPossibleStaticLoggerBinderPathSet — Logback probe; o
  PRM continua controlado antes). Replica encontrada: suíte
  `org.primftpd.log.PrimFtpdLoggerFactoryTest`. Necessário (canto-canto):
  Enumeration minimal (`hasMoreElements`/`nextElement`,
  `NoSuchElementException`) + getResources vazio (Java 9+: NPE em name null).
  Follow-ups da Enumeration: `Collections.emptyEnumeration` e
  `Collections.list(Enumeration)` no mesmo host; `ClassLoader.getResource`
  (singular) coberto por exceção quando o launch pedir; bloco `java.net.URL`
  quando a sequência real exigir URL.

## ✅ M8 concluído (2026-10) — Compat real, escopo completo (v0.9.0)

Interceptação seletiva (`crates/rd-vm/src/m8.rs`, ADR 003): o dispatch consulta
o host M8 antes do DEX só para métodos listados; o resto roda o DEX real da
biblioteca do APK. Estado real e consultável via `Engine::m8_*`; testes em
`crates/rd-vm/tests/m8.rs` (9 testes) + suíte do agente `tests/suites/m8-compat.json`.

1. ✅ **RecyclerView**: `setAdapter` pergunta `getItemCount()` ao adapter DEX,
   cria ViewHolders via `onCreateViewHolder` DEX, vincula via `onBindViewHolder`,
   anexa itemViews como filhos (cap 20 = viewport); `notify*` repopula e conta;
   LayoutManager/Linear/Grid; inflate de `<androidx.recyclerview.widget.RecyclerView>`.
2. ✅ **Fragments**: legacy completo (registro/transações) + androidx
   FragmentManager/FragmentTransaction (add/replace/remove/commit/commitNow,
   findByTag/Id, popBackStack, getSupportFragmentManager canônico).
3. ✅ **Dialogs**: Dialog/AlertDialog/Builder (title/message/view/buttons),
   show/dismiss/isShowing; clique dispara `OnClickListener` DEX
   (`Engine::m8_click_dialog_button`).
4. ✅ **OkHttp shim**: OkHttpClient/Request.Builder/Call.execute/enqueue
   (síncrono, Callback DEX), Response/ResponseBody; resposta determinística
   registrada (`m8_set_http_response`, default 200), URLs registradas. Sem rede.
5. ✅ **SQLite/Room**: SQLite em memória (DDL CREATE/DROP, insert/replace/
   update/delete, query/rawQuery SELECT…FROM, transações, ContentValues,
   Cursor completo, `SQLiteOpenHelper.onCreate` DEX); Room
   databaseBuilder/Builder/build sobre esse host.
6. ✅ **Services/broadcasts/deep links**: start/stop/bindService registrados;
   sendBroadcast entrega a receivers (`onReceive` DEX); Intent action/data +
   Uri parse/scheme/host/path; startActivity VIEW registra deep link e navega
   com handler registrado; JobScheduler host.
7. ✅ **WorkManager**: getInstance canônico; `enqueue*` registra WorkRecord
   (ENQUEUED → SUCCEEDED via `m8_complete_work`, `cancel*` → CANCELLED);
   Operation/ListenableFuture completados. Sem thread de background.
8. ✅ **SharedPreferences stateful**: Editor put/remove/clear + commit/apply
   aplicam no storage da VM; getters leem o storage; contains/getAll reais.
9. ✅ **Regressão real**: launch do `org.primftpd` inalterado (mesma
   ClassCastException fiel do APK sem META-INF/services); workspace verde.

## ✅ M9 concluído (2026-10) — Componentes avançados + NDK

Arquitetura e limites: [`docs/m9.md`](m9.md); decisão: [ADR 004](adr/004-m9-native-isolation.md).
O código nativo **nunca roda na CPU do host**. O ELF é carregado por `rd-ndk` e
executado num worker Python/Unicorn 2.1.4 em processo separado. Esse worker tem
fuel, watchdog, syscalls bloqueadas e libc fail-closed. Não há `unsafe` novo, e o
GPL fica fora do binário. Features: `advanced-components` (default) e `native`
(opt-in).

1. ✅ **SYS-09 notificações**: canais e grupos, Builder/Compat, ações, BigText,
   progress, timeout, permissão `POST_NOTIFICATIONS` (targetSdk ≥ 33),
   PendingIntent com flag de mutabilidade (≥ 31), clique com auto-cancel,
   `NotificationListenerService`. Tool `notifications` funcional.
2. ✅ **SYS-09 IME**: foco/teclado em EditText, `InputConnection` (commit,
   composing, delete surrounding, seleção, editor action) e ciclo de vida do
   `InputMethodService` DEX. Unicode correto. Tool `ime`.
3. ✅ **SYS-09 widgets**: AppWidgetManager/Host, ciclo do `AppWidgetProvider`
   DEX e RemoteViews (texto, visibilidade, enabled, clique com PendingIntent),
   renderizados na mesma árvore `UiNode`. Tools `widgets` e `widget_screenshot`.
   ProgressBar e coleções → `NOT_IMPLEMENTED`.
4. ✅ **SYS-10 acessibilidade e atalhos**: árvore de nós e eventos para
   `AccessibilityService` DEX, ações focus/click/set_text (mesmo editor do IME);
   `ShortcutManager` dinâmico/pinned. Tools `accessibility` e `shortcuts`.
5. ✅ **LANG-02 ELF**: parser ELF32/64 limitado (x86_64/AArch64/ARM;
   REL/RELA/JMPREL/RELR; hash GNU). A campanha de mutação rodou 164M casos em
   12 min sem panic.
6. ✅ **LANG-02 JNI**: tabela JNIEnv/JavaVM (FindClass, MethodID/FieldID,
   `Call*Method[A]`, strings e regiões, arrays e críticos, weak globals,
   exceções, `RegisterNatives`, `JNI_OnLoad`) com fixtures nas 3 ABIs
   (`golden/native/`). Corrigido um bug de numeração: os slots 226–228 estavam
   deslocados.
7. ✅ **Gate real** (`golden-apks/native-gate.sh`, APKs fixados por SHA-256).
   Os 5 APKs fazem chamada JNI a partir do DEX real, e o script confere cada
   resultado. Passa também com as bibliotecas ARM dos mesmos APKs
   (`RD_NATIVE_ABI=arm64-v8a|armeabi-v7a`): 15/15 execuções.
   - voicesmith: `ConicConverter.convert` dá 16 quadráticas, igual à previsão
     de `computeQuadPOW2` do Skia.
   - termux: `JNI.setPtyWindowSize` e `JNI.close`.
   - netguard: `jni_getprop("net.dns1")` devolve `""`.
   - binaryeye: `encodeStringAsSvg` gera um SVG QR 21×21 (cerca de 500 mil
     instruções), e o `zbarimg` decodifica `RustyDroid` nas 3 ABIs.
   - whobird: `createErrorReporter` + `delete` (handle C++ real).

Correções que saíram do gate ARM: o detector de SVC confundia Thumb-2 com SVC,
valores de 32 bits traziam lixo na metade alta e argumentos variádicos 64-bit
não usavam par alinhado. Também foi corrigida a contagem de instruções, que
somava totais acumulados.

Ressalva: os componentes foram verificados no fixture `test.m9`. Também
`Call*MethodV` (va_list) é suportado nos 3 ABIs, mas não há threads, `pthread_cond_wait` nem
direct ByteBuffer (inferência TFLite); a reentrância nativa aninhada é
recusada, os arrays JNI vão até 1M elementos e o JNA `libjnidispatch` não
inicializa.

MCP: catálogo 32 → 39 tools (`component_service`, `widgets`,
`widget_screenshot`, `ime`, `accessibility`, `shortcuts`, `native_state`).

## Apps alvo ponta a ponta (requisito do dono, 2026-11-01)

- Lista de 17 apps que devem rodar de ponta a ponta, com o status real de cada um:
  [docs/target-apps.md](target-apps.md). Nenhum deles está verificado como funcionando.
- Política de aquisição (decidida pelo dono): APKs só para teste interno, nunca
  commitados; ficam fora do git e entram por caminho em variável de ambiente.
- Lucky Patcher: em andamento (dono aprovou prosseguir).
- Decisão pendente do dono: escolha dos apps "a escolher" (GTA clone, photo manager,
  password manager, auto-clicker, auto-scroll, contatos).
- Suporte a Google Play Services (GMS): **um dos últimos itens**, depois dos golden
  flows dos demais apps.

## Objetivos adicionais do dono (2026-11-02)

- **Suporte a XAPK.** Aceitar arquivos `.xapk` (bundle com `manifest.json` e os
  APKs de split, além de OBB quando existir) em `rd inspect`, `rd dex disasm` e no
  fluxo de instalação, tratando o conjunto de splits como um único app. Status
  (2026-11-02): **parcial** — `rd inspect` (texto e `--json`) e `Apk::open` leem o
  bundle e usam o split `base`; splits e OBB aparecem no inspect; `rd dex disasm`
  cobre os DEX de todos os splits. Instalação (`install` do agente): todos os splits
  são parseados e validados, o split `base` é instalado, e a resposta traz `bundle.splits`
  com o resumo de cada um. Execução (2026-11-03): o **DEX** dos demais splits entra
  no classpath da execução (`bundle.split_dex_merged`, teste
  `install_xapk_mounts_split_dex_into_execution`). Limite honesto: as **libs nativas**
  dos splits ainda não são carregadas (`native_libs_pending`; `base_only_execution` fica
  `true` enquanto houver lib nativa de split pendente). `rd test` sobre o XAPK: verificado
  por `rd_test_runs_two_scenarios_over_an_xapk_bundle_with_split_dex` (2 cenários, instalação
  do bundle com split de feature e reinstalação). Libs nativas de split: base-only, decisão
  registrada no ADR 022.
  Decisão em [ADR 022](adr/022-xapk-bundles.md).
- **Layering de APKs.** Permitir executar mais de um APK ao mesmo tempo, com um
  APK por cima do outro. Caso de uso citado pelo dono: um jogo clicker e um
  auto-clicker rodando simultaneamente. Status: não iniciado; exige decisão de
  design (isolamento de processo e de dados, compartilhamento de tela e de
  eventos de toque, e o que acontece com permissões e serviços de cada camada).
  Status (2026-11-02): proposta em [ADR 021](adr/021-apk-layering.md). O dono escolheu a
  etapa 1 (sessões com roteamento de entrada). A revisão do ADR 001 que ela exige está
  aceita em [ADR 023](adr/023-revisa-adr-001-multiplas-sessoes.md) (mergeada). Código da
  etapa 1 mergeada em #510: `RunningApp` (#489), `SessionHub` com `session_open`,
  `session_list`, `session_close` e `engine_id` opcional em todas as tools de app
  (catálogo de 47 para 50 tools). Validado: CI 10/10 (job `native-languages` inclui
  as tools de sessão), workspace 1388 passed.
  Segunda rodada (#513, ADR 023 decisões 3 e 5): orçamento de heap por sessão,
  `min(256 MB, teto/N)` com teto do perfil moto-e5 (1024 MB), e `InputRouter` no hub
  com registro de cada toque por sessão. Dois apps rodando ao mesmo tempo, com toques
  intercalados, têm teste de regressão. Lacunas declaradas na ADR 023: o roteador
  está no hub e não no M10 (o M10 não tem roteador de entrada); o orçamento é de heap
  do VM, não de RSS por sessão; `batch` conta como um evento só.
  Pré-requisito da etapa 1 (ADR 024, concluído em #495, #497, #498 e #499): o estado host indexado por `ObjRef`
  e o destino do System.out saem do thread-local e vão para `HostState`. Passo 1
  (System.out por engine) mergeado em #495. Passo 2 (tabelas de spannable, regex, URI,
  XML, io-chars, anotações e seeds de Random) feito, com teste de dois engines
  intercalados. Passo 3 (contadores e RNG de UUID, #498) feito. Passo 4 (VFS por
  sessão, `VfsHandle` em `HostState`) feito em #499: sessões não se veem, `package_clear`
  apaga só o pacote, e relançamento na mesma sessão mantém os arquivos.
  ADR 025 (Room `init` sobre o SQLite de framework): etapa 1 feita pelo caminho A1, sem
  intrínsecos de coroutines. A causa do ponto de parada do spike era `queryCoroutineContext`
  não nulo (o Room usa nulo). Também foram corrigidos os builders de WorkRequest e as
  setters de NotificationChannel. `App.onCreate` do NewPipe roda até o fim.
  **Atualização (2026-11-03, bloco 9):** no F-Droid real, `App.onCreate` conclui sem
  exceção, e o teste `fdroid_oncreate_e2e` passa. A cadeia do Ktor pelo Kotlin reflect
  exigiu `Class.getTypeParameters()` (array vazio só para classes não genéricas;
  `NOT_IMPLEMENTED` para as demais), `Class.isAnnotation`/`isSynthetic` e
  `AssertionError(Object)`. Decisão em [ADR 027](adr/027-reflexao-class-metadados-genericos.md).
  Reflexão genérica completa (`TypeVariable`, `ParameterizedType`, enumeração de membros
  com tipos genéricos) segue fora de escopo até um app exigir.
  A primeira tela do F-Droid real renderiza (`rd app shot`: barra "F-Droid", "Fetching app
  repositories...", navegação Discover/Search/My apps). Isso exigiu rodar a CLI inteira
  numa thread de 32 MiB: na thread principal de 8 MiB, o orçamento de pilha nativa cortava
  o draw do Compose em ~400 quadros (`StackOverflowError`, tela branca).

## 🟡 M12 em andamento — site de documentação publicado (2026-11-10)

O `docs/` tem 71 arquivos markdown e ~226 links internos que só existiam na
interface do GitHub. O workflow `docs.yml` construía o mdBook em todo push, mas
**não publicava**: ficava atrás de `vars.PAGES_ENABLED == 'true'`, variável que
nunca foi criada, então `https://nadabgfccvd.github.io/RustyDroid/` respondia
**404** na raiz desde a criação do repositório.

O Pages do repositório já estava habilitado em modo **legacy** com
`source = gh-pages:/`. Isso dispensa qualquer ajuste de configuração por um
mantenedor: publicar é um push de branch, e o job só precisa de
`contents: write`.

1. ✅ **Publicação real** — `docs.yml` constrói o livro e publica em `gh-pages`
   preservando `dev/bench/` (histórico do `bench.yml`) e escrevendo
   `.nojekyll`. A escrita é idempotente (sem commit quando nada mudou) e
   repete o ciclo fetch → merge → push até 3 vezes, porque `bench.yml` empurra
   na mesma branch.
2. ✅ **Índice de ADRs gerado** — `scripts/gen_adr_index.py`. A lista de ADRs no
   `SUMMARY.md` era escrita à mão e parava no ADR 020: **18 registros existiam
   em disco e não apareciam no livro**, e a lista nem estava em ordem numérica.
   Agora o bloco entre `<!-- adr:begin -->` e `<!-- adr:end -->` é regerado a
   partir de `docs/adr/*.md`, junto com `docs/adr/README.md` (tabela com data e
   status). Há gate de sincronia no `ci.yml` e no `docs.yml`.
3. ✅ **Cobertura do livro** — 0 arquivos órfãos (eram 26): os 39 ADRs, os
   apêndices B–F e C-inventory, os perfis do Comprix e `target-apps.md` estão
   no `SUMMARY.md`.
4. ✅ **compat-matrix viva na mesma origem** (2026-11-10) — `nightly-compat.yml`
   continua só produzindo evidência (JUnit por suíte, `rd inspect --json`, o
   placar gerado) e o artefato tem retenção de 14 dias; quem publica segue sendo
   o `docs.yml`, único escritor na `gh-pages`. O job `build` busca a última run
   **bem-sucedida** do nightly (`actions: read`), e `scripts/compat_live.py`
   renderiza `docs/compat-live.md` + `docs/compat-badge.svg` antes do
   `mdbook build`. Um `schedule` diário (06:17 UTC, depois do nightly das 04:43)
   republica o site mesmo em dias sem commit. Sem run, com artefato expirado ou
   sem permissão, a página publica o estado **"sem dados"** em vez de número
   velho — um placar ausente não pode derrubar a documentação. O renderizador é
   determinístico (nada de `now()`: o único carimbo é o `created_at` da run) e
   tem self-test hermético em `tests/scripts/compat_live_test.sh` (23 casos).
5. ⬜ **Faltam:** releases publicadas no `gh-pages`, e o corte da v1.0.
