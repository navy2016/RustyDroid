# ADR 039 — M11 S2: Boa spike isolado para bundle JavaScript de React Native

- **Status:** spike aprovado e implementado; execução de APKs reais continua bloqueada por isolamento de memória · **Data:** 2026-12-09
- **Escopo:** `tools/rn-js-spike/`, `golden/engines/react-native/`, `.github/workflows/rn-js-spike.yml`
- **Relacionados:** ADR 013 (ordem de M11 e critérios de golden), ADR 020 (opção A para React Native), ADR 004 (limites do isolamento nativo)

## Contexto

O dono escolheu a opção A do ADR 020: avaliar um engine JavaScript escrito em Rust com um bundle-fonte. O spike mede a fronteira JS/host e a viabilidade da dependência; o estado LANG-05 continua `not_implemented` até haver evidência do runtime RN.

Boa 0.22.0 foi verificado no crates.io: MSRV 1.91.0 (o workspace exige 1.97.0), licença `Unlicense OR MIT` (ambas permitidas por `deny.toml`), edição 2024, release não yanked. O pacote informa cobertura acima de 90% de ECMAScript, mas é experimental e não demonstra compatibilidade com o reconciler ou bundles de produção do React Native.

## Decisão

1. Fixar `boa_engine = 0.22.0` exclusivamente em um crate de spike standalone (workspace Cargo próprio), fora do workspace padrão e do binário `rd`. Habilitar a feature `fuzz` do Boa para obter uma contagem determinística de instruções, além de limitar loops, recursão, pilha e tamanho do bundle. O lockfile de 144 pacotes gerado no GitHub Actions fica versionado e `--locked` é obrigatório. O spike tem `deny.toml` próprio sem exceções/advisories herdados; `unused-allowed-license = "warn"` mantém visível que o grafo do Boa não usa todas as licenças aceitas pelo workspace.
2. Fazer o golden carregar `assets/index.android.bundle` de um APK fixture determinístico. O fixture contém somente o ZIP, o manifest copiado de outro APK sintético e o bundle-fonte de 40 bytes; ele não contém DEX, bibliotecas RN, reconciler ou framework React Native. O bundle chama `NativeModules.RustyDroidMath.add(2, 3)` e o host retorna o resultado. O runner compara os bytes do APK com o fixture versionado antes de analisá-lo e também confere o bundle extraído; nenhum APK arbitrário pode alcançar Boa. O teste comprova a fronteira JS/host, não é um app RN e não conta para o DoD de execução M11.
3. Medir no GitHub Actions a execução, instruções Boa, tamanho do bundle, RSS máximo observado e tamanho do binário release. Fixar a origem do bundle e reportar SHA-256. Capturar e carregar como artifact o log de medição, checksum e lockfile. Nenhum número de runner representa medição no Moto E5.
4. **Não** ligar o spike ao `rd-engine-registry`, `rd-vm`, CLI ou MCP; não alterar o estado de `react-native` em `data/engines.toml`.
5. **Bloqueio de segurança:** os limites públicos do Boa não impõem teto ao heap nem interrompem todos os builtins executados em Rust. O limite de instruções/loops não impede alocações grandes em operações como repetição/concatenação de strings. Portanto, o spike só executa o fixture versionado; avaliar bundle arbitrário de APK ou código de terceiro fica desabilitado até um ADR aprovar worker com limites de memória e watchdog do sistema operacional.

## Consequências

- O spike mede integração e custo de uma dependência sem ampliar o grafo padrão do RustyDroid.
- Uma avaliação bem-sucedida não fecha S2: continuam necessários um bundle RN genuíno, a ponte/módulos RN delimitados, golden flow de UI e evidência de isolamento e Moto E5.
- Se o bundle de produção usar Hermes bytecode, este spike de fonte não o executa e não altera a estratégia para a opção B.
- [Execução CI 48261827691](https://github.com/navy2016/RustyDroid/actions/runs/48261827691), commit `96a58b8`, Rust 1.100.1, runner Ubuntu x86_64: `cargo fmt --check`, `cargo deny 0.20.2` (advisories, bans, licenses e sources), 10 testes, Clippy e build release passaram com o lockfile versionado. O fixture retornou 5 com 14 instruções Boa; RSS máximo observado 11 608 KiB e binário release 15 350 456 bytes. SHA-256 do bundle: `acf3676c197190d863edcacc856afd14c0bc933bcec4b8483a9919ae6b4222e7`; SHA-256 do APK: `dc232449c4157f2972287461819f8c0f402dec5b763382c8621e41a1a5f0351d`. Esses valores são do runner GitHub, não do Moto E5, e não contam como golden RN.
