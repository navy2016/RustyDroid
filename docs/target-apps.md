# Target apps: must run end-to-end on RustyDroid

> Requisito do dono (2026-11-01). Lista de apps que **devem rodar de ponta a ponta**
> no RustyDroid. Este documento registra escopo e status com base em evidência
> reproduzível: Comprix tem um fluxo MCP parcial em [comprix-e2e.md](comprix-e2e.md);
> NewPipe v0.29.3 tem uma execução parcial com APK upstream verificado por SHA-256.
> Uma execução anterior chegou a `NavigationMenuAdapter.onCreateViewHolder` e parou
> porque `RecyclerView.ViewHolder.itemView` estava nulo; o host passou a preencher o
> campo lido pelo DEX. Outra execução terminou em `MainActivity.onCreate`, com receiver
> nulo em `View.getResources()`. O teste antigo informou sucesso apesar da saída 1,
> pois só verificava markers negativos; agora exige `rd app run` bem-sucedido.
> A rota de `NavigationView app:headerLayout` reconhece o
> namespace `res-auto`, resolve o typed reference do AXML e infla `drawer_header` em
> `presenter.headerLayout`, o campo que `MainActivity` acessa diretamente. Contêineres
> existentes são reutilizados; os ainda sem parent são anexados à árvore host. O host
> também implementa `getHeaderView(int)` quando o DEX não fornece o método, sem
> substituir implementações DEX. No commit `8268b49`, o [Nightly 48953344721](https://github.com/navy2016/RustyDroid/actions/runs/48953344721)
> compilou e executou o APK fixado, passou pelo binding do header e falhou corretamente:
> `TextView.setSingleLine()V` não resolvido em `Toolbar.setTitle`, ainda em
> `MainActivity.onCreate`. O host passou a modelar as duas sobrecargas de `setSingleLine`
> com estado consultável e medida de uma linha. A Nightly `48957668373` compilou a VM e
> executou 60 testes de dispatch: 59 passaram, mas o novo teste expôs cache de medida não
> invalidado após mudar o texto/single-line; o APK foi pulado. A `48959367628` confirmou
> o layout solicitado e a altura de uma linha, mas expôs `getMinLines()` permanecendo 1
> depois de `setSingleLine(false)`; novamente o APK foi pulado. `1b4f157` solicita layout
> e `c683694` restaura `MinLines=0` ao desativar single-line. A Nightly
> `48960290885` confirmou a altura/estado TextView, mas o teste de inflação revelou
> subtração de `method_idx` fora de ordem no DEX sintético e pulou o APK; a CI
> `48960290065` também só chegou ao rustfmt. O fixture local agora registra
> `getHeaderView` antes dos demais métodos virtuais, e o framework está formatado;
> estas correções ainda aguardam execução remota. O app não alcançou o primeiro frame.
> Os demais itens mantêm os estados abaixo.
> Nenhum status parcial significa compatibilidade completa.

## O que "ponta a ponta" significa (critério proposto)

Para cada app, o DoD é reproduzível a partir do repositório, no formato do M6/M7:

1. **Aquisição** reproduzível (ver a política abaixo), com sha256 registrado.
2. **Install** pelo `rd` e pelo MCP, sem erro.
3. **Launch** até o primeiro frame, sem `NOT_IMPLEMENTED` nem exceção.
4. **Golden flow**: um caminho real do usuário, com asserções de estado ou de texto
   (`rd test` com suíte JSON em `tests/suites/` ou `golden/`).
5. **Evidência**: screenshot ou árvore de UI, log e tempo, medidos nos orçamentos
   do moto-e5 (ADR 008). Números de host não contam como prova.

## Política de aquisição (decidida pelo dono em 2026-11-01)

- Os APKs são usados **só em testes internos**, não publicados. O método de aquisição
  não importa para o dono.
- **Nenhum APK é commitado.** Eles ficam fora do git (por exemplo `golden-apks/*.apk`,
  já ignorado, ou um diretório local fora do repositório) e entram nos testes por
  caminho em variável de ambiente, nunca por caminho fixo.
- `golden-apks/fetch.sh` (GH-05) continua sendo o caminho para OSS do F-Droid. Para os
  apps proprietários, o registro de procedência (origem e sha256) fica fora do repositório.
- Para itens sem app definido ("qualquer GTA clone", "um photo manager", "um password
  manager", "auto-clicker", "auto-scroll", "organizador de contatos") a escolha do app
  concreto é do dono. Sugestões de OSS são candidatas e precisam de confirmação.

## Lista e status

| # | App | Origem | Bloqueios principais (ver ROADMAP) | Status |
|---|---|---|---|---|
| 1 | TikTok | Play Store (proprietário) | APK grande e multi-DEX; câmera e mídia (M10 parcial); rede; serviços Google; Play Integrity | ⬜ não iniciado |
| 2 | Block Blast | Play Store (proprietário) | jogo com render GPU; render atual é só software (ADR 019 pendente) | ⬜ não iniciado |
| 3 | Chrome | Play Store (proprietário) | Chromium multiprocesso; WebView não implementado (SYS-06); código nativo muito além da rota ELF/JNI limitada (ADR 004) | ⬜ não iniciado |
| 4 | Plants vs. Zombies 1 | Play Store (proprietário) | jogo com render GPU; licenciamento e serviços Google | ⬜ não iniciado |
| 5 | Brave | Play Store (proprietário) | mesmo caso do Chrome (Chromium) | ⬜ não iniciado |
| 6 | Opera GX | Play Store (proprietário) | mesmo caso do Chrome (Chromium) | ⬜ não iniciado |
| 7 | Lucky Patcher | fora da Play Store (APK de terceiro) | altera licença e pacotes de outros apps; pede privilégios (package manager, acesso a outros pacotes, `ACCESS_SUPERUSER`) que o RustyDroid não expõe. **Obtido e verificado só o instalador:** `LuckyPatcherInstaller.apk` de `chelpus.com/luckypatcher/` (15.000.487 bytes, SHA-256 `ce85434f99153a0d99b2562cf60eef6fef180da3ec09e23e67cafbae3c62b8bf`; `rd inspect`: package `ru.aaaaabas.installer`, 12.10.9, versionCode 1979, assinado com o certificado genérico "Android Debug"). Um segundo APK de `chelpus.com` (`LuckyPatchers.com_Official_Installer_12.10.8.apk`, SHA-256 `173d4597…354cb354d`) é o mesmo tipo de instalador, com package `ru.aaaaabar.installer`, e foi rejeitado. O app Lucky Patcher real (`com.dimonvideo.luckypatcher`) **não foi obtido**: o instalador baixa componentes em tempo de execução e não contém o app. Nada foi executado nem commitado (GH-05). | 🟠 em andamento; **aquisição do app não verificada**, nenhum launch. Próximo passo: o dono fornece o APK `com.dimonvideo.luckypatcher` com SHA-256 conferido |
| 8 | Um clone de GTA | Play Store (a escolher) | jogo 3D com render GPU; tamanho de APK e de dados; escolha do app pendente | ⬜ app a escolher |
| 9 | Photo manager | a escolher (candidato OSS: Fossify Gallery 1.14.1, `org.fossify.gallery`, F-Droid, a confirmar) | MediaStore e ContentProvider; decodificação de imagem; file I/O | ⬜ não verificado. O último bloqueio registrado foi `PriorityBlockingQueue.<init>()V`; o runtime agora tem modelo para essa classe, então é necessário obter novamente o APK e medir o próximo bloqueio antes de atualizar o status |
| 10 | Password manager | a escolher (candidato OSS: KeePassDX 4.5.6, `com.kunzisoft.keepass.libre`, F-Droid, a confirmar) | Autofill framework; Android Keystore; criptografia; SQLite | ⬜ não verificado. `SdkExtensions.getExtensionVersion` e `ArrayDeque.descendingIterator` agora têm host; o último bloqueio registrado, `Context.getDrawable(I)`, foi modelado desde então; o próximo bloqueio requer novo launch do APK |
| 11 | Zombie Tsunami | Play Store (proprietário) | jogo com render GPU; serviços Google | ⬜ não iniciado |
| 12 | Play Store | Google (proprietário) | Google Play Services e login de conta; Play Integrity. Há shims parciais de GMS (`rd-vm`, `gms`). **Suporte a Google Play Services é um dos últimos itens** (ver a seção "Apps alvo" do ROADMAP) | ⬜ último item (depende de M9–M10 e dos apps acima) |
| 13 | Comprix | <https://github.com/nadabgfccvd/Comprix> (app do dono) | fluxo de lista/navegação documentado; Scanner, OCR/câmera, limites de longa sessão e Moto E5 real pendentes; ver [comprix-e2e.md](comprix-e2e.md) | 🟡 fluxo MCP parcial |
| 14 | Auto-clicker | a escolher (candidato OSS: Klick'r 4.0.5, `com.buzbuz.smartautoclicker`, F-Droid, GPL, a confirmar) | AccessibilityService (`dispatchGesture`) e overlay; M9 accessibility parcial | ⬜ não verificado. `Class.getEnclosingMethod()`, `getEnclosingConstructor()` e `getEnclosingClass()` agora leem `dalvik.annotation.EnclosingMethod`/`EnclosingClass`; o candidato precisa de novo launch real para descobrir o próximo bloqueio. APK do app não obtido nem executado. |
| 15 | Auto-scroll | a escolher (candidato OSS: VolumeScroll 1.0.2, `com.yeapguy.volumescroll`, F-Droid, MIT, a confirmar; rola página a página com os botões de volume) | AccessibilityService; overlay; mesmo caso do auto-clicker | ⬜ não verificado. A `ClassCastException` de `OnBackAnimationCallback` foi corrigida e enclosing metadata/`Context.getDrawable(I)` agora são modelados; o próximo bloqueio requer nova execução do APK. |
| 16 | RAR | Play Store (proprietário) | file I/O e formatos de arquivo; código nativo a verificar | ⬜ não iniciado |
| 17 | Organizador de contatos | a escolher (candidato OSS: Fossify Contacts 1.6.0, `org.fossify.contacts`, F-Droid, a confirmar) | ContactsContract e ContentProvider no dispositivo virtual | ⬜ não verificado. O último bloqueio registrado foi `Context.getDrawable(I)` em `SplashActivity`; essa API e vetores agora são modelados, portanto o próximo bloqueio precisa ser reidentificado com um launch atual |

Legenda: ⬜ não iniciado · 🟡 parcial, com evidência · ⛔ bloqueado por decisão do dono.

## Bloqueios transversais

- **Escopo do roadmap.** Hoje a validação real inclui o APK demo do WASM, um
  fluxo MCP parcial do Comprix e os OSS do M8. Nenhum app listado satisfaz o DoD
  completo acima: o fluxo do Comprix não cobre Scanner/OCR nem medição em Moto E5.
  `PriorityBlockingQueue` e `Context.getDrawable` (incluindo vetores) já têm
  modelos gerais; bloqueios antigos de Gallery, KeePassDX, VolumeScroll e Contacts
  precisam ser reavaliados com os APKs atuais. Os itens 1–12 e 16 também exigem
  fases incompletas como M4 render, M9/M10 em profundidade, WebView e GMS.
- **Render.** Jogos (4, 8, 11, 2) precisam de GPU. O render atual é software e
  headless (ADR 019 pendente).
- **Navegadores (3, 5, 6).** Dependem de WebView/Chromium (SYS-06), que não existe.
- **Play Store e serviços Google (1, 12 e vários jogos).** Dependem de GMS, que só
  tem shims parciais.

## Próximos passos

0. Continuar lançamentos medidos (`rd app run`) para Gallery, Contacts, KeePassDX, VolumeScroll e Klick'r. Os bloqueios listados vieram de execuções antigas: `PriorityBlockingQueue` e `Context.getDrawable(I)` (cores e vetores) agora têm modelos gerais, mas formatos de drawable restantes e o próximo erro de cada APK ainda precisam ser confirmados por novos launches.
1. Lucky Patcher: falta o APK `com.dimonvideo.luckypatcher` (os instaladores de `chelpus.com` não o contêm; ver linha 7). Fonte aprovada pelo dono (`luckypatchers.com/pt/lucky-patcher-todas-as-versoes-baixar-gratis/`) checada: oferece só o "LP Installer" 12.10.8 (já rejeitado no PR #479) e versões antigas que devolvem 404 (ex.: 12.0.8). Nenhum APK `com.dimonvideo.luckypatcher` foi obtido. Próximo passo: o dono fornece o APK com SHA-256 ou outra fonte aprovada; depois, primeiro launch.
2. Dono escolhe os apps concretos para os itens "a escolher".
3. Para cada app com APK acessível, criar o golden flow (suíte `rd test`) e registrar
   o status com evidência.
4. Google Play Services: último item, depois que os demais tiverem golden flow.
5. Atualizar este documento e `docs/ROADMAP.md` a cada fase concluída.
