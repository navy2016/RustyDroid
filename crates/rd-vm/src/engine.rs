//! Motor da VM: estado global (classpath, heap arena, campos estáticos),
//! máquina de chamadas, inicialização de classes (`<clinit>`/static_values)
//! e propagação de exceções entre frames.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rd_dex::classes::ClassDef;
use rd_dex::code::CodeItem;
use rd_dex::methods::EncodedMethod;

use crate::classpath::Classpath;
use crate::err::{Throwable, VmExit};
use crate::heap::{Heap, ObjRef};
use crate::interp;
use crate::intrinsics;
use crate::value::Value;

/// ADR 034 A: receptores distintos memoizados por site de `invoke`.
pub(crate) const INVOKE_SITE_WAYS: usize = 4;

/// ADR 034 C: teto de buffers de registradores guardados no pool.
pub(crate) const REG_POOL_MAX: usize = 256;

/// Entrada de cache de site: decisão DEX-first para um receptor.
pub(crate) struct InvokeSite {
    pub(crate) recv: Arc<str>,
    /// `Some((dex, classe, método))` quando o despacho DEX-first vence;
    /// `None` quando o site cai para a cadeia host.
    pub(crate) target: Option<(usize, ClassDef, EncodedMethod)>,
}

pub const ACC_STATIC: u32 = 0x0008;
pub const ACC_NATIVE: u32 = 0x0100;
pub const ACC_ABSTRACT: u32 = 0x0400;

/// Configuração de execução (orçamentos do piso moto-e5 por default).
#[derive(Debug, Clone)]
pub struct VmConfig {
    /// limite de instruções executadas (contra loop infinito) — VM_FUEL
    pub fuel: u64,
    /// profundidade máxima da pilha de chamadas — VM_STACK_OVERFLOW
    pub max_depth: usize,
    /// heap do app em bytes — 256 MB = piso E5 (PRF-06)
    pub heap_budget: usize,
    /// Observabilidade OPT-IN (default OFF para preservar todas as saídas
    /// existentes, incl. golden vectors byte-idênticos): exceções Java
    /// não tratadas anotam uma linha `\n  at classe->metodo(proto)` por
    /// frame enquanto desempilham — o stack trace da JVM, innermost-first.
    /// Erros estruturados da VM (NOT_FOUND/…) não recebem frames.
    pub exception_trace: bool,
}

/// Reserva mínima preservada acima da guard page nativa (512 KiB) e orçamento
/// conservador de fallback quando `/proc` não está disponível (1,25 MiB).
const NATIVE_STACK_GUARD_RESERVE: usize = 512 * 1024;
/// Folga mínima abaixo do orçamento para o último salto antes da próxima
/// checagem (#469). Só limita o orçamento quando a VMA é maior que a pilha real.
const NATIVE_STACK_HEADROOM: usize = 1024 * 1024;
const FALLBACK_NATIVE_STACK_BYTES: usize = 1_280 * 1024;
const MAX_MAIN_NATIVE_STACK_BYTES: usize = 6 * 1024 * 1024;

/// Stack requested by CLI and MCP app-runtime worker threads.
pub const APP_RUNTIME_STACK_BYTES: usize = 32 * 1024 * 1024;
/// Piso absoluto do orçamento de pilha nativa. Não pode ser maior que o que a
/// pilha realmente tem: com o piso antigo (256 KiB fixos) uma thread de 256 KiB
/// recebia um orçamento igual ao tamanho inteiro da pilha e abortava com SIGABRT
/// em vez de lançar `StackOverflowError` (#637). O piso agora é relativo à pilha.
const MIN_NATIVE_STACK_BUDGET: usize = 64 * 1024;
/// Estimativa conservadora do custo nativo de um frame DEX do interpretador,
/// usada para derivar um **teto de profundidade** a partir do orçamento de pilha.
///
/// Medido em build debug neste repositório: a recursão de 128 frames de
/// `catchRecurse` precisa de ~350 KiB (a 384 KiB roda, a 320 KiB aborta), ou
/// seja ~2,7 KiB/frame. 4 KiB/frame é a estimativa com folga para frames DEX.
const FRAME_COST_BYTES: usize = 4 * 1024;
/// Dispatches host recursivos passam por várias funções Rust por nível e podem
/// usar muito mais pilha que um frame DEX (issue #313 registrou 12–40 KiB por
/// nível de reentrância). Pesamos esses frames separadamente: sem isso, um ciclo
/// host→host podia atingir `max_depth` antes do guard de bytes em runners CI e
/// terminar em SIGABRT em vez de StackOverflowError capturável.
///
/// A medição local do ciclo `Base64InputStream.available()` mostra ~69 KiB por
/// nível com debuginfo completo; `HOST_FRAME_COST_BYTES` (96 KiB) deixa folga
/// para essa variação entre runners/builds, enquanto
/// `HOST_NEXT_FRAME_RESERVE` (256 KiB) reserva folga extra contra o SP real
/// medido antes de entrar no próximo salto host→host — evitando tanto SIGABRT
/// em frames grandes quanto falsos `StackOverflowError` em cadeias rasas de
/// layout/transição (4–6 níveis) em threads de 2 MiB.
const HOST_FRAME_COST_BYTES: usize = 96 * 1024;
const HOST_NEXT_FRAME_RESERVE: usize = 256 * 1024;
// 映射可能包含相邻匿名内存，缺少显式栈大小时按 2 MiB 线程为纯宿主递归留出余量。
const UNHINTED_HOST_BUDGET: usize = 2 * 1024 * 1024 - NATIVE_STACK_HEADROOM;
/// Nº mínimo de frames que o teto derivado do orçamento pode impor. Evita que
/// uma pilha minúscula produza um teto degenerado (0/1 frame) que rejeitaria
/// até uma chamada trivial; com 16 frames × ~4 KiB = 64 KiB, ainda cabe numa
/// pilha de 256 KiB com folga para o guard page.
const MIN_DEPTH_FLOOR: usize = 16;

fn stack_budget_with_hint(measured: usize, stack_size_hint: Option<usize>) -> usize {
    match stack_size_hint {
        Some(bytes) => bytes.saturating_sub(NATIVE_STACK_GUARD_RESERVE + NATIVE_STACK_HEADROOM),
        None => measured,
    }
}

#[inline(never)]
fn current_stack_addr() -> usize {
    let marker = 0u8;
    std::ptr::addr_of!(marker) as usize
}

/// `true` quando a VMA que começa em `lo` tem, imediatamente abaixo, a página
/// guarda `PROT_NONE` que a glibc mapeia para pilhas de thread. É o único caso
/// em que o tamanho da VMA descreve a pilha inteira: sem a página guarda o
/// kernel pode ter fundido a pilha com mapeamentos anônimos vizinhos e
/// `hi - lo` passa a não significar nada (#313, #394).
#[cfg(target_os = "linux")]
fn guard_page_below(lines: &[&str], lo: usize) -> bool {
    lines.iter().any(|prev| {
        let Some((range, rest)) = prev.split_once(' ') else {
            return false;
        };
        let Some((_, hi_hex)) = range.split_once('-') else {
            return false;
        };
        let Ok(prev_hi) = usize::from_str_radix(hi_hex, 16) else {
            return false;
        };
        prev_hi == lo && !rest.starts_with('r')
    })
}

/// Localiza a VMA `rw` que contém `sp` em `/proc/thread-self/maps` numa única
/// leitura atômica do arquivo. Fonte ÚNICA compartilhada por
/// `detect_native_stack_budget` e pelos testes de invariante #469/#643 — evita
/// TOCTOU entre leituras separadas quando threads concorrentes alteram VMAs.
/// Retorna `(lo, hi, is_main_stack, anchored_by_guard_page)` ou `None`.
#[cfg(target_os = "linux")]
fn stack_vma_info(sp: usize) -> Option<(usize, usize, bool, bool)> {
    let maps = std::fs::read_to_string("/proc/thread-self/maps").ok()?;
    let lines: Vec<&str> = maps.lines().collect();
    for line in &lines {
        let Some((range, rest)) = line.split_once(' ') else {
            continue;
        };
        if !rest.starts_with("rw") {
            continue;
        }
        let Some((lo_hex, hi_hex)) = range.split_once('-') else {
            continue;
        };
        let (Ok(lo), Ok(hi)) = (
            usize::from_str_radix(lo_hex, 16),
            usize::from_str_radix(hi_hex, 16),
        ) else {
            continue;
        };
        if sp >= lo && sp <= hi {
            let is_main = line.trim_end().ends_with("[stack]");
            let anchored = is_main || guard_page_below(&lines, lo);
            return Some((lo, hi, is_main, anchored));
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn budget_for_vma(sp_now: usize, vma: (usize, usize, bool, bool)) -> usize {
    let (lo, hi, is_main_stack, anchored_by_guard_page) = vma;
    // A VMA `[stack]` da thread principal cresce sob demanda até `RLIMIT_STACK`.
    if is_main_stack {
        return main_thread_stack_budget();
    }
    // Regressão #313 no CI: com só `livre - 512 KiB` uma thread de 2 MiB
    // abortava. Nunca confiamos em mais de METADE da VMA.
    let half_vma = hi.saturating_sub(lo) / 2;
    // Sem página guarda `PROT_NONE` imediatamente abaixo, o kernel pode ter
    // fundido a pilha com mapeamentos anônimos vizinhos (#313/#394).
    let ceiling = if anchored_by_guard_page {
        half_vma
    } else {
        half_vma.min(FALLBACK_NATIVE_STACK_BYTES)
    };
    // #469: reserva de 1 MiB abaixo do orçamento.
    let free = sp_now
        .saturating_sub(lo)
        .saturating_sub(NATIVE_STACK_HEADROOM);
    // #637/#643: o piso nunca passa de 1/8 da VMA nem excede a folga real.
    let floor = MIN_NATIVE_STACK_BUDGET.min(hi.saturating_sub(lo) / 8);
    let free_raw = sp_now.saturating_sub(lo);
    let floor = floor.min(free_raw);
    free.min(ceiling).max(floor)
}

/// Calcula o orçamento seguro de pilha nativa disponível abaixo de `sp_now`
/// na entrada externa da thread atual (executado apenas 1× quando `entry_sp == 0`).
fn detect_native_stack_budget(sp_now: usize) -> usize {
    #[cfg(target_os = "linux")]
    {
        if let Some(vma) = stack_vma_info(sp_now) {
            return budget_for_vma(sp_now, vma);
        }
    }
    let _ = sp_now;
    if std::thread::current().name() == Some("main") {
        MAX_MAIN_NATIVE_STACK_BYTES
    } else {
        // #643: sem detecção da VMA, usar o piso absoluto (64 KiB) em vez de
        // presumir thread de ≥ 8 MiB.
        MIN_NATIVE_STACK_BUDGET
    }
}

#[cfg(target_os = "linux")]
fn main_thread_stack_budget() -> usize {
    if let Ok(limits) = std::fs::read_to_string("/proc/self/limits") {
        for line in limits.lines() {
            if let Some(rest) = line.strip_prefix("Max stack size") {
                if let Some(tok) = rest.split_whitespace().next() {
                    if let Ok(bytes) = tok.parse::<usize>() {
                        return bytes
                            .saturating_sub(4 * NATIVE_STACK_GUARD_RESERVE)
                            .clamp(FALLBACK_NATIVE_STACK_BYTES, MAX_MAIN_NATIVE_STACK_BYTES);
                    }
                }
            }
        }
    }
    MAX_MAIN_NATIVE_STACK_BYTES
}

impl Default for VmConfig {
    fn default() -> Self {
        VmConfig {
            fuel: 200_000_000,
            max_depth: 128,
            heap_budget: crate::heap::DEFAULT_HEAP_BUDGET,
            exception_trace: false,
        }
    }
}

impl VmConfig {
    /// Config for *app runtime* hosts — the CLI (`rd app run`) and the MCP
    /// server — which run the app on a thread with a normal process stack
    /// (≥ 8 MiB). The 128-frame default of [`VmConfig::default`] exists for
    /// callers on 2 MiB threads (ADR/issue #313) and is far below what real
    /// apps need: Compose + Room + coroutines legitimately nest ~150–250
    /// frames (F-Droid cold start hit the cap inside
    /// `StringsKt.indexOf$default` while Room synced its triggers).
    ///
    /// Raising the frame cap is safe because the **native** stack guard
    /// (`entry_sp` + `detect_native_stack_budget`) stays authoritative and
    /// throws a catchable `StackOverflowError` before the OS guard page when the
    /// real stack runs out.
    pub fn app_runtime() -> Self {
        VmConfig {
            max_depth: 1024,
            ..VmConfig::default()
        }
    }
}

/// M7 — telemetria de launch (opt-in via `RD_LAUNCH_TRACE`): decompõe o
/// custo do caminho frio (`launch_app_cold` ~330 ms no primftpd para só
/// ~236k instruções guest) em resolução de método/classe, resolução de
/// strings, intrinsics host e `<clinit>`. Contadores em `Cell` para os
/// pontos quentes poderem acumular via `&self` sem tocar as assinaturas
/// de resolução; desligada (`None` no `Engine`), cada ponto custa um
/// branch. O resíduo (total − Σcategorias, contra `fuel_used`) estima o
/// loop de despacho. Campos por inclusão, não partição: um intrinsic
/// que chama guest conta o tempo aninhado no próprio balde.
#[derive(Default)]
pub(crate) struct LaunchTrace {
    resolve_ns: std::cell::Cell<u64>,
    resolve_calls: std::cell::Cell<u64>,
    intrinsic_ns: std::cell::Cell<u64>,
    intrinsic_calls: std::cell::Cell<u64>,
    clinit_ns: std::cell::Cell<u64>,
    clinit_calls: std::cell::Cell<u64>,
    string_ns: std::cell::Cell<u64>,
    string_calls: std::cell::Cell<u64>,
    /// v2: tempo de intrinsic por classe declarante (descritor) — o
    /// balde agregado sozinho não diz QUAIS stubs custam ~5,7 µs.
    /// v3: tempo exclusivo (sem filhos intrínsecos) por classe, além do
    /// inclusivo: (inclusivo_ns, exclusivo_ns, chamadas).
    intrinsic_by_class: std::cell::RefCell<rustc_hash::FxHashMap<String, (u64, u64, u64)>>,
    /// Inclusivo acumulado dos intrínsecos filhos diretos do intrínseco em
    /// curso: na saída de cada um, o contador volta para `início + inclusivo`,
    /// então o pai subtrai só os filhos diretos (não os netos).
    intr_done_ns: std::cell::Cell<u64>,
    /// Inclusivo de `<clinit>` por classe inicializada: (inclusivo_ns, inicializações).
    /// Inclui o trabalho aninhado (outros `<clinit>` e guest chamado a partir dele).
    clinit_by_class: std::cell::RefCell<rustc_hash::FxHashMap<String, (u64, u64)>>,
}

/// Marca de início de uma medição: instante e contador de filhos intrínsecos
/// no momento do início.
pub(crate) type TraceT0 = Option<(std::time::Instant, u64)>;

impl LaunchTrace {
    #[inline]
    fn add(ns: &std::cell::Cell<u64>, calls: &std::cell::Cell<u64>, v: u64) {
        ns.set(ns.get().saturating_add(v));
        calls.set(calls.get().saturating_add(1));
    }
}

/// Motor interpretador. O heap é coletado por mark-sweep em safe points
/// (`Engine::gc` / `maybe_gc`, ver `gc.rs`) e descartado quando o Engine cai.
pub struct Engine {
    #[cfg(feature = "react-native-engine")]
    pub(crate) react_native: crate::react_native_bridge::BridgeState,
    #[cfg(feature = "jit")]
    pub(crate) jit: crate::jit::JitState,
    #[cfg(feature = "native")]
    pub(crate) native: Option<crate::native::NativeState>,
    #[cfg(feature = "native")]
    pub(crate) native_active: bool,
    pub cp: Classpath,
    pub heap: Heap,
    pub config: VmConfig,
    /// (classe, campo) → valor
    pub statics: rustc_hash::FxHashMap<(String, String), Value>,
    clinit_done: HashSet<String>,
    clinit_running: HashSet<String>,
    /// classes cujo `<clinit>` falhou — JLS 12.4.2: acessos seguintes levantam
    /// NoClassDefFoundError (issue #37)
    clinit_failed: HashSet<String>,
    /// M3: estado host do framework (Activity/View/Handler/…)
    pub fw: crate::framework::HostState,
    pub(crate) depth: usize,
    pub(crate) fuel_used: u64,
    pub(crate) fuel_window_start: u64,
    /// M7: telemetria de launch — `Some` só com `RD_LAUNCH_TRACE` no
    /// ambiente; desligada, custa um branch por resolução.
    pub(crate) launch_trace: Option<LaunchTrace>,
    /// AG-09: cobertura de métodos — chave `(dex_idx << 32) | method_idx`
    /// de cada corpo DEX que chegou a executar neste Engine.
    pub(crate) coverage: rustc_hash::FxHashSet<u64>,
    /// ADR 034 A: decisão DEX-first de `invoke` memoizada por site
    /// `(dex_idx, method_idx, opcode)`, com até `INVOKE_SITE_WAYS` receptores.
    pub(crate) invoke_sites: rustc_hash::FxHashMap<(usize, u32, u8), Vec<InvokeSite>>,
    /// ADR 034 C: buffers de raízes reaproveitados entre frames DEX.
    pub(crate) gc_frame_pool: Vec<Vec<crate::heap::ObjRef>>,
    /// ADR 034 C: buffers de registradores de frames DEX reaproveitados.
    pub(crate) reg_pool: Vec<Vec<crate::value::Value>>,
    /// (dex_idx, method_idx) de cada frame ativo; o rótulo textual é gerado
    /// só quando um diagnóstico o lê (`label_of`), sem `format!` por chamada.
    pub(crate) frame_labels: Vec<(usize, u32)>,
    /// Cooperative green threads (threads.rs)
    pub threads: crate::threads::Threads,
    /// Monitores mantidos (`monitor-enter`/`exit`); só entradas vivas ocupam RAM.
    pub(crate) monitors: crate::monitors::Monitors,
    /// Session permission grant set (perms.rs); None = all granted.
    pub granted_permissions: Option<HashSet<String>>,
    pub(crate) target_sdk: u32,
    pub(crate) runtime_sdk: u32,
    pub(crate) tcp_sockets: HashMap<ObjRef, crate::jnet::TcpSocketState>,
    pub(crate) http_connections: HashMap<ObjRef, crate::jhttp::Connection>,
    /// Apêndice B `instant`: o app roda instalado como instantâneo.
    /// `PackageManager.isInstantApp()` responde este valor. Falso por padrão.
    pub instant_app: bool,
    /// Permissões cuja justificativa deve ser mostrada (Apêndice B: uma negativa
    /// do diálogo). Vazio por padrão: sem sessão, nada tem justificativa.
    pub permission_rationale: HashSet<String>,
    pub(crate) pending_permission_results: Vec<crate::perms::PendingPermissionResult>,
    /// `SoundPool.load` completions waiting for the Looper (android_media.rs).
    pub(crate) pending_sound_loads: Vec<crate::android_media::PendingSoundLoad>,
    pub(crate) toast: Option<crate::android_toast::Showing>,
    /// window → (decor, content frame) (window.rs)
    pub(crate) window_decor:
        HashMap<crate::heap::ObjRef, (crate::heap::ObjRef, crate::heap::ObjRef)>,
    pub(crate) system_ui_visibility: HashMap<crate::heap::ObjRef, i32>,
    /// General View property store (view_props.rs): (view, property) → value
    pub(crate) view_props: HashMap<(crate::heap::ObjRef, String), Value>,
    /// `java.text.BreakIterator` state (jbreakiter.rs)
    pub(crate) break_iters: HashMap<crate::heap::ObjRef, crate::jbreakiter::BreakState>,
    /// BigDecimal/BigInteger values: (unscaled, scale) (jbigdecimal.rs).
    pub(crate) bignums: HashMap<crate::heap::ObjRef, (i128, i32)>,
    /// dex pc of the instruction the interpreter executed last (diagnostics:
    /// VM errors name the faulting instruction of the innermost frame)
    pub(crate) last_pc: usize,
    /// view_attach.rs: OnAttachStateChangeListeners per view
    pub(crate) attach_listeners: HashMap<crate::heap::ObjRef, Vec<crate::heap::ObjRef>>,
    /// view_attach.rs: views currently attached to a window
    pub(crate) attached_views: HashSet<crate::heap::ObjRef>,
    /// graphics.rs: native state of host graphics objects + window display list
    pub(crate) gfx: crate::graphics::Gfx,
    /// android_util.rs: sparse-array contents (sorted)
    pub(crate) sparse: HashMap<crate::heap::ObjRef, std::collections::BTreeMap<i64, Value>>,
    /// view_attach.rs: windows made visible (makeVisible)
    pub(crate) window_attached: HashSet<crate::heap::ObjRef>,
    /// vto.rs: ViewTreeObserver state, and the observer of each tree root
    pub(crate) vto: HashMap<crate::heap::ObjRef, crate::vto::Observer>,
    pub(crate) vto_by_root: HashMap<crate::heap::ObjRef, crate::heap::ObjRef>,
    /// view_attach.rs: the window token handed to attached views
    pub(crate) window_token: Option<crate::heap::ObjRef>,
    /// choreographer.rs: frame callbacks
    pub(crate) frames: crate::choreographer::FrameState,
    pub(crate) frame_pump_active: bool,
    /// activity_callbacks.rs: ActivityLifecycleCallbacks registry
    pub(crate) activity_callbacks: crate::activity_callbacks::Registry,
    /// activity_extras.rs: setResult, back dispatchers and their callbacks
    pub(crate) activity_results: HashMap<crate::heap::ObjRef, (i32, Option<crate::heap::ObjRef>)>,
    pub(crate) back_dispatchers: HashMap<crate::heap::ObjRef, crate::heap::ObjRef>,
    pub(crate) back_callbacks: HashMap<crate::heap::ObjRef, Vec<(i32, crate::heap::ObjRef)>>,
    /// bundle.rs: Intent action/data/type/flags/package/categories
    pub(crate) intent_meta: HashMap<crate::heap::ObjRef, crate::bundle::IntentMeta>,
    /// content.rs: ContentResolver observers + Settings table
    pub(crate) content: crate::content::ContentState,
    /// Mark-sweep collector statistics (`gc.rs`).
    pub(crate) gc_stats: crate::gc::GcStats,
    pub(crate) gc_slots_after: usize,
    pub(crate) guest_gc_pending: bool,
    pub(crate) next_guest_gc_fuel: u64,
    pub(crate) gc_frames: Vec<Vec<crate::heap::ObjRef>>,
    host_depth: usize,
    stack_size_hint: Option<usize>,
    entry_sp: usize,
    entry_stack_budget: usize,
    /// Teto de profundidade derivado do orçamento de pilha da entrada atual.
    /// `usize::MAX` quando não há âncora (usa só `config.max_depth`).
    entry_depth_cap: usize,
    /// Active host->host reentrant call depth (`object_to_string`, `obj_equals`, `obj_hash`, etc.).
    pub(crate) host_reentrant_depth: usize,
}

/// Cobertura por classe (AG-09, nível de método).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassCoverage {
    /// Descritor da classe (ex.: `Lcom/x/Main;`).
    pub class: String,
    /// Métodos com corpo (`code_off != 0`) na classe.
    pub methods_total: u32,
    /// Quantos executaram neste Engine.
    pub methods_executed: u32,
}

/// Snapshot de cobertura do Engine (AG-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverageSnapshot {
    /// Classes com pelo menos um método executável.
    pub classes_total: usize,
    pub methods_total: u32,
    pub methods_executed: u32,
    pub classes: Vec<ClassCoverage>,
}

impl Engine {
    /// Destino do System.out deste engine (ADR 024). Por padrão herda o padrão
    /// do processo (`rd_vm::set_default_app_stdout`); quem roda várias sessões
    /// deve fixar o destino de cada engine com este método.
    pub fn set_app_stdout(&mut self, mode: crate::intrinsics::HostOut) {
        self.fw.app_stdout = mode;
    }

    /// Liga este engine ao disco virtual da sessão (ADR 024, passo 4). Engines
    /// com o mesmo handle veem os mesmos arquivos; sem esta chamada o engine
    /// usa um disco próprio e vazio.
    pub fn set_vfs(&mut self, vfs: crate::jfile::VfsHandle) {
        self.fw.vfs = vfs;
    }

    /// Supplies the current thread's explicitly requested stack size before
    /// guest execution. Keep this Engine on the same thread after setting it.
    pub fn set_native_stack_size_hint(&mut self, bytes: usize) {
        self.stack_size_hint = Some(bytes);
    }

    pub fn new(dexes: Vec<rd_dex::Dex>, config: VmConfig) -> Self {
        Self::new_shared(dexes.into_iter().map(std::sync::Arc::new).collect(), config)
    }

    /// Engine sobre DEX compartilhados entre sessões (ADR 031). Mesmo estado
    /// inicial que [`Engine::new`]; só muda quem é dono dos DEX.
    pub fn new_shared(dexes: Vec<std::sync::Arc<rd_dex::Dex>>, config: VmConfig) -> Self {
        Self::new_with_decode(
            dexes,
            std::sync::Arc::new(crate::classpath::DecodeCache::default()),
            config,
        )
    }

    /// Engine sobre DEX compartilhados e um cache de decodificação compartilhado
    /// (ADR 032). `decode` deve ter sido criado para esse mesmo conjunto de DEX.
    pub fn new_with_decode(
        dexes: Vec<std::sync::Arc<rd_dex::Dex>>,
        decode: std::sync::Arc<crate::classpath::DecodeCache>,
        config: VmConfig,
    ) -> Self {
        // Issue #230 / ADR 024: o estado host indexado por `ObjRef` vive em
        // `HostState`, então um engine novo já nasce com tabelas vazias.
        let budget = config.heap_budget;
        Engine {
            #[cfg(feature = "react-native-engine")]
            react_native: Default::default(),
            #[cfg(feature = "native")]
            native: None,
            #[cfg(feature = "native")]
            native_active: false,
            cp: Classpath::new_shared_with_decode(dexes, decode),
            heap: Heap::new(budget),
            config,
            statics: rustc_hash::FxHashMap::default(),
            clinit_done: HashSet::new(),
            clinit_running: HashSet::new(),
            clinit_failed: HashSet::new(),
            fw: crate::framework::HostState::with_app_stdout(
                crate::intrinsics::default_app_stdout(),
            ),
            depth: 0,
            fuel_used: 0,
            fuel_window_start: 0,
            launch_trace: std::env::var_os("RD_LAUNCH_TRACE")
                .is_some()
                .then(LaunchTrace::default),
            coverage: rustc_hash::FxHashSet::default(),
            invoke_sites: rustc_hash::FxHashMap::default(),
            gc_frame_pool: Vec::new(),
            reg_pool: Vec::new(),
            frame_labels: Vec::new(),
            threads: Default::default(),
            monitors: Default::default(),
            granted_permissions: None,
            target_sdk: 26,
            runtime_sdk: crate::android_build::sdk_int() as u32,
            tcp_sockets: HashMap::new(),
            http_connections: HashMap::new(),
            instant_app: false,
            permission_rationale: HashSet::new(),
            pending_permission_results: Vec::new(),
            pending_sound_loads: Vec::new(),
            toast: None,
            window_decor: HashMap::new(),
            system_ui_visibility: HashMap::new(),
            view_props: HashMap::new(),
            break_iters: HashMap::new(),
            bignums: HashMap::new(),
            last_pc: 0,
            attach_listeners: HashMap::new(),
            attached_views: HashSet::new(),
            gfx: Default::default(),
            sparse: HashMap::new(),
            window_attached: HashSet::new(),
            vto: HashMap::new(),
            vto_by_root: HashMap::new(),
            window_token: None,
            frames: Default::default(),
            frame_pump_active: false,
            activity_callbacks: Default::default(),
            activity_results: HashMap::new(),
            back_dispatchers: HashMap::new(),
            back_callbacks: HashMap::new(),
            intent_meta: HashMap::new(),
            content: Default::default(),
            gc_stats: Default::default(),
            gc_slots_after: 0,
            guest_gc_pending: false,
            next_guest_gc_fuel: 0,
            gc_frames: Vec::new(),
            host_depth: 0,
            stack_size_hint: None,
            entry_sp: 0,
            entry_stack_budget: FALLBACK_NATIVE_STACK_BYTES,
            entry_depth_cap: usize::MAX,
            host_reentrant_depth: 0,
            #[cfg(feature = "jit")]
            jit: {
                let mut j = crate::jit::JitState::default();
                if std::env::var("RD_JIT")
                    .map(|v| v == "on" || v == "1")
                    .unwrap_or(false)
                {
                    if let Err(e) = j.enable() {
                        j.stats.last_error = Some(e);
                    }
                }
                j
            },
        }
    }

    /// Opt in to the bounded integer leaf JIT (default remains interpreter).
    #[cfg(feature = "jit")]
    pub fn enable_jit(&mut self) -> Result<(), String> {
        self.jit.enable()
    }

    #[cfg(feature = "jit")]
    pub fn jit_stats(&self) -> &crate::jit::JitStats {
        &self.jit.stats
    }

    pub fn heap_used(&self) -> usize {
        self.heap.used()
    }

    /// Pico do heap do app (M7 — orçamento `ram_app_heap_mb`).
    pub fn heap_peak(&self) -> usize {
        self.heap.peak()
    }

    /// M8 (38º gap real): descritor da classe de `Application` declarada no
    /// AndroidManifest.xml (`android:name`). Quando presente, `launch_app`
    /// instancia ESSA classe (e não `Landroid/app/Application;`) e roda o
    /// onCreate DEX dela antes do onCreate da activity — como o Android faz.
    pub fn set_application_class(&mut self, application_desc: String) {
        self.fw.application_class = Some(application_desc);
    }

    /// Start a new bounded host/tool operation without losing lifetime counters.
    pub fn reset_fuel_window(&mut self) {
        self.fuel_window_start = self.fuel_used;
    }

    /// M7 (`RD_LAUNCH_TRACE`): marco inicial de uma categoria cronometrada.
    #[inline]
    pub(crate) fn trace_start(&self) -> TraceT0 {
        self.launch_trace
            .as_ref()
            .map(|tr| (std::time::Instant::now(), tr.intr_done_ns.get()))
    }

    #[inline]
    pub(crate) fn trace_resolve(&self, t0: TraceT0) {
        if let (Some(tr), Some((t0, _))) = (&self.launch_trace, t0) {
            LaunchTrace::add(
                &tr.resolve_ns,
                &tr.resolve_calls,
                t0.elapsed().as_nanos() as u64,
            );
        }
    }

    #[inline]
    pub(crate) fn trace_intrinsic(&self, t0: TraceT0, class: &str) {
        if let (Some(tr), Some((t0, done_at_start))) = (&self.launch_trace, t0) {
            let ns = t0.elapsed().as_nanos() as u64;
            // filhos diretos já concluídos durante esta chamada
            let child = tr.intr_done_ns.get().saturating_sub(done_at_start);
            let excl = ns.saturating_sub(child);
            tr.intr_done_ns.set(done_at_start.saturating_add(ns));
            LaunchTrace::add(&tr.intrinsic_ns, &tr.intrinsic_calls, ns);
            let mut by = tr.intrinsic_by_class.borrow_mut();
            match by.get_mut(class) {
                Some(e) => {
                    e.0 = e.0.saturating_add(ns);
                    e.1 = e.1.saturating_add(excl);
                    e.2 = e.2.saturating_add(1);
                }
                None => {
                    by.insert(class.to_string(), (ns, excl, 1));
                }
            }
        }
    }

    #[inline]
    pub(crate) fn trace_string(&self, t0: TraceT0) {
        if let (Some(tr), Some((t0, _))) = (&self.launch_trace, t0) {
            LaunchTrace::add(
                &tr.string_ns,
                &tr.string_calls,
                t0.elapsed().as_nanos() as u64,
            );
        }
    }

    #[inline]
    fn trace_clinit(&self, t0: TraceT0, class: &str) {
        if let (Some(tr), Some((t0, _))) = (&self.launch_trace, t0) {
            let ns = t0.elapsed().as_nanos() as u64;
            LaunchTrace::add(&tr.clinit_ns, &tr.clinit_calls, ns);
            let mut by = tr.clinit_by_class.borrow_mut();
            let e = by.entry(class.to_string()).or_insert((0, 0));
            e.0 = e.0.saturating_add(ns);
            e.1 = e.1.saturating_add(1);
        }
    }

    /// M7: linha única de decomposição do launch (`None` sem a flag).
    /// Formato estável o bastante para grep em scripts de medição.
    /// `true` quando `RD_LAUNCH_TRACE` está ativo para este engine.
    pub fn launch_trace_enabled(&self) -> bool {
        self.launch_trace.is_some()
    }

    /// Zera a telemetria de lançamento. Usado por passo (uma chamada MCP),
    /// para que o relatório de cada passo mostre só o trabalho daquele passo.
    pub fn launch_trace_reset(&mut self) {
        if let Some(tr) = self.launch_trace.as_mut() {
            *tr = LaunchTrace::default();
        }
    }

    pub fn launch_trace_report(&self) -> Option<String> {
        let tr = self.launch_trace.as_ref()?;
        let ms = |ns: u64| ns as f64 / 1.0e6;
        let mut top: Vec<(String, (u64, u64, u64))> = tr
            .intrinsic_by_class
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        // ordenado pelo exclusivo: o inclusivo soma o trabalho aninhado
        top.sort_by_key(|t| std::cmp::Reverse(t.1 .1));
        let top: Vec<String> = top
            .iter()
            .take(12)
            .map(|(k, (incl, excl, n))| {
                format!("{k}=excl {:.1}ms/incl {:.1}ms/{n}", ms(*excl), ms(*incl))
            })
            .collect();
        let mut clinit_top: Vec<(String, (u64, u64))> = tr
            .clinit_by_class
            .borrow()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        clinit_top.sort_by_key(|t| std::cmp::Reverse(t.1 .0));
        let clinit_top: Vec<String> = clinit_top
            .iter()
            .take(8)
            .map(|(k, (incl, n))| format!("{k}=incl {:.1}ms/{n}", ms(*incl)))
            .collect();
        Some(format!(
            "[launch-trace] fuel={} resolve={:.1}ms/{} intrinsic={:.1}ms/{} clinit={:.1}ms/{} clinit_top=[{}] string={:.1}ms/{} top=[{}]",
            self.fuel_used,
            ms(tr.resolve_ns.get()),
            tr.resolve_calls.get(),
            ms(tr.intrinsic_ns.get()),
            tr.intrinsic_calls.get(),
            ms(tr.clinit_ns.get()),
            tr.clinit_calls.get(),
            clinit_top.join(" "),
            ms(tr.string_ns.get()),
            tr.string_calls.get(),
            top.join(" "),
        ))
    }

    pub fn fuel_remaining(&self) -> u64 {
        self.config
            .fuel
            .saturating_sub(self.fuel_used.saturating_sub(self.fuel_window_start))
    }

    pub fn fuel_used(&self) -> u64 {
        self.fuel_used
    }

    /// Ponto de entrada público: invoca um método static e devolve o valor.
    /// Exceções Java não capturadas sobem como `VmExit::Exception`.
    pub fn invoke_static(
        &mut self,
        class: &str,
        method: &str,
        sig: &str,
        args: &[Value],
    ) -> Result<Value, VmExit> {
        #[cfg(feature = "jit")]
        if self.jit.stats.enabled && trace_method_pattern().is_none() {
            if let Some(res) = crate::jit::try_invoke_static_fast(self, class, method, sig, args) {
                return res;
            }
        }
        let param_types = parse_param_types(sig).ok_or_else(|| {
            crate::err::vm_error("INVALID_ARG", format!("assinatura malformada: {sig}"))
        })?;
        if param_types.len() != args.len() {
            return Err(crate::err::vm_error(
                "INVALID_ARG",
                format!(
                    "{sig} pede {} argumentos, recebi {}",
                    param_types.len(),
                    args.len()
                ),
            )
            .into());
        }
        // intrínseco de plataforma (Math/Integer/…) não precisa de DEX
        // (strings placeholder → heap primeiro)
        let args: Vec<Value> = args
            .iter()
            .map(|v| match v {
                Value::StrPlaceholder(s) => {
                    intrinsics::alloc_string(self, s.as_ref().clone()).map(Value::Obj)
                }
                other => Ok(other.clone()),
            })
            .collect::<Result<Vec<_>, VmExit>>()?;
        #[cfg(feature = "react-native-engine")]
        if let Some(v) = crate::react_native_bridge::call_static(self, class, method, sig, &args)? {
            return Ok(v);
        }
        if let Some(v) = crate::intrinsics::call_native_loader(self, class, method, sig, &args)? {
            return Ok(v);
        }
        #[cfg(feature = "advanced-components")]
        if let Some(v) = crate::m9::call_static(self, class, method, sig, &args)? {
            return Ok(v);
        }
        if let Some(v) = intrinsics::call_static_intrinsic(self, class, method, sig, &args)? {
            return Ok(v);
        }
        if let Some(v) = crate::m8::call_m8_static(self, class, method, sig, &args)? {
            return Ok(v);
        }
        if class.starts_with("Landroid/") {
            if let Some(v) = crate::framework::call_host_static(self, class, method, sig, &args)? {
                return Ok(v);
            }
        }
        let Some((dex_idx, def, m)) = self.cp.resolve_method(class, method, sig) else {
            return Err(crate::classpath::unresolved_method(class, method, sig).into());
        };
        if m.access_flags & ACC_STATIC == 0 {
            return Err(crate::err::vm_error(
                "INVALID_ARG",
                format!("{class}->{method}{sig} não é static"),
            )
            .into());
        }
        self.ensure_initialized(class)?;
        let slots = slot_form(&args, &param_types);
        let res = self.call(dex_idx, def, &m, slots);
        #[cfg(feature = "jit")]
        if res.is_ok() && self.jit.stats.enabled {
            let key = ((dex_idx as u64) << 32) | u64::from(m.method_idx);
            if self.jit.is_compiled(key) {
                self.jit.bind_static_ic(class, method, sig, key);
            }
        }
        res
    }

    /// Public entry point: `new C()` — runs `<clinit>` (if pending), allocates
    /// the instance, attaches host state and runs the no-arg constructor.
    pub fn new_instance(&mut self, class: &str) -> Result<ObjRef, VmExit> {
        self.ensure_initialized(class)?;
        let r = self.heap.alloc_instance(class.to_string(), Vec::new())?;
        self.attach_host_state(class, r)?;
        self.invoke_instance(r, "<init>", "()V", &[])?;
        Ok(r)
    }

    /// Public entry point: invoke an instance method on `recv`, resolved from
    /// its runtime class (virtual dispatch). Native methods go through the JNI
    /// bridge like any DEX call.
    pub fn invoke_instance(
        &mut self,
        recv: ObjRef,
        method: &str,
        sig: &str,
        args: &[Value],
    ) -> Result<Value, VmExit> {
        let param_types = parse_param_types(sig).ok_or_else(|| {
            crate::err::vm_error("INVALID_ARG", format!("assinatura malformada: {sig}"))
        })?;
        if param_types.len() != args.len() {
            return Err(crate::err::vm_error(
                "INVALID_ARG",
                format!(
                    "{sig} pede {} argumentos, recebi {}",
                    param_types.len(),
                    args.len()
                ),
            )
            .into());
        }
        let args: Vec<Value> = args
            .iter()
            .map(|v| match v {
                Value::StrPlaceholder(s) => {
                    intrinsics::alloc_string(self, s.as_ref().clone()).map(Value::Obj)
                }
                other => Ok(other.clone()),
            })
            .collect::<Result<Vec<_>, VmExit>>()?;
        let class = self.heap.class_of(recv)?.to_string();
        let Some((dex_idx, def, m)) = self.cp.resolve_method(&class, method, sig) else {
            // `java.lang.reflect.Proxy` objects carry their interfaces and
            // handler in heap fields; forward their method calls before the
            // generic host fallback so guest interfaces dispatch correctly.
            if let Some(v) = crate::reflect::dispatch_proxy(self, method, sig, recv, &args)? {
                return Ok(v);
            }
            // Host receiver (String, collections, java.io, android.*): the
            // same host chains the interpreter's invoke uses.
            let tok = self.enter_stack_frame(false)?;
            let host_res = (|| {
                if let Some(v) = intrinsics::call_instance_intrinsic_mref(
                    self, &class, &class, method, sig, recv, &args,
                )? {
                    return Ok(v);
                }
                if let Some(v) =
                    crate::m8::call_m8_instance(self, &class, method, sig, recv, &args)?
                {
                    return Ok(v);
                }
                if class == "Lcom/google/android/material/navigation/NavigationView;"
                    && method == "getHeaderView"
                {
                    if let Some(value) = crate::androidx_widgets::call_instance(
                        self, &class, method, sig, recv, &args,
                    )? {
                        return Ok(value);
                    }
                }
                if let Some(v) =
                    crate::interp::inherited_android_host(self, &class, method, sig, recv, &args)?
                {
                    return Ok(v);
                }
                if let Some(v) =
                    crate::view_props::fallback(self, &class, method, sig, recv, &args)?
                {
                    return Ok(v);
                }
                Err(crate::classpath::unresolved_method(&class, method, sig).into())
            })();
            self.leave_stack_frame(tok);
            return host_res;
        };
        if m.access_flags & ACC_STATIC != 0 {
            return Err(crate::err::vm_error(
                "INVALID_ARG",
                format!("{class}->{method}{sig} é static"),
            )
            .into());
        }
        let mut slots = vec![Value::Obj(recv)];
        slots.extend(slot_form(&args, &param_types));
        self.call(dex_idx, def, &m, slots)
    }

    /// Monta a forma de registradores (wide → par com WideHi).
    pub fn slot_form_public(&self, args: &[Value], param_types: &[String]) -> Vec<Value> {
        slot_form(args, param_types)
    }

    fn enter_stack_frame(&mut self, count_vm_frame: bool) -> Result<(bool, bool), VmExit> {
        let sp_now = current_stack_addr();
        let combined = self.depth.saturating_add(self.host_depth);
        let used_bytes = self.entry_sp.abs_diff(sp_now);
        let next_reserve = if count_vm_frame {
            FRAME_COST_BYTES
        } else {
            HOST_NEXT_FRAME_RESERVE
        };
        let budget = if !count_vm_frame && self.depth == 0 && self.stack_size_hint.is_none() {
            self.entry_stack_budget.min(UNHINTED_HOST_BUDGET)
        } else {
            self.entry_stack_budget
        };
        let projected_bytes = used_bytes.saturating_add(next_reserve);
        let stack_exceeded = self.entry_sp != 0 && projected_bytes >= budget;
        // #313/#637: a medição do SP (com folga `next_reserve` antes do salto)
        // continua sendo a fonte real. A estimativa ponderada complementa esse
        // guard em builds com frames pequenos para que ciclos host→host parem
        // antes do teto genérico sem penalizar cadeias rasas legítimas.
        let next_frame_cost = if count_vm_frame {
            FRAME_COST_BYTES
        } else {
            HOST_FRAME_COST_BYTES
        };
        let estimated_stack_bytes = self
            .depth
            .saturating_mul(FRAME_COST_BYTES)
            .saturating_add(self.host_depth.saturating_mul(HOST_FRAME_COST_BYTES))
            .saturating_add(next_frame_cost);
        let estimated_stack_exceeded = self.entry_sp != 0 && estimated_stack_bytes >= budget;
        if combined >= self.config.max_depth
            || combined >= self.entry_depth_cap
            || stack_exceeded
            || estimated_stack_exceeded
        {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/StackOverflowError;",
                format!(
                    "profundidade de chamadas ≥ {} (limite do motor: {})",
                    combined,
                    self.config.max_depth.min(self.entry_depth_cap)
                ),
            )));
        }
        let anchored = if self.entry_sp == 0 {
            self.entry_sp = sp_now;
            self.entry_stack_budget =
                stack_budget_with_hint(detect_native_stack_budget(sp_now), self.stack_size_hint);
            // #637: derive a separate DEX-depth ceiling from the measured
            // budget. Host-frame cost is also checked explicitly above because
            // 4 KiB/frame was measured for `catchRecurse`, not host dispatch.
            self.entry_depth_cap =
                (self.entry_stack_budget / FRAME_COST_BYTES).max(MIN_DEPTH_FLOOR);
            true
        } else {
            false
        };
        if count_vm_frame {
            self.depth += 1;
        } else {
            self.host_depth += 1;
        }
        Ok((anchored, count_vm_frame))
    }

    fn leave_stack_frame(&mut self, token: (bool, bool)) {
        if token.1 {
            self.depth = self.depth.saturating_sub(1);
        } else {
            self.host_depth = self.host_depth.saturating_sub(1);
        }
        if token.0 {
            self.entry_sp = 0;
            self.entry_stack_budget = FALLBACK_NATIVE_STACK_BYTES;
            self.entry_depth_cap = usize::MAX;
        }
    }

    /// Checagem de pilha nativa para caminhos que recursam **sem reentrar** no
    /// interpretador — por exemplo `object_to_string`, que chama o intrínseco
    /// diretamente. Sem esta checagem a recursão cresce em frames Rust puros,
    /// nenhum guard é consultado e o processo aborta com SIGABRT em vez de
    /// lançar `StackOverflowError` (#394, caso `ArrayMap` em ciclo).
    /// Usa a âncora `entry_sp` já estabelecida pela entrada externa; não
    /// empilha nem desempilha frame.
    pub(crate) fn check_native_stack(&self) -> Result<(), VmExit> {
        if self.entry_sp == 0 {
            return Ok(());
        }
        let sp_now = current_stack_addr();
        if self.entry_sp.abs_diff(sp_now) >= self.entry_stack_budget {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/StackOverflowError;",
                format!(
                    "profundidade de chamadas ≥ {} (limite do motor: {})",
                    self.depth.saturating_add(self.host_depth),
                    self.config.max_depth
                ),
            )));
        }
        Ok(())
    }

    /// Executa um frame completo (loop de interpretador em `interp.rs`).
    pub(super) fn call(
        &mut self,
        dex_idx: usize,
        def: ClassDef,
        m: &EncodedMethod,
        ins: Vec<Value>,
    ) -> Result<Value, VmExit> {
        let sp_check = current_stack_addr();
        let combined = self.depth.saturating_add(self.host_depth);
        if combined >= self.config.max_depth
            || (self.entry_sp != 0 && self.entry_sp.abs_diff(sp_check) >= self.entry_stack_budget)
        {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/StackOverflowError;",
                format!(
                    "profundidade de chamadas ≥ {} (limite do motor: {})",
                    combined, self.config.max_depth
                ),
            )));
        }
        if let Some(pat) = trace_method_pattern() {
            let label = self.method_label(dex_idx, m);
            if label.contains(pat) {
                eprintln!("T/RustyDroid: call {label} depth={}", self.depth);
            }
        }
        let Some(code) = self.cp.code(dex_idx, m.code_off)? else {
            if m.access_flags & ACC_NATIVE != 0 {
                #[cfg(feature = "native")]
                {
                    let r = self.cp.method_ref(dex_idx, m.method_idx)?;
                    let nat_tok = self.enter_stack_frame(true)?;
                    let nat_res = crate::native::invoke(
                        self,
                        &r.class,
                        &r.name,
                        &r.proto,
                        m.access_flags & ACC_STATIC != 0,
                        &ins,
                    );
                    self.leave_stack_frame(nat_tok);
                    return nat_res;
                }
                #[cfg(not(feature = "native"))]
                return Err(crate::err::not_implemented(format!(
                    "método nativo {}",
                    self.method_label(dex_idx, m)
                ))
                .into());
            }
            return Err(crate::err::vm_error(
                "NOT_FOUND",
                format!(
                    "método {} sem corpo (abstrato?)",
                    self.method_label(dex_idx, m)
                ),
            )
            .into());
        };
        // AG-09: cobertura de métodos — o corpo existe e vai executar.
        self.coverage
            .insert(((dex_idx as u64) << 32) | u64::from(m.method_idx));
        #[cfg(feature = "jit")]
        if self.jit.stats.enabled {
            let key = ((dex_idx as u64) << 32) | u64::from(m.method_idx);
            if let Some(value) = crate::jit::try_exec_method(self, dex_idx, m, key, &code, &ins)? {
                return Ok(value);
            }
        }
        let stack_tok = self.enter_stack_frame(true)?;
        // Ponto de partida DEX-corrto do invoke-super: a SUPER da classe que
        // DECLARA o frame atual (não `super(mref.class)` — Dalvik Reference).
        // Resolvido aqui onde temos o ClassDef do frame em mãos.
        // `Arc<Dex>` local: o empréstimo da superclasse não prende `self`, então
        // não há `String` por chamada (antes: um `to_string()` a cada invoke).
        let dex_rc = self.cp.dexes[dex_idx].clone();
        let frame_super: Option<&str> = {
            let s = dex_rc.type_str(def.superclass_idx);
            if s.is_empty() || s == "?" {
                None
            } else {
                Some(s)
            }
        };
        // p0 是可写寄存器，只有入帧时的实例才有资格调用本帧的直接父类构造器。
        let constructor = ins.first().and_then(|value| {
            let Value::Obj(this) = value else {
                return None;
            };
            if m.access_flags & (ACC_STATIC | rd_dex::fields::ACC_CONSTRUCTOR)
                != rd_dex::fields::ACC_CONSTRUCTOR
            {
                return None;
            }
            let id = dex_rc.method(m.method_idx).ok()?;
            (u32::from(id.class_idx) == def.class_idx && dex_rc.string(id.name_idx) == "<init>")
                .then(|| (*this, dex_rc.type_str(def.class_idx)))
        });
        // 显式重调 <clinit> 或递归进入同一帧不属于首次类初始化。
        let static_ctor = ACC_STATIC | rd_dex::fields::ACC_CONSTRUCTOR;
        let initializing = m.access_flags == static_ctor
            && self.clinit_running.contains(dex_rc.type_str(def.class_idx))
            && !self.frame_labels.contains(&(dex_idx, m.method_idx));
        let caller = interp::Caller {
            superclass: frame_super,
            constructor,
            initializer: initializing.then_some(m.method_idx),
        };
        self.frame_labels.push((dex_idx, m.method_idx));
        let scope_depth = self.heap.gc_scope_depth();
        if self.gc_frames.is_empty() {
            self.heap.gc_host_enter(true);
        }
        self.heap.gc_guest_enter();
        let mut roots = self.gc_frame_pool.pop().unwrap_or_default();
        roots.clear();
        roots.extend(ins.iter().filter_map(|v| match v {
            Value::Obj(r) => Some(*r),
            _ => None,
        }));
        self.gc_frames.push(roots);
        let mut ret = interp::exec_frame(self, dex_idx, &caller, code.clone(), ins);
        if let Some(mut done) = self.gc_frames.pop() {
            done.clear();
            self.gc_frame_pool.push(done);
        }
        self.heap.gc_scope_restore(scope_depth);
        // A guest allocation returned into a Rust host temporary must survive
        // the host's next guest callback, even before it is stored in a table.
        match &ret {
            Ok(Value::Obj(r)) => self.heap.gc_pin_return(*r),
            Err(VmExit::Exception(t)) => {
                if let Some(r) = t.obj {
                    self.heap.gc_pin_return(r);
                }
            }
            _ => {}
        }
        self.leave_stack_frame(stack_tok);
        self.frame_labels.pop();
        // Observabilidade opt-in (default off — nenhuma saída existente muda):
        // exceção Java que este frame NÃO tratou recebe a linha "at" do frame
        // ao desempilhar (estilo JVM, innermost primeiro). Erros estruturados
        // da VM não são Java e não ganham frames.
        if self.config.exception_trace {
            match ret {
                Err(VmExit::Exception(ref mut t)) => {
                    let line = format!("\n  at {}", self.method_label(dex_idx, m));
                    t.message.get_or_insert_with(String::new).push_str(&line);
                    // A VM-built exception already has its heap object, which
                    // is what guest catch blocks see. Mirror the frame into
                    // its `rd_trace` so caught-and-rethrown exceptions keep
                    // the guest stack.
                    if let Some(obj) = t.obj {
                        let prev = match self.heap.get_field(obj, "rd_trace") {
                            Ok(Value::Obj(r)) => {
                                self.heap.as_str(r).map(str::to_string).unwrap_or_default()
                            }
                            _ => String::new(),
                        };
                        if prev.matches("\n  at ").count() < 24 {
                            if let Ok(r) = self.heap.alloc_string(prev + &line) {
                                let _ = self.heap.put_field(obj, "rd_trace", Value::Obj(r));
                            }
                        }
                    }
                }
                // Structured VM errors (NOT_FOUND/NOT_IMPLEMENTED/...) get
                // the guest stack too, so an agent can see which app code
                // hit the gap. The green-thread park signal is control flow,
                // not an error.
                Err(VmExit::Error(ref mut e)) if e.code != crate::threads::PARK_SIGNAL => {
                    if !e.cause.contains("\n  at ") {
                        // innermost frame: name the faulting instruction
                        let pc = self.last_pc;
                        if let Some((_, insn)) = code.instructions.iter().find(|(a, _)| *a == pc) {
                            let mut d = format!("{insn:?}");
                            d.truncate(160);
                            e.cause.push_str(&format!(" [pc 0x{pc:x}: {d}]"));
                        }
                    }
                    let line = format!("\n  at {}", self.method_label(dex_idx, m));
                    e.cause.push_str(&line);
                }
                _ => {}
            }
        }
        ret
    }

    /// Snapshot de cobertura de métodos (AG-09): denominador = métodos com
    /// corpo (`code_off != 0`) nos DEX do classpath; numerador = corpos que
    /// executaram neste Engine. Classes host (framework/intrinsics) não
    /// entram — não são código DEX do app.
    pub fn coverage_snapshot(&mut self) -> CoverageSnapshot {
        let mut classes = Vec::new();
        let mut methods_total = 0u32;
        let mut methods_executed = 0u32;
        for dex_idx in 0..self.cp.dexes.len() {
            // clone barato: ClassDef é pequeno e evita briga de borrow com
            // class_data(&mut self)
            let defs = self.cp.dexes[dex_idx].class_defs.clone();
            for def in &defs {
                let Ok(Some(data)) = self.cp.class_data(dex_idx, def) else {
                    continue;
                };
                let mut total = 0u32;
                let mut executed = 0u32;
                for m in data
                    .direct_methods
                    .iter()
                    .chain(data.virtual_methods.iter())
                {
                    if m.code_off == 0 {
                        continue; // abstract/native — não executável aqui
                    }
                    total += 1;
                    if self
                        .coverage
                        .contains(&(((dex_idx as u64) << 32) | u64::from(m.method_idx)))
                    {
                        executed += 1;
                    }
                }
                if total == 0 {
                    continue;
                }
                methods_total += total;
                methods_executed += executed;
                classes.push(ClassCoverage {
                    class: self.cp.type_str(dex_idx, def.class_idx),
                    methods_total: total,
                    methods_executed: executed,
                });
            }
        }
        CoverageSnapshot {
            classes_total: classes.len(),
            methods_total,
            methods_executed,
            classes,
        }
    }

    /// Rótulos (`Lcls;->nome(proto)`) dos corpos DEX que executaram neste
    /// Engine, ordenados alfabeticamente (o conjunto interno não tem ordem —
    /// a saída ordenada é determinística para diffs/relatórios). Cobertura de
    /// **entrada de método** (AG-09), gravada sempre pelo interpretador —
    /// zero custo de config; métodos host (framework/intrinsics) não entram.
    /// Uso: postmortem de diagnóstico (ex.: `rd app run --trace` lista o que
    /// executou antes de uma exceção não capturada).
    pub fn executed_labels(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.coverage.len());
        for key in &self.coverage {
            let dex_idx = (key >> 32) as usize;
            let method_idx = (*key & 0xffff_ffff) as u32;
            if let Ok(r) = self.cp.method_ref(dex_idx, method_idx) {
                out.push(format!("{}->{}{}", r.class, r.name, r.proto));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(super) fn method_label(&self, dex_idx: usize, m: &EncodedMethod) -> String {
        self.label_of(dex_idx, m.method_idx)
    }

    /// Rótulo `Classe->nome(proto)` de um método (mesmo texto de `method_label`).
    pub(crate) fn label_of(&self, dex_idx: usize, method_idx: u32) -> String {
        match self.cp.method_ref(dex_idx, method_idx) {
            Ok(r) => format!("{}->{}{}", r.class, r.name, r.proto),
            Err(_) => format!("method@{method_idx}"),
        }
    }

    // ── inicialização de classe + campos estáticos ──────────────────────────

    /// Garante que a classe passou por static_values + `<clinit>`.
    /// issue #37 (semântica JLS 12.4.2): falha de `<clinit>` converte para
    /// `ExceptionInInitializerError` no primeiro acesso e vira
    /// `NoClassDefFoundError` permanente nos acessos seguintes.
    pub fn ensure_initialized(&mut self, class: &str) -> Result<(), VmExit> {
        if self.clinit_done.contains(class) || self.clinit_running.contains(class) {
            return Ok(());
        }
        if self.clinit_failed.contains(class) {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NoClassDefFoundError;",
                format!("{class} falhou na inicialização anterior (JLS 12.4.2)"),
            )));
        }
        self.clinit_running.insert(class.to_string());
        let t0 = self.trace_start();
        let result = self.initialize_class(class);
        self.trace_clinit(t0, class);
        self.clinit_running.remove(class);
        match result {
            Ok(()) => {
                self.clinit_done.insert(class.to_string());
                Ok(())
            }
            Err(e) => {
                if std::env::var_os("RD_TRACE_CLINIT").is_some() {
                    eprintln!("[clinit-fail] {class}: {e:?}");
                }
                self.clinit_failed.insert(class.to_string());
                // issue #41 (JLS 12.4.2): se a falha VEIO da superclasse (o erro
                // já está embrulhado em EIIE/NCDFE), propaga o erro ORIGINAL —
                // duplo-wrap divergia da JVM e mentia na message
                if let VmExit::Exception(t) = &e {
                    if t.class == "Ljava/lang/ExceptionInInitializerError;"
                        || t.class == "Ljava/lang/NoClassDefFoundError;"
                    {
                        return Err(e);
                    }
                }
                let cause = match &e {
                    VmExit::Exception(t) => {
                        format!("{}: {}", t.class, t.message.clone().unwrap_or_default())
                    }
                    VmExit::Error(rd) => rd.cause.clone(),
                };
                Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ExceptionInInitializerError;",
                    cause,
                )))
            }
        }
    }

    /// Resolução CANÔNICA de constantes estáticas de host não embutidas em
    /// DEX (System.out/.err, TimeUnit, wrappers JDK, java.util.Locale,
    /// constantes do android.jar, …).
    ///
    /// Issue #330: fonte ÚNICA compartilhada pelo bytecode Dalvik `sget*`
    /// (interp.rs, opcodes 0x60..=0x66) e pelo acesso reflexivo
    /// (`Class.getField` / `Field.get(null)` / enum-constant em
    /// intrinsics.rs). Antes da unificação os dois caminhos tinham conjuntos
    /// de providers divergentes (split-brain): o `sget` devolvia 0/Null para
    /// campos que a reflexão enxergava (android_sysservices /
    /// android_stub_surfaces) e a reflexão não via os 8 providers que o
    /// bytecode enxergava (TimeUnit, jtext_format, android_colorspace,
    /// graphics, parcel, platform_base, collections, jtime) — e nenhum via
    /// as constantes `Locale.*`. A ordem dos providers é documentada e
    /// determinística (owners são disjuntos entre providers, então a ordem
    /// define determinismo, não semântica). Hits são cacheados em
    /// `self.statics`: semântica JDK, duas leituras da mesma constante
    /// devolvem o MESMO objeto (identidade), enquanto `Locale.US` permanece
    /// distinto de qualquer `new Locale("en","US")` construído pelo guest.
    pub(crate) fn resolve_host_static(
        &mut self,
        owner: &str,
        field: &str,
    ) -> Result<Option<Value>, VmExit> {
        let key = (owner.to_string(), field.to_string());
        if let Some(v) = self.statics.get(&key).cloned() {
            return Ok(Some(v));
        }
        // issues #43/#48: System.out/.err materializam um PrintStream embutido
        // na primeira leitura (println/print são intrínsecos; a saída vai para
        // stdout/stderr do host; spec PrintStream: nunca lança)
        if owner == "Ljava/lang/System;" && (field == "out" || field == "err") {
            let fd = if field == "err" { 2 } else { 1 };
            let r = self
                .heap
                .alloc_instance(
                    "Ljava/io/PrintStream;".to_string(),
                    vec![("fd".to_string(), Value::Int(fd))],
                )
                .map_err(crate::err::oom_throwable)?;
            let v = Value::Obj(r);
            self.statics.insert(key, v.clone());
            return Ok(Some(v));
        }
        // TimeUnit: instâncias dos 7 enums do JDK (sget já as servia; a
        // reflexão não via — unificado aqui)
        if owner == "Ljava/util/concurrent/TimeUnit;"
            && matches!(
                field,
                "NANOSECONDS"
                    | "MICROSECONDS"
                    | "MILLISECONDS"
                    | "SECONDS"
                    | "MINUTES"
                    | "HOURS"
                    | "DAYS"
            )
        {
            let unit = self.time_unit_obj(field)?;
            let v = Value::Obj(unit);
            self.statics.insert(key, v.clone());
            return Ok(Some(v));
        }
        let v = self.host_static_providers(owner, field)?;
        if let Some(v) = &v {
            self.statics.insert(key, v.clone());
        }
        Ok(v)
    }

    /// Cadeia de providers host estáticos, na ordem canônica do issue #330
    /// (a ordem histórica do `sget`, com os providers que faltavam em cada
    /// lado adicionados no fim de suas metades). Owners são disjuntos entre
    /// providers; cada provider devolve `Ok(None)` para classes que não são
    /// suas.
    fn host_static_providers(&mut self, owner: &str, field: &str) -> Result<Option<Value>, VmExit> {
        if let Some(v) = crate::boxes::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::m8::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        // issue #330: constantes predefinidas de java.util.Locale (antes
        // `sget-object Locale.US` devolvia Null e quebrava <clinit> de APKs
        // reais — org.primftpd_71.apk via DateTimeFormatter.ofPattern)
        if let Some(v) = crate::android_res::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::java_util_logging::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::jnormalizer::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::jbigdecimal::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::org_json::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::jcharset::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::jtext_format::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_colorspace::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_env::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_build::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::graphics::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::parcel::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_util::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::platform_base::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::collections::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::jtime::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        // m10: constantes do android.jar (Context.*_SERVICE, Sensor.TYPE_*,
        // …) existem independem de hardware virtual ativo — mesmo gate do
        // `sget` histórico (feature-only). A reflexão gateava em
        // virtual_hardware_enabled (divergência do split-brain); unificado.
        #[cfg(feature = "virtual-devices")]
        if let Some(v) = crate::m10::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_sysservices::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if owner == crate::android_toast::TOAST {
            return Ok(match field {
                "LENGTH_SHORT" => Some(Value::Int(0)),
                "LENGTH_LONG" => Some(Value::Int(1)),
                _ => None,
            });
        }
        if let Some(v) = crate::android_media::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_anim::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_async_task::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        if let Some(v) = crate::android_stub_surfaces::host_static(self, owner, field)? {
            return Ok(Some(v));
        }
        Ok(None)
    }

    /// issue #57 (JVMS 5.4.3.2): classe DECLARANTE do slot static de um campo
    /// referenciado por `ref_class` — sobe superclasses/interfaces. Classe
    /// fora do DEX (plataforma embutida, ex. System) declara nela mesma
    /// (System.out/err é materializado no sget). Campo inexistente em toda a
    /// cadeia → `NoSuchFieldError` CAPTURÁVEL (antes: default silencioso e,
    /// no sput, slot divergente por referência).
    pub(crate) fn resolve_static_owner(
        &mut self,
        ref_class: &str,
        name: &str,
    ) -> Result<String, VmExit> {
        if self.cp.find_class(ref_class).is_none() {
            return Ok(ref_class.to_string()); // builtin/plataforma: própria
        }
        if let Some(owner) = self.cp.resolve_static_field(ref_class, name) {
            return Ok(owner);
        }
        Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/NoSuchFieldError;",
            format!(
                "campo estático '{name}' não existe em {ref_class} (nem na cadeia de superclasses/interfaces) — JVMS 5.4.3.2"
            ),
        )))
    }

    /// issue #61: valor TIPADO de um recurso (melhor config do arsc) — o que
    /// o LayoutInflater usa para resolver `@dimen`/`@bool` por referência.
    /// Erro tipado se o resid não existe ou o tipo não é representável
    /// (nunca default silencioso — resíduo da deferral da #46).
    pub fn resolve_resource_value(
        &self,
        resid: u32,
    ) -> Result<rd_apk::arsc::ResolvedValue, VmExit> {
        let dev = self.resource_device_config();
        let apk = self.resources()?;
        let arsc = apk
            .arsc
            .as_ref()
            .ok_or_else(|| crate::err::vm_error("RESOURCES_MISSING", "APK sem resources.arsc"))?;
        arsc.resolve_value_for(resid, &dev).ok_or_else(|| {
            crate::err::with_suggestion(
                crate::err::vm_error(
                    "RESOURCE_NOT_FOUND",
                    format!("recurso 0x{resid:08x} não resolvido no resources.arsc (inexistente ou tipo bag/complex)"),
                ),
                "resid inválido para este APK; entradas complexas (bags) não são valores tipados",
            )
            .into()
        })
    }

    fn initialize_class(&mut self, class: &str) -> Result<(), VmExit> {
        // issue #25: JLS 12.4.2 — a superclasse inicializa ANTES da subclasse
        // (o guard de re-entrância em ensure_initialized protege ciclos)
        if let Some(super_desc) = self.cp.superclass_of(class) {
            if super_desc != class {
                self.ensure_initialized(&super_desc)?;
            }
        }
        let Some((dex_idx, def)) = self.cp.find_class(class) else {
            return Ok(()); // classe de plataforma embutida: nada a inicializar
        };
        let (dex_idx, def) = (dex_idx, *def);
        // defaults por tipo + static_values por posição
        let static_values = self.cp.dexes[dex_idx].static_values(&def)?;
        let data = self.cp.class_data(dex_idx, &def)?;
        if let Some(cd) = &data {
            for (i, f) in cd.static_fields.iter().enumerate() {
                let (_fclass, fname, ftype) = self.cp.field_ref(dex_idx, f.field_idx)?;
                let v = match static_values.get(i) {
                    // issue #25: EncodedValue::String alocado no heap — R8/otimizadores
                    // elidem o sput de strings estáticas (viram static_values) e o
                    // campo NÃO pode virar null silenciosamente
                    Some(rd_dex::annotations::EncodedValue::String(idx)) => {
                        let s = self.cp.dexes[dex_idx].string(*idx).to_string();
                        Value::Obj(intrinsics::alloc_string(self, s)?)
                    }
                    Some(ev) => crate::value_from_encoded(ev, &self.cp.dexes[dex_idx])
                        .unwrap_or_else(|| default_for(&ftype)),
                    None => default_for(&ftype),
                };
                self.statics.insert((class.to_string(), fname), v);
            }
        }
        // <clinit> (se existir) — issue #39: procurar APENAS na própria classe.
        // resolve_method sobe a cadeia de supers e re-executaria o <clinit> do
        // ancestral (que já rodou no ensure_initialized(super) acima).
        if let Some((dex_idx, def, m)) = self.cp.find_own_method(class, "<clinit>", "()V") {
            self.call(dex_idx, def, &m, Vec::new())?;
        }
        Ok(())
    }

    // ── exceções ────────────────────────────────────────────────────────────

    /// Procura handler para a exceção lançada em `at_pc`. Materializa o
    /// Throwable como objeto quando o handler vai usá-lo.
    ///
    /// issue #23: o DEX ordena os tries por start_addr — um try EXTERNO que
    /// contém o pc vem antes de um interno. ART/JVM selecionam o MAIS INTERNO
    /// com handler compatível: coletamos todos os tries que cobrem `at_pc` e
    /// vence o de maior start_addr com typed-handler ou catch-all casando.
    pub(super) fn enter_handler(
        &mut self,
        dex_idx: usize,
        code: &Arc<CodeItem>,
        at_pc: usize,
        t: Throwable,
    ) -> Result<usize, VmExit> {
        let mut best: Option<(u32, usize)> = None; // (start_addr, handler_addr)
        for (i, try_item) in code.tries.iter().enumerate() {
            let start = try_item.start_addr as usize;
            if at_pc < start || at_pc >= start + try_item.insn_count as usize {
                continue;
            }
            let handler = &code.handlers[i];
            let mut matched: Option<usize> = None;
            for (type_idx, addr) in &handler.typed {
                let catch_desc = self.cp.type_str(dex_idx, *type_idx);
                if catch_desc == t.class || self.cp.is_subtype(&t.class, &catch_desc) {
                    matched = Some(*addr as usize);
                    break;
                }
            }
            let matched = matched.or(handler.catch_all.map(|a| a as usize));
            if let Some(addr) = matched {
                // mais interno = maior start_addr que ainda cobre o pc
                if best.is_none_or(|(bs, _)| start as u32 >= bs) {
                    best = Some((start as u32, addr));
                }
            }
        }
        best.map(|(_, addr)| Ok(addr))
            .unwrap_or_else(|| Err(VmExit::Exception(t)))
    }

    /// Materializa um Throwable como instância de heap (para move-exception).
    pub(super) fn materialize_throwable(&mut self, t: &Throwable) -> Result<ObjRef, VmExit> {
        if let Some(obj) = t.obj {
            return Ok(obj);
        }
        let msg = match &t.message {
            Some(m) => Value::Obj(
                self.heap
                    .alloc_string(m.clone())
                    .map_err(crate::err::oom_throwable)?,
            ),
            None => Value::Null,
        };
        let obj = self
            .heap
            .alloc_instance(t.class.clone(), vec![("message".to_string(), msg)])
            .map_err(crate::err::oom_throwable)?;
        Ok(obj)
    }

    /// Chave de heap qualificada para um campo de INSTÂNCIA quando o nome é
    /// ambíguo por *field hiding* (JLS 8.3): `SwitchPreference` declara
    /// `mListener` e `Preference` também, então um único slot por nome fazia a
    /// escrita da subclasse sobrescrever o campo da superclasse. O
    /// `PreferenceGroupAdapter` escrevia o adapter em `Preference.mListener`,
    /// o `SwitchPreference.<init>` escrevia o listener booleano na MESMA
    /// entrada, e `Preference.notifyChanged()` lia um
    /// `SwitchPreference$Listener` onde esperava o adapter — NPE em
    /// `mVisiblePreferences.indexOf` no launch real do NewPipe.
    ///
    /// `None` = sem ambiguidade: o slot por nome continua valendo (custo zero
    /// e nenhuma mudança de comportamento para os outros 99% dos campos).
    /// Quando há ambiguidade, a chave vira `declClass#nome`, que é o que o
    /// bytecode descreve: o campo da classe declarante, não "o campo com esse
    /// nome em qualquer nível da hierarquia".
    pub(crate) fn qualified_field_key(
        &mut self,
        recv: crate::heap::ObjRef,
        decl_class: &str,
        fname: &str,
    ) -> Result<Option<String>, VmExit> {
        // Fast path (sem alocar): receptor exatamente da classe declarante.
        let recv_class = match self.heap.class_of(recv) {
            Ok(c) if c == decl_class => return Ok(None),
            Ok(c) => c.to_string(),
            Err(_) => return Ok(None),
        };
        let mut cur = recv_class;
        for _ in 0..16 {
            if cur == decl_class {
                return Ok(None);
            }
            if self.class_declares_field(&cur, fname)? {
                return Ok(Some(format!("{decl_class}#{fname}")));
            }
            match self.cp.superclass_of(&cur) {
                Some(s) => cur = s,
                None => return Ok(None),
            }
        }
        Ok(None)
    }

    /// A classe (do DEX) declara um campo de instância com esse nome?
    /// Classes de plataforma (sem DEX) respondem `false`: elas não participam
    /// do heap por campo e não criam ambiguidade de nome.
    fn class_declares_field(&mut self, class_desc: &str, fname: &str) -> Result<bool, VmExit> {
        if let Some(hit) = self.cp.declares_field_memo_get(class_desc, fname) {
            return Ok(hit);
        }
        let out = self.class_declares_field_uncached(class_desc, fname)?;
        self.cp.declares_field_memo_put(class_desc, fname, out);
        Ok(out)
    }

    fn class_declares_field_uncached(
        &mut self,
        class_desc: &str,
        fname: &str,
    ) -> Result<bool, VmExit> {
        let Some((dex_idx, def)) = self.cp.find_class(class_desc) else {
            return Ok(false);
        };
        let def = *def;
        let Ok(Some(data)) = self.cp.class_data(dex_idx, &def) else {
            return Ok(false);
        };
        for f in &data.instance_fields {
            if f.field_idx == rd_dex::strings::NO_INDEX {
                continue;
            }
            if let Ok(fr) = self.cp.field_ref_shared(dex_idx, f.field_idx) {
                if fr.1 == fname {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Texto de uma exceção que escapou, com a cadeia `Caused by:` (Lei 1:
    /// o agente vê a causa real, não só o embrulho que o app lançou).
    pub fn describe_throwable(&self, t: &Throwable) -> String {
        crate::throwable::describe_with_causes(self, t)
    }

    /// Cria um Throwable VM-built (ArithmeticException, NPE, …) com objeto.
    pub(super) fn vm_exception(&mut self, class: &str, message: &str) -> Result<Throwable, VmExit> {
        let obj = self
            .heap
            .alloc_instance(class.to_string(), Vec::new())
            .map_err(crate::err::oom_throwable)?;
        let msg_ref = self
            .heap
            .alloc_string(message.to_string())
            .map_err(crate::err::oom_throwable)?;
        crate::err::put_field_result(self.heap.put_field(obj, "message", Value::Obj(msg_ref)))?;
        Ok(Throwable {
            class: class.to_string(),
            message: Some(message.to_string()),
            obj: Some(obj),
        })
    }
}

/// Valor default por descritor de campo.
pub fn default_for(desc: &str) -> Value {
    match desc {
        "J" => Value::Long(0),
        "F" => Value::Float(0.0),
        "D" => Value::Double(0.0),
        "L" | "Z" | "B" | "C" | "S" | "I" => Value::Int(0),
        d if d.starts_with('L') || d.starts_with('[') => Value::Null,
        _ => Value::Int(0),
    }
}

/// Converte args tipados para a forma de registradores (wide = 2 slots).
pub fn slot_form(args: &[Value], param_types: &[String]) -> Vec<Value> {
    let mut out = Vec::with_capacity(args.len() + 2);
    for (v, t) in args.iter().zip(param_types) {
        let is_wide = t == "J" || t == "D";
        match (is_wide, v) {
            (true, Value::Long(l)) => {
                out.push(Value::Long(*l));
                out.push(Value::WideHi);
            }
            (true, Value::Double(d)) => {
                out.push(Value::Double(*d));
                out.push(Value::WideHi);
            }
            (_, Value::Long(l)) => {
                // arg passado como long mas param não-wide: trunca (IJ misto é
                // erro do caller; tolerar com truncamento explícito)
                out.push(Value::Int(*l as i32));
            }
            (_, other) => out.push(other.clone()),
        }
    }
    out
}

/// Quebra `(params)ret` em descritores de parâmetro.
/// issue #37: assinatura malformada (ex. `(Lfoo)` sem `;`, `[` solto, letra
/// inválida) devolve None — erro tipado no chamador, nunca pânico/abort
/// (o loop antigo `while b[i] != b';'` estourava o buffer).
/// M8: parâmetros de uma assinatura Dalvik (para slotize de chamadas DEX
/// feitas pelo host, ex.: callbacks de adapter/dialog/broadcast).
pub fn parse_params_for_m8(sig: &str) -> Vec<String> {
    parse_param_types(sig).unwrap_or_default()
}

pub fn parse_param_types(sig: &str) -> Option<Vec<String>> {
    let rest = sig.strip_prefix('(')?;
    let close = rest.rfind(')')?;
    let params = &rest[..close];
    let mut out = Vec::new();
    let b = params.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i] == b'[' {
            i += 1;
        }
        if i >= b.len() {
            return None; // `[` sem componente
        }
        match b[i] {
            b'L' => {
                while i < b.len() && b[i] != b';' {
                    i += 1;
                }
                if i >= b.len() {
                    return None; // classe sem terminador `;`
                }
            }
            b'J' | b'F' | b'D' | b'B' | b'Z' | b'C' | b'S' | b'I' => {}
            _ => return None, // desc de parâmetro inválido
        }
        i += 1;
        out.push(params[start..i].to_string());
    }
    Some(out)
}

fn trace_method_pattern() -> Option<&'static str> {
    static PAT: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PAT.get_or_init(|| {
        std::env::var("RD_TRACE_METHOD")
            .ok()
            .filter(|s| !s.is_empty())
    })
    .as_deref()
}

#[cfg(all(test, target_os = "linux"))]
mod stack_budget_tests {
    use super::guard_page_below;

    /// Linha real de `/proc/thread-self/maps` para uma pilha de thread da glibc:
    /// a página guarda `PROT_NONE` vem imediatamente abaixo.
    #[test]
    fn thread_stack_with_guard_page_is_trusted() {
        let lo = 0x7f30_5233_e000usize;
        let lines = [
            "7f305233d000-7f305233e000 ---p 00000000 00:00 0",
            "7f305233e000-7f3052540000 rw-p 00000000 00:00 0",
        ];
        assert!(guard_page_below(&lines, lo));
    }

    /// O caso que quebrava o CI (#313/#394): o kernel funde a pilha com
    /// mapeamentos anônimos vizinhos, então a VMA que contém o SP é muito maior
    /// que a pilha real e não há página guarda para ancorar `hi - lo`.
    #[test]
    fn merged_anonymous_vma_is_not_trusted() {
        let lo = 0x7f30_5233_e000usize;
        let lines = [
            "7f3052000000-7f305233e000 rw-p 00000000 00:00 0",
            "7f305233e000-7f3052540000 rw-p 00000000 00:00 0",
        ];
        assert!(!guard_page_below(&lines, lo));
    }

    /// Região isolada (sem vizinho adjacente): também não é confiável.
    #[test]
    fn isolated_vma_without_adjacent_guard_is_not_trusted() {
        let lo = 0x7f30_5233_e000usize;
        let lines = [
            "7f3051b3c000-7f3051b3d000 r--p 00000000 08:01 1234 /usr/lib/libc.so.6",
            "7f305233e000-7f3052540000 rw-p 00000000 00:00 0",
        ];
        assert!(!guard_page_below(&lines, lo));
    }

    /// A guarda só vale se for *imediatamente* anterior.
    #[test]
    fn non_adjacent_guard_page_is_not_trusted() {
        let lo = 0x7f30_5233_e000usize;
        let lines = [
            "7f305233c000-7f305233d000 ---p 00000000 00:00 0",
            "7f305233e000-7f3052540000 rw-p 00000000 00:00 0",
        ];
        assert!(!guard_page_below(&lines, lo));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod native_stack_budget_tests {
    use super::*;

    #[test]
    fn host_recursion_caps_inflated_stack_estimates_and_unwinds() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        let outer = vm.enter_stack_frame(false).unwrap();
        // 固定一个偏大的估计值，使测试与内核是否合并相邻栈无关。
        vm.entry_stack_budget = 8 * 1024 * 1024;
        let mut nested = Vec::new();
        for _ in 1..10 {
            nested.push(vm.enter_stack_frame(false).unwrap());
        }
        let err = vm.enter_stack_frame(false).unwrap_err();
        let overflow = "Ljava/lang/StackOverflowError;";
        assert!(matches!(err, VmExit::Exception(e) if e.class == overflow));
        for token in nested.into_iter().rev() {
            vm.leave_stack_frame(token);
        }
        vm.leave_stack_frame(outer);
        assert_eq!((vm.host_depth, vm.entry_sp), (0, 0));

        vm.set_native_stack_size_hint(APP_RUNTIME_STACK_BYTES);
        let mut frames = Vec::new();
        for _ in 0..16 {
            frames.push(vm.enter_stack_frame(false).unwrap());
        }
        for token in frames.into_iter().rev() {
            vm.leave_stack_frame(token);
        }
    }

    #[test]
    fn explicit_stack_hint_applies_guard_and_headroom_without_changing_fallback() {
        let measured = FALLBACK_NATIVE_STACK_BYTES;
        assert_eq!(stack_budget_with_hint(measured, None), measured);
        let requested = APP_RUNTIME_STACK_BYTES / 2;
        assert_eq!(
            stack_budget_with_hint(measured, Some(requested)),
            requested - NATIVE_STACK_GUARD_RESERVE - NATIVE_STACK_HEADROOM
        );
    }

    /// #469: em thread de 2 MiB, o orçamento deixa pelo menos 1 MiB de folga
    /// entre o orçamento e o início (base) da pilha — margem para o último
    /// salto host→host antes da próxima checagem.
    ///
    /// #643 (robustez ao layout do runner): a folga de 1 MiB só é EXIGÍVEL
    /// quando a VMA é uma pilha de thread de verdade — ancorada pela página
    /// guarda `PROT_NONE` logo abaixo (glibc). No runner do CI (glibc mais
    /// nova), a pilha de 2 MiB pode nascer FUNDIDA com mapeamentos anônimos
    /// vizinhos e sem a guarda visível: aí `hi - lo` não descreve a pilha e
    /// o teto cai para o fallback — o orçamento correto é o piso relativo
    /// (#637), e o teste passa a exigir a invariante universal
    /// (`budget ≤ folga real`), não a folga de 1 MiB que a VMA fundida não
    /// pode prometer. Sem isso o próprio teste virava flake no runner.
    #[test]
    fn two_mib_thread_budget_keeps_one_mib_headroom_469() {
        let handle = std::thread::Builder::new()
            .name("budget-469".into())
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let sp = current_stack_addr();
                // Single /proc/thread-self/maps snapshot shared between budget
                // calculation and invariant checks (avoids TOCTOU VMA merges).
                let info = stack_vma_info(sp);
                let budget = match info {
                    Some(vma) => budget_for_vma(sp, vma),
                    None => detect_native_stack_budget(sp),
                };
                let lo = info.map(|(lo, _, _, _)| lo);
                let anchored = info.is_some_and(|(_, _, _, anchored)| anchored);
                (budget, lo, anchored, sp)
            })
            .expect("spawn 2 MiB thread");
        let (budget, lo, anchored, sp) = handle.join().expect("budget thread");
        if let Some(lo) = lo {
            assert!(
                budget <= sp - lo,
                "orçamento {budget} B excede a folga real de {} B (#643)",
                sp - lo
            );
            if anchored {
                assert!(
                    sp - lo - budget >= NATIVE_STACK_HEADROOM,
                    "orçamento {budget} B deixa menos de 1 MiB de folga (pilha {} B)",
                    sp - lo
                );
            }
        }
        assert!(budget >= 256 * 1024, "orçamento {budget} B abaixo do piso");
    }

    /// #643 (flake do job NDK no CI): o piso do orçamento nunca pode exceder a
    /// folga REAL entre o SP e a base da pilha. Antes do fix, em threads de
    /// 320 KiB o orçamento vinha no piso absoluto (64 KiB) enquanto a folga
    /// restante podia ser menor — o guard em bytes não disparava antes da
    /// guard page do SO e o processo abortava com SIGABRT (#637 intermitente:
    /// dependia do layout de VMA/mmap do runner). Aqui a invariante é direta:
    /// `budget ≤ free_raw` para qualquer pilha de thread detectável.
    #[test]
    fn budget_floor_never_exceeds_real_stack_headroom_643() {
        for kib in [256usize, 320, 512, 2048] {
            let handle = std::thread::Builder::new()
                .name(format!("budget-643-{kib}"))
                .stack_size(kib * 1024)
                .spawn(move || {
                    let sp = current_stack_addr();
                    // Single /proc/thread-self/maps snapshot shared with budget_for_vma.
                    stack_vma_info(sp).map(|vma| (budget_for_vma(sp, vma), sp - vma.0))
                })
                .expect("spawn budget probe thread");
            if let Some((budget, free_raw)) = handle.join().expect("join budget probe thread") {
                assert!(
                    budget <= free_raw,
                    "{kib} KiB: orçamento {budget} B excede a folga real de {free_raw} B — \
                     o piso não pode fabricar pilha que não existe"
                );
            }
        }
    }
}

#[cfg(test)]
mod launch_trace_tests {
    use super::*;

    #[test]
    fn step_reset_zeroes_counters_and_report_lists_clinit_by_class() {
        let mut vm = Engine::new(Vec::new(), VmConfig::default());
        assert!(!vm.launch_trace_enabled());
        vm.launch_trace = Some(LaunchTrace::default());
        assert!(vm.launch_trace_enabled());

        vm.trace_clinit(Some((std::time::Instant::now(), 0)), "Lx/A;");
        let before = vm.launch_trace_report().unwrap();
        assert!(!before.contains("clinit=0.0ms/0"), "{before}");
        assert!(before.contains("Lx/A;=incl"), "{before}");

        vm.launch_trace_reset();
        let after = vm.launch_trace_report().unwrap();
        assert!(after.contains("clinit=0.0ms/0"), "{after}");
        assert!(after.contains("clinit_top=[]"), "{after}");
    }
}
