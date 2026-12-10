# ADR 020 — M11 S2: React Native (LANG-05) — estratégia de execução

- **Status:** proposta de estratégia supersedida em parte pelo ADR 039 (worker/bridge demo implementados); full React Native/Hermes continua não implementado
- **Data:** 2026-11-01 · **Escopo:** M11 S2 (Apêndice G, LANG-05, entrada #12 `react-native`), crate futuro `rd-engine-react-native`, `data/engines.toml`, `golden/engines/react-native/`
- **Relacionados:** ADR 003 (registro ≠ execução), ADR 004 (isolamento e evidência golden), ADR 008 (piso moto-e5, orçamentos e Leis 1/2/4), ADR 013 (ordem WASM → RN → Mono → Flutter e fatiamento S1–S4)
- **Divergência da spec:** a PARTE 4 descreve LANG-05 como "engine JS embutida + ponte RN/Expo→views (experimental)". Este ADR só propõe como fatiar isso; não diverge do alvo.

## Contexto

O S1 do M11 (WASM) fechou com o adaptador `wasm` no registro (`partial_wasm`, ADR 013 adendo S1c).
O próximo slice pela ordem do ADR 013 é React Native (#12). Diferente do WASM, RN depende de uma
engine JavaScript completa: o framework do React Native (reconciler, `__fbBatchedBridge`,
módulos nativos via `NativeModules`/`TurboModules`) é JavaScript de produção, minificado e, em
APKs release, compilado para Hermes bytecode (HBC) ou exportado como JSC/JS puro.

Fatos que o registro já usa, sem executar nada:

- o bundle típico fica em `assets/index.android.bundle`;
- a lib nativa típica é `libreactnativejni.so` (ou `libreactnative.so`), e Hermes aparece como `libhermes.so`;
- o demo RustyDroid da opção A usa o mesmo asset path e JNI C ARM64, mas não contém o reconciler/framework RN; Hermes sozinho não prova React Native.

## Opções

| Opção | Descrição | Prós | Contras |
|---|---|---|---|
| A. Engine JS em Rust, bundle-fonte | Embutir um interpretador JS escrito em Rust (candidato: `boa_engine`, a verificar: MSRV, licença, conformidade ES, tamanho) e rodar bundles **não** compilados | Sem formato proprietário; testável com bundles de texto | Só cobre bundle de texto; release de RN costuma vir em HBC; o framework precisa de ES2018+ |
| B. Intérprete de Hermes bytecode | Implementar o parser e o intérprete de HBC (formato versionado por release do Hermes) | Cobre o APK real de release | Formato muda por versão; precisa dos objetos e builtins do Hermes; alto custo |
| C. Executar `libhermes.so` pelo caminho nativo | Rodar a lib C++ de Hermes no worker Unicorn do ADR 004 | Reaproveita o binário real | Exige libc++/STL e ABI que o caminho ELF/JNI limitado não cobre (`native_execution.rs` documenta esse limite); ADR 004 veda |
| D. Adiar RN e seguir para S3 (Mono) | Mantém a ordem do ADR 013 e fecha LANG-07 antes | Entrega valor sem engine JS | Quebra a ordem já decidida no ADR 013 |

**Recomendação:** começar por **A** como spike com medição, com um golden de bundle de texto que chama
um módulo nativo sintético pela ponte. Só depois decidir **B** com base no tamanho, no tempo e na conformidade
medidos no spike. **C** fica rejeitado enquanto o caminho nativo for limitado. Se o spike de A
mostrar conformidade ou orçamento inaceitáveis no moto-e5, o dono decide entre B e D.

**Decisão do dono (2026-12-09):** opção A. O spike e a avaliação da dependência Boa estão em
[ADR 039](039-m11-s2-boa-spike.md). O spike sintético comprovava só a fronteira JS/host. O
seguimento aprovado usa worker Linux `timeout` + limites de recurso via shell (Alpine-compatible) e uma APK source-JS ARM64 própria para
validar bundle → Boa → DEX bridge → JNI ARM64 → UI. Isso demonstra somente o demo documentado: não
contém o React reconciler, e não habilita bundles arbitrários de terceiros.

## Critério de "rodar" (proposto, espelha ADR 013 §10)

Um golden de RN só conta como execução se mostrar, com evidência:

1. o bundle (sha256, fonte e licença) é lido do APK, não de um caminho do host;
2. a ponte chama pelo menos um módulo nativo e recebe retorno (ida e volta);
3. o texto ou a árvore de UI resultante bate com um valor esperado;
4. os contadores de execução JS (instruções ou fuel) são medidos e positivos;
5. o relatório usa a frase "RN hospedado pelo RustyDroid via bridge documentada" e não promete
   Expo, TurboModules completos, Fabric nem Hermes bytecode, a não ser que a opção B tenha sido escolhida.

## Limites que este ADR não resolve

- O worker usa `RLIMIT_AS` de 512 MiB (um limite de espaço de endereços, não um teto de RSS), CPU 3 s, wall 5 s, stack 8 MiB, 32 descritores e sem core dump, com `timeout` e `ulimit` do shell; isso não é seccomp/cgroup/namespace nem um sandbox de segurança geral.
- O runtime aceita só o bundle source-fonte byte-idêntico do demo RustyDroid; Hermes HBC, reconciler RN, Expo, TurboModules/Fabric e bundles arbitrários permanecem fora do escopo.
- Não há medição no moto-e5. Qualquer número de tempo ou memória do spike é de host de desenvolvimento
  até ser medido no aparelho ou em emulação calibrada (ADR 008).

## Próximos passos

1. ~~Dono escolhe A, B ou D.~~ A escolhida em 2026-12-09.
2. Spike isolado de Boa e golden sintético: [ADR 039](039-m11-s2-boa-spike.md).
3. O gate opt-in do demo source-JS/ARM64 e worker Linux com rlimits está integrado em ADR 039 e `golden/native-languages/gate.sh`; o worker e os contratos de registry já têm testes locais, mas a execução completa com APK/Unicorn/MCP e a CI ainda precisam ser verificadas. A opção B (Hermes bytecode) continua decisão separada, condicionada a evidência real.
