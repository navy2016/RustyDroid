# Desvios do modelo de execução (Zoom nativo)

Itens que a VM aceita com comportamento aproximado. Cada um é observável no código pelo comentário citado. Documento escrito à mão (o `compat-matrix.md` é gerado por `cargo xtask compat-report`).

| Desvio | Comportamento | Onde |
|---|---|---|
| `ReferenceQueue.remove()` sem timeout num worker de executor vazio | Parkeia o worker (bloqueio para sempre). O GC não acorda o worker depois. Fora de worker, devolve `null` (como antes). | `intrinsics.rs` (`exec_as_worker`, braço `ReferenceQueue`) |
| `Object.clone()` | Cópia rasa de array ou de instância `Cloneable`. Estado de host (`fw.objects`) não é copiado. | `intrinsics.rs` (`object_shallow_clone`) |
| `StrictMode.{Thread,Vm}Policy.Builder` | Métodos fluentes não mudam nada (o device virtual não impõe StrictMode). `build()` devolve uma policy nova. | `intrinsics.rs` (`STRICT_POLICY_BUILDERS`) |
| Drawable de arquivo (`res/…`) | Vira `VectorDrawable` se a raiz for `<vector>` (AXML ou texto), senão `Drawable` base. Nenhum dos dois pinta. Rasterizar vetores exige um renderizador próprio. | `android_res.rs` (`getDrawable`) |
| `Icon.createWithResource` | Handle opaco sem pixels. | `intrinsics.rs` (`static_intrinsic`) |
| `ShortcutInfo.Builder` / `ShortcutManager` | Builder fluente; `setDynamicShortcuts` devolve `true`. Sem launcher, nada aparece no device virtual. | `intrinsics.rs` |
| `MessageQueue.addIdleHandler` | Handlers rodam quando o Looper principal fica ocioso (uma vez por ociosidade). | `framework.rs` (`run_main_idle_handlers`) |
| Limite de regex (`delegate_size_limit`) | 2 MiB → 8 MiB (`REGEX_NFA_LIMIT`). Continua fixo contra padrões hostis. | `jregex.rs`, `jlstring.rs` |
| `WebView.setDataDirectorySuffix` | No-op (sem processo WebView separado). | `android_stub_surfaces.rs` |
| `BluetoothGattCallback()` | Construtor sem estado; sem BLE os callbacks não disparam. | `intrinsics.rs` |
| `PriorityBlockingQueue` | Mesma ordenação de `PriorityQueue`. `put`/`take` bloqueantes não são modelados. | `jpriorityqueue.rs` |
| `ConcurrentLinkedQueue` | FIFO não bloqueante, sem `null` (mesmo modelo host do `LinkedBlockingQueue`). | `intrinsics.rs` |
| `Process.setThreadPriority` | No-op; `getThreadPriority` devolve 0. | `m8.rs` |
| `Looper.getQueue` / `MessageQueue` | Singleton por VM da fila principal. | `framework.rs` |
| `Activity.isFinishing` | Lê o flag `finished` já mantido pelo `finish()`. | `framework.rs` |
| `Window.getContext` | Contexto de criação da janela (a Activity). | `framework.rs`, `window.rs` |
| `Class` implementa `java.lang.reflect.Type` | Hierarquia host (necessário ao `TypeToken` do Gson). | `classpath.rs` |
| `Class.getModifiers()` de classe membro | Usa `accessFlags` de `dalvik.annotation.InnerClass` (inclui `static`). | `jannotations.rs`, `jlclass.rs` |
| `Objects.toString` | Igual à JDK (nulo → default ou `"null"`). | `intrinsics.rs` |
| `Object.equals/hashCode/toString` via interface | Quando o receptor não sobrescreve, usa a identidade de `Object` (JLS 9.2). | `interp.rs` |
| `Runtime.exec` / `ProcessBuilder` | Lança `IOException`: o VM não executa comandos do host (apps que testam root com `su`/`sh` tratam a falha). | `intrinsics.rs` (`Runtime`) |
| `Activity.set/getRequestedOrientation` | Registra o valor (padrão -1, `SCREEN_ORIENTATION_UNSPECIFIED`); a tela não gira. | `framework.rs` |
| `Activity.isInMultiWindowMode` / `isInPictureInPictureMode` | Sempre `false` (janela única, sem PiP). | `framework.rs` |
| `Color.colorToHSV` / `RGBToHSV` / `HSVToColor` | Float como no AOSP. Acromáticos (preto, cinza) saem com matiz 0; o AOSP divide 0/0 nesse caso. A confirmar contra o AOSP. | `graphics.rs` |
| `Locale.getDefault(Category)` / `setDefault(Category, …)` | Um único locale padrão para todas as categorias. | `android_res.rs` |
| `CompoundButton` (checked, tint list/mode, button drawable) | Guardados em `view_props` pelo fallback genérico, sem render. `getButtonTintList`/`getButtonTintMode` começam `null`. | `view_props.rs` |
| `TextView.getCompoundDrawables(Relative)` | Devolve 4 posições nulas. Drawables de texto definidos pelo app não são guardados. | `view_props.rs` |
| `Resources.getColorStateList` | Cor simples vira `ColorStateList.valueOf`. Seletor XML (`res/color/*.xml`) com `<item android:color>` literal e `state_*` booleano é lido do APK (IDs do resource map). Referência `@color/…` dentro do seletor e demais formas falham com `NOT_IMPLEMENTED` e o caminho. | `android_res.rs` (`color_state_list_of`), `color_selector.rs` |
| `Field.getGenericType` / `Class.getGenericSuperclass` | Sem `Signature`, devolvem a classe crua. Com tipo parametrizado, falham com `NOT_IMPLEMENTED` (sem `ParameterizedType`). | `intrinsics.rs`, `jlclass.rs` |
| `finish()` durante o `onCreate` do lançamento | A destruição é adiada até depois do pós-`onCreate`; a Activity não recebe `onStart`/`onResume`, como no `ActivityThread`. | `framework.rs` (`launch_activity_inner`) |
| Intent de lançamento | Herda action, data, mime, categories e flags do intent de origem; componente, pacote e seletor não são herdados. | `framework.rs` (`start_activity_with`) |
| Drawables de forma (`ShapeDrawable`, `shapes.Shape`/`OvalShape`) | `getPaint()` devolve um `Paint` real (cor e sombra guardadas), mas a forma **não é rasterizada**. Construtores e `getShape`/`setShape` são modelados. | `android_drawable.rs` |
| `Paint.setShadowLayer` | Aceito e guardado pelo catch-all de `set*`; a sombra não é desenhada. | `graphics.rs` |
| `InputMethodManager.getEnabledInputMethodList` / `getInputMethodList` | Lista vazia: o modelo não tem IME de terceiros instalado. | `m9/ime.rs` |
| `Activity.isDestroyed` | Verdadeiro depois de `onDestroy` (AOSP `mDestroyed`). | `framework.rs` |
| `Dialog.setOwnerActivity` / `getOwnerActivity` / `findViewById` | Dono guardado sem efeito; `findViewById` delega à janela do diálogo. | `m8.rs` |
| `Vector.toArray` | Mesmo snapshot de `Collection.toArray`. | `intrinsics.rs` |
| Constantes `android.R.integer.config_{short,medium,long}AnimTime` | 200, 400 e 500 ms (padrão AOSP). O valor de `long` (500) não foi conferido no `config.xml` do AOSP. | `android_res.rs` (`FRAMEWORK_INTEGERS`) |
| `SocketFactory` / `Socket` | TCP host real via `connect`, `InputStream`/`OutputStream`, shutdown e close. Exige `INTERNET`; com runtime SDK ≥37 e targetSdk ≥37, endereços privados/link-local/site-local/ULA/CGNAT, multicast/broadcast e nomes `.local` exigem `ACCESS_LOCAL_NETWORK`; loopback fica isento. A classificação usa faixas estáticas comuns e não consulta rotas/interfaces do host; a negativa local simula `SocketTimeoutException` do TCP bloqueado, e grants são rechecados em cada read/write/shutdown. Limites: 128 sockets, 16 endereços DNS por consulta, 8 workers DNS concorrentes com timeout de 5 s, connect máximo 30 s, leitura/escrita máximo 30 s e buffers de I/O limitados a 1 MiB por chamada. `InputStream.available()` falha explicitamente por não modelar bytes bufferizados. TLS client-side via `SSLSocketFactory` usa Rustls com verificação SNI/certificados e raízes Mozilla; `SSLSession` é um objeto tipado mínimo. Native NDK oferece sockets TCP cliente via descriptors sintéticos, `getaddrinfo` limitado, `send`/`recv`, shutdown e options selecionadas; respeita `INTERNET`, o gate API 37 e os limites documentados em `m9.md`. UDP, server sockets, mDNS/SSDP e connect não bloqueante seguem ausentes; overloads fora do subconjunto falham explicitamente. | `jnet.rs`, `perms.rs`; teste `jnet_socket_factory` |
| `URL` / `HttpURLConnection` / `HttpsURLConnection` | HTTP/1.0–1.1 real, com TLS Rustls/Mozilla e validação de hostname. GET/HEAD/POST/PUT/DELETE/OPTIONS/PATCH, headers, corpo de saída bufferizado, status, corpo de erro, Content-Length/chunked/EOF e até cinco redirects da mesma origem. `connect`/leitura de status consomem a resposta inteira; não há streaming incremental nem cache HTTP. Limites: 32 conexões abertas por Engine, 1 MiB por corpo, 64 KiB de headers/framing, linhas de 8 KiB, 128 headers e 30 s totais incluindo DNS/TLS/redirects; timeouts menores são respeitados. `INTERNET` e o gate local API 37 são rechecados, inclusive ao ler o corpo bufferizado. `usesCleartextTraffic`/targetSdk e a negativa do NetworkSecurityPolicy são honrados; o subconjunto de `networkSecurityConfig` resolve o XML APK e a herança de `base-config`/`domain-config` (incluindo `includeSubdomains`), aplica por hostname/IP o cleartext e aceita raízes `system` e certificados do tipo `@raw` em PEM/DER, sempre com validação de hostname. Configs debug/pin/CT/overridePins, repositório de certificados do usuário e fontes/qualificadores fora do subconjunto falham tipadamente; nenhuma validação TLS é desativada. URLs exigem ASCII/percent-encoding e não aceitam credenciais embutidas. Redirects de outra origem, proxies, HTTP/2, cookies automáticos, autenticação automática, certificados de cliente, trust/hostname verifiers customizados e modos de streaming seguem fora do subconjunto. A URL `apk:/` e o shim OkHttp offline mantêm seus contratos. | `jhttp.rs`, `jhttp/wire.rs`, `jnet.rs`, `jnet/security.rs`; testes `jhttp_url`, `jhttp::tests` e `jnet::security::tests` |
