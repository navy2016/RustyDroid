# ADR 039 — M11 S2: Boa spike isolado para bundle JavaScript de React Native

- **Status:** spike aprovado e validado; opt-in demo runtime integrado localmente, aguardando product gate · **Data:** 2026-12-09
- **Escopo:** `tools/rn-js-spike/`, `crates/rd-engine-react-native/`, `crates/rd-vm/`, `crates/rd-engine-registry/`, `golden/native-languages/`
- **Relacionados:** ADR 013 (ordem de M11 e critérios de golden), ADR 020 (opção A para React Native), ADR 004 (limites do isolamento nativo)

## Contexto

O dono escolheu a opção A do ADR 020. O spike inicial mediu a fronteira JS/host; a integração opt-in agora cobre somente o bundle source-JS byte-idêntico do projeto, a bridge DEX documentada, JNI ARM64 e UI do demo próprio. `partial_react_native` descreve essa cobertura estreita, não compatibilidade com o framework RN/Hermes nem com APKs arbitrários. O product gate ainda precisa passar antes de considerar o demo validado.

Boa 0.22.0 foi verificado no crates.io: MSRV 1.91.0 (o workspace exige 1.97.0), licença `Unlicense OR MIT` (ambas permitidas por `deny.toml`), edição 2024, release não yanked. O pacote informa cobertura acima de 90% de ECMAScript, mas é experimental e não demonstra compatibilidade com o reconciler ou bundles de produção do React Native.

## Decisão

1. Fixar `boa_engine = 0.22.0` no crate opcional `rd-engine-react-native`; a feature `react-native-engine` de `rd-cli`/`rd-agent` habilita o worker, o adapter e a bridge, e continua desligada por padrão. Habilitar a feature `fuzz` do Boa para obter contagem determinística de instruções, além de limitar loops, recursão, pilha e tamanho do bundle. O `Cargo.lock` workspace é obrigatório com `--locked`. O spike tem `deny.toml` próprio sem exceções/advisories herdados; `unused-allowed-license = "warn"` mantém visível que o grafo do Boa não usa todas as licenças aceitas pelo workspace.
2. Fazer o golden carregar `assets/index.android.bundle` de um APK fixture determinístico. O fixture contém somente o ZIP, o manifest copiado de outro APK sintético e o bundle-fonte de 40 bytes; ele não contém DEX, bibliotecas RN, reconciler ou framework React Native. O bundle chama `NativeModules.RustyDroidMath.add(2, 3)` e o host retorna o resultado. O runner compara os bytes do APK com o fixture versionado antes de analisá-lo e também confere o bundle extraído; nenhum APK arbitrário pode alcançar Boa. O teste comprova a fronteira JS/host, não é um app RN e não conta para o DoD de execução M11.
3. Medir no GitHub Actions a execução, instruções Boa, tamanho do bundle, RSS máximo observado e tamanho do binário release. Fixar a origem do bundle e reportar SHA-256. Capturar e carregar como artifact o log de medição, checksum e lockfile. Nenhum número de runner representa medição no Moto E5.
4. A integração aceita apenas `assets/index.android.bundle` idêntico ao fixture versionado e exige a assinatura estática `ReactNativeBridge.evaluate(String)I`. `scripts/react-native-negative.py` verifica bundle divergente e ABI incompatível fail-closed; `golden/native-languages/gate.sh` executa registry, CLI e MCP gates.
5. Boa roda em worker Linux separado sob `timeout` e `ulimit` do `/bin/sh`: 512 MiB de RLIMIT_AS, 3 CPU s, 5 s wall, 8 MiB stack, 32 FDs, sem core dump; o worker confirma os limites antes de construir o runtime. A configuração não depende do executável opcional `prlimit`, ausente no Alpine mínimo. RLIMIT_AS não é teto de RSS, rlimits não são sandbox completa, e limites de instruções/loops não evitam todas as alocações grandes em builtins Rust. Portanto, não executar bundle arbitrário de APK ou código de terceiro.

## Consequências

- Boa entra no lockfile do workspace, mas somente dependências opcionais selecionadas por `react-native-engine` a compilam; o build padrão não a ativa.
- O spike mede integração e custo de uma dependência sem ampliar o grafo padrão do RustyDroid.
- Um gate positivo comprovará somente o demo próprio: bundle → Boa → bridge → JNI → UI; continua necessário decidir separadamente qualquer suporte genuíno a React Native/Hermes e medir em Moto E5.
- Se o bundle de produção usar Hermes bytecode, este spike de fonte não o executa e não altera a estratégia para a opção B.
- [Execução CI 48261827691](https://github.com/navy2016/RustyDroid/actions/runs/48261827691), commit `96a58b8`, Rust 1.100.1, runner Ubuntu x86_64: `cargo fmt --check`, `cargo deny 0.20.2` (advisories, bans, licenses e sources), 10 testes, Clippy e build release passaram com o lockfile versionado. O fixture retornou 5 com 14 instruções Boa; RSS máximo observado 11 608 KiB e binário release 15 350 456 bytes. SHA-256 do bundle: `acf3676c197190d863edcacc856afd14c0bc933bcec4b8483a9919ae6b4222e7`; SHA-256 do APK: `dc232449c4157f2972287461819f8c0f402dec5b763382c8621e41a1a5f0351d`. Esses valores são do runner GitHub, não do Moto E5, e não contam como golden RN.
