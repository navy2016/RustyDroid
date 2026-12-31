//! Intrínsecos de plataforma — métodos de java.lang que o M2 executa
//! nativamente (as classes não estão no DEX). Qualquer método de plataforma
//! não listado responde `NOT_IMPLEMENTED` com o alvo nomeado (Lei 1).

use crate::engine::Engine;
use crate::err::{not_implemented, Throwable, VmExit};
use crate::heap::HeapObj;
use crate::repr;
use crate::value::Value;

pub use crate::android_display::{
    dispatch_display_event, EVENT_FLAG_DISPLAY_ADDED, EVENT_FLAG_DISPLAY_CHANGED,
    EVENT_FLAG_DISPLAY_REMOVED,
};

const STRING: &str = "Ljava/lang/String;";
const CHAR_SEQUENCE: &str = "Ljava/lang/CharSequence;";
const SB: &str = "Ljava/lang/StringBuilder;";
const OBJECT: &str = "Ljava/lang/Object;";
/// M8 (compat real): primeiro gap de launch do app real org.primftpd 8.2.
const ATOMIC_REF: &str = "Ljava/util/concurrent/atomic/AtomicReference;";
/// M8: nono gap do launch real (`AtomicInteger.<init>`). Mesmo padrão do
/// AtomicReference (campo de heap `value`), aritmética i32 com semântica
/// Java (overflow silencioso — wrapping). VM single-threaded ⇒ CAS exato.
const ATOMIC_INT: &str = "Ljava/util/concurrent/atomic/AtomicInteger;";
const ATOMIC_REF_ARRAY: &str = "Ljava/util/concurrent/atomic/AtomicReferenceArray;";
/// M8: views/iteradores (13º gap: `LinkedHashMap.entrySet`). Views são
/// SNAPSHOTS independentes da coleção de origem (em Java são vivas — desvio
/// documentado); ordem = ordem de inserção (estado é Vec).
const VIEW_SET: &str = "Ljava/util/HashSet;";
const MAP_ENTRY: &str = "Ljava/util/Map$Entry;";
const SIMPLE_ENTRY: &str = "Ljava/util/AbstractMap$SimpleEntry;";
const IMMUTABLE_ENTRY: &str = "Ljava/util/AbstractMap$SimpleImmutableEntry;";
const ITERATOR: &str = "Ljava/util/Iterator;";
const EXECUTORS: &str = "Ljava/util/concurrent/Executors;";
/// Fábrica de threads do `Executors.defaultThreadFactory()` (host).
const DEFAULT_TF: &str = "Ljava/util/concurrent/Executors$DefaultThreadFactory;";
const KOTLIN_REFLECTION: &str = "Lkotlin/jvm/internal/Reflection;";
const EXECUTOR: &str = "Ljava/util/concurrent/Executor;";
const EXECUTOR_SVC: &str = "Ljava/util/concurrent/ExecutorService;";
const FORK_JOIN_POOL: &str = "Ljava/util/concurrent/ForkJoinPool;";
/// `new ThreadPoolExecutor(...)` (CameraX builds its own executor this way).
/// It is the same inline executor as `Executors.newFixedThreadPool`: the VM is
/// single-threaded, so pool size, keep-alive, queue and custom rejection
/// handler are accepted and not applied (documented in `compat_gaps`).
const THREAD_POOL_EXECUTOR: &str = "Ljava/util/concurrent/ThreadPoolExecutor;";
const ABSTRACT_EXECUTOR_SERVICE: &str = "Ljava/util/concurrent/AbstractExecutorService;";
const SCHEDULED_POOL: &str = "Ljava/util/concurrent/ScheduledThreadPoolExecutor;";
const SCHEDULED_POOL_FACTORY_CTOR: &str = "(ILjava/util/concurrent/ThreadFactory;)V";
const SCHEDULED_FUTURE: &str = "Ljava/util/concurrent/ScheduledFuture;";
const SYNC_QUEUE: &str = "Ljava/util/concurrent/SynchronousQueue;";
const FUTURE: &str = "Ljava/util/concurrent/Future;";
/// M8: 24º gap do launch real (`ServiceLoader.load`). Sem leitura de
/// `META-INF/services` no APK, o loader é deliberadamente vazio; isso mantém
/// o caminho de inicialização vivo sem inventar providers que não existem.
const SERVICE_LOADER: &str = "Ljava/util/ServiceLoader;";
/// Enumeration é o cursor legado da JDK 1.0 — semanticamente o mesmo cursor
/// do Iterator host (`HostObj::Iter`), agora também usado para recursos APK.
const ENUMERATION: &str = "Ljava/util/Enumeration;";
const REFLECT_FIELD: &str = "Ljava/lang/reflect/Field;";
const UNSAFE_CLASS: &str = "Lsun/misc/Unsafe;";
const TIME_UNIT: &str = "Ljava/util/concurrent/TimeUnit;";
use crate::framework::{CLASS, THREAD};
const MATH: &str = "Ljava/lang/Math;";
/// M8 (compat real): coleções java.util host — segundo gap de launch do
/// org.primftpd (`WeakHashMap.<init>`). WeakHashMap ≡ HashMap (sem GC na
/// arena, entradas nunca são limpas — limitação documentada); LinkedList
/// ≡ ArrayList (mesmo contrato de List para os métodos suportados).
/// M8: base de enums — terceiro gap do launch real (EIIE em Enum.<init>).
const ENUM: &str = "Ljava/lang/Enum;";
/// M8: família java.lang.ref — quarto gap do launch real (WeakReference.
/// <init>). O GC (`gc.rs`) limpa o referent de WeakReference/PhantomReference
/// quando nada mais o alcança; SoftReference fica forte (Android só limpa sob
/// pressão de memória). Limpas com fila registrada vão para a ReferenceQueue.
/// M8: quinto gap do launch real — `newUpdater(Class,Class,String)` caía no
/// NOT_IMPLEMENTED tipado do catch-all `Ljava/`. Updater host: captura o NOME
/// do campo e opera via get_field/put_field (sem volatile/checks — VM
/// single-threaded, documentado).
const ARFU: &str = "Ljava/util/concurrent/atomic/AtomicReferenceFieldUpdater;";
const ALFU: &str = "Ljava/util/concurrent/atomic/AtomicLongFieldUpdater;";
const AIFU: &str = "Ljava/util/concurrent/atomic/AtomicIntegerFieldUpdater;";
const WEAK_REF: &str = "Ljava/lang/ref/WeakReference;";
const SOFT_REF: &str = "Ljava/lang/ref/SoftReference;";
const REF_QUEUE: &str = "Ljava/lang/ref/ReferenceQueue;";
const HASH_MAP: &str = "Ljava/util/HashMap;";
const PROPERTIES: &str = "Ljava/util/Properties;";
const OUTPUT_STREAM: &str = "Ljava/io/OutputStream;";
const RUNNING_APP_PROCESS_INFO: &str = "Landroid/app/ActivityManager$RunningAppProcessInfo;";
/// `java.util.EnumMap`: chaves são constantes de enum. O modelo host é o mesmo
/// `HostObj::Map` do HashMap (o estado guarda as chaves como objetos; a ordem de
/// enumeração das constantes não é reconstruída — documentado, não inventado).
const ENUM_MAP: &str = "Ljava/util/EnumMap;";
/// M8 (40º gap real): classe-marcadora host da view de
/// `Collections.unmodifiableMap` — mutações → UOE, leituras delegam.
const UNMODIFIABLE_MAP: &str = "Ljava/util/Collections$UnmodifiableMap;";
/// M8 (41º gap real): idem para `Collections.singletonList`.
pub(crate) const SINGLETON_LIST: &str = "Ljava/util/Collections$SingletonList;";
/// M8 (43º gap real): idem para `Collections.unmodifiableSet`.
const UNMODIFIABLE_SET: &str = "Ljava/util/Collections$UnmodifiableSet;";
const WEAK_MAP: &str = "Ljava/util/WeakHashMap;";
/// M8: 25º gap do launch real (`LinkedHashSet.<init>`). Reusa o estado List
/// dos demais Sets: deduplicação por igualdade Java e ordem de inserção.
const LINKED_SET: &str = "Ljava/util/LinkedHashSet;";
/// M8: host LinkedHashMap uses Map's ordered Vec state; the `(IFZ)V` form
/// records access-order mode and moves accessed entries to the tail.
const LINKED_MAP: &str = "Ljava/util/LinkedHashMap;";
/// M8: 17º gap do launch real (`ConcurrentHashMap.<init>`). VM
/// single-threaded ⇒ sem segmentação/concorrência: mesmo estado e métodos do
/// HashMap host. `putIfAbsent`/`computeIfAbsent` ficam para sondagem futura.
const CONCURRENT_MAP: &str = "Ljava/util/concurrent/ConcurrentHashMap;";
/// M8: 18º gap do launch real (`LinkedBlockingQueue.<init>`). FIFO sobre o
/// estado List. BLOQUEANTES (take/put com condição) são fail-fast em VM
/// single-threaded: bloquear sem outra thread = deadlock ⇒ `take`/`poll(J,…)`
/// com fila vazia materializam `IllegalStateException` tipado (honesto:
/// prefere falha visível a pendurar). `offer`/`add`/`poll()`/`peek` normais.
const BLOCKING_Q: &str = "Ljava/util/concurrent/LinkedBlockingQueue;";
/// Gap do Gallery (`PriorityBlockingQueue.<init>`). Min-heap sobre o estado
/// List (ordenado, menor no índice 0). Ordenação por `Comparator` (campo
/// `rd_comparator`) ou por `Comparable.compareTo` via DEX. Bloqueantes
/// fail-fast como o LinkedBlockingQueue.
const PRIORITY_Q: &str = "Ljava/util/concurrent/PriorityBlockingQueue;";
/// ConcurrentLinkedQueue: FIFO não bloqueante, sem null (mesmo modelo host do LBQ).
const CONCURRENT_LINKED_QUEUE: &str = "Ljava/util/concurrent/ConcurrentLinkedQueue;";
const VALUE_ANIMATOR: &str = "Landroid/animation/ValueAnimator;";
const BIT_SET: &str = "Ljava/util/BitSet;";
/// M8: 19º gap do launch real (`ThreadLocal.<init>`). Single-threaded ⇒ um
/// valor por ThreadLocal (campo de heap "tl_value" + flag "tl_set"): `get`
/// chama `initialValue()` (DEX) na primeira leitura, como na JDK;
/// `withInitial(Supplier)` fica para sondagem futura (exige Callable host).
const THREAD_LOCAL: &str = "Ljava/lang/ThreadLocal;";
/// M8: subclasse direta (mesma família — sem ela o ThreadLocal host não
/// cobria `new InheritableThreadLocal()`, 20º gap sondado). Single-threaded
/// ⇒ "herdável" não tem efeito: comportamento idêntico ao ThreadLocal.
const INHERITABLE_TL: &str = "Ljava/lang/InheritableThreadLocal;";
/// Coleções abstratas da plataforma modeladas no classpath cujo `<init>()V`
/// é no-op host (M8, 37º gap) — ver `call_instance_intrinsic_mref`.
/// Builders de StrictMode (ver o braço em `instance_intrinsic_core`).
const STRICT_POLICY_BUILDERS: [&str; 2] = [
    "Landroid/os/StrictMode$ThreadPolicy$Builder;",
    "Landroid/os/StrictMode$VmPolicy$Builder;",
];
const ABSTRACT_COLLECTION_CTORS: [&str; 8] = [
    "Ljava/util/ResourceBundle;",
    "Ljava/util/ListResourceBundle;",
    "Ljava/util/AbstractCollection;",
    "Ljava/util/AbstractList;",
    "Ljava/util/AbstractSequentialList;",
    "Ljava/util/AbstractSet;",
    "Ljava/util/AbstractMap;",
    "Ljava/util/AbstractQueue;",
];

const ENUM_SET: &str = "Ljava/util/EnumSet;";

const ARRAY_LIST: &str = "Ljava/util/ArrayList;";

/// `BarcodeScannerImpl.process(InputImage)` sem o módulo do GMS: devolve a
/// `Task` real do ML Kit (`r3/o`) já concluída com lista vazia.
pub(crate) fn barcode_process_empty(vm: &mut Engine) -> Result<Value, VmExit> {
    let list = vm.heap.alloc_instance(ARRAY_LIST.to_string(), vec![])?;
    vm.fw
        .objects
        .insert(list, crate::framework::HostObj::List { elems: Vec::new() });
    let task = vm.new_dex_instance_pub("Lr3/o;")?;
    vm.invoke_instance(task, "<init>", "()V", &[])?;
    vm.invoke_instance(task, "i", "(Ljava/lang/Object;)V", &[Value::Obj(list)])?;
    Ok(Value::Obj(task))
}
const LINKED_LIST: &str = "Ljava/util/LinkedList;";
const VECTOR: &str = "Ljava/util/Vector;";
const STACK: &str = "Ljava/util/Stack;";
/// M8: coleções concorrentes — sexto gap do launch real
/// (`CopyOnWriteArraySet.<init>`). VM single-threaded ⇒ cópia-em-escrita é
/// irrelevante: ArraySet vira Set host (add deduplica) e ArrayList segue o
/// estado List comum.
/// M8: 15º gap do launch real (`ArrayDeque.<init>`). Deque host sobre o
/// estado `List` (frente = índice 0). Como na JDK: NÃO aceita null (NPE) e
/// removeFirst/pop em vazio → NoSuchElementException; poll/peek → null.
const ARRAY_DEQUE: &str = "Ljava/util/ArrayDeque;";
const COW_SET: &str = "Ljava/util/concurrent/CopyOnWriteArraySet;";
const COW_LIST: &str = "Ljava/util/concurrent/CopyOnWriteArrayList;";
const BOOLEAN: &str = "Ljava/lang/Boolean;";
const DOUBLE: &str = "Ljava/lang/Double;";
const FLOAT: &str = "Ljava/lang/Float;";
const INTEGER: &str = "Ljava/lang/Integer;";
const LONG: &str = "Ljava/lang/Long;";
const PRINTSTREAM: &str = "Ljava/io/PrintStream;";
const NFE: &str = "Ljava/lang/NumberFormatException;";
const ARITH: &str = "Ljava/lang/ArithmeticException;";

/// Semântica FLOOR do Java (issue #48): `div_euclid`/`rem_euclid` do Rust são
/// SEMÂNTICA EUCLIDIANA — `floorDiv(4,−3)` Java = −2, `div_euclid` dá −1.
/// floorDiv = truncado com ajuste quando o resto é não-zero e tem sinal
/// oposto ao divisor; floorMod = a − floorDiv·b (com wrapping nos cantos
/// MIN/−1, que a JVM também sofre por contrato).
fn java_floor_div_i32(a: i32, b: i32) -> i32 {
    let q = a.wrapping_div(b);
    let r = a.wrapping_rem(b);
    if r != 0 && ((r < 0) != (b < 0)) {
        q.wrapping_sub(1)
    } else {
        q
    }
}
fn java_floor_mod_i32(a: i32, b: i32) -> i32 {
    a.wrapping_sub(java_floor_div_i32(a, b).wrapping_mul(b))
}
fn java_floor_div_i64(a: i64, b: i64) -> i64 {
    let q = a.wrapping_div(b);
    let r = a.wrapping_rem(b);
    if r != 0 && ((r < 0) != (b < 0)) {
        q.wrapping_sub(1)
    } else {
        q
    }
}
fn java_floor_mod_i64(a: i64, b: i64) -> i64 {
    a.wrapping_sub(java_floor_div_i64(a, b).wrapping_mul(b))
}

/// toString de um objeto para print/println/append(Object)/String.valueOf
/// (issues #43/#48): Str → conteúdo; boxes de plataforma → valor; classe de
/// usuário que DECLARA toString → executa no DEX (pode lançar exceção Java);
/// caso contrário → `Classe@id` (contrato Object).
pub(crate) fn object_to_string(vm: &mut Engine, r: crate::heap::ObjRef) -> Result<String, VmExit> {
    if let Ok(HeapObj::Str(s)) = vm.heap.get(r) {
        return Ok(s.clone());
    }
    // Este caminho chama o intrínseco direto (sem `invoke_instance`), então a
    // recursão de `toString` em estruturas cíclicas não passaria por nenhum
    // guard de pilha e abortaria o processo — ver #394.
    vm.check_native_stack()?;
    crate::arrays::with_host_reentrant(vm, |vm| {
        let cls = vm.heap.class_of(r)?.to_string();
        match call_instance_intrinsic(vm, &cls, "toString", "()Ljava/lang/String;", r, &[])? {
            Some(Value::Obj(sref)) => Ok(vm.heap.as_str(sref)?.to_string()),
            Some(Value::Null) => Ok("null".to_string()),
            Some(_) => Err(crate::err::vm_error(
                "INVALID_FORMAT",
                format!("{cls}->toString() retornou não-string"),
            )
            .into()),
            None => {
                // classe declara toString no DEX: executa de verdade
                if let Some((dex_idx, def, m)) =
                    vm.cp
                        .resolve_method(&cls, "toString", "()Ljava/lang/String;")
                {
                    match vm.call(dex_idx, def, &m, vec![Value::Obj(r)])? {
                        Value::Obj(sref) => Ok(vm.heap.as_str(sref)?.to_string()),
                        Value::Null => Ok("null".to_string()),
                        _ => Err(crate::err::vm_error(
                            "INVALID_FORMAT",
                            format!("{cls}->toString() retornou não-string"),
                        )
                        .into()),
                    }
                } else {
                    Ok(default_to_string(&cls, r))
                }
            }
        }
    })
}

/// Maximum bytes retained in an in-memory [`HostOut::Buffer`].
/// Bounds guest `System.out` loops similarly to Android's circular logcat buffer,
/// keeping the most recent bytes when exceeded.
pub const HOST_OUT_BUFFER_CAP: usize = 8 * 1024 * 1024;

/// Escreve no stdout/stderr do host. PrintStream Java NUNCA lança IOException
/// (spec de java.io.PrintStream) — engolir falha de E/S é a semântica correta.
pub(crate) fn host_print(vm: &Engine, fd: i32, s: &str) {
    use std::io::Write;
    if fd == 2 {
        let _ = std::io::stderr().write_all(s.as_bytes());
        let _ = std::io::stderr().flush();
        return;
    }
    // issue #55: fd=1 do app segue o modo configurado — o CLI roteia para o
    // stderr do host (stdout reservado ao artefato do comando: dump XML/JSON);
    // default da LIB continua stdout (comportamento Java real).
    match vm.fw.app_stdout.clone() {
        HostOut::Std => {
            let _ = std::io::stdout().write_all(s.as_bytes());
            let _ = std::io::stdout().flush();
        }
        HostOut::Stderr => {
            let _ = std::io::stderr().write_all(s.as_bytes());
            let _ = std::io::stderr().flush();
        }
        HostOut::Buffer(buf) => {
            let mut locked = buf.lock().unwrap_or_else(|e| e.into_inner());
            let bytes = s.as_bytes();
            if bytes.len() >= HOST_OUT_BUFFER_CAP {
                locked.clear();
                locked.extend_from_slice(&bytes[bytes.len() - HOST_OUT_BUFFER_CAP..]);
            } else {
                let total = locked.len().saturating_add(bytes.len());
                if total > HOST_OUT_BUFFER_CAP {
                    let drop_len = total - HOST_OUT_BUFFER_CAP;
                    locked.drain(..drop_len);
                }
                locked.extend_from_slice(bytes);
            }
        }
    }
}

// ── issue #55: roteamento da saída do app ───────────────────────────────────

/// Destino do fd=1 do app (System.out). fd=2 (System.err) é SEMPRE o stderr
/// do host — Android real manda app stdout/Log para o logcat, nunca para o
/// stream do dump.
#[derive(Clone, Default, Debug)]
pub enum HostOut {
    /// stdout do host (default da biblioteca — semântica Java).
    #[default]
    Std,
    /// stderr do host (modo CLI — stdout reservado ao artefato do comando).
    Stderr,
    /// Buffer em memória (testes — assert do conteúdo impresso).
    Buffer(std::sync::Arc<std::sync::Mutex<Vec<u8>>>),
}

/// Padrão de System.out para engines criados depois (CLI: stderr; lib: stdout).
/// Só semeia `Engine::new`: o destino de cada engine vive em `HostState`
/// (`Engine::set_app_stdout`), então sessões no mesmo processo não se misturam
/// (ADR 024, passo 1).
static DEFAULT_APP_STDOUT: std::sync::Mutex<HostOut> = std::sync::Mutex::new(HostOut::Std);

pub(crate) fn default_app_stdout() -> HostOut {
    DEFAULT_APP_STDOUT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Configura o padrão de System.out para engines criados depois (issue #55).
/// Não afeta engines já criados.
pub fn set_default_app_stdout(mode: HostOut) {
    let lock = &DEFAULT_APP_STDOUT;
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = mode;
}

/// Roteia System.out do app para o STDERR do host (contrato de máquina:
/// stdout reservado ao artefato do comando — issue #55). Idempotente.
pub fn route_default_app_stdout_to_stderr() {
    set_default_app_stdout(HostOut::Stderr);
}

/// Intrínseco STATIC: chamado de invoke-static (e do entrypoint público).
/// `Ok(None)` = nenhum intrínseco casa → segue resolução normal no DEX.
pub fn call_static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    vm.with_host_roots(|vm| call_static_intrinsic_rooted(vm, class, name, sig, args))
}

fn call_static_intrinsic_rooted(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class == crate::webkit_cookies::COOKIE_MANAGER {
        if let Some(value) = crate::webkit_cookies::static_intrinsic(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if class == "Ljava/lang/reflect/Proxy;"
        && name == "newProxyInstance"
        && sig == "(Ljava/lang/ClassLoader;[Ljava/lang/Class;Ljava/lang/reflect/InvocationHandler;)Ljava/lang/Object;"
    {
        return Ok(Some(crate::reflect::new_proxy_instance(
            vm,
            args.get(1),
            args.get(2),
        )?));
    }
    if class == crate::webkit_cookies::COOKIE_SYNC_MANAGER {
        if let Some(value) = crate::webkit_cookies::sync_manager_static(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if class == "Ljava/net/Authenticator;"
        && name == "setDefault"
        && sig == "(Ljava/net/Authenticator;)V"
    {
        // Sem rede de verdade no sandbox: o autenticador padrão é só guardado (no-op).
        return Ok(Some(Value::Null));
    }
    if class == crate::java_util_logging::LOGGER {
        if let Some(value) = crate::java_util_logging::static_intrinsic(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if class == ENUM_SET {
        if let Some(value) = enum_set_intrinsic(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if class == crate::resbundle::RESOURCE_BUNDLE {
        if let Some(value) = crate::resbundle::static_intrinsic(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if class == "Landroid/graphics/Color;" && name == "colorToHSV" {
        // android.graphics.Color.colorToHSV(int, float[]): RGB → HSV
        let color = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0) as u32;
        let r = ((color >> 16) & 0xff) as f32 / 255.0;
        let g = ((color >> 8) & 0xff) as f32 / 255.0;
        let b = (color & 0xff) as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = if delta == 0.0 {
            0.0
        } else if max == r {
            60.0 * (((g - b) / delta) % 6.0)
        } else if max == g {
            60.0 * (((b - r) / delta) + 2.0)
        } else {
            60.0 * (((r - g) / delta) + 4.0)
        };
        let h = if h < 0.0 { h + 360.0 } else { h };
        let s = if max == 0.0 { 0.0 } else { delta / max };
        let v = max;
        if let Some(Value::Obj(arr)) = args.get(1) {
            if let Ok(elems) = vm.heap.array_elems_mut(*arr) {
                while elems.len() < 3 {
                    elems.push(Value::Float(0.0));
                }
                elems[0] = Value::Float(h);
                elems[1] = Value::Float(s);
                elems[2] = Value::Float(v);
            }
        }
        return Ok(Some(Value::Null));
    }
    if class == "Ljava/util/Objects;" && name == "requireNonNull" {
        let value = args.first().cloned().unwrap_or(Value::Null);
        if !matches!(value, Value::Null | Value::Int(0)) {
            return Ok(Some(value));
        }
        let message = match sig {
            "(Ljava/lang/Object;)Ljava/lang/Object;" => None,
            "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;" => match args.get(1) {
                Some(Value::Obj(message)) => vm.heap.as_str(*message).ok().map(str::to_string),
                _ => None,
            },
            "(Ljava/lang/Object;Ljava/util/function/Supplier;)Ljava/lang/Object;" => {
                let supplied = match args.get(1) {
                    Some(Value::Obj(supplier)) => {
                        vm.invoke_instance(*supplier, "get", "()Ljava/lang/Object;", &[])?
                    }
                    _ => Value::Null,
                };
                match supplied {
                    Value::Obj(message) => vm.heap.as_str(message).ok().map(str::to_string),
                    _ => None,
                }
            }
            _ => return Ok(None),
        };
        return Err(VmExit::Exception(Throwable {
            class: "Ljava/lang/NullPointerException;".to_string(),
            message,
            obj: None,
        }));
    }
    if class == "Ljava/util/Objects;"
        && name == "equals"
        && sig == "(Ljava/lang/Object;Ljava/lang/Object;)Z"
    {
        let left = args.first().cloned().unwrap_or(Value::Null);
        let right = args.get(1).cloned().unwrap_or(Value::Null);
        let is_null = |value: &Value| matches!(value, Value::Null | Value::Int(0));
        if is_null(&left) || is_null(&right) {
            return Ok(Some(Value::Int((is_null(&left) && is_null(&right)) as i32)));
        }
        if let (Value::Obj(left_ref), Value::Obj(right_ref)) = (&left, &right) {
            if left_ref == right_ref {
                return Ok(Some(Value::Int(1)));
            }
        }
        if let Value::Obj(left_ref) = left {
            return vm
                .invoke_instance(left_ref, "equals", "(Ljava/lang/Object;)Z", &[right])
                .map(Some);
        }
        return Ok(Some(Value::Int(0)));
    }
    // Icon.createWithResource: handle opaco de ícone, sem pixels (mesmo desvio
    // de drawable de arquivo, ver docs/compat-desvios.md). Usado por atalhos.
    if class == "Landroid/graphics/drawable/Icon;"
        && name == "createWithResource"
        && sig == "(Landroid/content/Context;I)Landroid/graphics/drawable/Icon;"
    {
        return Ok(Some(Value::Obj(vm.heap.alloc_instance(
            "Landroid/graphics/drawable/Icon;".to_string(),
            Vec::new(),
        )?)));
    }
    // Objects.toString(o[, nullDefault]): não-nulo → toString virtual do objeto;
    // nulo → o default (2 argumentos) ou "null".
    if class == "Ljava/util/Objects;"
        && name == "toString"
        && matches!(
            sig,
            "(Ljava/lang/Object;)Ljava/lang/String;"
                | "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/String;"
        )
    {
        let obj = args.first().cloned().unwrap_or(Value::Null);
        return match obj {
            Value::Obj(r) => vm
                .invoke_instance(r, "toString", "()Ljava/lang/String;", &[])
                .map(Some),
            _ if sig.contains("String;)") => Ok(Some(args.get(1).cloned().unwrap_or(Value::Null))),
            _ => Ok(Some(Value::Obj(alloc_string(vm, "null".to_string())?))),
        };
    }
    if class == "Landroid/text/method/LinkMovementMethod;"
        && name == "getInstance"
        && sig == "()Landroid/text/method/MovementMethod;"
    {
        let key = (class.to_string(), "INSTANCE".to_string());
        if let Some(value) = vm.statics.get(&key) {
            return Ok(Some(value.clone()));
        }
        let instance = vm.heap.alloc_instance(class.to_string(), Vec::new())?;
        let value = Value::Obj(instance);
        vm.statics.insert(key, value.clone());
        return Ok(Some(value));
    }
    // java.lang primitive wrappers (boxes.rs): valueOf/hashCode/compare/bits
    if let Some(v) = crate::boxes::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // java.util.BitSet valueOf factories (jbitset.rs) — issue #293
    if let Some(v) = crate::jbitset::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // Parcel.obtain / Binder identity statics (parcel.rs)
    if let Some(v) = crate::parcel::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::xml_res::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_motion::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_velocity::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_colorspace::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if class == ENUM && name == "valueOf" {
        return enum_value_of(vm, args).map(Some);
    }
    if let Some(v) = crate::jrandom::static_intrinsic(vm, class, name)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jnormalizer::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if class.starts_with("Ljava/math/") {
        if let Some(v) = crate::jbigdecimal::static_intrinsic(vm, class, name, sig, args)? {
            return Ok(Some(v));
        }
    }
    if let Some(v) = crate::jbreakiter::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_spannable::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::juuid::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jkeystore::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jtext_collator::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::org_json::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jcharset::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jtext_format::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    #[cfg(feature = "virtual-devices")]
    if vm.fw.vdev.virtual_hardware_enabled {
        if let Some(v) = crate::m10::call_static(vm, class, name, sig, args)? {
            return Ok(Some(v));
        }
    }
    if let Some(v) = crate::android_sysservices::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_anim::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_async_task::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_stub_surfaces::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jregex::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if class == "Ljava/util/logging/Logger;" && name == "getLogger" {
        // Named Logger singletons; logging output is discarded (the
        // headless VM has no log sink), levels are never enabled.
        let name_str = args
            .first()
            .and_then(|v| v.as_ref().ok().flatten())
            .and_then(|o| vm.heap.as_str(o).ok())
            .unwrap_or_default();
        let key = (
            "Ljava/util/logging/Logger;".to_string(),
            format!("logger:{name_str}"),
        );
        if let Some(v) = vm.statics.get(&key).cloned() {
            return Ok(Some(v));
        }
        let logger = vm
            .heap
            .alloc_instance("Ljava/util/logging/Logger;".to_string(), Vec::new())
            .map_err(crate::err::oom_throwable)?;
        crate::err::put_field_result(vm.heap.put_field(
            logger,
            "name",
            args.first().cloned().unwrap_or(Value::Null),
        ))?;
        vm.statics.insert(key, Value::Obj(logger));
        return Ok(Some(Value::Obj(logger)));
    }
    if let Some(v) = crate::jnio::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // javax.crypto / MessageDigest (jcrypto.rs)
    if let Some(v) = crate::jcrypto::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jfile::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    // java.time values + DateTimeFormatter (jtime.rs)
    if let Some(v) = crate::jtime::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // java.lang.System: arraycopy/identityHashCode/virtual-clock time
    if let Some(v) = crate::jlsystem::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // java.security.AccessController: run PrivilegedAction callbacks inline.
    if let Some(v) = crate::jsecurity::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::view_layout::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::platform_base::vibrator_static(vm, class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_util::static_intrinsic(vm, class, name, args)? {
        return Ok(Some(v));
    }
    // BaseBundle.dumpStats (bundle.rs)
    if let Some(v) = crate::bundle::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // android.graphics / android.text layout statics (graphics.rs)
    if let Some(v) = crate::graphics::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // Resources/Locale/LocaleList statics (android_res.rs)
    if let Some(v) = crate::android_res::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jhttp::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // javax.net socket factories (jnet.rs).
    if let Some(v) = crate::jnet::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if class == "Ljava/util/stream/Collectors;" {
        use crate::framework::HostObj;
        let state = match (name, sig, args) {
            ("toSet", "()Ljava/util/stream/Collector;", []) => Some(HostObj::SetCollector),
            ("joining", "(Ljava/lang/CharSequence;)Ljava/util/stream/Collector;", [sep]) => {
                Some(HostObj::JoiningCollector {
                    delimiter: sep.as_ref()?,
                })
            }
            _ => None,
        };
        if let Some(state) = state {
            let collector = vm
                .heap
                .alloc_instance("Ljava/util/stream/Collector;".into(), vec![])
                .map_err(crate::err::oom_throwable)?;
            vm.fw.objects.insert(collector, state);
            return Ok(Some(Value::Obj(collector)));
        }
    }
    // java.util.Collections extras (collections.rs)
    if let Some(v) = crate::collections::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // Settings.* / Uri statics (content.rs)
    if let Some(v) = crate::content::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // java.util.Arrays (arrays.rs)
    if let Some(v) = crate::arrays::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // Integer/Long/Float/Double/Character/Math statics (numerics.rs)
    if let Some(v) = crate::numerics::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // Handler.createAsync / Message.obtain (handler_msg.rs)
    if let Some(v) = crate::handler_msg::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // String.format/join (jlstring.rs)
    if let Some(v) = crate::jlstring::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // green threads (threads.rs): currentThread/interrupted/LockSupport
    if let Some(v) = crate::threads::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // android.text.TextUtils
    if let Some(v) = crate::android_text::static_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    // android.util.Log → app output (MCP `logs`)
    if let Some(v) = crate::choreographer::static_intrinsic(vm, class, name, sig)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_text::log_intrinsic(vm, class, name, sig, args)? {
        return Ok(Some(v));
    }
    if class == "Ljava/lang/reflect/Modifier;" {
        if sig == "(I)Z" {
            let mask = match name {
                "isPublic" => Some(0x0001),
                "isPrivate" => Some(0x0002),
                "isProtected" => Some(0x0004),
                "isStatic" => Some(0x0008),
                "isFinal" => Some(0x0010),
                "isSynchronized" => Some(0x0020),
                "isVolatile" => Some(0x0040),
                "isTransient" => Some(0x0080),
                "isNative" => Some(0x0100),
                "isInterface" => Some(0x0200),
                "isAbstract" => Some(0x0400),
                "isStrict" => Some(0x0800),
                "isSynthetic" => Some(0x1000),
                "isAnnotation" => Some(0x2000),
                "isEnum" => Some(0x4000),
                "isMandated" => Some(0x8000),
                _ => None,
            };
            if let Some(mask) = mask {
                return Ok(Some(Value::Int((args[0].as_int()? & mask != 0) as i32)));
            }
        } else if name == "toString" && sig == "(I)Ljava/lang/String;" {
            let modifiers = args[0].as_int()?;
            let words = [
                (0x0001, "public"),
                (0x0004, "protected"),
                (0x0002, "private"),
                (0x0400, "abstract"),
                (0x0008, "static"),
                (0x0010, "final"),
                (0x0080, "transient"),
                (0x0040, "volatile"),
                (0x0020, "synchronized"),
                (0x0100, "native"),
                (0x0800, "strictfp"),
            ];
            let text = words
                .iter()
                .filter_map(|(mask, word)| (modifiers & mask != 0).then_some(*word))
                .collect::<Vec<_>>()
                .join(" ");
            return Ok(Some(Value::Obj(alloc_string(vm, text)?)));
        }
    }
    // dalvik.system.ZipPathValidator (API 34): apps register/clear a
    // zip-entry name callback at startup. The headless runtime extracts
    // nothing to the host file system, so validation is a no-op and no
    // callback is ever installed.
    if class == "Ldalvik/system/ZipPathValidator;" {
        return Ok(Some(match sig.rsplit(')').next().unwrap_or("V") {
            "Z" => Value::Int(0),
            "I" | "B" | "S" | "C" => Value::Int(0),
            "J" => Value::Long(0),
            "F" => Value::Float(0.0),
            "D" => Value::Double(0.0),
            _ => Value::Null,
        }));
    }
    match (class, name, sig) {
        // ConcurrentHashMap.newKeySet(): a Set view over a CHM. The host
        // model is a plain HashSet (single-threaded VM; same Set contract).
        (CONCURRENT_MAP, "newKeySet", "()Ljava/util/concurrent/ConcurrentHashMap$KeySetView;")
        | (CONCURRENT_MAP, "newKeySet", "(I)Ljava/util/concurrent/ConcurrentHashMap$KeySetView;") => {
            let s = vm
                .heap
                .alloc_instance(VIEW_SET.to_string(), Vec::new())
                .map_err(crate::err::oom_throwable)?;
            vm.fw
                .objects
                .insert(s, crate::framework::HostObj::List { elems: Vec::new() });
            Ok(Some(Value::Obj(s)))
        }
        ("Ljava/util/Arrays;", "asList", "([Ljava/lang/Object;)Ljava/util/List;") => {
            let array = args.first().and_then(|v| v.as_ref().ok().flatten()).ok_or_else(|| VmExit::Exception(Throwable::new("Ljava/lang/NullPointerException;", "Arrays.asList array null")))?;
            let elems = vm.heap.as_array_elems(array)?.0.to_vec();
            let list = vm.heap.alloc_instance("Ljava/util/ArrayList;".to_string(), Vec::new()).map_err(crate::err::oom_throwable)?;
            vm.fw.objects.insert(list, crate::framework::HostObj::List { elems });
            Ok(Some(Value::Obj(list)))
        }
        ("Ljava/lang/Runtime;", "getRuntime", "()Ljava/lang/Runtime;") => {
            Ok(Some(Value::Obj(vm.runtime_obj()?)))
        }
        ("Ljava/lang/System;", "gc", "()V") => {
            vm.request_guest_gc();
            Ok(Some(Value::Null))
        }
        (MATH, "abs", "(I)I") => Ok(Some(Value::Int(args[0].as_int()?.wrapping_abs()))),
        (MATH, "abs", "(J)J") => Ok(Some(Value::Long(args[0].as_long()?.wrapping_abs()))),
        (MATH, "abs", "(F)F") => Ok(Some(Value::Float(args[0].as_float()?.abs()))),
        (MATH, "abs", "(D)D") => Ok(Some(Value::Double(args[0].as_double()?.abs()))),
        (MATH, "min", "(II)I") => Ok(Some(Value::Int(args[0].as_int()?.min(args[1].as_int()?)))),
        (MATH, "max", "(II)I") => Ok(Some(Value::Int(args[0].as_int()?.max(args[1].as_int()?)))),
        (MATH, "min", "(JJ)J") => Ok(Some(Value::Long(
            args[0].as_long()?.min(args[1].as_long()?),
        ))),
        (MATH, "max", "(JJ)J") => Ok(Some(Value::Long(
            args[0].as_long()?.max(args[1].as_long()?),
        ))),
        (MATH, "min", "(FF)F") => Ok(Some(Value::Float(java_min_f32(
            args[0].as_float()?,
            args[1].as_float()?,
        )))),
        (MATH, "max", "(FF)F") => Ok(Some(Value::Float(java_max_f32(
            args[0].as_float()?,
            args[1].as_float()?,
        )))),
        (MATH, "min", "(DD)D") => Ok(Some(Value::Double(java_min_f64(
            args[0].as_double()?,
            args[1].as_double()?,
        )))),
        (MATH, "max", "(DD)D") => Ok(Some(Value::Double(java_max_f64(
            args[0].as_double()?,
            args[1].as_double()?,
        )))),
        (MATH, "sqrt", "(D)D") => Ok(Some(Value::Double(args[0].as_double()?.sqrt()))),
        (MATH, "pow", "(DD)D") => Ok(Some(Value::Double(java_pow(
            args[0].as_double()?,
            args[1].as_double()?,
        )))),
        (MATH, "floor", "(D)D") => Ok(Some(Value::Double(args[0].as_double()?.floor()))),
        (MATH, "ceil", "(D)D") => Ok(Some(Value::Double(args[0].as_double()?.ceil()))),
        // issue #27: rotina emitida por d8 em código real
        (MATH, "round", "(F)I") => {
            let v = args[0].as_float()?;
            Ok(Some(Value::Int(java_round_f32(v))))
        }
        (MATH, "round", "(D)J") => {
            let v = args[0].as_double()?;
            Ok(Some(Value::Long(java_round_f64(v))))
        }
        (MATH, "floorDiv", "(II)I") => {
            let a = args[0].as_int()?;
            let b = args[1].as_int()?;
            if b == 0 {
                return Err(VmExit::Exception(Throwable::new(ARITH, "divide by zero")));
            }
            // issue #48: floor real do Java (não euclidiano)
            Ok(Some(Value::Int(java_floor_div_i32(a, b))))
        }
        (MATH, "floorMod", "(II)I") => {
            let a = args[0].as_int()?;
            let b = args[1].as_int()?;
            if b == 0 {
                return Err(VmExit::Exception(Throwable::new(ARITH, "divide by zero")));
            }
            Ok(Some(Value::Int(java_floor_mod_i32(a, b))))
        }
        (MATH, "floorDiv", "(JJ)J") => {
            let a = args[0].as_long()?;
            let b = args[1].as_long()?;
            if b == 0 {
                return Err(VmExit::Exception(Throwable::new(ARITH, "divide by zero")));
            }
            Ok(Some(Value::Long(java_floor_div_i64(a, b))))
        }
        (MATH, "floorMod", "(JJ)J") => {
            let a = args[0].as_long()?;
            let b = args[1].as_long()?;
            if b == 0 {
                return Err(VmExit::Exception(Throwable::new(ARITH, "divide by zero")));
            }
            Ok(Some(Value::Long(java_floor_mod_i64(a, b))))
        }
        (MATH, "signum", "(D)D") => {
            let v = args[0].as_double()?;
            Ok(Some(Value::Double(if v.is_nan() {
                f64::NAN
            } else if v == 0.0 {
                v
            } else if v > 0.0 {
                1.0
            } else {
                -1.0
            })))
        }
        (INTEGER, "parseInt", "(Ljava/lang/String;)I") => {
            // issue #37: parseInt(null) → NumberFormatException("null") na JVM
            // (não NPE — o javadoc de Integer.parseInt especifica NFE)
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(_) => string_arg(vm, &args[0])?,
            };
            parse_int(&s)
                .map(|v| Ok(Some(Value::Int(v))))
                .map_err(|e| {
                    VmExit::Exception(Throwable::new("Ljava/lang/NumberFormatException;", e))
                })?
        }
        (
            INTEGER,
            "getInteger",
            "(Ljava/lang/String;)Ljava/lang/Integer;" | "(Ljava/lang/String;I)Ljava/lang/Integer;",
        ) => {
            let property = if matches!(args.first(), Some(Value::Obj(_))) {
                system_get_property(vm, &args[..1])?
            } else {
                None
            };
            let parsed = match property {
                Some(Value::Obj(value)) => {
                    crate::numerics::decode_integer(vm.heap.as_str(value)?).ok()
                }
                _ => None,
            };
            let default = if sig == "(Ljava/lang/String;I)Ljava/lang/Integer;" {
                Some(args[1].as_int()?)
            } else {
                None
            };
            match parsed.or(default) {
                Some(value) => Ok(Some(Value::Obj(crate::boxes::box_value(
                    vm,
                    INTEGER,
                    Value::Int(value),
                )?))),
                None => Ok(Some(Value::Null)),
            }
        }
        (LONG, "parseLong",  "(Ljava/lang/String;)J") => {
            // issue #48: parseLong(null) → NumberFormatException("null") como
            // parseInt (o javadoc de Long.parseLong especifica NFE, não NPE)
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(_) => string_arg(vm, &args[0])?,
            };
            parse_long(&s)
                .map(|v| Ok(Some(Value::Long(v))))
                .map_err(|e| VmExit::Exception(Throwable::new(NFE, e)))?
        }
        (LONG, "getLong", "(Ljava/lang/String;J)Ljava/lang/Long;") => {
            let property = system_get_property(vm, &args[..1])?;
            let value = match property {
                Some(Value::Obj(r)) => parse_long(vm.heap.as_str(r)?).ok(),
                _ => None,
            }
            .unwrap_or(args[1].as_long()?);
            let boxed = vm
                .heap
                .alloc_instance(
                    LONG.to_string(),
                    vec![("value".to_string(), Value::Long(value))],
                )
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Obj(boxed)))
        }
        (STRING, "valueOf", "(I)Ljava/lang/String;") => {
            let v = args[0].as_int()?;
            Ok(Some(Value::Obj(alloc_string(vm, v.to_string())?)))
        }
        // issue #27: autoboxing — d8 emite Integer.valueOf para TODO List<Integer>/
        // Collections; sem isto, código Java real falha logo no primeiro uso
        (INTEGER, "valueOf", "(I)Ljava/lang/Integer;") => {
            let v = args[0].as_int()?;
            // issue #49: OOM → OutOfMemoryError capturável
            let r = vm
                .heap
                .alloc_instance(
                    INTEGER.to_string(),
                    vec![("value".to_string(), Value::Int(v))],
                )
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Obj(r)))
        }
        (INTEGER, "toString", "(I)Ljava/lang/String;") => {
            let v = args[0].as_int()?;
            Ok(Some(Value::Obj(alloc_string(vm, v.to_string())?)))
        }
        (INTEGER, "compare", "(II)I") => {
            let a = args[0].as_int()?;
            let b = args[1].as_int()?;
            Ok(Some(Value::Int(match a.cmp(&b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            })))
        }
        (LONG, "valueOf", "(J)Ljava/lang/Long;") => {
            let v = args[0].as_long()?;
            // issue #49: OOM → OutOfMemoryError capturável
            let r = vm
                .heap
                .alloc_instance(
                    LONG.to_string(),
                    vec![("value".to_string(), Value::Long(v))],
                )
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Obj(r)))
        }
        (STRING, "valueOf", "(J)Ljava/lang/String;") => {
            let v = args[0].as_long()?;
            Ok(Some(Value::Obj(alloc_string(vm, v.to_string())?)))
        }
        (STRING, "valueOf", "(Z)Ljava/lang/String;") => {
            let v = args[0].as_int()? != 0;
            Ok(Some(Value::Obj(alloc_string(vm, v.to_string())?)))
        }
        (STRING, "valueOf", "(C)Ljava/lang/String;") => {
            let v = char::from_u32(args[0].as_int()? as u32).unwrap_or('\u{FFFD}');
            Ok(Some(Value::Obj(alloc_string(vm, v.to_string())?)))
        }
        (STRING, "valueOf", "(F)Ljava/lang/String;") => {
            let v = args[0].as_float()?;
            Ok(Some(Value::Obj(alloc_string(vm, repr::java_float(v))?)))
        }
        (STRING, "valueOf", "(D)Ljava/lang/String;") => {
            let v = args[0].as_double()?;
            Ok(Some(Value::Obj(alloc_string(vm, repr::java_double(v))?)))
        }
        (STRING, "valueOf", "(Ljava/lang/Object;)Ljava/lang/String;") => {
            // issues #43/#48: null → "null"; String → conteúdo; boxes → valor;
            // classe de usuário com toString declarado → executa; resto → Cls@id
            match args[0].as_ref()? {
                None => Ok(Some(Value::Obj(alloc_string(vm, "null".into())?))),
                Some(r) => {
                    let s = object_to_string(vm, r)?;
                    Ok(Some(Value::Obj(alloc_string(vm, s)?)))
                }
            }
        }
        // M8: AtomicReferenceFieldUpdater.newUpdater — as classes (tclass/
        // vclass) são IGNORADAS (sem access check; volatile não se aplica a
        // VM single-threaded); só o nome do campo é capturado no updater.
        (
            ARFU,
            "newUpdater",
            "(Ljava/lang/Class;Ljava/lang/Class;Ljava/lang/String;)Ljava/util/concurrent/atomic/AtomicReferenceFieldUpdater;",
        ) => {
            let Some(_) = args[2].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "newUpdater com fieldName null",
                )));
            };
            let r = vm.heap.alloc_instance(ARFU.to_string(), vec![])?;
            crate::err::put_field_result(
                vm.heap.put_field(r, "arfu_name", args[2].clone()),
            )?;
            Ok(Some(Value::Obj(r)))
        }
        (ALFU, "newUpdater", "(Ljava/lang/Class;Ljava/lang/String;)Ljava/util/concurrent/atomic/AtomicLongFieldUpdater;") => {
            let Some(_) = args.get(1).ok_or_else(|| crate::err::vm_error("INVALID_ARG", "AtomicLongFieldUpdater.newUpdater field missing"))?.as_ref()? else {
                return Err(VmExit::Exception(Throwable::new("Ljava/lang/NullPointerException;", "newUpdater with null fieldName")));
            };
            let updater = vm.heap.alloc_instance(ALFU.to_string(), Vec::new()).map_err(crate::err::oom_throwable)?;
            crate::err::put_field_result(vm.heap.put_field(updater, "arfu_name", args[1].clone()))?;
            Ok(Some(Value::Obj(updater)))
        }
        (AIFU, "newUpdater", "(Ljava/lang/Class;Ljava/lang/String;)Ljava/util/concurrent/atomic/AtomicIntegerFieldUpdater;") => {
            let Some(_) = args.get(1).ok_or_else(|| crate::err::vm_error("INVALID_ARG", "AtomicIntegerFieldUpdater.newUpdater field missing"))?.as_ref()? else {
                return Err(VmExit::Exception(Throwable::new("Ljava/lang/NullPointerException;", "newUpdater with null fieldName")));
            };
            let updater = vm.heap.alloc_instance(AIFU.to_string(), Vec::new()).map_err(crate::err::oom_throwable)?;
            crate::err::put_field_result(vm.heap.put_field(updater, "arfu_name", args[1].clone()))?;
            Ok(Some(Value::Obj(updater)))
        }
        // M8 (23º gap real): Android NÃO tem SecurityManager (deprecated na
        // JDK; APIs de segurança são no-op) ⇒ sempre null.
        (
            "Ljava/lang/System;",
            "getSecurityManager",
            "()Ljava/lang/SecurityManager;",
        ) => Ok(Some(Value::Null)),
        // M8 (21º gap real): System.getProperty — tabela da plataforma com
        // valores coerentes com o ambiente Android/VM; desconhecida → null
        // (semântica JDK). getProperty(k,def) devolve def; getProperties fora.
        ("Ljava/lang/System;", "getProperty", "(Ljava/lang/String;)Ljava/lang/String;") => Ok(
            Some(system_get_property(vm, args)?.unwrap_or(Value::Null)),
        ),
        (
            "Ljava/lang/System;",
            "getProperty",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        ) => Ok(Some(
            system_get_property(vm, args)?.unwrap_or_else(|| args[1].clone()),
        )),
        // `Boolean.getBoolean(nome)` lê a *propriedade de sistema* e a
        // interpreta como booleano (JDK). Sem a tabela de propriedades, o
        // `<clinit>` de classes que a consultam morre — foi o caso do NewPipe
        // logo depois do CookieManager. Valor ausente/qualquer coisa ≠ "true"
        // devolve false (semântica JDK, e não um erro).
        (
            "Ljava/lang/Boolean;",
            "getBoolean",
            "(Ljava/lang/String;)Z",
        ) => {
            let name = match args.first() {
                Some(Value::Obj(r)) => vm.heap.as_str(*r)?.to_string(),
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "propriedade nula",
                    )))
                }
            };
            let key = Value::Obj(alloc_string(vm, name)?);
            let value = system_get_property(vm, &[key])?;
            let truthy = match &value {
                Some(Value::Obj(r)) => vm
                    .heap
                    .as_str(*r)
                    .map(|t| t.eq_ignore_ascii_case("true"))
                    .unwrap_or(false),
                _ => false,
            };
            Ok(Some(Value::Int(i32::from(truthy))))
        }
        // M8: Thread statics — VM single-threaded: UMA thread sintética
        // "main"; sleep/yield operam sobre o relógio virtual (≡ SystemClock).
        ("Ljava/lang/Thread;", "currentThread", "()Ljava/lang/Thread;") => {
            Ok(Some(Value::Obj(crate::threads::current_thread(vm)?)))
        }
        ("Ljava/lang/Thread;", "sleep", "(J)V") | ("Ljava/lang/Thread;", "sleep", "(JI)V") => {
            let ms = match args.first() {
                Some(Value::Long(v)) => (*v).max(0) as u64,
                _ => 0,
            };
            vm.advance_clock(ms)?;
            Ok(Some(Value::Null))
        }
        ("Ljava/lang/Thread;", "yield", "()V") => Ok(Some(Value::Null)),
        // M8 (14º gap real): Collections.synchronized* — VM single-threaded,
        // sincronização é no-op ⇒ o wrapper devolve a PRÓPRIA coleção
        // (identidade; desvio documentado em compat_gaps). null → NPE.
        ("Ljava/util/Collections;", n, s) if collections_sync_wrapper(n, s) => {
            let Some(r) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Collections.synchronized* com coleção null",
                )));
            };
            Ok(Some(Value::Obj(r)))
        }
        // M8 (40º gap real): Collections.unmodifiableMap — pedido pelo
        // launch real (PftpdApp.onCreate → LogController.<clinit>). View de
        // leitura em classe-marcadora host: leituras delegam ao estado
        // (SNAPSHOT das entradas na criação — desvio de view documentado
        // como o de synchronized*); mutações pela view → UOE (JDK). null →
        // NPE; coleção sem estado host → VM_TYPE_ERROR tipado.
        (
            "Ljava/util/Collections;",
            "unmodifiableMap",
            "(Ljava/util/Map;)Ljava/util/Map;",
        ) => {
            let Some(Value::Obj(src)) = args.first() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Collections.unmodifiableMap com coleção null",
                )));
            };
            let entries = match vm.fw.objects.get(src) {
                Some(crate::framework::HostObj::Map { entries }) => entries.clone(),
                _ => {
                    return Err(crate::err::vm_error(
                        "VM_TYPE_ERROR",
                        "unmodifiableMap sobre coleção sem estado host (Map)",
                    )
                    .into())
                }
            };
            let r = vm
                .heap
                .alloc_instance(UNMODIFIABLE_MAP.to_string(), vec![])?;
            vm.fw
                .objects
                .insert(r, crate::framework::HostObj::Map { entries });
            Ok(Some(Value::Obj(r)))
        }
        // M8 (41º gap real): Collections.singletonList — pedido pelo launch
        // real (LogController.readPrefs): lista host imutável de 1 elemento
        // em classe-marcadora; mutações pela view → UOE (JDK). Elemento
        // null é aceito (JDK não valida) — a lista contém literalmente null.
        (
            "Ljava/util/Collections;",
            "singletonList",
            "(Ljava/lang/Object;)Ljava/util/List;",
        ) => {
            let v = args
                .first()
                .cloned()
                .unwrap_or(Value::Null);
            let r = vm
                .heap
                .alloc_instance(SINGLETON_LIST.to_string(), vec![])?;
            vm.fw
                .objects
                .insert(r, crate::framework::HostObj::List { elems: vec![v] });
            Ok(Some(Value::Obj(r)))
        }
        // Collections immutable factories: singleton/emptyX and list/collection
        // views reuse the immutable marker classes (mutations → UOE). Views
        // are snapshots of host state, like unmodifiableSet; a source without
        // host state (DEX collection) is returned as-is.
        ("Ljava/util/Collections;", "singleton", "(Ljava/lang/Object;)Ljava/util/Set;")
        | ("Ljava/util/Collections;", "emptySet", "()Ljava/util/Set;")
        | ("Ljava/util/Collections;", "emptyList", "()Ljava/util/List;")
        | ("Ljava/util/Collections;", "emptyMap", "()Ljava/util/Map;")
        | ("Ljava/util/Collections;", "emptySortedSet", "()Ljava/util/SortedSet;")
        | ("Ljava/util/Collections;", "emptySortedMap", "()Ljava/util/SortedMap;") => {
            let (class, state) = match name {
                "singleton" => (
                    UNMODIFIABLE_SET,
                    crate::framework::HostObj::List {
                        elems: vec![args.first().cloned().unwrap_or(Value::Null)],
                    },
                ),
                "emptySet" | "emptySortedSet" => {
                    (UNMODIFIABLE_SET, crate::framework::HostObj::List { elems: vec![] })
                }
                "emptyList" => (SINGLETON_LIST, crate::framework::HostObj::List { elems: vec![] }),
                _ => (UNMODIFIABLE_MAP, crate::framework::HostObj::Map { entries: vec![] }),
            };
            let r = vm.heap.alloc_instance(class.to_string(), vec![])?;
            vm.fw.objects.insert(r, state);
            Ok(Some(Value::Obj(r)))
        }
        ("Ljava/util/Collections;", "unmodifiableList", "(Ljava/util/List;)Ljava/util/List;")
        | (
            "Ljava/util/Collections;",
            "unmodifiableCollection",
            "(Ljava/util/Collection;)Ljava/util/Collection;",
        ) => {
            let Some(Value::Obj(src)) = args.first() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    format!("Collections.{name} com coleção null"),
                )));
            };
            let elems = match vm.fw.objects.get(src) {
                Some(crate::framework::HostObj::List { elems }) => elems.clone(),
                _ => return Ok(Some(Value::Obj(*src))),
            };
            let r = vm.heap.alloc_instance(SINGLETON_LIST.to_string(), vec![])?;
            vm.fw.objects.insert(r, crate::framework::HostObj::List { elems });
            Ok(Some(Value::Obj(r)))
        }
        // M8 (43º gap real): Collections.unmodifiableSet — pedido pelo
        // launch real (LogController.readPrefs): view dedup de leitura em
        // classe-marcadora (snapshot; desvio de view documentado —
        // mesmo regime de unmodifiableMap); mutações → UOE; null → NPE;
        // sem estado host → VM_TYPE_ERROR tipado.
        (
            "Ljava/util/Collections;",
            "unmodifiableSet",
            "(Ljava/util/Set;)Ljava/util/Set;",
        ) => {
            let Some(Value::Obj(src)) = args.first() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Collections.unmodifiableSet com coleção null",
                )));
            };
            let src = *src;
            let elems = match vm.fw.objects.get(&src) {
                Some(crate::framework::HostObj::List { elems }) => elems.clone(),
                // Set escrito em DEX (ex.: `Lq/g;` do ML Kit, que implementa
                // Set): snapshot pelo próprio iterator(), como o caso host.
                None if vm.cp.is_subtype(vm.heap.class_of(src)?, "Ljava/util/Set;") => {
                    let it = match vm.invoke_instance(src, "iterator", "()Ljava/util/Iterator;", &[])? {
                        Value::Obj(o) => o,
                        _ => {
                            return Err(VmExit::Exception(Throwable::new(
                                "Ljava/lang/NullPointerException;",
                                "Set.iterator() devolveu null",
                            )))
                        }
                    };
                    let mut out = Vec::new();
                    while matches!(
                        vm.invoke_instance(it, "hasNext", "()Z", &[])?,
                        Value::Int(x) if x != 0
                    ) {
                        out.push(vm.invoke_instance(it, "next", "()Ljava/lang/Object;", &[])?);
                    }
                    out
                }
                _ => {
                    let cls = vm.heap.class_of(src).unwrap_or("?").to_string();
                    return Err(crate::err::vm_error(
                        "VM_TYPE_ERROR",
                        format!("unmodifiableSet sobre coleção sem estado host (Set: {cls})"),
                    )
                    .into());
                }
            };
            let r = vm
                .heap
                .alloc_instance(UNMODIFIABLE_SET.to_string(), vec![])?;
            vm.fw
                .objects
                .insert(r, crate::framework::HostObj::List { elems });
            Ok(Some(Value::Obj(r)))
        }
        // M8 (24º gap real, elevado a descoberta real no 45º gap): providers
        // vêm de `META-INF/services/<nome binário da interface>` quando o APK
        // está anexado à Engine (`Engine::set_resources` — o mesmo objeto já
        // usado para dex/AXML). Formato JDK: linhas, comentários `#`,
        // nomes binários com pontos. Sem APK anexado ou sem arquivo →
        // loader vazio (explícito e seguro como antes). O ClassLoader pode
        // ser null (bootstrap) na API Java; só service é obrigatório e
        // precisa preservar a NPE de contrato.
        (
            SERVICE_LOADER,
            "load",
            "(Ljava/lang/Class;)Ljava/util/ServiceLoader;",
        )
        | (
            SERVICE_LOADER,
            "load",
            "(Ljava/lang/Class;Ljava/lang/ClassLoader;)Ljava/util/ServiceLoader;",
        ) => {
            let Some(cr) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "ServiceLoader.load com service null",
                )));
            };
            // descritor da interface do service a partir do objeto Class.
            let service_desc = match vm.heap.get_field(cr, "class_name") {
                Ok(Value::Obj(sr)) => vm.heap.as_str(sr)?.to_string(),
                _ => String::new(),
            };
            let providers = service_providers_for(vm, &service_desc)?;
            let r = vm.heap.alloc_instance(SERVICE_LOADER.to_string(), vec![])?;
            vm.fw.objects.insert(
                r,
                crate::framework::HostObj::ServiceLoader {
                    service_desc,
                    providers,
                },
            );
            Ok(Some(Value::Obj(r)))
        }
        // M8: fábricas de thread pool → executor host (execução inline).
        // O tamanho do pool é ignorado (VM single-threaded).
        // `Executors.defaultThreadFactory()`: fábrica host que cria `Thread`
        // para cada tarefa (ver `DEFAULT_TF`). Executores inline a usam em
        // `execute`/`submit` (`exec_run_task`), como o pool real faz por thread.
        (EXECUTORS, "defaultThreadFactory", "()Ljava/util/concurrent/ThreadFactory;") => {
            let f = vm.heap.alloc_instance(DEFAULT_TF.to_string(), vec![])?;
            Ok(Some(Value::Obj(f)))
        }
        (c, n, s) if c == EXECUTORS && executors_factory(n, s) => {
            // Allocate the concrete JDK class (apps check-cast
            // newFixedThreadPool/newCachedThreadPool results to
            // ThreadPoolExecutor, scheduled factories to
            // ScheduledThreadPoolExecutor).
            let cls = if n.contains("Scheduled") || n.contains("scheduled") {
                SCHEDULED_POOL
            } else if n == "newSingleThreadExecutor" {
                // JDK returns a DelegatedExecutorService wrapper (not a
                // ThreadPoolExecutor); the interface descriptor keeps a
                // cast to ThreadPoolExecutor honestly failing.
                EXECUTOR_SVC
            } else if n == "newWorkStealingPool" {
                FORK_JOIN_POOL
            } else {
                THREAD_POOL_EXECUTOR
            };
            let r = vm.heap.alloc_instance(cls.to_string(), vec![])?;
            if let Some(f @ Value::Obj(_)) = args.last() {
                crate::err::put_field_result(vm.heap.put_field(r, "rd_factory", f.clone()))?;
            }
            Ok(Some(Value::Obj(r)))
        }
        // ADR 025 (etapa 1): `Reflection.getOrCreateKotlinClass(Class)` sem
        // kotlin-reflect devolve `ClassReference(jClass)`, como o stdlib faz
        // quando o reflect não está no classpath. Sem isto o VM cai em
        // ReflectionFactoryImpl, que não executa (NPE em `getClass`).
        (KOTLIN_REFLECTION, "getOrCreateKotlinClass", "(Ljava/lang/Class;)Lkotlin/reflect/KClass;") => {
            let jcls = args.first().cloned().unwrap_or(Value::Null);
            let r = vm.new_dex_instance_pub("Lkotlin/jvm/internal/ClassReference;")?;
            vm.invoke_instance(r, "<init>", "(Ljava/lang/Class;)V", &[jcls])?;
            Ok(Some(Value::Obj(r)))
        }
        (FORK_JOIN_POOL, "commonPool", "()Ljava/util/concurrent/ForkJoinPool;") => {
            let key = (FORK_JOIN_POOL.to_string(), "commonPool".to_string());
            if let Some(pool) = vm.statics.get(&key) {
                return Ok(Some(pool.clone()));
            }
            let pool = Value::Obj(vm.heap.alloc_instance(FORK_JOIN_POOL.to_string(), vec![])?);
            vm.statics.insert(key, pool.clone());
            Ok(Some(pool))
        }
        _ => {
            if class.starts_with("Ljava/") || class.starts_with("Ljavax/") {
                return Err(not_implemented(format!("intrínseco {class}->{name}{sig}")).into());
            }
            Ok(None)
        }
    }
}

/// Intrínseco DE INSTÂNCIA (invoke-virtual/direct sobre objetos da VM).
/// `receiver` já é Some(ref) — NPE foi tratada pelo chamador.
/// `Ok(None)` = sem intrínseco → dispatch normal no DEX (classe do usuário).
/// Valor atual de um AtomicInteger host (campo "value"; tolerante a Long).
fn atomic_int_cur(vm: &Engine, recv: crate::heap::ObjRef, field: &str) -> i32 {
    match vm.heap.get_field(recv, field) {
        Ok(Value::Int(v)) => v,
        Ok(Value::Long(v)) => v as i32,
        _ => 0,
    }
}

/// i32 de um argumento (Int direto; Long estreita; resto → 0).
fn arg_i32(v: &Value) -> i32 {
    match v {
        Value::Int(i) => *i,
        Value::Long(l) => *l as i32,
        _ => 0,
    }
}

/// (name, sig) mutadores de Set bloqueados pela view de
/// `Collections.unmodifiableSet` (JDK: UnsupportedOperationException).
fn set_mutation_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("add" | "remove", "(Ljava/lang/Object;)Z")
            | ("clear", "()V")
            | (
                "addAll" | "removeAll" | "retainAll",
                "(Ljava/util/Collection;)Z"
            )
            | ("removeIf", "(Ljava/util/function/Predicate;)Z")
    )
}

/// (name, sig) mutadores de List bloqueados pela view de
/// `Collections.singletonList` (JDK: UnsupportedOperationException).
fn list_mutation_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("add", "(Ljava/lang/Object;)Z")
            | ("add", "(ILjava/lang/Object;)V")
            | ("set", "(ILjava/lang/Object;)Ljava/lang/Object;")
            | ("remove", "(I)Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("clear", "()V")
    )
}

/// (name, sig) mutadores de Map bloqueados pela view de
/// `Collections.unmodifiableMap` (JDK: UnsupportedOperationException).
fn map_mutation_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        (
            "put",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
        ) | ("remove", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("clear", "()V")
    )
}

/// (name, sig) de wrappers sincronizados de `Collections` (M8): identidade —
/// a VM é single-threaded, nada a sincronizar.
/// `java.util.EnumSet`: o modelo host é um `Set` ordenado (`HostObj::List`), o
/// mesmo usado por `HashSet`/`LinkedHashSet` — `of(...)` é a fábrica que APKs
/// reais usam para conjuntos de tamanho fixo.
fn enum_set_intrinsic(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if name == "copyOf" && sig == "(Ljava/util/Collection;)Ljava/util/EnumSet;" {
        return enum_set_copy_of(vm, args);
    }
    if name == "copyOf" && sig == "(Ljava/util/EnumSet;)Ljava/util/EnumSet;" {
        return enum_set_copy_of_set(vm, args);
    }
    if name == "noneOf" && sig == "(Ljava/lang/Class;)Ljava/util/EnumSet;" {
        return enum_set_none_of(vm, args);
    }
    if name == "allOf" && sig == "(Ljava/lang/Class;)Ljava/util/EnumSet;" {
        return enum_set_all_of(vm, args);
    }
    if name == "range" && sig == "(Ljava/lang/Enum;Ljava/lang/Enum;)Ljava/util/EnumSet;" {
        return enum_set_range(vm, args);
    }
    if name == "complementOf" && sig == "(Ljava/util/EnumSet;)Ljava/util/EnumSet;" {
        return enum_set_complement_of(vm, args);
    }
    if name == "of" && sig == "(Ljava/lang/Enum;[Ljava/lang/Enum;)Ljava/util/EnumSet;" {
        return enum_set_of_varargs(vm, args);
    }
    let arity = match (name, sig) {
        ("of", "(Ljava/lang/Enum;)Ljava/util/EnumSet;") => 1,
        ("of", "(Ljava/lang/Enum;Ljava/lang/Enum;)Ljava/util/EnumSet;") => 2,
        (
            "of",
            "(Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;)Ljava/util/EnumSet;",
        ) => 3,
        (
            "of",
            "(Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;)Ljava/util/EnumSet;",
        ) => 4,
        (
            "of",
            "(Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;Ljava/lang/Enum;)Ljava/util/EnumSet;",
        ) => 5,
        _ => 0,
    };
    if arity == 0 {
        return Ok(None);
    }
    let mut elems: Vec<Value> = Vec::with_capacity(arity);
    for value in args.iter().take(arity) {
        if matches!(value, Value::Null | Value::Int(0)) {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.of element null",
            )));
        }
        // Java: duplicata em `EnumSet.of` é IllegalArgumentException.
        if elems.contains(value) {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/IllegalArgumentException;",
                "duplicate element in EnumSet.of",
            )));
        }
        elems.push(value.clone());
    }
    let set = vm
        .heap
        .alloc_instance(ENUM_SET.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.fw
        .objects
        .insert(set, crate::framework::HostObj::List { elems });
    Ok(Some(Value::Obj(set)))
}

/// `EnumSet.copyOf(Collection)` (usado por `ExceptionInInitializerError` no `<clinit>` do
/// CameraX): cópia dos elementos sem duplicatas. Como no JDK, uma coleção que não é `EnumSet`
/// e está vazia lança `IllegalArgumentException`, e `null` lança `NullPointerException`. Só
/// coleções host (`HostObj::List`) são modeladas; outras caem no `NOT_FOUND` tipado.
fn enum_set_copy_of(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let src = match args.first() {
        Some(Value::Obj(r)) => *r,
        Some(Value::Null) | Some(Value::Int(0)) | None => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.copyOf collection null",
            )));
        }
        _ => return Ok(None),
    };
    let (elems, src_is_enum_set) = match vm.fw.objects.get(&src) {
        Some(crate::framework::HostObj::List { elems }) => {
            let is_enum_set = vm
                .heap
                .class_of(src)
                .map(|c| c == ENUM_SET)
                .unwrap_or(false);
            (elems.clone(), is_enum_set)
        }
        _ => return Ok(None),
    };
    if elems.is_empty() && !src_is_enum_set {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/IllegalArgumentException;",
            "Collection is empty",
        )));
    }
    let mut uniq: Vec<Value> = Vec::with_capacity(elems.len());
    for e in elems {
        if !uniq.contains(&e) {
            uniq.push(e);
        }
    }
    let set = vm
        .heap
        .alloc_instance(ENUM_SET.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.fw
        .objects
        .insert(set, crate::framework::HostObj::List { elems: uniq });
    Ok(Some(Value::Obj(set)))
}

/// Extrai o descritor da classe enum de um objeto `Class` (campo `class_name`).
/// `null` → `NullPointerException` como no JDK.
fn enum_class_desc(vm: &Engine, args: &[Value]) -> Result<String, VmExit> {
    match args.first() {
        Some(Value::Obj(cr)) => match vm.heap.get_field(*cr, "class_name") {
            Ok(Value::Obj(sr)) => vm.heap.as_str(sr).map(|s| s.to_string()).map_err(|_| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "EnumSet class null",
                ))
            }),
            _ => Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet class null",
            ))),
        },
        _ => Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/NullPointerException;",
            "EnumSet class null",
        ))),
    }
}

/// Enumera as constantes do enum em ordem de declaração (ordem dos campos
/// estáticos no `class_data`, que é a ordem de declaração no fonte).
/// Garante `<clinit>` e lê os valores de `vm.statics`. Classe fora do DEX
/// (enum host) → `Ok(None)` para cair no `NOT_FOUND` tipado, nunca inventado.
fn enum_constants(vm: &mut Engine, enum_desc: &str) -> Result<Option<Vec<Value>>, VmExit> {
    vm.ensure_initialized(enum_desc)?;
    let Some((dex_idx, def)) = vm.cp.find_class(enum_desc) else {
        return Ok(None);
    };
    let def = *def;
    let data = vm.cp.class_data(dex_idx, &def)?;
    let mut out = Vec::new();
    if let Some(cd) = data {
        for f in &cd.static_fields {
            let Ok((_fc, fname, ftype)) = vm.cp.field_ref(dex_idx, f.field_idx) else {
                continue;
            };
            if ftype == enum_desc {
                if let Some(v) = vm
                    .statics
                    .get(&(enum_desc.to_string(), fname.clone()))
                    .cloned()
                {
                    out.push(v);
                }
            }
        }
    }
    Ok(Some(out))
}

fn alloc_enum_set(vm: &mut Engine, elems: Vec<Value>) -> Result<Option<Value>, VmExit> {
    let set = vm
        .heap
        .alloc_instance(ENUM_SET.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.fw
        .objects
        .insert(set, crate::framework::HostObj::List { elems });
    Ok(Some(Value::Obj(set)))
}

/// `EnumSet.noneOf(Class)` — conjunto vazio. Não precisa enumerar constantes.
fn enum_set_none_of(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    // Valida que o argumento é um Class não-nulo (JDK: NPE se null).
    let _ = enum_class_desc(vm, args)?;
    alloc_enum_set(vm, Vec::new())
}

/// `EnumSet.allOf(Class)` — todas as constantes em ordem de declaração.
fn enum_set_all_of(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let desc = enum_class_desc(vm, args)?;
    match enum_constants(vm, &desc)? {
        Some(consts) => alloc_enum_set(vm, consts),
        None => Ok(None),
    }
}

/// `EnumSet.range(first, last)` — constantes de `first` a `last` inclusive,
/// na ordem de declaração. `first`/`last` null → NPE; `first` depois de
/// `last` → `IllegalArgumentException` como no JDK.
fn enum_set_range(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let (first, last) = match (args.first(), args.get(1)) {
        (Some(Value::Obj(f)), Some(Value::Obj(l))) => (*f, *l),
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.range element null",
            )));
        }
    };
    let desc = vm
        .heap
        .class_of(first)
        .map(|c| c.to_string())
        .unwrap_or_default();
    if desc.is_empty() {
        return Ok(None);
    }
    let Some(consts) = enum_constants(vm, &desc)? else {
        return Ok(None);
    };
    let fi = consts
        .iter()
        .position(|v| matches!(v, Value::Obj(r) if *r == first));
    let li = consts
        .iter()
        .position(|v| matches!(v, Value::Obj(r) if *r == last));
    let (Some(fi), Some(li)) = (fi, li) else {
        return Ok(None);
    };
    if fi > li {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/IllegalArgumentException;",
            "first is after last in EnumSet.range",
        )));
    }
    alloc_enum_set(vm, consts[fi..=li].to_vec())
}

/// `EnumSet.complementOf(set)` — todas as constantes menos as do conjunto.
fn enum_set_complement_of(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let src = match args.first() {
        Some(Value::Obj(r)) => *r,
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.complementOf set null",
            )));
        }
    };
    let elems = match vm.fw.objects.get(&src) {
        Some(crate::framework::HostObj::List { elems }) => elems.clone(),
        _ => return Ok(None),
    };
    if elems.is_empty() {
        // Sem elementos não há como saber o tipo do enum — JDK usa o
        // elemento do conjunto; conjunto vazio não tem tipo. Cai no
        // NOT_FOUND tipado em vez de inventar.
        return Ok(None);
    }
    let desc = match elems.first() {
        Some(Value::Obj(r)) => vm
            .heap
            .class_of(*r)
            .map(|c| c.to_string())
            .unwrap_or_default(),
        _ => return Ok(None),
    };
    if desc.is_empty() {
        return Ok(None);
    }
    let Some(consts) = enum_constants(vm, &desc)? else {
        return Ok(None);
    };
    let rest: Vec<Value> = consts.into_iter().filter(|c| !elems.contains(c)).collect();
    alloc_enum_set(vm, rest)
}

/// `EnumSet.copyOf(EnumSet)` — cópia independente (o JDK devolve um novo
/// conjunto; mutar um não afeta o outro).
fn enum_set_copy_of_set(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let src = match args.first() {
        Some(Value::Obj(r)) => *r,
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.copyOf set null",
            )));
        }
    };
    let elems = match vm.fw.objects.get(&src) {
        Some(crate::framework::HostObj::List { elems }) => elems.clone(),
        _ => return Ok(None),
    };
    alloc_enum_set(vm, elems)
}

/// `EnumSet.of(first, rest...)` — forma varargs (o compilador empacota o
/// restante num array). Mesma validação do `of` fixo: null → NPE,
/// duplicata → IAE.
fn enum_set_of_varargs(vm: &mut Engine, args: &[Value]) -> Result<Option<Value>, VmExit> {
    let first = match args.first() {
        Some(Value::Obj(r)) => Value::Obj(*r),
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "EnumSet.of element null",
            )));
        }
    };
    let mut elems = vec![first];
    if let Some(Value::Obj(arr)) = args.get(1) {
        if let Ok((items, _)) = vm.heap.as_array_elems(*arr) {
            for item in items {
                if matches!(item, Value::Null | Value::Int(0)) {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "EnumSet.of element null",
                    )));
                }
                if elems.contains(item) {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/IllegalArgumentException;",
                        "duplicate element in EnumSet.of",
                    )));
                }
                elems.push(item.clone());
            }
        }
    }
    alloc_enum_set(vm, elems)
}

fn collections_sync_wrapper(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("synchronizedMap", "(Ljava/util/Map;)Ljava/util/Map;")
            | (
                "synchronizedSortedMap",
                "(Ljava/util/SortedMap;)Ljava/util/SortedMap;"
            )
            | ("synchronizedList", "(Ljava/util/List;)Ljava/util/List;")
            | ("synchronizedSet", "(Ljava/util/Set;)Ljava/util/Set;")
            | (
                "synchronizedSortedSet",
                "(Ljava/util/SortedSet;)Ljava/util/SortedSet;"
            )
            | (
                "synchronizedCollection",
                "(Ljava/util/Collection;)Ljava/util/Collection;"
            )
    )
}

/// (name, sig) de `Class` host suportados (M8).
fn class_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        (
            "getResourceAsStream",
            "(Ljava/lang/String;)Ljava/io/InputStream;"
        ) | ("getName", "()Ljava/lang/String;")
            | ("getSimpleName", "()Ljava/lang/String;")
            | ("toString", "()Ljava/lang/String;")
            | ("getClassLoader", "()Ljava/lang/ClassLoader;")
            | (
                "getDeclaredField",
                "(Ljava/lang/String;)Ljava/lang/reflect/Field;"
            )
            | ("getFields", "()[Ljava/lang/reflect/Field;")
            | ("getDeclaredFields", "()[Ljava/lang/reflect/Field;")
            | ("getField", "(Ljava/lang/String;)Ljava/lang/reflect/Field;")
            | ("getTypeParameters", "()[Ljava/lang/reflect/TypeVariable;")
    )
}

/// Value of a platform static constant (Build.VERSION.SDK_INT, Integer.MAX_VALUE,
/// BigDecimal.ZERO, …) through the same host hooks `sget` uses; cached in
/// `vm.statics`.
fn platform_static(vm: &mut Engine, owner: &str, field: &str) -> Result<Option<Value>, VmExit> {
    // #330: MESMA fonte canônica que os opcodes `sget*` usam. Antes este
    // caminho mantinha uma cadeia de providers própria e divergente, então a
    // reflexão enxergava campos que o bytecode lia como 0/Null e vice-versa.
    vm.resolve_host_static(owner, field)
}

/// Field descriptor for a host static value (reflection metadata).
fn type_of_value(vm: &Engine, v: &Value) -> String {
    match v {
        Value::Int(_) => "I".into(),
        Value::Long(_) => "J".into(),
        Value::Float(_) => "F".into(),
        Value::Double(_) => "D".into(),
        Value::Obj(r) => vm
            .heap
            .class_of(*r)
            .unwrap_or("Ljava/lang/Object;")
            .to_string(),
        _ => "Ljava/lang/Object;".into(),
    }
}

/// Descritor → nome binário Java ("Lcom/x/Y;" → "com.x.Y"; arrays/primitivos
/// mantêm o descritor, como "[I").
fn descriptor_to_class_name(desc: &str) -> String {
    match desc.strip_prefix('L').and_then(|d| d.strip_suffix(';')) {
        Some(inner) => inner.replace('/', "."),
        None => desc.to_string(),
    }
}

/// Class host (M8): nome vem do campo de heap "class_name" (descritor).
/// Classes de plataforma sem parâmetros de tipo (não genéricas). Qualquer
/// outra classe de plataforma é desconhecida para `getTypeParameters`.
const NON_GENERIC_HOST_TYPES: &[&str] = &[
    "Ljava/lang/Object;",
    "Ljava/lang/String;",
    "Ljava/lang/Cloneable;",
    "Ljava/io/Serializable;",
    "Ljava/lang/Runnable;",
    "Ljava/lang/CharSequence;",
    "Ljava/lang/Number;",
    "Ljava/lang/Boolean;",
    "Ljava/lang/Byte;",
    "Ljava/lang/Short;",
    "Ljava/lang/Character;",
    "Ljava/lang/Integer;",
    "Ljava/lang/Long;",
    "Ljava/lang/Float;",
    "Ljava/lang/Double;",
    "Ljava/lang/Void;",
    "Ljava/lang/Throwable;",
    "Ljava/lang/Exception;",
    "Ljava/lang/RuntimeException;",
    "Ljava/lang/Error;",
];

/// `Class.getTypeParameters()` (`TypeVariable[]`), sem falsear:
/// - arrays e primitivos não têm parâmetros: array vazio;
/// - classe DEX sem `Signature` genérica (`<...>`): array vazio;
/// - classe DEX genérica, ou classe de plataforma fora da lista acima: falha
///   estruturada `NOT_IMPLEMENTED` (`TypeVariable` não é modelado).
fn type_parameters_of(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
) -> Result<crate::heap::ObjRef, VmExit> {
    let desc = crate::reflect::class_desc(vm, recv).unwrap_or_default();
    let no_params =
        desc.starts_with('[') || (desc.len() == 1 && "ZBSCIJFDV".contains(desc.as_str()));
    let generic = if no_params {
        false
    } else if vm.cp.find_class(&desc).is_some() {
        crate::jannotations::class_generic_signature(vm, &desc)
            .is_some_and(|sig| sig.starts_with('<'))
    } else if NON_GENERIC_HOST_TYPES.contains(&desc.as_str()) {
        false
    } else {
        return Err(VmExit::Error(crate::err::not_implemented(format!(
            "Class.getTypeParameters() de {desc} (classe de plataforma sem metadado genérico)"
        ))));
    };
    if generic {
        return Err(VmExit::Error(crate::err::not_implemented(format!(
            "Class.getTypeParameters() de {desc} (parâmetros de tipo genéricos: TypeVariable)"
        ))));
    }
    vm.heap
        .alloc_array(
            crate::heap::ElemKind::Obj,
            0,
            "[Ljava/lang/reflect/TypeVariable;",
        )
        .map_err(crate::err::oom_throwable)
}

fn reflected_fields(vm: &mut Engine, desc: &str) -> Vec<(String, String, String, u32, bool)> {
    if desc == crate::android_media::DEVICE && vm.cp.find_class(desc).is_none() {
        return crate::android_media::device_types(vm.runtime_sdk)
            .map(|(name, _)| (desc.into(), name.into(), "I".into(), 0x0019, true))
            .collect();
    }
    vm.cp.declared_fields_info(desc)
}

fn class_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    // getClassLoader não precisa do descritor: um ClassLoader canônico por VM
    // (single-classloader; a distinção bootstrap=null não se aplica ao host).
    if name == "getClassLoader" {
        let l = vm.class_loader_obj()?;
        return Ok(Some(Value::Obj(l)));
    }
    let class_name = vm
        .heap
        .get_field(recv, "class_name")
        .or_else(|_| vm.heap.get_field(recv, "name"));
    let desc = match class_name {
        Ok(Value::Obj(r)) => vm.heap.as_str(r)?.to_string(),
        _ => String::new(),
    };
    if name == "getResourceAsStream" {
        let res = string_arg(vm, &args[0])?;
        let base = desc
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('.', "/");
        let pkg = base
            .rsplit_once('/')
            .map(|(p, _)| format!("{p}/"))
            .unwrap_or_default();
        let entry = match res.strip_prefix('/') {
            Some(abs) => abs.to_string(),
            None => format!("{pkg}{res}"),
        };
        let bytes = match vm
            .fw
            .resources
            .as_ref()
            .and_then(|apk| apk.zip.find(&entry).map(|e| apk.zip.read_entry(e)))
        {
            Some(Ok(b)) => b,
            // Recurso ausente → null, como `Class.getResourceAsStream` no JDK.
            _ => return Ok(Some(Value::Null)),
        };
        return crate::jio_chars::new_byte_input_stream(vm, bytes).map(Some);
    }
    if name == "getField" {
        // public fields of the class and its superclasses (JLS getField);
        // platform classes without DEX metadata expose their host constants
        let field_name = string_arg(vm, &args[0])?;
        let mut cur = Some(desc.clone());
        let mut found = None;
        let mut depth = 0;
        while let Some(c) = cur {
            if depth > 32 {
                break;
            }
            depth += 1;
            if let Some(f) = reflected_fields(vm, &c)
                .into_iter()
                .find(|(_, n, _, m, _)| n == &field_name && m & 0x0001 != 0)
            {
                found = Some(f);
                break;
            }
            cur = vm.cp.superclass_of(&c);
        }
        if found.is_none() && vm.cp.find_class(&desc).is_none() {
            if let Some(v) = platform_static(vm, &desc, &field_name)? {
                let ty = type_of_value(vm, &v);
                found = Some((desc.clone(), field_name.clone(), ty, 0x0019, true));
            }
        }
        let Some((declaring_class, field_name, field_type, modifiers, is_static)) = found else {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NoSuchFieldException;",
                field_name,
            )));
        };
        let field = vm
            .heap
            .alloc_instance(REFLECT_FIELD.to_string(), Vec::new())
            .map_err(crate::err::oom_throwable)?;
        vm.fw.objects.insert(
            field,
            crate::framework::HostObj::ReflectField {
                declaring_class,
                name: field_name,
                field_type,
                modifiers,
                is_static,
                accessible: false,
            },
        );
        return Ok(Some(Value::Obj(field)));
    }
    if name == "getDeclaredField" {
        let field_name = string_arg(vm, &args[0])?;
        let metadata = if desc == UNSAFE_CLASS && field_name == "theUnsafe" {
            Some((desc.clone(), field_name.clone(), desc.clone(), 0x001A, true))
        } else {
            reflected_fields(vm, &desc)
                .into_iter()
                .find(|(_, name, _, _, _)| name == &field_name)
        };
        let Some((declaring_class, field_name, field_type, modifiers, is_static)) = metadata else {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NoSuchFieldException;",
                field_name,
            )));
        };
        let field = vm
            .heap
            .alloc_instance(REFLECT_FIELD.to_string(), Vec::new())
            .map_err(crate::err::oom_throwable)?;
        vm.fw.objects.insert(
            field,
            crate::framework::HostObj::ReflectField {
                declaring_class,
                name: field_name,
                field_type,
                modifiers,
                is_static,
                accessible: false,
            },
        );
        return Ok(Some(Value::Obj(field)));
    }
    if name == "getTypeParameters" {
        let array = type_parameters_of(vm, recv)?;
        return Ok(Some(Value::Obj(array)));
    }
    if name == "getFields" {
        // Public fields of the class and its superclasses (JLS getFields).
        let mut fields = Vec::new();
        let mut cur = Some(desc.clone());
        let mut depth = 0;
        while let Some(c) = cur {
            if depth > 32 {
                break;
            }
            depth += 1;
            for (declaring_class, field_name, field_type, modifiers, is_static) in
                reflected_fields(vm, &c)
            {
                if modifiers & 0x0001 != 0 {
                    fields.push((
                        declaring_class,
                        field_name,
                        field_type,
                        modifiers,
                        is_static,
                    ));
                }
            }
            cur = vm.cp.superclass_of(&c);
        }
        let array = vm
            .heap
            .alloc_array(
                crate::heap::ElemKind::Obj,
                fields.len(),
                "[Ljava/lang/reflect/Field;",
            )
            .map_err(crate::err::oom_throwable)?;
        for (declaring_class, field_name, field_type, modifiers, is_static) in fields {
            let field = vm
                .heap
                .alloc_instance(REFLECT_FIELD.to_string(), Vec::new())
                .map_err(crate::err::oom_throwable)?;
            vm.fw.objects.insert(
                field,
                crate::framework::HostObj::ReflectField {
                    declaring_class,
                    name: field_name,
                    field_type,
                    modifiers,
                    is_static,
                    accessible: false,
                },
            );
            vm.heap.array_elems_mut(array)?.push(Value::Obj(field));
        }
        return Ok(Some(Value::Obj(array)));
    }
    if name == "getDeclaredFields" {
        let mut fields = reflected_fields(vm, &desc);
        // Host Unsafe classes carry no DEX field metadata; protobuf's
        // UnsafeUtil scans getDeclaredFields() for theUnsafe and calls
        // Field.get(null) on it, so it must be listed (Field.get has the
        // matching special case returning the singleton).
        if (desc == UNSAFE_CLASS || desc == "Ljdk/internal/misc/Unsafe;")
            && !fields.iter().any(|(_, n, _, _, _)| n == "theUnsafe")
        {
            fields.push((
                desc.clone(),
                "theUnsafe".to_string(),
                desc.clone(),
                0x001A,
                true,
            ));
        }
        let array = vm
            .heap
            .alloc_array(
                crate::heap::ElemKind::Obj,
                fields.len(),
                "[Ljava/lang/reflect/Field;",
            )
            .map_err(crate::err::oom_throwable)?;
        for (declaring_class, field_name, field_type, modifiers, is_static) in fields {
            let field = vm
                .heap
                .alloc_instance(REFLECT_FIELD.to_string(), Vec::new())
                .map_err(crate::err::oom_throwable)?;
            vm.fw.objects.insert(
                field,
                crate::framework::HostObj::ReflectField {
                    declaring_class,
                    name: field_name,
                    field_type,
                    modifiers,
                    is_static,
                    accessible: false,
                },
            );
            vm.heap.array_elems_mut(array)?.push(Value::Obj(field));
        }
        return Ok(Some(Value::Obj(array)));
    }
    let bin = descriptor_to_class_name(&desc);
    let out = match name {
        "getName" => bin,
        "getSimpleName" => {
            // Java: sem pacote e sem classes externas ("La/b/C$D;" → "D")
            let tail = desc.trim_start_matches('L').trim_end_matches(';');
            let after_slash = tail.rsplit('/').next().unwrap_or(tail);
            after_slash
                .rsplit('$')
                .next()
                .unwrap_or(after_slash)
                .to_string()
        }
        "toString" => format!("class {bin}"),
        _ => return Ok(None),
    };
    Ok(Some(Value::Obj(alloc_string(vm, out)?)))
}

fn unsafe_singleton(vm: &mut Engine, class: &str) -> Result<crate::heap::ObjRef, VmExit> {
    if let Some(obj) = vm.fw.unsafe_singleton {
        return Ok(obj);
    }
    let obj = vm
        .heap
        .alloc_instance(class.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.fw.unsafe_singleton = Some(obj);
    Ok(obj)
}

/// Base sintética de array no modelo de `Unsafe` (o heap não expõe endereços).
///
/// Fica **acima** de qualquer offset de campo: `objectFieldOffset` numera os
/// campos a partir de 8, e um offset de campo colidindo com o primeiro elemento
/// de um array faria a escrita cair no objeto errado (foi um defeito real desta
/// rodada, achado pelo `CHM.b` do R8).
const ARRAY_BASE_OFFSET: i32 = 0x4000_0000;
/// Escala sintética de índice de array: 8 bytes por elemento, uniforme.
const ARRAY_INDEX_SCALE: i32 = 8;

/// Slot endereçado por um `long offset` de `Unsafe`.
///
/// O heap do VM não tem endereços, então `Unsafe` trabalha sobre um mapa
/// sintético: `objectFieldOffset`/`staticFieldOffset` registram um offset por
/// campo, e os offsets a partir de [`ARRAY_BASE_OFFSET`] endereçam elementos de
/// array (`base + índice * escala`). Um offset fora desses dois espaços é um
/// erro tipado, nunca um acesso silencioso ao objeto errado.
enum UnsafeSlot {
    Field(crate::heap::ObjRef, String),
    Elem(crate::heap::ObjRef, usize),
}

fn unsafe_slot(vm: &Engine, args: &[Value]) -> Result<UnsafeSlot, VmExit> {
    let target = args
        .first()
        .and_then(|v| v.as_ref().ok().flatten())
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "Unsafe field target null",
            ))
        })?;
    let offset = args
        .get(1)
        .ok_or_else(|| crate::err::vm_error("INVALID_ARG", "Unsafe field offset missing"))?
        .as_long()?;
    if let Some((_, field_name, _)) = vm.fw.unsafe_offsets.get(&offset) {
        return Ok(UnsafeSlot::Field(target, field_name.clone()));
    }
    if offset >= ARRAY_BASE_OFFSET as i64 {
        let scale = ARRAY_INDEX_SCALE as i64;
        if offset % scale == 0 {
            let idx = ((offset - ARRAY_BASE_OFFSET as i64) / scale) as usize;
            if vm.heap.as_array_elems(target).is_ok() {
                return Ok(UnsafeSlot::Elem(target, idx));
            }
        }
    }
    Err(crate::err::vm_error(
        "INVALID_ARG",
        format!("unknown synthetic field offset {offset}"),
    )
    .into())
}

fn unsafe_read(vm: &Engine, args: &[Value], default: Value) -> Result<Value, VmExit> {
    match unsafe_slot(vm, args)? {
        UnsafeSlot::Field(target, name) => Ok(vm.heap.get_field(target, &name).unwrap_or(default)),
        UnsafeSlot::Elem(target, idx) => {
            let (elems, _) = vm
                .heap
                .as_array_elems(target)
                .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?;
            match elems.get(idx) {
                Some(v) => Ok(v.clone()),
                None => Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("Unsafe array index {idx} length {}", elems.len()),
                ))),
            }
        }
    }
}

fn unsafe_write(vm: &mut Engine, args: &[Value], value: Value) -> Result<(), VmExit> {
    match unsafe_slot(vm, args)? {
        UnsafeSlot::Field(target, name) => {
            crate::err::put_field_result(vm.heap.put_field(target, &name, value))
        }
        UnsafeSlot::Elem(target, idx) => {
            let elems = vm
                .heap
                .array_elems_mut(target)
                .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?;
            if idx >= elems.len() {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("Unsafe array index {idx} length {}", elems.len()),
                )));
            }
            elems[idx] = value;
            Ok(())
        }
    }
}

fn unsafe_ref_identity_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Obj(x), Value::Obj(y)) => x == y,
        (Value::Null | Value::Int(0), Value::Null | Value::Int(0)) => true,
        _ => false,
    }
}

fn unsafe_intrinsic(
    vm: &mut Engine,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig) {
        ("objectFieldOffset", "(Ljava/lang/reflect/Field;)J")
        | ("staticFieldOffset", "(Ljava/lang/reflect/Field;)J") => {
            let field_ref = args
                .first()
                .and_then(|v| v.as_ref().ok().flatten())
                .ok_or_else(|| {
                    VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "Unsafe.objectFieldOffset field null",
                    ))
                })?;
            let meta = match vm.fw.objects.get(&field_ref) {
                Some(crate::framework::HostObj::ReflectField {
                    declaring_class,
                    name,
                    field_type,
                    ..
                }) => (declaring_class.clone(), name.clone(), field_type.clone()),
                _ => {
                    return Err(crate::err::vm_error(
                        "VM_TYPE_ERROR",
                        "Unsafe field offset requires reflected Field",
                    )
                    .into())
                }
            };
            if let Some((offset, _)) = vm
                .fw
                .unsafe_offsets
                .iter()
                .find(|(_, existing)| **existing == meta)
            {
                return Ok(Some(Value::Long(*offset)));
            }
            let offset = (vm.fw.unsafe_offsets.len() as i64 + 1) * 8;
            vm.fw.unsafe_offsets.insert(offset, meta);
            Ok(Some(Value::Long(offset)))
        }
        // Modelo sintético de array: o heap não tem endereços, então o par
        // (base, escala) é uma constante determinística e o acesso por offset
        // em array continua fora do modelo — quem tentar recebe um erro
        // tipado (`unknown synthetic field offset`), não um índice inventado.
        ("arrayBaseOffset", "(Ljava/lang/Class;)I") => Ok(Some(Value::Int(ARRAY_BASE_OFFSET))),
        ("arrayIndexScale", "(Ljava/lang/Class;)I") => Ok(Some(Value::Int(ARRAY_INDEX_SCALE))),
        ("addressSize", "()I") => Ok(Some(Value::Int(8))),
        ("pageSize", "()I") => Ok(Some(Value::Int(4096))),
        ("getObjectVolatile", "(Ljava/lang/Object;J)Ljava/lang/Object;")
        | ("getObject", "(Ljava/lang/Object;J)Ljava/lang/Object;") => {
            Ok(Some(unsafe_read(vm, args, Value::Null)?))
        }
        ("putObjectVolatile", "(Ljava/lang/Object;JLjava/lang/Object;)V")
        | ("putObject", "(Ljava/lang/Object;JLjava/lang/Object;)V") => {
            let value = args.get(2).cloned().unwrap_or(Value::Null);
            unsafe_write(vm, args, value)?;
            Ok(Some(Value::Null))
        }
        ("getIntVolatile", "(Ljava/lang/Object;J)I") | ("getInt", "(Ljava/lang/Object;J)I") => {
            let value = unsafe_read(vm, args, Value::Int(0))?;
            Ok(Some(Value::Int(value.as_int().unwrap_or(0))))
        }
        ("putIntVolatile", "(Ljava/lang/Object;JI)V") | ("putInt", "(Ljava/lang/Object;JI)V") => {
            let value = args.get(2).cloned().unwrap_or(Value::Int(0));
            unsafe_write(vm, args, value)?;
            Ok(Some(Value::Null))
        }
        ("getLongVolatile", "(Ljava/lang/Object;J)J") | ("getLong", "(Ljava/lang/Object;J)J") => {
            let value = unsafe_read(vm, args, Value::Long(0))?;
            Ok(Some(Value::Long(value.as_long().unwrap_or(0))))
        }
        ("putLongVolatile", "(Ljava/lang/Object;JJ)V") | ("putLong", "(Ljava/lang/Object;JJ)V") => {
            let value = args.get(2).cloned().unwrap_or(Value::Long(0));
            unsafe_write(vm, args, value)?;
            Ok(Some(Value::Null))
        }
        ("getAndSetObject", "(Ljava/lang/Object;JLjava/lang/Object;)Ljava/lang/Object;") => {
            let current = unsafe_read(vm, args, Value::Null)?;
            let update = args.get(2).cloned().unwrap_or(Value::Null);
            unsafe_write(vm, args, update)?;
            Ok(Some(current))
        }
        ("compareAndSwapObject", "(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Z")
        | ("compareAndSetObject", "(Ljava/lang/Object;JLjava/lang/Object;Ljava/lang/Object;)Z") => {
            let current = unsafe_read(vm, args, Value::Null)?;
            let expected = args.get(2).cloned().unwrap_or(Value::Null);
            if unsafe_ref_identity_eq(&current, &expected) {
                let update = args.get(3).cloned().unwrap_or(Value::Null);
                unsafe_write(vm, args, update)?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        ("compareAndSwapInt", "(Ljava/lang/Object;JII)Z")
        | ("compareAndSetInt", "(Ljava/lang/Object;JII)Z") => {
            let current = unsafe_read(vm, args, Value::Int(0))?;
            if current.as_int().unwrap_or(0)
                == args.get(2).and_then(|v| v.as_int().ok()).unwrap_or(0)
            {
                let update = args.get(3).cloned().unwrap_or(Value::Int(0));
                unsafe_write(vm, args, update)?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        ("compareAndSwapLong", "(Ljava/lang/Object;JJJ)Z")
        | ("compareAndSetLong", "(Ljava/lang/Object;JJJ)Z") => {
            let current = unsafe_read(vm, args, Value::Long(0))?;
            if current.as_long().unwrap_or(0)
                == args.get(2).and_then(|v| v.as_long().ok()).unwrap_or(0)
            {
                let update = args.get(3).cloned().unwrap_or(Value::Long(0));
                unsafe_write(vm, args, update)?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        ("getByte", "(Ljava/lang/Object;J)B") | ("getByte", "(Ljava/lang/Object;J)I") => {
            // byte[] base-offset addressing (base 16, scale 1)
            let target = args.first().and_then(|v| v.as_ref().ok().flatten());
            let offset = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            match target {
                Some(t) => {
                    let idx = (offset - 16) as usize;
                    let v = vm
                        .heap
                        .as_array_elems(t)
                        .ok()
                        .and_then(|(e, _)| e.get(idx).and_then(|v| v.as_int().ok()))
                        .unwrap_or(0);
                    Ok(Some(Value::Int(v)))
                }
                None => Ok(Some(Value::Int(0))),
            }
        }
        ("putByte", "(Ljava/lang/Object;JB)V") => {
            let target = args.first().and_then(|v| v.as_ref().ok().flatten());
            let offset = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            let val = args.get(3).and_then(|v| v.as_int().ok()).unwrap_or(0);
            if let Some(t) = target {
                let idx = (offset - 16) as usize;
                if let Ok(elems) = vm.heap.array_elems_mut(t) {
                    if let Some(slot) = elems.get_mut(idx) {
                        *slot = Value::Int(val);
                    }
                }
            }
            Ok(Some(Value::Null))
        }
        ("ensureClassInitialized", "(Ljava/lang/Class;)V") => Ok(Some(Value::Null)),
        ("shouldBeInitialized", "(Ljava/lang/Class;)Z") => Ok(Some(Value::Int(0))),
        _ => Ok(None),
    }
}

fn reflect_field_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let (declaring_class, field_name, field_type, modifiers, is_static) = match vm
        .fw
        .objects
        .get(&recv)
    {
        Some(crate::framework::HostObj::ReflectField {
            declaring_class,
            name,
            field_type,
            modifiers,
            is_static,
            ..
        }) => (
            declaring_class.clone(),
            name.clone(),
            field_type.clone(),
            *modifiers,
            *is_static,
        ),
        _ => return Err(crate::err::vm_error("VM_TYPE_ERROR", "Field sem metadados host").into()),
    };
    match (name, sig) {
        ("setAccessible", "(Z)V") | ("trySetAccessible", "()Z") => {
            if let Some(crate::framework::HostObj::ReflectField { accessible, .. }) =
                vm.fw.objects.get_mut(&recv)
            {
                *accessible = true;
            }
            Ok(Some(if sig == "()Z" {
                Value::Int(1)
            } else {
                Value::Null
            }))
        }
        ("getName", "()Ljava/lang/String;") => Ok(Some(Value::Obj(alloc_string(vm, field_name)?))),
        ("getModifiers", "()I") => Ok(Some(Value::Int(modifiers as i32))),
        // Campo gerado pelo compilador (ex.: `this$0` de classe interna): o javac
        // usa `this$…` e `$…`, sem marca no DEX que o modelo leia. Gson exclui
        // campos sintéticos (Excluder.excludeField).
        ("isSynthetic", "()Z") => Ok(Some(Value::Int(i32::from(
            field_name.starts_with("this$") || field_name.starts_with('$'),
        )))),
        ("getType", "()Ljava/lang/Class;") => {
            Ok(Some(Value::Obj(vm.class_object_for(&field_type)?)))
        }
        // Tipo genérico do campo: sem a Signature (dalvik.annotation.Signature)
        // é a própria classe. Com `<…>` ou tipo variável, ParameterizedType/
        // TypeVariable ainda não são modelados: falha visível, não a classe crua.
        (
            "getAnnotation" | "getDeclaredAnnotation" | "isAnnotationPresent" | "getAnnotations"
            | "getDeclaredAnnotations",
            _,
        ) => crate::jannotations::field_annotation_intrinsic(
            vm,
            name,
            sig,
            &declaring_class,
            &field_name,
            args,
        ),
        ("getGenericType", "()Ljava/lang/reflect/Type;") => {
            match crate::jannotations::field_generic_signature(vm, &declaring_class, &field_name) {
                Some(sig) if sig.contains('<') || sig.starts_with('T') || sig.starts_with("[T") => {
                    Err(VmExit::Error(crate::err::not_implemented(format!(
                        "Field.getGenericType de {declaring_class}.{field_name} ({sig}): tipos genéricos de campo ainda não são modelados"
                    ))))
                }
                _ => Ok(Some(Value::Obj(vm.class_object_for(&field_type)?))),
            }
        }
        ("get", "(Ljava/lang/Object;)Ljava/lang/Object;") => {
            if (declaring_class == UNSAFE_CLASS || declaring_class == "Ljdk/internal/misc/Unsafe;")
                && field_name == "theUnsafe"
            {
                return Ok(Some(Value::Obj(unsafe_singleton(vm, &declaring_class)?)));
            }
            if is_static {
                let v = match vm
                    .statics
                    .get(&(declaring_class.clone(), field_name.clone()))
                {
                    Some(v) => v.clone(),
                    None => {
                        platform_static(vm, &declaring_class, &field_name)?.unwrap_or(Value::Null)
                    }
                };
                return Ok(Some(box_field_value(vm, &field_type, v)?));
            }
            let Some(target) = args.first().and_then(|v| v.as_ref().ok().flatten()) else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Field.get target null",
                )));
            };
            let v = vm
                .heap
                .get_field(target, &field_name)
                .map_err(|e| crate::err::vm_error("INVALID_FORMAT", e))?;
            Ok(Some(box_field_value(vm, &field_type, v)?))
        }
        ("getInt", "(Ljava/lang/Object;)I") | ("getLong", "(Ljava/lang/Object;)J") => {
            let value = if is_static {
                platform_static(vm, &declaring_class, &field_name)?.unwrap_or(Value::Int(0))
            } else {
                let Some(target) = args.first().and_then(|v| v.as_ref().ok().flatten()) else {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "Field.get target null",
                    )));
                };
                vm.heap
                    .get_field(target, &field_name)
                    .unwrap_or(Value::Int(0))
            };
            if sig.ends_with(")J") {
                let wide = match value {
                    Value::Int(i) => i64::from(i),
                    _ => value.as_long().unwrap_or(0),
                };
                Ok(Some(Value::Long(wide)))
            } else {
                Ok(Some(Value::Int(value.as_int().unwrap_or(0))))
            }
        }
        _ => Ok(None),
    }
}

/// `ThreadPoolExecutor` constructors of the JDK (the four overloads).
fn thread_pool_ctor(sig: &str) -> bool {
    matches!(
        sig,
        "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;)V"
            | "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;Ljava/util/concurrent/ThreadFactory;)V"
            | "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;Ljava/util/concurrent/RejectedExecutionHandler;)V"
            | "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;Ljava/util/concurrent/ThreadFactory;Ljava/util/concurrent/RejectedExecutionHandler;)V"
    )
}

/// `ThreadPoolExecutor` configuration setters (JDK signatures).
fn thread_pool_config(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        (
            "setRejectedExecutionHandler",
            "(Ljava/util/concurrent/RejectedExecutionHandler;)V"
        ) | (
            "setThreadFactory",
            "(Ljava/util/concurrent/ThreadFactory;)V"
        ) | ("setCorePoolSize", "(I)V")
            | ("setMaximumPoolSize", "(I)V")
            | ("setKeepAliveTime", "(JLjava/util/concurrent/TimeUnit;)V")
            | ("allowCoreThreadTimeOut", "(Z)V")
    )
}

/// (name, sig) de fábricas `Executors` suportadas (M8).
fn executors_factory(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        (
            "newFixedThreadPool",
            "(I)Ljava/util/concurrent/ExecutorService;"
        ) | (
            "newFixedThreadPool",
            "(ILjava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;"
        ) | (
            "newSingleThreadExecutor",
            "()Ljava/util/concurrent/ExecutorService;"
        ) | (
            "newSingleThreadExecutor",
            "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;"
        ) | (
            "newCachedThreadPool",
            "()Ljava/util/concurrent/ExecutorService;"
        ) | (
            "newCachedThreadPool",
            "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ExecutorService;"
        ) | ("newWorkStealingPool", "()Ljava/util/concurrent/ExecutorService;")
            | ("newWorkStealingPool", "(I)Ljava/util/concurrent/ExecutorService;")
            | (
                "newScheduledThreadPool",
                "(I)Ljava/util/concurrent/ScheduledExecutorService;"
            )
            | (
                "newScheduledThreadPool",
                "(ILjava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ScheduledExecutorService;"
            )
            | (
                "newSingleThreadScheduledExecutor",
                "()Ljava/util/concurrent/ScheduledExecutorService;"
            )
            | (
                "newSingleThreadScheduledExecutor",
                "(Ljava/util/concurrent/ThreadFactory;)Ljava/util/concurrent/ScheduledExecutorService;"
            )
    )
}

/// (name, sig) de ExecutorService host suportados (M8).
fn exec_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("execute", "(Ljava/lang/Runnable;)V")
            | (
                "submit",
                "(Ljava/lang/Runnable;)Ljava/util/concurrent/Future;"
            )
            | (
                "submit",
                "(Ljava/lang/Runnable;Ljava/lang/Object;)Ljava/util/concurrent/Future;"
            )
            | (
                "submit",
                "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/Future;"
            )
            | ("shutdown", "()V")
            | ("shutdownNow", "()Ljava/util/List;")
            | ("awaitTermination", "(JLjava/util/concurrent/TimeUnit;)Z")
            | (
                "schedule",
                "(Ljava/lang/Runnable;JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;"
            )
            | (
                "schedule",
                "(Ljava/util/concurrent/Callable;JLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;"
            )
            | (
                "scheduleAtFixedRate",
                "(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;"
            )
            | (
                "scheduleWithFixedDelay",
                "(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;)Ljava/util/concurrent/ScheduledFuture;"
            )
            | ("isShutdown", "()Z")
            | ("isTerminated", "()Z")
    )
}

/// (name, sig) de Future host suportados (M8) — sempre já completado.
fn future_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("get", "()Ljava/lang/Object;")
            | (
                "get",
                "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;"
            )
            | ("isDone", "()Z")
            | ("isCancelled", "()Z")
            | ("cancel", "(Z)Z")
            | ("getDelay", "(Ljava/util/concurrent/TimeUnit;)J")
            | ("compareTo", "(Ljava/lang/Object;)I")
    )
}

/// `Object.clone()`: cópia rasa de um array, ou de uma instância `Cloneable`.
/// Instância não-`Cloneable` lança `CloneNotSupportedException`, como na JVM.
fn object_shallow_clone(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
) -> Result<crate::heap::ObjRef, VmExit> {
    use crate::heap::HeapObj;
    let class = vm.heap.class_of(recv)?.to_string();
    if class.starts_with('[') {
        let (elem, elems) = match vm.heap.get(recv)? {
            HeapObj::Array { elem, elems, .. } => (*elem, elems.clone()),
            _ => return Err(VmExit::from("clone de array sem elementos".to_string())),
        };
        let copy = vm.heap.alloc_array_exact(elem, elems.len(), &class)?;
        *vm.heap.array_elems_mut(copy)? = elems;
        return Ok(copy);
    }
    if !vm.cp.is_subtype(&class, "Ljava/lang/Cloneable;") {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/CloneNotSupportedException;",
            class,
        )));
    }
    let fields: Vec<(String, Value)> = match vm.heap.get(recv)? {
        HeapObj::Instance { fields, .. } => fields
            .iter()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect(),
        _ => Vec::new(),
    };
    Ok(vm.heap.alloc_instance(class, fields)?)
}

/// Roda uma tarefa de executor como worker. Sem green thread ativa, a tarefa
/// roda inline: se ela bloquear para sempre (ex.: `ReferenceQueue.remove()`
/// sem referências pendentes, no loop de limpeza do Glide), o worker fica
/// parkeado e a tarefa termina sem retomar, como a thread real que espera.
/// Dentro de uma green thread o park segue para o escalonador.
fn exec_as_worker(
    vm: &mut Engine,
    f: impl FnOnce(&mut Engine) -> Result<(), VmExit>,
) -> Result<(), VmExit> {
    if vm.threads.current.is_some() {
        return f(vm);
    }
    vm.threads.inline_worker += 1;
    let r = f(vm);
    vm.threads.inline_worker -= 1;
    match r {
        Err(VmExit::Error(e)) if e.code == crate::threads::PARK_SIGNAL => Ok(()),
        other => other,
    }
}

/// Roda `Runnable.run()` inline (mesmo mecanismo do drain do Looper).
fn exec_run_inline(vm: &mut Engine, r: crate::heap::ObjRef) -> Result<(), VmExit> {
    let rclass = vm.heap.class_of(r)?.to_string();
    let Some((d, def, m)) = vm.cp.resolve_method(&rclass, "run", "()V") else {
        return Err(crate::classpath::unresolved_method(&rclass, "run", "()V").into());
    };
    exec_as_worker(vm, |vm| {
        vm.call(d, def, &m, vec![Value::Obj(r)]).map(|_| ())
    })
}

/// Roda uma tarefa do executor. Se o executor tem ThreadFactory (`rd_factory`),
/// o Thread criado por ela roda a tarefa (como o pool real, que executa em
/// uma thread de trabalho); sem fábrica, roda inline.
fn exec_run_task(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    r: crate::heap::ObjRef,
) -> Result<(), VmExit> {
    if let Ok(Value::Obj(f)) = vm.heap.get_field(recv, "rd_factory") {
        if f != 0 {
            let t = vm.invoke_instance(
                f,
                "newThread",
                "(Ljava/lang/Runnable;)Ljava/lang/Thread;",
                &[Value::Obj(r)],
            )?;
            if let Value::Obj(t) = t {
                return exec_as_worker(vm, |vm| {
                    vm.invoke_instance(t, "run", "()V", &[]).map(|_| ())
                });
            }
        }
    }
    exec_run_inline(vm, r)
}

/// Um executor serial pode chamar `execute` no `finally` de `run`. Rodar a
/// próxima tarefa antes do retorno cresceria a pilha a cada elo da cadeia.
fn exec_dispatch_task(
    vm: &mut Engine,
    executor: crate::heap::ObjRef,
    task: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use std::collections::hash_map::Entry;

    if exec_is_shutdown(vm, executor) {
        let rejected = "Ljava/util/concurrent/RejectedExecutionException;";
        return Err(vm.vm_exception(rejected, "executor shut down")?.into());
    }
    let outer = match vm.threads.executor_queues.entry(executor) {
        Entry::Occupied(mut entry) if name == "execute" => {
            entry.get_mut().push_back(task);
            return Ok(Some(Value::Null));
        }
        // `submit` precisa do resultado antes de construir o Future concluído.
        Entry::Occupied(_) => false,
        Entry::Vacant(entry) => {
            entry.insert(Default::default());
            true
        }
    };
    let mut result = if sig.starts_with("(Ljava/util/concurrent/Callable;") {
        exec_call_inline(vm, task)
    } else {
        let value = args.get(1).cloned().unwrap_or(Value::Null);
        exec_run_task(vm, executor, task).map(|()| value)
    };
    if outer {
        // Uma exceção Java não cancela trabalhos já aceitos. O escopo host
        // mantém o retorno/exceção DEX vivo até o fim dos callbacks.
        // Erros da VM (inclusive park e fuel) interrompem o drain imediatamente.
        while !matches!(result, Err(VmExit::Error(_))) {
            let queues = &mut vm.threads.executor_queues;
            let Some(next) = queues.get_mut(&executor).and_then(|q| q.pop_front()) else {
                break;
            };
            match exec_run_task(vm, executor, next) {
                Err(err @ VmExit::Error(_)) => result = Err(err),
                Err(err) if result.is_ok() => result = Err(err),
                _ => {}
            }
        }
        vm.threads.executor_queues.remove(&executor);
    }
    if name == "submit" {
        exec_completed_future(vm, result?)
    } else {
        result.map(Some)
    }
}

fn exec_is_shutdown(vm: &Engine, recv: crate::heap::ObjRef) -> bool {
    matches!(vm.heap.get_field(recv, "exec_shutdown"), Ok(Value::Int(1)))
}

/// Roda `Callable.call()` inline e devolve o valor produzido.
fn exec_call_inline(vm: &mut Engine, r: crate::heap::ObjRef) -> Result<Value, VmExit> {
    let rclass = vm.heap.class_of(r)?.to_string();
    let Some((d, def, m)) = vm
        .cp
        .resolve_method(&rclass, "call", "()Ljava/lang/Object;")
    else {
        return Err(
            crate::classpath::unresolved_method(&rclass, "call", "()Ljava/lang/Object;").into(),
        );
    };
    vm.call(d, def, &m, vec![Value::Obj(r)])
}

/// Future já completado com `result` (campo de heap "future_result").
fn exec_completed_future(vm: &mut Engine, result: Value) -> Result<Option<Value>, VmExit> {
    let f = vm.heap.alloc_instance(FUTURE.to_string(), vec![])?;
    crate::err::put_field_result(vm.heap.put_field(f, "future_result", result))?;
    Ok(Some(Value::Obj(f)))
}

fn exec_npe(msg: &str) -> VmExit {
    VmExit::Exception(Throwable::new("Ljava/lang/NullPointerException;", msg))
}

/// ExecutorService host (M8): execução inline determinística.
fn exec_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig) {
        ("<init>", _) => {
            // ThreadPoolExecutor/ScheduledThreadPoolExecutor ctor: pool
            // sizing/queue/factory are inert under inline execution; the
            // work queue (first BlockingQueue argument, if any) is kept
            // for getQueue().
            for a in args {
                if let Value::Obj(o) = a {
                    if vm.fw.objects.contains_key(o) {
                        crate::err::put_field_result(vm.heap.put_field(
                            recv,
                            "exec_queue",
                            Value::Obj(*o),
                        ))?;
                        break;
                    }
                }
            }
            Ok(Some(Value::Null))
        }
        ("schedule", _) | ("scheduleAtFixedRate", _) | ("scheduleWithFixedDelay", _) => {
            // Deterministic inline scheduling: the task runs once, now
            // (delays/periods are virtual-clock concepts the inline
            // executor does not defer; documented deviation).
            let Some(r) = args.first().and_then(|v| v.as_ref().ok().flatten()) else {
                return Err(exec_npe("schedule sem task"));
            };
            let result = if sig.contains("Callable") {
                exec_call_inline(vm, r)?
            } else {
                exec_run_inline(vm, r)?;
                Value::Null
            };
            let f = vm
                .heap
                .alloc_instance(SCHEDULED_FUTURE.to_string(), vec![])?;
            crate::err::put_field_result(vm.heap.put_field(f, "future_result", result))?;
            Ok(Some(Value::Obj(f)))
        }
        ("invokeAll", _) => {
            let tasks: Vec<Value> = match args.first().and_then(|v| v.as_ref().ok().flatten()) {
                Some(c) => match vm.fw.objects.get(&c) {
                    Some(crate::framework::HostObj::List { elems }) => elems.clone(),
                    _ => Vec::new(),
                },
                None => Vec::new(),
            };
            let mut futs = Vec::new();
            for task in tasks {
                let v = match task.as_ref().ok().flatten() {
                    Some(r) => exec_call_inline(vm, r)?,
                    None => Value::Null,
                };
                if let Some(f) = exec_completed_future(vm, v)? {
                    futs.push(f)
                }
            }
            let l = vm.heap.alloc_instance(ARRAY_LIST.to_string(), vec![])?;
            vm.fw
                .objects
                .insert(l, crate::framework::HostObj::List { elems: futs });
            Ok(Some(Value::Obj(l)))
        }
        ("invokeAny", _) => {
            let tasks: Vec<Value> = match args.first().and_then(|v| v.as_ref().ok().flatten()) {
                Some(c) => match vm.fw.objects.get(&c) {
                    Some(crate::framework::HostObj::List { elems }) => elems.clone(),
                    _ => Vec::new(),
                },
                None => Vec::new(),
            };
            match tasks.first().and_then(|v| v.as_ref().ok().flatten()) {
                Some(r) => exec_call_inline(vm, r).map(Some),
                None => Ok(Some(Value::Null)),
            }
        }
        ("execute" | "submit", _) => {
            let Some(task) = args[0].as_ref()? else {
                return Err(exec_npe("executor sem tarefa"));
            };
            exec_dispatch_task(vm, recv, task, name, sig, args)
        }
        ("shutdown" | "shutdownNow", _) => {
            use crate::framework::HostObj;
            // ForkJoinPool.commonPool() não pertence ao chamador.
            let key = (FORK_JOIN_POOL.to_string(), "commonPool".to_string());
            let common = vm.statics.get(&key) == Some(&Value::Obj(recv));
            if !common {
                let flag = vm.heap.put_field(recv, "exec_shutdown", Value::Int(1));
                crate::err::put_field_result(flag)?;
            }
            if name == "shutdown" {
                return Ok(Some(Value::Null));
            }
            let l = vm.heap.alloc_instance(ARRAY_LIST.to_string(), vec![])?;
            let elems = match vm.threads.executor_queues.get_mut(&recv) {
                Some(pending) if !common => pending.drain(..).map(Value::Obj).collect(),
                _ => Vec::new(),
            };
            vm.fw.objects.insert(l, HostObj::List { elems });
            Ok(Some(Value::Obj(l)))
        }
        ("isShutdown" | "isTerminated" | "awaitTermination", _) => {
            if name == "awaitTermination"
                && matches!(args.get(1), None | Some(Value::Null) | Some(Value::Int(0)))
            {
                return Err(exec_npe("unit"));
            }
            let idle = !vm.threads.executor_queues.contains_key(&recv);
            let state = exec_is_shutdown(vm, recv) && (name == "isShutdown" || idle);
            Ok(Some(Value::Int(i32::from(state))))
        }
        _ => Ok(None),
    }
}

/// Future host (M8): sempre já completado (execução inline).
fn future_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
) -> Result<Option<Value>, VmExit> {
    match name {
        "get" => Ok(Some(
            vm.heap
                .get_field(recv, "future_result")
                .unwrap_or(Value::Null),
        )),
        "getDelay" => Ok(Some(Value::Long(0))),
        "compareTo" => Ok(Some(Value::Int(0))),
        "isDone" => Ok(Some(Value::Int(1))),
        "isCancelled" => Ok(Some(Value::Int(0))),
        "cancel" => Ok(Some(Value::Int(0))), // já completado → não cancelável
        _ => Ok(None),
    }
}

/// (name, sig) de `ServiceLoader` suportados (M8). O loader host é sempre
/// vazio enquanto a leitura de `META-INF/services` não fizer parte do runtime.
fn service_loader_supported(name: &str, sig: &str) -> bool {
    matches!((name, sig), ("iterator", "()Ljava/util/Iterator;"))
}

/// M8 (45º gap): parser do arquivo de configuração
/// `META-INF/services/<nome binário>` do APK anexado (formato JDK: nomes
/// binários, `#` comenta o restante da linha). Sem APK ou sem arquivo →
/// lista vazia (contrato: "no providers found" — java.util.ServiceLoader).
/// Erros de leitura do zip viram VM_ERROR tipado (configuração corrompida),
/// não silêncio.
fn service_providers_for(vm: &mut Engine, service_desc: &str) -> Result<Vec<String>, VmExit> {
    let bin = service_desc
        .trim_start_matches('L')
        .trim_end_matches(';')
        .replace('/', ".");
    if bin.is_empty() {
        return Ok(Vec::new());
    }
    let Some(apk) = &vm.fw.resources else {
        return Ok(Vec::new());
    };
    let path = format!("META-INF/services/{bin}");
    let Some(entry) = apk.zip.find(&path) else {
        return Ok(Vec::new());
    };
    let bytes = apk.zip.read_entry(entry).map_err(|e| {
        crate::err::vm_error(
            "VM_ERROR",
            format!("lendo {path} do APK para ServiceLoader: {}", e.cause),
        )
    })?;
    let text = String::from_utf8_lossy(&bytes);
    let mut out = Vec::new();
    for line in text.lines() {
        let clean = line.split('#').next().unwrap_or("").trim();
        if !clean.is_empty() {
            out.push(format!("L{};", clean.replace('.', "/")));
        }
    }
    Ok(out)
}

/// M8 (24º/45º gaps): `ServiceLoader.iterator()` — instancia EAGER os
/// providers descobertos (desvio de preguiça do JDK: iterador deveria
/// instanciar sob demanda; documentado — volume de providers real = 1-3) e
/// devolve o iterador host do snapshot. Provider ausente dos dex →
/// ServiceConfigurationError (JLS: configuração inválida), não skip.
/// Exceções dos ctores propagam-se (JDK as embrulha em
/// ServiceConfigurationError — desvio documentado).
fn service_loader_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
) -> Result<Option<Value>, VmExit> {
    let descs = match vm.fw.objects.get(&recv) {
        Some(crate::framework::HostObj::ServiceLoader { providers, .. }) => providers.clone(),
        // loader antigo sem estado (garantia para objetos criados antes do
        // 45º gap ter estado — defesa em profundidade): vazio e explícito.
        _ => Vec::new(),
    };
    let mut elems = Vec::with_capacity(descs.len());
    for d in descs {
        if vm.cp.find_class(&d).is_none() {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/util/ServiceConfigurationError;",
                format!("ServiceLoader: provider {d} ausente dos dex do app"),
            )));
        }
        let obj = vm.new_dex_instance(&d)?;
        elems.push(Value::Obj(obj));
    }
    let it = vm.heap.alloc_instance(ITERATOR.to_string(), vec![])?;
    vm.fw
        .objects
        .insert(it, crate::framework::HostObj::Iter { elems, pos: 0 });
    Ok(Some(Value::Obj(it)))
}

/// (name, sig) de Enumeration host suportados (M8).
fn enumeration_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("hasMoreElements", "()Z") | ("nextElement", "()Ljava/lang/Object;")
    )
}

/// Enumeration host (M8): cursor legado idêntico ao Iterator — só mudam os
/// nomes (`hasMoreElements`/`nextElement`), então delega ao cursor de Iterator
/// (`nextElement` vazio materializa `NoSuchElementException`, semântica Java).
fn enumeration_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
) -> Result<Option<Value>, VmExit> {
    let cursor_name = match name {
        "hasMoreElements" => "hasNext",
        _ => "next",
    };
    iterator_intrinsic(vm, recv, cursor_name)
}

/// (name, sig) de Iterator host suportados (M8).
fn iterator_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("hasNext", "()Z") | ("next", "()Ljava/lang/Object;") | ("remove", "()V")
    )
}

/// Iterator host (M8): cursor sobre snapshot. `next` sem elemento →
/// NoSuchElementException materializado (semântica Java).
fn iterator_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
) -> Result<Option<Value>, VmExit> {
    crate::jiterator::navigate(vm, recv, name)
}

fn entry_ref(value: &Value) -> Value {
    match value {
        Value::Int(0) => Value::Null,
        other => other.clone(),
    }
}

/// Entries from entrySet are independent snapshots, just like SimpleEntry copies.
fn entry_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::arrays::{obj_equals, obj_hash};
    use crate::err::put_field_result;
    const GET: &str = "()Ljava/lang/Object;";
    if name == "<init>" && vm.heap.class_of(recv)? != MAP_ENTRY {
        let (key, value) = match (sig, args) {
            ("(Ljava/lang/Object;Ljava/lang/Object;)V", [k, v]) => (entry_ref(k), entry_ref(v)),
            ("(Ljava/util/Map$Entry;)V", [entry]) => {
                let Some(src) = entry.as_ref()? else {
                    let npe = "Ljava/lang/NullPointerException;";
                    return Err(vm.vm_exception(npe, "entry")?.into());
                };
                let k = vm.invoke_instance(src, "getKey", GET, &[])?;
                let v = vm.invoke_instance(src, "getValue", GET, &[])?;
                (entry_ref(&k), entry_ref(&v))
            }
            _ => return Ok(None),
        };
        put_field_result(vm.heap.put_field(recv, "entry_key", key))?;
        put_field_result(vm.heap.put_field(recv, "entry_value", value))?;
        return Ok(Some(Value::Null));
    }
    let key = vm.heap.get_field(recv, "entry_key")?;
    let value = vm.heap.get_field(recv, "entry_value")?;
    let result = match (name, sig, args) {
        ("getKey", GET, []) => key,
        ("getValue", GET, []) => value,
        ("setValue", "(Ljava/lang/Object;)Ljava/lang/Object;", [v]) => {
            if vm.cp.is_subtype(vm.heap.class_of(recv)?, IMMUTABLE_ENTRY) {
                let class = "Ljava/lang/UnsupportedOperationException;";
                return Err(vm.vm_exception(class, "setValue")?.into());
            }
            put_field_result(vm.heap.put_field(recv, "entry_value", entry_ref(v)))?;
            value
        }
        ("equals", "(Ljava/lang/Object;)Z", [other]) => {
            let Some(obj) = other.as_ref()? else {
                return Ok(Some(Value::Int(0)));
            };
            if !vm.cp.is_subtype(vm.heap.class_of(obj)?, MAP_ENTRY) {
                return Ok(Some(Value::Int(0)));
            }
            let k = vm.invoke_instance(obj, "getKey", GET, &[])?;
            if !obj_equals(vm, &key, &entry_ref(&k))? {
                return Ok(Some(Value::Int(0)));
            }
            let v = vm.invoke_instance(obj, "getValue", GET, &[])?;
            Value::Int(i32::from(obj_equals(vm, &value, &entry_ref(&v))?))
        }
        ("hashCode", "()I", []) => Value::Int(obj_hash(vm, &key)? ^ obj_hash(vm, &value)?),
        ("toString", "()Ljava/lang/String;", []) => {
            let render = |vm: &mut Engine, v: Value| match v {
                Value::Obj(r) => object_to_string(vm, r),
                Value::Null => Ok("null".to_string()),
                other => Ok(format!("{other:?}")),
            };
            let k = render(vm, key)?;
            let v = render(vm, value)?;
            Value::Obj(alloc_string(vm, format!("{k}={v}"))?)
        }
        _ => return Ok(None),
    };
    Ok(Some(result))
}

/// (name, sig) de Thread host suportados (M8).
fn thread_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("getName", "()Ljava/lang/String;")
            | ("setName", "(Ljava/lang/String;)V")
            | ("getId", "()J")
            | ("threadId", "()I")
            | ("isDaemon", "()Z")
            | ("isAlive", "()Z")
            | ("toString", "()Ljava/lang/String;")
            | ("getStackTrace", "()[Ljava/lang/StackTraceElement;")
    )
}

/// Thread host (M8): a VM é single-threaded — uma única thread "main".
fn thread_intrinsic(vm: &mut Engine, name: &str, _sig: &str) -> Result<Option<Value>, VmExit> {
    match name {
        "getName" => Ok(Some(Value::Obj(alloc_string(vm, "main".to_string())?))),
        "setName" => Ok(Some(Value::Null)), // ignorado — thread única
        "getId" => Ok(Some(Value::Long(1))),
        "threadId" => Ok(Some(Value::Int(1))),
        "isDaemon" => Ok(Some(Value::Int(0))),
        "isAlive" => Ok(Some(Value::Int(1))),
        "toString" => Ok(Some(Value::Obj(alloc_string(
            vm,
            "Thread[main,1,main]".to_string(),
        )?))),
        // Stack trace mínimo (1 elemento): a VM não modela frames Java como
        // StackTraceElement, mas apps acessam [0] para logging — um elemento
        // sintético honesto (classe/método do thread main).
        "getStackTrace" => {
            // Pilha real do VM (frame_labels: (dex_idx, method_idx) innermost-first).
            // Apps de logging (ex.: k4.p) procuram a própria classe no trace
            // para achar o chamador — um trace sintético sem a classe do
            // chamador faz o loop sair do array (AIOOBE). Usar os frames reais.
            let labels: Vec<(usize, u32)> = vm.frame_labels.clone();
            let arr = vm
                .heap
                .alloc_array(
                    crate::heap::ElemKind::Obj,
                    labels.len().max(1),
                    "Ljava/lang/StackTraceElement;",
                )
                .map_err(crate::err::oom_throwable)?;
            // Thread.getStackTrace é o frame 0 na JVM
            let thread_elem = vm
                .heap
                .alloc_instance("Ljava/lang/StackTraceElement;".to_string(), Vec::new())
                .map_err(crate::err::oom_throwable)?;
            let dc = alloc_string(vm, "java.lang.Thread".to_string())?;
            let mn = alloc_string(vm, "getStackTrace".to_string())?;
            let _ = vm
                .heap
                .put_field(thread_elem, "declaringClass", Value::Obj(dc));
            let _ = vm.heap.put_field(thread_elem, "methodName", Value::Obj(mn));
            let _ = vm.heap.put_field(thread_elem, "fileName", Value::Null);
            let _ = vm.heap.put_field(thread_elem, "lineNumber", Value::Int(-2));
            if let Ok(elems) = vm.heap.array_elems_mut(arr) {
                elems.push(Value::Obj(thread_elem));
            }
            // Frames DEX reais (innermost primeiro = ordem de frame_labels)
            for (dex_idx, method_idx) in labels.iter().rev() {
                let label = vm.label_of(*dex_idx, *method_idx);
                // label é "Lclass;->method(proto)" — extrai classe e método
                let (cls, rest) = label.split_once("->").unwrap_or((&label, ""));
                let method = rest.split('(').next().unwrap_or(rest);
                let elem = vm
                    .heap
                    .alloc_instance("Ljava/lang/StackTraceElement;".to_string(), Vec::new())
                    .map_err(crate::err::oom_throwable)?;
                let dc = alloc_string(
                    vm,
                    cls.trim_start_matches('L')
                        .trim_end_matches(';')
                        .replace('/', ".")
                        .to_string(),
                )?;
                let mn = alloc_string(vm, method.to_string())?;
                let _ = vm.heap.put_field(elem, "declaringClass", Value::Obj(dc));
                let _ = vm.heap.put_field(elem, "methodName", Value::Obj(mn));
                let _ = vm.heap.put_field(elem, "fileName", Value::Null);
                let _ = vm.heap.put_field(elem, "lineNumber", Value::Int(-2));
                if let Ok(elems) = vm.heap.array_elems_mut(arr) {
                    elems.push(Value::Obj(elem));
                }
            }
            Ok(Some(Value::Obj(arr)))
        }
        _ => Ok(None),
    }
}

fn atomic_ref_array_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if name == "<init>" && sig == "(I)V" {
        let len = usize::try_from(args[0].as_int()?).map_err(|_| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NegativeArraySizeException;",
                "negative AtomicReferenceArray length",
            ))
        })?;
        let array = vm
            .heap
            .alloc_array(crate::heap::ElemKind::Obj, len, "[Ljava/lang/Object;")
            .map_err(crate::err::oom_throwable)?;
        vm.heap
            .array_elems_mut(array)?
            .extend(std::iter::repeat_n(Value::Null, len));
        crate::err::put_field_result(vm.heap.put_field(recv, "elements", Value::Obj(array)))?;
        return Ok(Some(Value::Null));
    }
    let array = vm
        .heap
        .get_field(recv, "elements")
        .map_err(|_| crate::err::vm_error("VM_TYPE_ERROR", "AtomicReferenceArray not initialized"))?
        .as_ref()?
        .ok_or_else(|| {
            crate::err::vm_error("VM_TYPE_ERROR", "AtomicReferenceArray storage null")
        })?;
    if name == "length" && sig == "()I" {
        return Ok(Some(Value::Int(
            vm.heap.as_array_elems(array)?.0.len() as i32
        )));
    }
    let index = args
        .first()
        .ok_or_else(|| crate::err::vm_error("INVALID_ARG", "AtomicReferenceArray index missing"))?
        .as_int()?;
    let len = vm.heap.as_array_elems(array)?.0.len();
    let pos = usize::try_from(index)
        .ok()
        .filter(|i| *i < len)
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/IndexOutOfBoundsException;",
                format!("index {index}, length {len}"),
            ))
        })?;
    let current = vm.heap.as_array_elems(array)?.0[pos].clone();
    match (name, sig) {
        ("get", "(I)Ljava/lang/Object;") => Ok(Some(current)),
        ("set", "(ILjava/lang/Object;)V") | ("lazySet", "(ILjava/lang/Object;)V") => {
            vm.heap.array_elems_mut(array)?[pos] = args.get(1).cloned().unwrap_or(Value::Null);
            Ok(Some(Value::Null))
        }
        ("getAndSet", "(ILjava/lang/Object;)Ljava/lang/Object;") => {
            vm.heap.array_elems_mut(array)?[pos] = args.get(1).cloned().unwrap_or(Value::Null);
            Ok(Some(current))
        }
        ("compareAndSet", "(ILjava/lang/Object;Ljava/lang/Object;)Z")
        | ("weakCompareAndSet", "(ILjava/lang/Object;Ljava/lang/Object;)Z") => {
            if unsafe_ref_identity_eq(&current, args.get(1).unwrap_or(&Value::Null)) {
                vm.heap.array_elems_mut(array)?[pos] = args.get(2).cloned().unwrap_or(Value::Null);
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        _ => Ok(None),
    }
}

fn alfu_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let field_ref = vm
        .heap
        .get_field(recv, "arfu_name")
        .map_err(|_| crate::err::vm_error("VM_TYPE_ERROR", "AtomicLongFieldUpdater sem fieldName"))?
        .as_ref()?
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "updater fieldName null",
            ))
        })?;
    let field = vm.heap.as_str(field_ref)?.to_string();
    let target = args
        .first()
        .and_then(|v| v.as_ref().ok().flatten())
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "AtomicLongFieldUpdater target null",
            ))
        })?;
    let current = vm
        .heap
        .get_field(target, &field)
        .unwrap_or(Value::Long(0))
        .as_long()
        .unwrap_or(0);
    match name {
        "get" => Ok(Some(Value::Long(current))),
        "set" | "lazySet" => {
            crate::err::put_field_result(vm.heap.put_field(
                target,
                &field,
                Value::Long(args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0)),
            ))?;
            Ok(Some(Value::Null))
        }
        "compareAndSet" | "weakCompareAndSet" => {
            let expected = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            if current == expected {
                crate::err::put_field_result(vm.heap.put_field(
                    target,
                    &field,
                    Value::Long(args.get(2).and_then(|v| v.as_long().ok()).unwrap_or(0)),
                ))?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        "getAndSet" => {
            let new = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Long(new)))?;
            Ok(Some(Value::Long(current)))
        }
        "getAndAdd" => {
            let delta = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            crate::err::put_field_result(vm.heap.put_field(
                target,
                &field,
                Value::Long(current.wrapping_add(delta)),
            ))?;
            Ok(Some(Value::Long(current)))
        }
        "addAndGet" => {
            let delta = args.get(1).and_then(|v| v.as_long().ok()).unwrap_or(0);
            let next = current.wrapping_add(delta);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Long(next)))?;
            Ok(Some(Value::Long(next)))
        }
        "getAndIncrement" | "getAndDecrement" => {
            let next = if name == "getAndIncrement" {
                current.wrapping_add(1)
            } else {
                current.wrapping_sub(1)
            };
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Long(next)))?;
            Ok(Some(Value::Long(current)))
        }
        "incrementAndGet" => {
            let next = current.wrapping_add(1);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Long(next)))?;
            Ok(Some(Value::Long(next)))
        }
        "decrementAndGet" => {
            let next = current.wrapping_sub(1);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Long(next)))?;
            Ok(Some(Value::Long(next)))
        }
        _ => Ok(None),
    }
}

fn aifu_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let field_ref = vm
        .heap
        .get_field(recv, "arfu_name")
        .map_err(|_| {
            crate::err::vm_error("VM_TYPE_ERROR", "AtomicIntegerFieldUpdater sem fieldName")
        })?
        .as_ref()?
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "updater fieldName null",
            ))
        })?;
    let field = vm.heap.as_str(field_ref)?.to_string();
    let target = args
        .first()
        .and_then(|v| v.as_ref().ok().flatten())
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "AtomicIntegerFieldUpdater target null",
            ))
        })?;
    let current = vm
        .heap
        .get_field(target, &field)
        .unwrap_or(Value::Int(0))
        .as_int()
        .unwrap_or(0);
    match name {
        "get" => Ok(Some(Value::Int(current))),
        "set" | "lazySet" => {
            crate::err::put_field_result(vm.heap.put_field(
                target,
                &field,
                Value::Int(args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0)),
            ))?;
            Ok(Some(Value::Null))
        }
        "compareAndSet" | "weakCompareAndSet" => {
            let expected = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0);
            if current == expected {
                crate::err::put_field_result(vm.heap.put_field(
                    target,
                    &field,
                    Value::Int(args.get(2).and_then(|v| v.as_int().ok()).unwrap_or(0)),
                ))?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        "getAndSet" => {
            let new = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Int(new)))?;
            Ok(Some(Value::Int(current)))
        }
        "getAndAdd" => {
            let delta = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0);
            crate::err::put_field_result(vm.heap.put_field(
                target,
                &field,
                Value::Int(current.wrapping_add(delta)),
            ))?;
            Ok(Some(Value::Int(current)))
        }
        "addAndGet" => {
            let delta = args.get(1).and_then(|v| v.as_int().ok()).unwrap_or(0);
            let next = current.wrapping_add(delta);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Int(next)))?;
            Ok(Some(Value::Int(next)))
        }
        "getAndIncrement" | "getAndDecrement" => {
            let next = if name == "getAndIncrement" {
                current.wrapping_add(1)
            } else {
                current.wrapping_sub(1)
            };
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Int(next)))?;
            Ok(Some(Value::Int(current)))
        }
        "incrementAndGet" => {
            let next = current.wrapping_add(1);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Int(next)))?;
            Ok(Some(Value::Int(next)))
        }
        "decrementAndGet" => {
            let next = current.wrapping_sub(1);
            crate::err::put_field_result(vm.heap.put_field(target, &field, Value::Int(next)))?;
            Ok(Some(Value::Int(next)))
        }
        _ => Ok(None),
    }
}

/// (name, sig) de AtomicReferenceFieldUpdater suportados como host (M8).
fn arfu_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("get", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("set", "(Ljava/lang/Object;Ljava/lang/Object;)V")
            | (
                "getAndSet",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | (
                "compareAndSet",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
            | (
                "weakCompareAndSet",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
    )
}

/// Métodos de instância do updater (M8): operam no campo capturado por
/// `newUpdater` (campo de heap `arfu_name`) sobre o objeto alvo. Alvo null →
/// NPE materializado (semântica Java). CAS por identidade de referência
/// (mesma política do AtomicReference; VM single-threaded ⇒ exato).
fn arfu_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let name_ref = vm
        .heap
        .get_field(recv, "arfu_name")
        .map_err(|_| {
            crate::err::vm_error(
                "VM_TYPE_ERROR",
                "AtomicReferenceFieldUpdater sem nome de campo (use newUpdater)",
            )
        })?
        .as_ref()?
        .ok_or_else(|| {
            VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "updater sem fieldName",
            ))
        })?;
    let field = vm.heap.as_str(name_ref)?.to_string();
    let Some(target) = args[0].as_ref()? else {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/NullPointerException;",
            format!("{name} em alvo null (campo {field})"),
        )));
    };
    match name {
        "get" => Ok(Some(
            vm.heap.get_field(target, &field).unwrap_or(Value::Null),
        )),
        "set" => {
            crate::err::put_field_result(vm.heap.put_field(target, &field, args[1].clone()))?;
            Ok(Some(Value::Null))
        }
        "getAndSet" => {
            let old = vm.heap.get_field(target, &field).unwrap_or(Value::Null);
            crate::err::put_field_result(vm.heap.put_field(target, &field, args[1].clone()))?;
            Ok(Some(old))
        }
        "compareAndSet" | "weakCompareAndSet" => {
            let cur = vm.heap.get_field(target, &field).unwrap_or(Value::Null);
            if ref_identity_eq(&cur, &args[1]) {
                crate::err::put_field_result(vm.heap.put_field(target, &field, args[2].clone()))?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        _ => Ok(None),
    }
}

/// `<init>` de WeakReference/SoftReference (M8): referent no campo de heap
/// "referent" (o GC não o traça através de WeakReference — ver `gc.rs`). A
/// variante com ReferenceQueue guarda a fila no campo `queue` (o GC enfileira).
fn ref_init(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let referent = if sig == "()V" {
        Value::Null
    } else {
        args[0].clone()
    };
    crate::err::put_field_result(vm.heap.put_field(recv, "referent", referent))?;
    if let Some(q @ Value::Obj(_)) = args.get(1) {
        crate::err::put_field_result(vm.heap.put_field(recv, "queue", q.clone()))?;
    }
    Ok(Some(Value::Null))
}

/// ReferenceQueue.poll/remove: pop the intrusive list the GC fills
/// (`gc.rs`). Non-blocking — `remove()` returning null when empty is the
/// honest single-threaded answer.
fn ref_queue_poll(vm: &mut Engine, q: crate::heap::ObjRef) -> Result<Option<Value>, VmExit> {
    let head = vm.heap.get_field(q, "rd$head").unwrap_or(Value::Null);
    if let Value::Obj(h) = head {
        let next = vm.heap.get_field(h, "rd$next").unwrap_or(Value::Null);
        crate::err::put_field_result(vm.heap.put_field(q, "rd$head", next))?;
        crate::err::put_field_result(vm.heap.put_field(h, "rd$next", Value::Null))?;
        crate::err::put_field_result(vm.heap.put_field(h, "rd$enq", Value::Int(0)))?;
        crate::err::put_field_result(vm.heap.put_field(h, "queue", Value::Null))?;
    }
    Ok(Some(head))
}

/// get/clear de WeakReference/SoftReference (M8).
fn ref_get_clear(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
) -> Result<Option<Value>, VmExit> {
    match name {
        "get" => Ok(Some(
            vm.heap.get_field(recv, "referent").unwrap_or(Value::Null),
        )),
        "clear" => {
            crate::err::put_field_result(vm.heap.put_field(recv, "referent", Value::Null))?;
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

/// Enum host (M8): estado nos campos de heap `name`/`ordinal` (padrão
/// StringBuilder/Throwable). `values()`/`valueOf()` são estáticos sintéticos
/// da classe do app (DEX) — executam normal no interpretador.
/// `Enum.valueOf(Class, String)`: the enum's constants are its static fields
/// of its own type; match on the `name` given to `Enum.<init>` (R8 may rename
/// the fields, never the names). Host enums resolve through host statics.
fn enum_value_of(vm: &mut Engine, args: &[Value]) -> Result<Value, VmExit> {
    let desc = match args.first() {
        Some(Value::Obj(c)) => match vm
            .heap
            .get_field(*c, "class_name")
            .or_else(|_| vm.heap.get_field(*c, "name"))
        {
            Ok(Value::Obj(r)) => vm.heap.as_str(r)?.to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    let wanted = match args.get(1) {
        Some(v @ Value::Obj(_)) => string_arg(vm, v)?,
        _ => {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/NullPointerException;",
                "Name is null",
            )))
        }
    };
    if vm.cp.find_class(&desc).is_some() {
        vm.ensure_initialized(&desc)?;
        for (decl, fname, ftype, _, is_static) in vm.cp.declared_fields_info(&desc) {
            if !is_static || ftype != desc {
                continue;
            }
            if let Some(Value::Obj(c)) = vm.statics.get(&(decl, fname)).cloned() {
                if let Ok(Value::Obj(n)) = vm.heap.get_field(c, "name") {
                    if vm.heap.as_str(n).ok() == Some(wanted.as_str()) {
                        return Ok(Value::Obj(c));
                    }
                }
            }
        }
    } else if let Some(v @ Value::Obj(_)) = platform_static(vm, &desc, &wanted)? {
        return Ok(v);
    }
    Err(VmExit::Exception(Throwable::new(
        "Ljava/lang/IllegalArgumentException;",
        format!(
            "No enum constant {}.{wanted}",
            descriptor_to_class_name(&desc)
        ),
    )))
}

fn enum_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match name {
        "<init>" => {
            // args: (String name, int ordinal) — name chega como Obj do DEX
            crate::err::put_field_result(vm.heap.put_field(recv, "name", args[0].clone()))?;
            crate::err::put_field_result(vm.heap.put_field(recv, "ordinal", args[1].clone()))?;
            Ok(Some(Value::Null))
        }
        "name" | "toString" => Ok(Some(vm.heap.get_field(recv, "name").unwrap_or(Value::Null))),
        "ordinal" => {
            let v = vm.heap.get_field(recv, "ordinal").unwrap_or(Value::Int(0));
            Ok(Some(Value::Int(v.as_int().unwrap_or(0))))
        }
        "compareTo" => {
            // Java (Enum.compareTo): this.ordinal - other.ordinal — subtração
            // simples, overflow inclusive (comportamento documentado na JDK).
            let a = vm
                .heap
                .get_field(recv, "ordinal")
                .unwrap_or(Value::Int(0))
                .as_int()
                .unwrap_or(0);
            let Some(other) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Enum.compareTo(null)",
                )));
            };
            let b = vm
                .heap
                .get_field(other, "ordinal")
                .unwrap_or(Value::Int(0))
                .as_int()
                .unwrap_or(0);
            Ok(Some(Value::Int(a.wrapping_sub(b))))
        }
        // M8 (34º gap real): Enum.clone() é FINAL na JDK/libcore e SEMPRE
        // lança CloneNotSupportedException — nunca copia. Materializamos a
        // exceção capturável (o app pode tratá-la e seguir, como em helpers
        // reflectivos); silenciar ou copiar seria semântica inventada.
        "clone" => Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/CloneNotSupportedException;",
            "Cannot clone an enum (java.lang.Enum.clone é final e sempre lança)",
        ))),
        _ => Ok(None),
    }
}

/// (name, sig) de Map suportados como host (M8).
fn map_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("<init>", "(IF)V")
            | ("<init>", "(IFZ)V")
            | ("<init>", "(IFI)V")
            | ("<init>", "(Ljava/util/Map;)V")
            | ("<init>", "(Ljava/lang/Class;)V")
            | ("<init>", "(Ljava/util/EnumMap;)V")
            | (
                "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | ("get", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("putAll", "(Ljava/util/Map;)V")
            | (
                "putIfAbsent",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | (
                "getOrDefault",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | ("remove", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("containsKey", "(Ljava/lang/Object;)Z")
            | ("containsValue", "(Ljava/lang/Object;)Z")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
            | ("entrySet", "()Ljava/util/Set;")
            | ("keySet", "()Ljava/util/Set;")
            | ("values", "()Ljava/util/Collection;")
    )
}

/// (name, sig) de List suportados como host (M8).
fn list_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("<init>", "(Ljava/util/Collection;)V")
            | ("add", "(Ljava/lang/Object;)Z")
            | ("add", "(ILjava/lang/Object;)V")
            | ("get", "(I)Ljava/lang/Object;")
            | ("set", "(ILjava/lang/Object;)Ljava/lang/Object;")
            | ("remove", "(I)Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("contains", "(Ljava/lang/Object;)Z")
            | ("indexOf", "(Ljava/lang/Object;)I")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
            | ("sort", "(Ljava/util/Comparator;)V")
    )
}

/// Operações herdadas/sincronizadas de Vector que não fazem parte de List.
fn vector_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("addElement", "(Ljava/lang/Object;)V")
            | ("elementAt", "(I)Ljava/lang/Object;")
            | ("firstElement", "()Ljava/lang/Object;")
            | ("lastElement", "()Ljava/lang/Object;")
            | ("removeElement", "(Ljava/lang/Object;)Z")
            | ("removeElementAt", "(I)V")
            | ("insertElementAt", "(Ljava/lang/Object;I)V")
            | ("elements", "()Ljava/util/Enumeration;")
            | ("capacity", "()I")
            | ("ensureCapacity", "(I)V")
            | ("trimToSize", "()V")
            | ("setSize", "(I)V")
            | ("copyInto", "([Ljava/lang/Object;)V")
            | ("toArray", "()[Ljava/lang/Object;")
            | ("toArray", "([Ljava/lang/Object;)[Ljava/lang/Object;")
    )
}

fn vector_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    match (name, sig) {
        ("addElement", _) => {
            list_elems(vm, recv)?.push(args[0].clone());
            Ok(Some(Value::Null))
        }
        ("elementAt", _) => list_intrinsic(vm, recv, "get", "(I)Ljava/lang/Object;", args),
        ("firstElement", _) | ("lastElement", _) => {
            let elems = list_elems(vm, recv)?;
            let value = if name == "firstElement" {
                elems.first()
            } else {
                elems.last()
            };
            value.cloned().map(Some).ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/util/NoSuchElementException;",
                    "Vector is empty",
                ))
            })
        }
        ("removeElement", _) => list_intrinsic(vm, recv, "remove", "(Ljava/lang/Object;)Z", args),
        ("removeElementAt", _) => {
            list_intrinsic(vm, recv, "remove", "(I)Ljava/lang/Object;", args)?;
            Ok(Some(Value::Null))
        }
        ("insertElementAt", _) => list_intrinsic(
            vm,
            recv,
            "add",
            "(ILjava/lang/Object;)V",
            &[args[1].clone(), args[0].clone()],
        ),
        ("elements", _) => {
            let elems = list_elems(vm, recv)?.clone();
            let enumeration = vm
                .heap
                .alloc_instance(ENUMERATION.to_string(), Vec::new())?;
            vm.fw
                .objects
                .insert(enumeration, HostObj::Iter { elems, pos: 0 });
            Ok(Some(Value::Obj(enumeration)))
        }
        ("capacity", _) => Ok(Some(Value::Int(list_elems(vm, recv)?.len() as i32))),
        ("ensureCapacity", _) | ("trimToSize", _) => Ok(Some(Value::Null)),
        ("setSize", _) => {
            let requested = args[0].as_int()?;
            if requested < 0 {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("negative Vector size {requested}"),
                )));
            }
            let req = requested as usize;
            let cur_len = list_elems(vm, recv)?.len();
            if req > cur_len {
                let extra_bytes = (req - cur_len).saturating_mul(std::mem::size_of::<Value>());
                let avail = vm.heap.budget().saturating_sub(vm.heap.used());
                if extra_bytes > avail {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/OutOfMemoryError;",
                        format!("Vector.setSize({requested}) exceeds heap budget"),
                    )));
                }
            }
            let elems = list_elems(vm, recv)?;
            elems.resize(req, Value::Null);
            Ok(Some(Value::Null))
        }
        // Vector.toArray(): same snapshot semantics as Collection.toArray.
        ("toArray", _) => {
            let items = list_elems(vm, recv)?.clone();
            let arr = crate::jcollections::to_array(vm, items, args.first())?;
            Ok(Some(arr))
        }
        ("copyInto", _) => {
            let Some(Value::Obj(array)) = args.first() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Vector.copyInto array == null",
                )));
            };
            let source = list_elems(vm, recv)?.clone();
            let target = vm
                .heap
                .array_elems_mut(*array)
                .map_err(|e| crate::err::vm_error("VM_TYPE_ERROR", e))?;
            if target.len() < source.len() {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    "destination array is shorter than Vector",
                )));
            }
            target[..source.len()].clone_from_slice(&source);
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

fn stack_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("push", "(Ljava/lang/Object;)Ljava/lang/Object;")
            | ("pop", "()Ljava/lang/Object;")
            | ("peek", "()Ljava/lang/Object;")
            | ("empty", "()Z")
            | ("search", "(Ljava/lang/Object;)I")
    )
}

fn stack_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match name {
        "push" => {
            let value = args.first().cloned().unwrap_or(Value::Null);
            list_elems(vm, recv)?.push(value.clone());
            Ok(Some(value))
        }
        "peek" | "pop" => {
            let elems = list_elems(vm, recv)?;
            let Some(value) = elems.last().cloned() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/util/EmptyStackException;",
                    "Stack is empty",
                )));
            };
            if name == "pop" {
                elems.pop();
            }
            Ok(Some(value))
        }
        "empty" => Ok(Some(Value::Int(list_elems(vm, recv)?.is_empty() as i32))),
        "search" => {
            let found = find_elem(vm, recv, args.first().unwrap_or(&Value::Null))?;
            let depth = found.map_or(-1, |index| {
                list_elems(vm, recv)
                    .map(|elems| (elems.len() - index) as i32)
                    .unwrap_or(-1)
            });
            Ok(Some(Value::Int(depth)))
        }
        _ => Ok(None),
    }
}

/// Igualdade JAVA para chaves/elementos de coleções (M8): Null==Null;
/// String por conteúdo; boxes (Integer/Long/Boolean/Double/Float) por valor;
/// senão identidade de referência (default de Object.equals). Classe de
/// usuário que sobrescreve equals NÃO é consultada — limitação documentada
/// em compat_gaps (`java-util-collections`).
pub fn values_equal(heap: &crate::heap::Heap, a: &Value, b: &Value) -> Result<bool, VmExit> {
    match (a, b) {
        (Value::Null, Value::Null) => Ok(true),
        (Value::Null, _) | (_, Value::Null) => Ok(false),
        (Value::Int(x), Value::Int(y)) => Ok(x == y),
        (Value::Long(x), Value::Long(y)) => Ok(x == y),
        (Value::Obj(x), Value::Obj(y)) => {
            if x == y {
                return Ok(true);
            }
            let cx = heap.class_of(*x).unwrap_or("");
            let cy = heap.class_of(*y).unwrap_or("");
            if cx != cy {
                return Ok(false);
            }
            match cx {
                STRING => Ok(heap.as_str(*x)? == heap.as_str(*y)?),
                // Long payloads are 64-bit (an Int payload widens)
                LONG => {
                    let wide = |v: Value| -> Result<i64, String> {
                        match v {
                            Value::Int(i) => Ok(i as i64),
                            other => other.as_long(),
                        }
                    };
                    Ok(wide(heap.get_field(*x, "value")?)? == wide(heap.get_field(*y, "value")?)?)
                }
                INTEGER
                | BOOLEAN
                | "Ljava/lang/Short;"
                | "Ljava/lang/Byte;"
                | "Ljava/lang/Character;" => Ok(heap.get_field(*x, "value")?.as_int()?
                    == heap.get_field(*y, "value")?.as_int()?),
                DOUBLE => Ok(heap.get_field(*x, "value")?.as_double()?
                    == heap.get_field(*y, "value")?.as_double()?),
                FLOAT => Ok(heap.get_field(*x, "value")?.as_float()?
                    == heap.get_field(*y, "value")?.as_float()?),
                _ => Ok(false), // identidade (já comparada acima)
            }
        }
        _ => Ok(false),
    }
}

fn map_entries(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
) -> Result<&mut Vec<(Value, Value)>, VmExit> {
    match vm.fw.objects.get_mut(&recv) {
        Some(crate::framework::HostObj::Map { entries }) => Ok(entries),
        _ => Err(
            crate::err::vm_error("VM_TYPE_ERROR", "coleção java.util sem estado host (Map)").into(),
        ),
    }
}

fn list_elems(vm: &mut Engine, recv: crate::heap::ObjRef) -> Result<&mut Vec<Value>, VmExit> {
    match vm.fw.objects.get_mut(&recv) {
        Some(crate::framework::HostObj::List { elems }) => Ok(elems),
        _ => Err(
            crate::err::vm_error("VM_TYPE_ERROR", "coleção java.util sem estado host (List)")
                .into(),
        ),
    }
}

fn map_touch_entry(vm: &mut Engine, recv: crate::heap::ObjRef, index: usize) -> Result<(), VmExit> {
    let access_order = matches!(
        vm.heap.get_field(recv, "rd$linked_map_access_order"),
        Ok(Value::Int(value)) if value != 0
    );
    if !access_order {
        return Ok(());
    }
    let entries = map_entries(vm, recv)?;
    if index < entries.len() && index + 1 < entries.len() {
        let entry = entries.remove(index);
        entries.push(entry);
    }
    Ok(())
}

fn is_fast_value_eq(heap: &crate::heap::Heap, v: &Value) -> bool {
    match v {
        Value::Obj(r) => {
            heap.as_str(*r).is_ok()
                || heap
                    .class_of(*r)
                    .map(|c| crate::boxes::kind(c).is_some())
                    .unwrap_or(false)
        }
        _ => true,
    }
}

fn find_key(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    key: &Value,
) -> Result<Option<usize>, VmExit> {
    if is_fast_value_eq(&vm.heap, key) {
        let Some(crate::framework::HostObj::Map { entries }) = vm.fw.objects.get(&recv) else {
            return Ok(None);
        };
        for (i, (k, _)) in entries.iter().enumerate() {
            if values_equal(&vm.heap, k, key)? {
                return Ok(Some(i));
            }
        }
        return Ok(None);
    }
    let snapshot = match vm.fw.objects.get(&recv) {
        Some(crate::framework::HostObj::Map { entries }) => entries.clone(),
        _ => return Ok(None),
    };
    for (i, (k, _)) in snapshot.iter().enumerate() {
        if crate::arrays::obj_equals(vm, key, k)? {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

fn find_elem(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    target: &Value,
) -> Result<Option<usize>, VmExit> {
    if is_fast_value_eq(&vm.heap, target) {
        let Some(crate::framework::HostObj::List { elems }) = vm.fw.objects.get(&recv) else {
            return Ok(None);
        };
        for (i, e) in elems.iter().enumerate() {
            if values_equal(&vm.heap, e, target)? {
                return Ok(Some(i));
            }
        }
        return Ok(None);
    }
    let snapshot = match vm.fw.objects.get(&recv) {
        Some(crate::framework::HostObj::List { elems }) => elems.clone(),
        _ => return Ok(None),
    };
    for (i, e) in snapshot.iter().enumerate() {
        if crate::arrays::obj_equals(vm, target, e)? {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// System.getProperty host (M8): propriedades da plataforma com valores
/// coerentes com a VM (Android/Linux, single-threaded, determinística).
/// Chave desconhecida → `Ok(None)` (null, como na JDK).
pub(crate) fn system_get_property(
    vm: &mut Engine,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let Some(key_ref) = args[0].as_ref()? else {
        return Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/NullPointerException;",
            "System.getProperty(null)",
        )));
    };
    let key = vm.heap.as_str(key_ref)?.to_string();
    let val: &str = match key.as_str() {
        "os.name" => "Linux",
        "os.arch" => "arm64-v8a",
        "os.version" => "4.14.0-rustydroid",
        "line.separator" => "\n",
        "file.separator" => "/",
        "path.separator" => ":",
        "java.io.tmpdir" => "/tmp",
        "user.dir" => "/",
        "user.language" => "en",
        "user.region" => "US",
        "user.timezone" => "UTC",
        "java.vendor" => "RustyDroid",
        "java.version" => "0",
        "java.specification.version" => "1.8",
        "java.vm.name" => "RustyDroid VM",
        "java.vm.vendor" => "RustyDroid",
        "java.vm.version" => "0.8",
        "java.class.path" => "",
        "java.boot.class.path" => "",
        "java.library.path" => "/system/lib64",
        "java.home" => "/system",
        "java.runtime.name" => "RustyDroid Runtime",
        "java.runtime.version" => "0.8",
        "java.specification.name" => "Java Platform API Specification",
        "java.specification.vendor" => "RustyDroid",
        "file.encoding" => "UTF-8",
        "http.agent" => "RustyDroid/0.8",
        _ => return Ok(None),
    };
    Ok(Some(Value::Obj(alloc_string(vm, val.to_string())?)))
}

/// (name, sig) de ThreadLocal host suportados (M8).
fn thread_local_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("get", "()Ljava/lang/Object;")
            | ("set", "(Ljava/lang/Object;)V")
            | ("remove", "()V")
    )
}

/// ThreadLocal host (M8): single-threaded ⇒ um valor por instância.
/// `get` sem set prévio chama `initialValue()` (resolução DEX; default de
/// Object/ThreadLocal → null), como na JDK.
/// Campos do ThreadLocal por green thread (JDK: um valor por thread). A
/// thread principal (`threads.current == None`) usa os nomes base; cada
/// green thread usa `tl_value@<tid>` / `tl_set@<tid>`, guardados no próprio
/// objeto (o GC continua enxergando as referências).
fn tl_field(vm: &Engine, base: &str) -> String {
    match vm.threads.current {
        Some(t) => format!("{base}@{t}"),
        None => base.to_string(),
    }
}

fn thread_local_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    recv_class: &str,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let f_val = tl_field(vm, "tl_value");
    let f_set = tl_field(vm, "tl_set");
    match name {
        "<init>" => {
            crate::err::put_field_result(vm.heap.put_field(recv, "tl_value", Value::Null))?;
            crate::err::put_field_result(vm.heap.put_field(recv, "tl_set", Value::Int(0)))?;
            Ok(Some(Value::Null))
        }
        "set" => {
            crate::err::put_field_result(vm.heap.put_field(recv, &f_val, args[0].clone()))?;
            crate::err::put_field_result(vm.heap.put_field(recv, &f_set, Value::Int(1)))?;
            Ok(Some(Value::Null))
        }
        "remove" => {
            crate::err::put_field_result(vm.heap.put_field(recv, &f_val, Value::Null))?;
            crate::err::put_field_result(vm.heap.put_field(recv, &f_set, Value::Int(0)))?;
            Ok(Some(Value::Null))
        }
        "get" => {
            let set = matches!(vm.heap.get_field(recv, &f_set), Ok(Value::Int(v)) if v != 0);
            if set {
                return Ok(Some(vm.heap.get_field(recv, &f_val).unwrap_or(Value::Null)));
            }
            // primeira leitura nesta thread: initialValue() via DEX (override de subclasse)
            let initial = if let Some((d, def, m)) =
                vm.cp
                    .resolve_method(recv_class, "initialValue", "()Ljava/lang/Object;")
            {
                vm.call(d, def, &m, vec![Value::Obj(recv)])?
            } else {
                Value::Null
            };
            crate::err::put_field_result(vm.heap.put_field(recv, &f_val, initial.clone()))?;
            crate::err::put_field_result(vm.heap.put_field(recv, &f_set, Value::Int(1)))?;
            Ok(Some(initial))
        }
        _ => Ok(None),
    }
}

/// (name, sig) de LinkedBlockingQueue host suportados (M8).
fn queue_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("<init>", "(Z)V")
            | ("<init>", "(Ljava/util/Collection;)V")
            | ("offer", "(Ljava/lang/Object;)Z")
            | (
                "offer",
                "(Ljava/lang/Object;JLjava/util/concurrent/TimeUnit;)Z"
            )
            | ("add", "(Ljava/lang/Object;)Z")
            | ("put", "(Ljava/lang/Object;)V")
            | ("poll", "()Ljava/lang/Object;")
            | (
                "poll",
                "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;"
            )
            | ("take", "()Ljava/lang/Object;")
            | ("peek", "()Ljava/lang/Object;")
            | ("element", "()Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("contains", "(Ljava/lang/Object;)Z")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
            | ("remainingCapacity", "()I")
            | ("drainTo", "(Ljava/util/Collection;)I")
            | ("drainTo", "(Ljava/util/Collection;I)I")
    )
}

fn queue_blocked() -> VmExit {
    VmExit::Exception(Throwable::new(
        "Ljava/lang/IllegalStateException;",
        "fila vazia: take/poll bloqueante é deadlock em VM single-threaded (substituto honesto: falha visível)",
    ))
}

/// `android.content.UriMatcher` host: padrões (authority, path, code).
/// `match(uri)`: authority deve casar exatamente; path é comparado por
/// segmentos (`*` = qualquer segmento, `#` = segmento numérico). Sem match
/// → `NO_MATCH` (-1). Sem Uri host modelado, o match usa a string do Uri
/// via `toString` (o Uri host guarda a string codificada).
fn uri_matcher_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    match (name, sig) {
        ("<init>", "(I)V") => {
            let code = args.first().and_then(|v| v.as_int().ok()).unwrap_or(0);
            vm.fw.objects.insert(
                recv,
                HostObj::UriMatcher {
                    default_code: code,
                    patterns: Vec::new(),
                },
            );
            Ok(Some(Value::Null))
        }
        ("addURI", "(Ljava/lang/String;Ljava/lang/String;I)V") => {
            let authority = match args.first() {
                Some(Value::Obj(s)) => vm.heap.as_str(*s).unwrap_or_default().to_string(),
                _ => String::new(),
            };
            let path = match args.get(1) {
                Some(Value::Obj(s)) => vm.heap.as_str(*s).unwrap_or_default().to_string(),
                _ => String::new(),
            };
            let code = args.get(2).and_then(|v| v.as_int().ok()).unwrap_or(0);
            // lazy-init se o <init> não rodou (defesa)
            if !matches!(vm.fw.objects.get(&recv), Some(HostObj::UriMatcher { .. })) {
                vm.fw.objects.insert(
                    recv,
                    HostObj::UriMatcher {
                        default_code: 0,
                        patterns: Vec::new(),
                    },
                );
            }
            if let Some(HostObj::UriMatcher { patterns, .. }) = vm.fw.objects.get_mut(&recv) {
                patterns.push((authority, path, code));
            }
            Ok(Some(Value::Null))
        }
        ("match", "(Landroid/net/Uri;)I") => {
            // Extrai authority + path do Uri (string codificada via toString)
            let (authority, path) = match args.first() {
                Some(Value::Obj(u)) => {
                    let s = vm.heap.as_str(*u).unwrap_or_default().to_string();
                    parse_uri_authority_path(&s)
                }
                _ => (String::new(), String::new()),
            };
            let patterns = match vm.fw.objects.get(&recv) {
                Some(HostObj::UriMatcher { patterns, .. }) => patterns.clone(),
                _ => Vec::new(),
            };
            for (p_auth, p_path, code) in &patterns {
                if *p_auth == authority && path_matches(p_path, &path) {
                    return Ok(Some(Value::Int(*code)));
                }
            }
            Ok(Some(Value::Int(-1))) // NO_MATCH
        }
        _ => Ok(None),
    }
}

/// `android.util.AttributeSet` vazio: count=0, valores null, defaults.
fn attribute_set_intrinsic(
    _vm: &mut Engine,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match (name, sig) {
        ("getAttributeCount", "()I") => Ok(Some(Value::Int(0))),
        ("getAttributeValue", "(ILjava/lang/String;)Ljava/lang/String;")
        | ("getAttributeValue", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;")
        | ("getClassAttribute", "()Ljava/lang/String;")
        | ("getIdAttribute", "()Ljava/lang/String;")
        | ("getStyleAttribute", "()Ljava/lang/String;") => Ok(Some(Value::Null)),
        ("getAttributeIntValue", "(ILjava/lang/String;I)I")
        | ("getAttributeIntValue", "(Ljava/lang/String;Ljava/lang/String;I)I")
        | ("getAttributeFloatValue", "(ILjava/lang/String;F)F")
        | ("getAttributeFloatValue", "(Ljava/lang/String;Ljava/lang/String;F)F")
        | ("getAttributeBooleanValue", "(ILjava/lang/String;Z)Z")
        | ("getAttributeBooleanValue", "(Ljava/lang/String;Ljava/lang/String;Z)Z") => {
            // Devolve o default (último argumento)
            Ok(Some(args.last().cloned().unwrap_or(Value::Null)))
        }
        ("getAttributeName", "(I)Ljava/lang/String;")
        | ("getAttributeNamespace", "(I)Ljava/lang/String;") => Ok(Some(Value::Null)),
        ("getIndexCount", "()I") => Ok(Some(Value::Int(0))),
        ("getIndex", "(Ljava/lang/String;Ljava/lang/String;)I") => Ok(Some(Value::Int(-1))),
        _ => Ok(None),
    }
}

/// `java.lang.StackTraceElement` getters (campos de heap do getStackTrace host).
fn stack_trace_element_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
) -> Result<Option<Value>, VmExit> {
    let field = match (name, sig) {
        ("getClassName", "()Ljava/lang/String;") => "declaringClass",
        ("getMethodName", "()Ljava/lang/String;") => "methodName",
        ("getFileName", "()Ljava/lang/String;") => "fileName",
        ("getLineNumber", "()I") => "lineNumber",
        _ => return Ok(None),
    };
    let v = vm.heap.get_field(recv, field).unwrap_or(Value::Null);
    // getFileName pode devolver null (JDK); getLineNumber default -2
    if field == "lineNumber" && matches!(v, Value::Null) {
        return Ok(Some(Value::Int(-2)));
    }
    Ok(Some(v))
}

/// Extrai (authority, path) de uma URI string. Suporta `scheme://auth/path`.
fn parse_uri_authority_path(s: &str) -> (String, String) {
    // Remove scheme
    let rest = if let Some(idx) = s.find("://") {
        &s[idx + 3..]
    } else if let Some(idx) = s.find(':') {
        &s[idx + 1..]
    } else {
        s
    };
    // Authority até o primeiro /
    let (auth, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    // Remove query/fragment do path
    let path = path.split(['?', '#']).next().unwrap_or(path);
    (auth.to_string(), path.to_string())
}

/// Casa um path de padrão contra um path real, por segmentos.
/// `*` casa qualquer segmento; `#` casa segmento numérico.
fn path_matches(pattern: &str, path: &str) -> bool {
    let p_segs: Vec<&str> = pattern.split('/').collect();
    let a_segs: Vec<&str> = path.split('/').collect();
    if p_segs.len() != a_segs.len() {
        return false;
    }
    for (p, a) in p_segs.iter().zip(a_segs.iter()) {
        match *p {
            "*" => {} // qualquer segmento
            "#" => {
                if a.is_empty() || !a.chars().all(|c| c.is_ascii_digit()) {
                    return false;
                }
            }
            other => {
                if other != *a {
                    return false;
                }
            }
        }
    }
    true
}

/// LinkedBlockingQueue host (M8): FIFO sobre `HostObj::List` (frente = 0).
/// Capacidade é ignorada (unbounded — como o default da JDK); null rejeitado.
fn queue_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::List { .. })) {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
    }
    match (name, sig) {
        ("offer", _) | ("add", _) | ("put", _) => {
            if matches!(args[0], Value::Null) {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "LinkedBlockingQueue não aceita null (como na JDK)",
                )));
            }
            // capacidade ignorada ⇒ offer/put nunca bloqueiam (unbounded)
            list_elems(vm, recv)?.push(args[0].clone());
            Ok(Some(if name == "put" {
                Value::Null
            } else {
                Value::Int(1)
            }))
        }
        ("poll", "()Ljava/lang/Object;") | ("peek", _) => {
            let v = {
                let elems = list_elems(vm, recv)?;
                elems.first().cloned()
            };
            if name == "poll" {
                if v.is_none() {
                    return Ok(Some(Value::Null));
                }
                list_elems(vm, recv)?.remove(0);
            }
            Ok(Some(v.unwrap_or(Value::Null)))
        }
        ("poll", _) | ("take", _) | ("element", _) => {
            // bloqueantes/element em fila vazia → falha visível (sem deadlock)
            let elems = list_elems(vm, recv)?;
            if elems.is_empty() {
                if name == "element" {
                    return Err(deque_empty_nse());
                }
                return Err(queue_blocked());
            }
            Ok(Some(elems.remove(0)))
        }
        ("remove", _) | ("contains", _) => {
            let idx = find_elem(vm, recv, &args[0])?;
            if name == "remove" {
                if let Some(i) = idx {
                    list_elems(vm, recv)?.remove(i);
                }
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        ("size", _) => {
            let n = list_elems(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        ("isEmpty", _) => {
            let empty = list_elems(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        ("drainTo", _) => {
            // M8 (28º gap real): drena até maxElements (sem a sobrecarga: tudo)
            // na ORDEM da fila para a Collection destino, respeitando o add do
            // destino (Set deduplica — igual à JDK, que chama c.add(e)). O
            // retorno conta os elementos RETIRADOS da fila (um duplicado
            // rejeitado por Set.add já saiu daqui — semântica JDK). Destino
            // null → NPE; drainTo(this) → IllegalArgumentException;
            // maxElements <= 0 → 0 (JDK); destino fora da superfície de
            // Collection host (coleção do app) → VM_TYPE_ERROR tipado, pois
            // não dá para honrar c.add sem chamar DEX.
            let Some(dst) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "drainTo com Collection destino null",
                )));
            };
            if dst == recv {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "drainTo para a própria fila",
                )));
            }
            let max = if sig == "(Ljava/util/Collection;I)I" {
                args[1].as_int()?.max(0) as usize
            } else {
                usize::MAX
            };
            let is_set = matches!(
                vm.heap.class_of(dst),
                Ok(dc) if vm.cp.is_subtype(dc, "Ljava/util/Set;")
            );
            let is_collection = matches!(
                vm.heap.class_of(dst),
                Ok(dc) if vm.cp.is_subtype(dc, "Ljava/util/Collection;")
            );
            if !is_collection {
                return Err(
                    "drainTo: destino fora da superfície de Collection host (coleção do app)"
                        .to_string()
                        .into(),
                );
            }
            // lazy-init do destino (mesmo estilo dos demais intrínsecos de coleção)
            if !matches!(vm.fw.objects.get(&dst), Some(HostObj::List { .. })) {
                vm.fw
                    .objects
                    .insert(dst, HostObj::List { elems: Vec::new() });
            }
            let k = list_elems(vm, recv)?.len().min(max);
            let drained: Vec<Value> = list_elems(vm, recv)?.drain(..k).collect();
            let mut taken = 0usize;
            for v in drained {
                if !(is_set && find_elem(vm, dst, &v)?.is_some()) {
                    list_elems(vm, dst)?.push(v);
                }
                taken += 1; // JDK: retirado da fila conta como transferido
            }
            Ok(Some(Value::Int(taken as i32)))
        }
        ("clear", _) => {
            list_elems(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        ("remainingCapacity", _) => Ok(Some(Value::Int(i32::MAX))), // unbounded
        _ => Ok(None),
    }
}

/// (name, sig) de PriorityBlockingQueue host suportados.
fn priority_queue_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("<init>", "(Ljava/util/Collection;)V")
            | ("<init>", "(ILjava/util/Comparator;)V")
            | ("offer", "(Ljava/lang/Object;)Z")
            | (
                "offer",
                "(Ljava/lang/Object;JLjava/util/concurrent/TimeUnit;)Z"
            )
            | ("add", "(Ljava/lang/Object;)Z")
            | ("put", "(Ljava/lang/Object;)V")
            | ("poll", "()Ljava/lang/Object;")
            | (
                "poll",
                "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;"
            )
            | ("take", "()Ljava/lang/Object;")
            | ("peek", "()Ljava/lang/Object;")
            | ("element", "()Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("contains", "(Ljava/lang/Object;)Z")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
            | ("remainingCapacity", "()I")
            | ("drainTo", "(Ljava/util/Collection;)I")
            | ("drainTo", "(Ljava/util/Collection;I)I")
            | ("comparator", "()Ljava/util/Comparator;")
    )
}

/// Compara dois elementos para a PriorityBlockingQueue: via Comparator
/// (campo `rd_comparator`) ou via `Comparable.compareTo` (DEX).
/// Retorna o resultado de `compare`/`compareTo` como i32.
fn priority_compare(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    a: &Value,
    b: &Value,
) -> Result<i32, VmExit> {
    // Comparator explícito?
    let comparator = vm.heap.get_field(recv, "rd_comparator").ok();
    if let Some(Value::Obj(cmp)) = comparator {
        let cmp_class = vm.heap.class_of(cmp).unwrap_or_default();
        if let Some((d, def, m)) = vm.cp.resolve_method(
            cmp_class,
            "compare",
            "(Ljava/lang/Object;Ljava/lang/Object;)I",
        ) {
            let r = vm.call(d, def, &m, vec![Value::Obj(cmp), a.clone(), b.clone()])?;
            return Ok(r.as_int()?);
        }
    }
    // Natural ordering: a.compareTo(b)
    let a_class = match a {
        Value::Obj(o) => vm.heap.class_of(*o).unwrap_or_default(),
        _ => return Ok(0),
    };
    if let Some((d, def, m)) = vm
        .cp
        .resolve_method(a_class, "compareTo", "(Ljava/lang/Object;)I")
    {
        let r = vm.call(d, def, &m, vec![a.clone(), b.clone()])?;
        return Ok(r.as_int()?);
    }
    // Sem Comparator e sem Comparable: JDK lança ClassCastException
    Err(VmExit::Exception(Throwable::new(
        "Ljava/lang/ClassCastException;",
        "elemento sem Comparator e sem Comparable (como na JDK)",
    )))
}

/// PriorityBlockingQueue host: min-heap sobre `HostObj::List` (ordenado,
/// menor no índice 0). Inserção encontra a posição por comparação (O(n),
/// correto para VM single-threaded). Null rejeitado (JDK). Bloqueantes
/// fail-fast como o LinkedBlockingQueue.
fn priority_queue_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
        // Comparator: só na sobrecarga (I, Comparator)V — args[1]
        let cmp = if sig == "(ILjava/util/Comparator;)V" {
            args.get(1).cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let _ = vm.heap.put_field(recv, "rd_comparator", cmp);
        // Collection: adiciona todos os elementos (ordenando)
        if sig == "(Ljava/util/Collection;)V" {
            if let Some(Value::Obj(src)) = args.first() {
                if let Some(HostObj::List { elems }) = vm.fw.objects.get(src).cloned() {
                    for e in elems {
                        priority_insert(vm, recv, e)?;
                    }
                }
            }
        }
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::List { .. })) {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
    }
    match (name, sig) {
        ("offer", _) | ("add", _) | ("put", _) => {
            if matches!(args[0], Value::Null) {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "PriorityBlockingQueue não aceita null (como na JDK)",
                )));
            }
            priority_insert(vm, recv, args[0].clone())?;
            Ok(Some(if name == "put" {
                Value::Null
            } else {
                Value::Int(1)
            }))
        }
        ("poll", "()Ljava/lang/Object;") | ("peek", _) => {
            let v = {
                let elems = list_elems(vm, recv)?;
                elems.first().cloned()
            };
            if name == "poll" {
                if v.is_none() {
                    return Ok(Some(Value::Null));
                }
                list_elems(vm, recv)?.remove(0);
            }
            Ok(Some(v.unwrap_or(Value::Null)))
        }
        ("poll", _) | ("take", _) | ("element", _) => {
            let elems = list_elems(vm, recv)?;
            if elems.is_empty() {
                if name == "element" {
                    return Err(deque_empty_nse());
                }
                return Err(queue_blocked());
            }
            Ok(Some(elems.remove(0)))
        }
        ("remove", _) | ("contains", _) => {
            let idx = find_elem(vm, recv, &args[0])?;
            if name == "remove" {
                if let Some(i) = idx {
                    list_elems(vm, recv)?.remove(i);
                }
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        ("size", _) => {
            let n = list_elems(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        ("isEmpty", _) => {
            let empty = list_elems(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        ("clear", _) => {
            list_elems(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        ("remainingCapacity", _) => Ok(Some(Value::Int(i32::MAX))),
        ("comparator", _) => {
            let cmp = vm
                .heap
                .get_field(recv, "rd_comparator")
                .unwrap_or(Value::Null);
            Ok(Some(cmp))
        }
        ("drainTo", _) => {
            // Reusa a semântica do LinkedBlockingQueue: drena na ordem da fila
            let Some(dst) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "drainTo com Collection destino null",
                )));
            };
            if dst == recv {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "drainTo para a própria fila",
                )));
            }
            let max = if sig == "(Ljava/util/Collection;I)I" {
                args[1].as_int()?.max(0) as usize
            } else {
                usize::MAX
            };
            let is_set = matches!(
                vm.heap.class_of(dst),
                Ok(dc) if vm.cp.is_subtype(dc, "Ljava/util/Set;")
            );
            let is_collection = matches!(
                vm.heap.class_of(dst),
                Ok(dc) if vm.cp.is_subtype(dc, "Ljava/util/Collection;")
            );
            if !is_collection {
                return Err(
                    "drainTo: destino fora da superfície de Collection host (coleção do app)"
                        .to_string()
                        .into(),
                );
            }
            if !matches!(vm.fw.objects.get(&dst), Some(HostObj::List { .. })) {
                vm.fw
                    .objects
                    .insert(dst, HostObj::List { elems: Vec::new() });
            }
            let k = list_elems(vm, recv)?.len().min(max);
            let drained: Vec<Value> = list_elems(vm, recv)?.drain(..k).collect();
            let mut taken = 0usize;
            for v in drained {
                if !(is_set && find_elem(vm, dst, &v)?.is_some()) {
                    list_elems(vm, dst)?.push(v);
                }
                taken += 1;
            }
            Ok(Some(Value::Int(taken as i32)))
        }
        _ => Ok(None),
    }
}

/// Insere um elemento mantendo a ordem (menor no índice 0).
fn priority_insert(vm: &mut Engine, recv: crate::heap::ObjRef, elem: Value) -> Result<(), VmExit> {
    // Copia os elementos atuais para comparar sem segurar o borrow do Vec
    // (priority_compare precisa de &mut Engine para chamar DEX).
    let snapshot: Vec<Value> = list_elems(vm, recv)?.clone();
    let mut pos = snapshot.len();
    for (i, existing) in snapshot.iter().enumerate() {
        let cmp = priority_compare(vm, recv, &elem, existing)?;
        if cmp < 0 {
            pos = i;
            break;
        }
    }
    list_elems(vm, recv)?.insert(pos, elem);
    Ok(())
}

/// (name, sig) de ArrayDeque host suportados (M8).
fn deque_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("addFirst", "(Ljava/lang/Object;)V")
            | ("addLast", "(Ljava/lang/Object;)V")
            | ("offerFirst", "(Ljava/lang/Object;)Z")
            | ("offerLast", "(Ljava/lang/Object;)Z")
            | ("removeFirst", "()Ljava/lang/Object;")
            | ("removeLast", "()Ljava/lang/Object;")
            | ("pollFirst", "()Ljava/lang/Object;")
            | ("poll", "()Ljava/lang/Object;")
            | ("peek", "()Ljava/lang/Object;")
            | ("element", "()Ljava/lang/Object;")
            | ("pollLast", "()Ljava/lang/Object;")
            | ("getFirst", "()Ljava/lang/Object;")
            | ("getLast", "()Ljava/lang/Object;")
            | ("peekFirst", "()Ljava/lang/Object;")
            | ("peekLast", "()Ljava/lang/Object;")
            | ("push", "(Ljava/lang/Object;)V")
            | ("pop", "()Ljava/lang/Object;")
            | ("add", "(Ljava/lang/Object;)Z")
            | ("offer", "(Ljava/lang/Object;)Z")
            | ("remove", "()Ljava/lang/Object;")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("removeFirstOccurrence", "(Ljava/lang/Object;)Z")
            | ("removeLastOccurrence", "(Ljava/lang/Object;)Z")
            | ("contains", "(Ljava/lang/Object;)Z")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
            | ("descendingIterator", "()Ljava/util/Iterator;")
    )
}

/// Última ocorrência de `target` (varredura reversa; igualdade Java).
fn find_elem_last(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    target: &Value,
) -> Result<Option<usize>, VmExit> {
    if is_fast_value_eq(&vm.heap, target) {
        let Some(crate::framework::HostObj::List { elems }) = vm.fw.objects.get(&recv) else {
            return Ok(None);
        };
        for i in (0..elems.len()).rev() {
            if values_equal(&vm.heap, &elems[i], target)? {
                return Ok(Some(i));
            }
        }
        return Ok(None);
    }
    let snapshot = match vm.fw.objects.get(&recv) {
        Some(crate::framework::HostObj::List { elems }) => elems.clone(),
        _ => return Ok(None),
    };
    for i in (0..snapshot.len()).rev() {
        if crate::arrays::obj_equals(vm, target, &snapshot[i])? {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

fn deque_null_rejected() -> VmExit {
    VmExit::Exception(Throwable::new(
        "Ljava/lang/NullPointerException;",
        "ArrayDeque não aceita elemento null (como na JDK)",
    ))
}

fn deque_empty_nse() -> VmExit {
    VmExit::Exception(Throwable::new(
        "Ljava/util/NoSuchElementException;",
        "ArrayDeque vazio (removeFirst/pop/getFirst/getLast)",
    ))
}

/// ArrayDeque host (M8): Deque sobre `HostObj::List` — frente = índice 0.
fn deque_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
    permits_null: bool,
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::List { .. })) {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
    }
    match (name, sig) {
        // descendingIterator(): snapshot invertido (frente = índice 0 ⇒ do fim ao
        // início). Sem `jiterator::bind`: o remove() por índice não corresponde ao
        // snapshot invertido, então o iterador é somente leitura.
        ("descendingIterator", "()Ljava/util/Iterator;") => {
            let mut elems = list_elems(vm, recv)?.clone();
            elems.reverse();
            let it = vm.heap.alloc_instance(ITERATOR.to_string(), vec![])?;
            vm.fw.objects.insert(it, HostObj::Iter { elems, pos: 0 });
            Ok(Some(Value::Obj(it)))
        }
        ("addFirst", _) | ("push", _) | ("offerFirst", _) => {
            if !permits_null && matches!(args[0], Value::Null) {
                return Err(deque_null_rejected());
            }
            list_elems(vm, recv)?.insert(0, args[0].clone());
            Ok(Some(if name == "offerFirst" {
                Value::Int(1)
            } else {
                Value::Null
            }))
        }
        ("addLast", _) | ("add", _) | ("offerLast", _) | ("offer", _) => {
            if !permits_null && matches!(args[0], Value::Null) {
                return Err(deque_null_rejected());
            }
            list_elems(vm, recv)?.push(args[0].clone());
            Ok(Some(if name == "addLast" {
                Value::Null
            } else {
                Value::Int(1)
            }))
        }
        ("removeFirst", _) | ("pop", _) | ("remove", "()Ljava/lang/Object;") => {
            let elems = list_elems(vm, recv)?;
            if elems.is_empty() {
                return Err(deque_empty_nse());
            }
            Ok(Some(elems.remove(0)))
        }
        ("removeLast", _) => {
            let elems = list_elems(vm, recv)?;
            if elems.is_empty() {
                return Err(deque_empty_nse());
            }
            Ok(Some(elems.pop().expect("não-vazio verificado")))
        }
        ("pollFirst", _) | ("poll", _) => {
            let elems = list_elems(vm, recv)?;
            Ok(if elems.is_empty() {
                Some(Value::Null)
            } else {
                Some(elems.remove(0))
            })
        }
        ("pollLast", _) => {
            let elems = list_elems(vm, recv)?;
            Ok(Some(elems.pop().unwrap_or(Value::Null)))
        }
        ("getFirst", _) | ("element", _) => {
            let elems = list_elems(vm, recv)?;
            match elems.first() {
                Some(v) => Ok(Some(v.clone())),
                None => Err(deque_empty_nse()),
            }
        }
        ("getLast", _) => {
            let elems = list_elems(vm, recv)?;
            match elems.last() {
                Some(v) => Ok(Some(v.clone())),
                None => Err(deque_empty_nse()),
            }
        }
        ("peekFirst", _) | ("peek", _) => {
            let v = list_elems(vm, recv)?.first().cloned();
            Ok(Some(v.unwrap_or(Value::Null)))
        }
        ("peekLast", _) => {
            let v = list_elems(vm, recv)?.last().cloned();
            Ok(Some(v.unwrap_or(Value::Null)))
        }
        ("remove", _) | ("removeFirstOccurrence", _) => {
            let idx = find_elem(vm, recv, &args[0])?;
            if let Some(i) = idx {
                list_elems(vm, recv)?.remove(i);
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        ("removeLastOccurrence", _) => {
            let idx = find_elem_last(vm, recv, &args[0])?;
            if let Some(i) = idx {
                list_elems(vm, recv)?.remove(i);
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        ("contains", _) => {
            let found = find_elem(vm, recv, &args[0])?.is_some();
            Ok(Some(Value::Int(found as i32)))
        }
        ("size", _) => {
            let n = list_elems(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        ("isEmpty", _) => {
            let empty = list_elems(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        ("clear", _) => {
            list_elems(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

/// (name, sig) de Set host suportados (M8, CopyOnWriteArraySet/LinkedHashSet).
fn set_supported(name: &str, sig: &str) -> bool {
    matches!(
        (name, sig),
        ("<init>", "()V")
            | ("<init>", "(I)V")
            | ("<init>", "(Ljava/util/Collection;)V")
            | ("add", "(Ljava/lang/Object;)Z")
            | ("remove", "(Ljava/lang/Object;)Z")
            | ("contains", "(Ljava/lang/Object;)Z")
            | ("size", "()I")
            | ("isEmpty", "()Z")
            | ("clear", "()V")
    )
}

/// Set host (M8): reusa `HostObj::List` com add deduplicado. Para
/// LinkedHashSet o Vec também preserva a ordem de inserção; para
/// CopyOnWriteArraySet a VM single-threaded torna a cópia-em-escrita irrelevante.
fn set_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        // M8 (42º gap real): `<init>(Collection)` — snapshot do iterador da
        // fonte host COM dedup de Set (values_equal; ordem preservada —
        // LinkedHashSet idem). Fonte null → NPE (c.toArray() na JDK); fonte
        // sem estado host → VM_TYPE_ERROR tipado (não itera coleção do app).
        let elems = if sig == "(Ljava/util/Collection;)V" {
            let Some(src) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Set.<init> com Collection null",
                )));
            };
            let Some(HostObj::List { elems: src_elems }) = vm.fw.objects.get(&src) else {
                return Err(crate::err::vm_error(
                    "VM_TYPE_ERROR",
                    "Set.<init>(Collection): fonte sem estado host (coleção do app)",
                )
                .into());
            };
            let src_snapshot = src_elems.clone();
            let mut out: Vec<Value> = Vec::new();
            'outer: for el in src_snapshot {
                for x in &out {
                    if crate::arrays::obj_equals(vm, &el, x)? {
                        continue 'outer;
                    }
                }
                out.push(el);
            }
            out
        } else {
            Vec::new()
        };
        vm.fw.objects.insert(recv, HostObj::List { elems });
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::List { .. })) {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
    }
    match name {
        "add" => {
            // Set: já presente → false (não duplica)
            if find_elem(vm, recv, &args[0])?.is_some() {
                return Ok(Some(Value::Int(0)));
            }
            list_elems(vm, recv)?.push(args[0].clone());
            Ok(Some(Value::Int(1)))
        }
        "remove" => {
            let idx = find_elem(vm, recv, &args[0])?;
            if let Some(i) = idx {
                list_elems(vm, recv)?.remove(i);
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        "contains" => {
            let found = find_elem(vm, recv, &args[0])?.is_some();
            Ok(Some(Value::Int(found as i32)))
        }
        "size" => {
            let n = list_elems(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        "isEmpty" => {
            let empty = list_elems(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        "clear" => {
            list_elems(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

fn iobe(msg: String) -> VmExit {
    VmExit::Exception(Throwable::new("Ljava/lang/IndexOutOfBoundsException;", msg))
}

/// Host maps. GC traces WeakHashMap keys weakly and values strongly.
/// Lê o InputStream até o fim (limite de 16 MiB: `Properties` de app é pequeno).
fn read_stream_bytes(vm: &mut Engine, stream: crate::heap::ObjRef) -> Result<Vec<u8>, VmExit> {
    const LIMIT: usize = 16 << 20;
    let mut out = Vec::new();
    while let Value::Int(b) = vm.invoke_instance(stream, "read", "()I", &[])? {
        if b < 0 {
            break;
        }
        if out.len() >= LIMIT {
            return Err(VmExit::Exception(Throwable::new(
                "Ljava/io/IOException;",
                "Properties.load: entrada maior que 16 MiB",
            )));
        }
        out.push(b as u8);
    }
    Ok(out)
}

fn property_chain(vm: &Engine, first: crate::heap::ObjRef) -> Vec<crate::heap::ObjRef> {
    let mut visited = std::collections::HashSet::new();
    let mut chain = Vec::new();
    let mut current = first;
    while visited.insert(current) {
        chain.push(current);
        let Ok(Value::Obj(next)) = vm.heap.get_field(current, "defaults") else {
            break;
        };
        current = next;
    }
    chain
}

fn string_property_names(vm: &mut Engine, recv: crate::heap::ObjRef) -> Result<Value, VmExit> {
    use crate::framework::HostObj;
    let mut elems = Vec::new();
    let mut names = std::collections::HashSet::new();
    for props in property_chain(vm, recv) {
        let Some(HostObj::Map { entries }) = vm.fw.get(props) else {
            continue;
        };
        for (key, value) in entries {
            let (Value::Obj(k), Value::Obj(v)) = (key, value) else {
                continue;
            };
            let pair = (vm.heap.get(*k)?, vm.heap.get(*v)?);
            let (HeapObj::Str(text), HeapObj::Str(_)) = pair else {
                continue;
            };
            if names.insert(text.as_str()) {
                elems.push(key.clone());
            }
        }
    }
    let set = vm.heap.alloc_instance(UNMODIFIABLE_SET.into(), vec![])?;
    vm.fw.objects.insert(set, HostObj::List { elems });
    Ok(Value::Obj(set))
}

/// Formato de `Properties.load` (JDK): linhas lógicas com `\` de continuação,
/// comentários `#`/`!`, separador `=`, `:` ou espaço em branco, escapes.
/// A entrada é ISO-8859-1 (um byte = um char), como no JDK para InputStream.
fn properties_parse(bytes: &[u8]) -> Vec<(String, String)> {
    let text: String = bytes.iter().map(|b| *b as char).collect();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut continuing = false;
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let t = line.trim_start();
        if !continuing && (t.is_empty() || t.starts_with('#') || t.starts_with('!')) {
            continue;
        }
        if !continuing {
            buf.clear();
        }
        buf.push_str(t);
        let trailing = t.len() - t.trim_end_matches('\\').len();
        if trailing % 2 == 1 {
            buf.pop();
            continuing = true;
            continue;
        }
        continuing = false;
        out.push(properties_split(&buf));
    }
    if continuing {
        out.push(properties_split(&buf));
    }
    out
}

fn properties_split(s: &str) -> (String, String) {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut key = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            key.push(c);
            key.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '=' || c == ':' || c.is_whitespace() {
            break;
        }
        key.push(c);
        i += 1;
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if i < chars.len() && (chars[i] == '=' || chars[i] == ':') {
        i += 1;
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    let value: String = chars[i..].iter().collect();
    (properties_unescape(&key), properties_unescape(&value))
}

/// Escapes de `Properties`: `\t \n \r \f \uXXXX`; `\c` → `c`. `\u` inválido
/// vira `?` (o JDK lança IllegalArgumentException — divergência documentada).
fn properties_unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            None => break,
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = (0..4).filter_map(|_| it.next()).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => out.push('?'),
                }
            }
            Some(other) => out.push(other),
        }
    }
    out
}

fn map_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        // ConcurrentHashMap(int, float, int): as mesmas validações da JDK
        // (fator > 0, capacidade ≥ 0, nível de concorrência > 0). O nível não
        // tem efeito no host single-threaded: o estado é o do HashMap.
        if sig == "(IFI)V" {
            let initial_capacity = args[0].as_int()?;
            let load_factor = args[1].as_float()?;
            let concurrency_level = args[2].as_int()?;
            if initial_capacity < 0
                || load_factor.is_nan()
                || load_factor <= 0.0
                || concurrency_level <= 0
            {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "",
                )));
            }
        }
        let access_order = if sig == "(IFZ)V" {
            let initial_capacity = args[0].as_int()?;
            let load_factor = args[1].as_float()?;
            if initial_capacity < 0 || load_factor <= 0.0 || load_factor.is_nan() {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/IllegalArgumentException;",
                    "Illegal initial capacity or load factor",
                )));
            }
            Some(args[2].as_int()? != 0)
        } else {
            None
        };
        let entries = if sig == "(Ljava/util/Map;)V" {
            match args.first() {
                Some(Value::Obj(other)) => match vm.fw.objects.get(other) {
                    Some(HostObj::Map { entries }) => entries.clone(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        } else {
            Vec::new() // capacidade inicial/fator de carga: só performance
        };
        vm.fw.objects.insert(recv, HostObj::Map { entries });
        if let Some(access_order) = access_order {
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                "rd$linked_map_access_order",
                Value::Int(access_order as i32),
            ))?;
        }
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::Map { .. })) {
        // defensivo: instância alocada sem <init> não existe em DEX válido
        vm.fw.objects.insert(
            recv,
            HostObj::Map {
                entries: Vec::new(),
            },
        );
    }
    match (name, sig) {
        // views (M8): snapshot em ordem de inserção; Map.Entry host carrega
        // chave/valor em campos de heap ("entry_key"/"entry_value").
        ("entrySet", _) | ("keySet", _) | ("values", _) => {
            let snapshot = map_entries(vm, recv)?.clone();
            let mut elems = Vec::with_capacity(snapshot.len());
            let keys: Vec<Value> = snapshot.iter().map(|(k, _)| k.clone()).collect();
            for (k, v) in snapshot {
                let item = match name {
                    "keySet" => k,
                    "values" => v,
                    _ => {
                        let en = vm.heap.alloc_instance(MAP_ENTRY.to_string(), vec![])?;
                        crate::err::put_field_result(vm.heap.put_field(en, "entry_key", k))?;
                        crate::err::put_field_result(vm.heap.put_field(en, "entry_value", v))?;
                        Value::Obj(en)
                    }
                };
                elems.push(item);
            }
            let readonly = vm.heap.class_of(recv)? == UNMODIFIABLE_MAP;
            let view = vm.heap.alloc_instance(
                if readonly { UNMODIFIABLE_SET } else { VIEW_SET }.to_string(),
                vec![],
            )?;
            vm.fw.objects.insert(view, HostObj::List { elems });
            crate::err::put_field_result(vm.heap.put_field(view, "rd$map", Value::Obj(recv)))?;
            for (i, k) in keys.into_iter().enumerate() {
                crate::err::put_field_result(vm.heap.put_field(view, &format!("rd$key{i}"), k))?;
            }
            Ok(Some(Value::Obj(view)))
        }
        ("put", _) => {
            let k = args[0].clone();
            let v = args[1].clone();
            let idx = find_key(vm, recv, &k)?;
            let old = {
                let entries = map_entries(vm, recv)?;
                if let Some(i) = idx {
                    Some(std::mem::replace(&mut entries[i].1, v))
                } else {
                    entries.push((k, v));
                    None
                }
            };
            if let Some(i) = idx {
                map_touch_entry(vm, recv, i)?;
            }
            Ok(Some(old.unwrap_or(Value::Null)))
        }
        ("get", _) => {
            let idx = find_key(vm, recv, &args[0])?;
            let value = {
                let entries = map_entries(vm, recv)?;
                idx.map_or(Value::Null, |i| entries[i].1.clone())
            };
            if let Some(i) = idx {
                map_touch_entry(vm, recv, i)?;
            }
            Ok(Some(value))
        }
        ("getOrDefault", _) => {
            let idx = find_key(vm, recv, &args[0])?;
            let value = {
                let entries = map_entries(vm, recv)?;
                idx.map_or(args[1].clone(), |i| entries[i].1.clone())
            };
            if let Some(i) = idx {
                map_touch_entry(vm, recv, i)?;
            }
            Ok(Some(value))
        }
        ("putIfAbsent", _) => {
            // Map.putIfAbsent: absent OR mapped to null → put; returns old
            let idx = find_key(vm, recv, &args[0])?;
            let (result, touched) = {
                let entries = map_entries(vm, recv)?;
                match idx {
                    Some(i) if !matches!(entries[i].1, Value::Null) => {
                        (entries[i].1.clone(), Some(i))
                    }
                    Some(i) => {
                        entries[i].1 = args[1].clone();
                        (Value::Null, Some(i))
                    }
                    None => {
                        entries.push((args[0].clone(), args[1].clone()));
                        (Value::Null, None)
                    }
                }
            };
            if let Some(i) = touched {
                map_touch_entry(vm, recv, i)?;
            }
            Ok(Some(result))
        }
        ("putAll", _) => {
            // source: a host map directly, or any java.util.Map (DEX/Kotlin
            // maps) through its entrySet().iterator() contract
            let src = match args.first() {
                Some(Value::Obj(o)) => match vm.fw.objects.get(o) {
                    Some(HostObj::Map { entries }) => entries.clone(),
                    _ => map_entries_via_iteration(vm, *o)?,
                },
                _ => {
                    return Err(VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "Map.putAll(null)",
                    )))
                }
            };
            for (k, v) in src {
                let idx = find_key(vm, recv, &k)?;
                {
                    let entries = map_entries(vm, recv)?;
                    match idx {
                        Some(i) => entries[i].1 = v,
                        None => entries.push((k, v)),
                    }
                }
                if let Some(i) = idx {
                    map_touch_entry(vm, recv, i)?;
                }
            }
            Ok(Some(Value::Null))
        }
        ("remove", _) => {
            let idx = find_key(vm, recv, &args[0])?;
            let entries = map_entries(vm, recv)?;
            Ok(Some(idx.map_or(Value::Null, |i| entries.remove(i).1)))
        }
        ("containsKey", _) => {
            let found = find_key(vm, recv, &args[0])?.is_some();
            Ok(Some(Value::Int(found as i32)))
        }
        ("containsValue", _) => {
            // clone pequeno: evita briga de borrow entre fw e heap
            let snapshot = map_entries(vm, recv)?.clone();
            let mut found = false;
            for (_, v) in &snapshot {
                if crate::arrays::obj_equals(vm, &args[0], v)? {
                    found = true;
                    break;
                }
            }
            Ok(Some(Value::Int(found as i32)))
        }
        ("size", _) => {
            let n = map_entries(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        ("isEmpty", _) => {
            let empty = map_entries(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        ("clear", _) => {
            map_entries(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

/// ArrayList/LinkedList host (M8). Estado em `HostObj::List`; OOB levanta
/// IndexOutOfBoundsException materializada (semântica Java).
fn list_intrinsic(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    use crate::framework::HostObj;
    if name == "<init>" {
        // M8 (27º gap real): `<init>(Collection)` — snapshot na ordem do
        // iterador da fonte host (ArrayList admite duplicatas; dedup fica a
        // cargo da fonte). Fonte null → NPE (c.toArray() na JDK). Coleção do
        // app sem estado host não é iterável sem chamar DEX: erro tipado
        // honesto em vez de lista silenciosamente vazia/errada.
        let elems = if sig == "(Ljava/util/Collection;)V" {
            let Some(src) = args[0].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "ArrayList.<init> com Collection null",
                )));
            };
            match vm.fw.objects.get(&src) {
                Some(HostObj::List { elems }) => elems.clone(),
                _ => {
                    return Err(crate::err::vm_error(
                        "VM_TYPE_ERROR",
                        "ArrayList.<init>(Collection): fonte sem estado host (coleção do app)",
                    )
                    .into())
                }
            }
        } else {
            Vec::new()
        };
        vm.fw.objects.insert(recv, HostObj::List { elems });
        return Ok(Some(Value::Null));
    }
    if !matches!(vm.fw.objects.get(&recv), Some(HostObj::List { .. })) {
        vm.fw
            .objects
            .insert(recv, HostObj::List { elems: Vec::new() });
    }
    match (name, sig) {
        ("add", "(Ljava/lang/Object;)Z") => {
            list_elems(vm, recv)?.push(args[0].clone());
            Ok(Some(Value::Int(1))) // ArrayList.add sempre true
        }
        ("add", "(ILjava/lang/Object;)V") => {
            let i = args[0].as_int()?;
            let elems = list_elems(vm, recv)?;
            if i < 0 || i as usize > elems.len() {
                return Err(iobe(format!("add índice {i}, tamanho {}", elems.len())));
            }
            elems.insert(i as usize, args[1].clone());
            Ok(Some(Value::Null))
        }
        ("get", _) => {
            let i = args[0].as_int()?;
            let elems = list_elems(vm, recv)?;
            if i < 0 || i as usize >= elems.len() {
                return Err(iobe(format!("get índice {i}, tamanho {}", elems.len())));
            }
            Ok(Some(elems[i as usize].clone()))
        }
        ("set", _) => {
            let i = args[0].as_int()?;
            let elems = list_elems(vm, recv)?;
            if i < 0 || i as usize >= elems.len() {
                return Err(iobe(format!("set índice {i}, tamanho {}", elems.len())));
            }
            let old = std::mem::replace(&mut elems[i as usize], args[1].clone());
            Ok(Some(old))
        }
        ("remove", "(I)Ljava/lang/Object;") => {
            let i = args[0].as_int()?;
            let elems = list_elems(vm, recv)?;
            if i < 0 || i as usize >= elems.len() {
                return Err(iobe(format!("remove índice {i}, tamanho {}", elems.len())));
            }
            Ok(Some(elems.remove(i as usize)))
        }
        ("remove", "(Ljava/lang/Object;)Z") => {
            let idx = find_elem(vm, recv, &args[0])?;
            if let Some(i) = idx {
                list_elems(vm, recv)?.remove(i);
            }
            Ok(Some(Value::Int(idx.is_some() as i32)))
        }
        ("contains", _) => {
            let found = find_elem(vm, recv, &args[0])?.is_some();
            Ok(Some(Value::Int(found as i32)))
        }
        ("indexOf", _) => {
            let idx = find_elem(vm, recv, &args[0])?;
            Ok(Some(Value::Int(idx.map_or(-1, |i| i as i32))))
        }
        ("size", _) => {
            let n = list_elems(vm, recv)?.len();
            Ok(Some(Value::Int(n as i32)))
        }
        ("isEmpty", _) => {
            let empty = list_elems(vm, recv)?.is_empty();
            Ok(Some(Value::Int(empty as i32)))
        }
        ("clear", _) => {
            list_elems(vm, recv)?.clear();
            Ok(Some(Value::Null))
        }
        ("sort", _) => {
            // List.sort(Comparator) (Java 8 default method): stable sort
            // in place; a null comparator means natural ordering, exactly
            // like Collections.sort.
            let items = list_elems(vm, recv)?.clone();
            let cmp = args
                .first()
                .filter(|v| !matches!(v, Value::Null | Value::Int(0)))
                .cloned();
            let sorted = crate::arrays::merge_sort(vm, items, cmp.as_ref())?;
            *list_elems(vm, recv)? = sorted;
            Ok(Some(Value::Null))
        }
        _ => Ok(None),
    }
}

/// Igualdade de identidade de referências (o `==` do Java sobre refs) — usada
/// pelo CAS do AtomicReference: Null == Null; Obj(i) == Obj(j) sse i == j.
/// Valores não-ref (Int/Long/…) nunca são payload de AtomicReference via DEX.
/// Reference identity for CAS-style comparisons. DEX materialises `null`
/// as `const/4 vX, 0`, so a register holding `Int(0)` in an object position
/// IS null: `CAS(expected = null)` against an unset field must succeed.
/// Before this, every kotlinx `loopOnState`/`installParentHandle` CAS with
/// a null expected value spun forever.
fn ref_identity_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null | Value::Int(0), Value::Null | Value::Int(0)) => true,
        (Value::Obj(x), Value::Obj(y)) => x == y,
        _ => false,
    }
}

/// Versão sem classe declarante: a mref class é a própria classe do
/// receiver (chamadas de teste e caminhos que não têm method ref).
pub fn call_instance_intrinsic(
    vm: &mut Engine,
    recv_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    call_instance_intrinsic_mref(vm, recv_class, recv_class, name, sig, recv, args)
}

/// Como `call_instance_intrinsic`, mas distingue a classe DECLARANTE do
/// method ref (`mref_class`) da classe concreta do receiver. Necessário
/// para Enum: a chamada super `Enum.<init>(String,int)` tem mref_class =
/// `Ljava/lang/Enum;` mas receiver de classe do app — e o construtor da
/// classe do app (DEX) NÃO pode ser sequestrado pelo intrínseco.
pub(crate) const CONTEXT_IMPL: &str = "Landroid/app/ContextImpl;";

/// The process-wide `ContextImpl` singleton (base context of activities,
/// services and the Application).
pub(crate) fn context_impl(vm: &mut Engine) -> Result<crate::heap::ObjRef, VmExit> {
    let key = (CONTEXT_IMPL.to_string(), "rd_instance".to_string());
    if let Some(Value::Obj(r)) = vm.statics.get(&key) {
        return Ok(*r);
    }
    let r = vm
        .heap
        .alloc_instance(CONTEXT_IMPL.to_string(), Vec::new())
        .map_err(crate::err::oom_throwable)?;
    vm.statics.insert(key, Value::Obj(r));
    Ok(r)
}

pub fn call_instance_intrinsic_mref(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    vm.with_host_roots(|vm| {
        call_instance_intrinsic_mref_rooted(vm, recv_class, mref_class, name, sig, recv, args)
    })
}

fn call_instance_intrinsic_mref_rooted(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if name == "stream"
        && sig == "()Ljava/util/stream/Stream;"
        && args.is_empty()
        && vm.cp.is_subtype(mref_class, "Ljava/util/Collection;")
        && vm.cp.is_subtype(vm.heap.class_of(recv)?, mref_class)
    {
        // invoke-super 已选定宿主父类；虚调用则必须在父类回退前让出 DEX 重写。
        if vm.cp.resolve_method(recv_class, name, sig).is_some() {
            return Ok(None);
        }
        return crate::jcollections::new_stream(vm, recv, Vec::new()).map(Some);
    }
    // `List.subList` views: refresh from / write back to the backing list.
    if vm.fw.sublists.contains_key(&recv) {
        crate::jcollections::sublist_refresh(vm, recv);
        let r = instance_intrinsic_dispatch(vm, recv_class, mref_class, name, sig, recv, args);
        crate::jcollections::sublist_write_back(vm, recv);
        return r;
    }
    // ContextImpl (base of every ContextWrapper chain): platform calls are
    // answered by the app's live context — the current activity, else the
    // Application.
    if recv_class == CONTEXT_IMPL && !matches!(name, "getBaseContext" | "<init>") {
        let target = match vm.fw.current_activity {
            Some(a) => a,
            None => vm.application_obj()?,
        };
        let tc = vm.heap.class_of(target)?.to_string();
        return call_instance_intrinsic_mref(vm, &tc, mref_class, name, sig, target, args);
    }
    // These methods are declared on ContextWrapper but D8 may name an
    // inherited owner such as Application. Resolve the real platform method
    // before the generic Context resource fallback, which otherwise invents a
    // ContextImpl even when a wrapper has an explicitly null or custom base.
    // A virtual call through a platform reference must not steal a DEX
    // override. The interpreter's invoke-super path passes its selected host
    // ancestor as recv_class, so that path still reaches the platform method.
    if matches!(
        (name, sig),
        ("attachBaseContext", "(Landroid/content/Context;)V")
            | ("getBaseContext", "()Landroid/content/Context;")
    ) && vm
        .cp
        .is_subtype(mref_class, "Landroid/content/ContextWrapper;")
    {
        if vm.cp.find_class(recv_class).is_some()
            && vm.cp.resolve_method(recv_class, name, sig).is_some()
        {
            return Ok(None);
        }
        if let Some(value) = crate::activity_extras::instance_intrinsic(
            vm,
            "Landroid/content/ContextWrapper;",
            name,
            sig,
            recv,
            args,
        )? {
            return Ok(Some(value));
        }
        // Application/ordinary wrappers start unattached. Activities and
        // services still use the existing process ContextImpl fallback until
        // their separate lifecycle attachment is modelled.
        if name == "getBaseContext"
            && !vm.cp.is_subtype(recv_class, "Landroid/app/Activity;")
            && !vm.cp.is_subtype(recv_class, "Landroid/app/Service;")
        {
            return Ok(Some(Value::Null));
        }
    }
    let r = instance_intrinsic_dispatch(vm, recv_class, mref_class, name, sig, recv, args)?;
    if r.is_some() {
        return Ok(r);
    }
    // super-<init> retry under the declaring (platform) class: a DEX
    // subclass constructor calls invoke-direct PlatformBase.<init>, but
    // the intrinsic gates key on the receiver class (the DEX subclass),
    // so the platform arm misses. <init> is direct (never virtual), so
    // dispatching as the platform class itself cannot hijack an override.
    if name == "<init>" {
        if recv_class != mref_class && vm.cp.find_class(mref_class).is_none() {
            return instance_intrinsic_dispatch(vm, mref_class, mref_class, name, sig, recv, args);
        }
        return Ok(r);
    }
    // Symmetric host-mref case: the method reference names a host
    // (platform) class directly while the receiver is a DEX subclass of
    // it (e.g. protobuf's MapFieldLite extends LinkedHashMap and calls
    // AbstractMap methods). Class-gated arms key on recv_class and miss;
    // dispatch as the host class itself, but only when no DEX class in
    // the receiver chain overrides the method.
    if recv_class != mref_class
        && vm.cp.find_class(mref_class).is_none()
        && vm.cp.resolve_method(recv_class, name, sig).is_none()
        && vm.cp.is_subtype(recv_class, mref_class)
    {
        if let Some(v) =
            instance_intrinsic_dispatch(vm, mref_class, mref_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
        // A referência pode ser uma superclasse abstrata (ex.: protobuf
        // `MapFieldLite` chama `AbstractMap.isEmpty` e estende
        // `LinkedHashMap`): os braços gateiam pela classe concreta que tem
        // o estado host. Sobe a cadeia DEX do receptor até a primeira classe
        // de plataforma e despacha como ela (mesmo critério do braço
        // "herdado" abaixo, que não cobre referência de plataforma).
        let mut c = recv_class.to_string();
        for _ in 0..64 {
            let Some(sup) = vm.cp.superclass_of(&c) else {
                break;
            };
            if sup == c || sup == OBJECT {
                break;
            }
            if vm.cp.find_class(&sup).is_none() {
                if let Some(v) = instance_intrinsic_dispatch(vm, &sup, &sup, name, sig, recv, args)?
                {
                    return Ok(Some(v));
                }
                break;
            }
            c = sup;
        }
    }
    // Inherited platform method named through a DEX subclass (e.g.
    // `invoke-virtual LApp/MyRef;->get()` on `class MyRef extends
    // WeakReference`): when no class in the DEX chain declares it, the
    // nearest platform ancestor's implementation answers (JVMS 5.4.3.3).
    if vm.cp.find_class(mref_class).is_some()
        && vm.cp.resolve_method(mref_class, name, sig).is_none()
    {
        let mut c = mref_class.to_string();
        for _ in 0..64 {
            let Some(sup) = vm.cp.superclass_of(&c) else {
                break;
            };
            if sup == c {
                break;
            }
            if vm.cp.find_class(&sup).is_none() {
                if sup == OBJECT {
                    break;
                }
                // Dispatch as the platform ancestor itself: class-gated
                // arms key on recv_class, which is still the DEX
                // subclass here and would miss them.
                return instance_intrinsic_dispatch(vm, &sup, &sup, name, sig, recv, args);
            }
            c = sup;
        }
    }
    Ok(None)
}

/// Entrada do dispatch de métodos de instância de plataforma.
///
/// Receivers `java/lang/String` com os métodos quentes `charAt`/`length`
/// (`String` ou `CharSequence` como mref) vão direto para a implementação
/// de String: nenhum handler da cadeia abaixo casa esses pares (a cadeia
/// gateia por classe/nome e o braço de String é o único que os reivindica —
/// ver `RD_STR_SHADOW`, que verifica isso a cada chamada em builds de validação).
fn instance_intrinsic_dispatch(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    // 输入流可逐层委托，避免每层都保留完整分派函数的栈帧。子类仍走原解析路径。
    if recv_class == crate::android_util::BASE64_INPUT_STREAM && mref_class == recv_class {
        if let Some(v) = crate::android_util::base64_input_stream(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
    }
    // android.media SoundPool / AudioAttributes (silent headless audio).
    if let Some(v) = crate::android_media::instance(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // android.view.MenuInflater base (AppCompat's subclass calls its <init>).
    if let Some(v) =
        crate::android_menu::instance(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    if recv_class == STRING
        && (mref_class == STRING || mref_class == CHAR_SEQUENCE)
        && matches!((name, sig), ("charAt", "(I)C") | ("length", "()I"))
    {
        let fast = string_hot_intrinsic(vm, name, recv, args)?;
        if !shadow_string_checks() {
            return Ok(fast);
        }
        let full =
            instance_intrinsic_dispatch_full(vm, recv_class, mref_class, name, sig, recv, args)?;
        if fast != full {
            panic!("RD_STR_SHADOW mismatch {name}{sig}: fast={fast:?} full={full:?}");
        }
        return Ok(full);
    }
    instance_intrinsic_dispatch_full(vm, recv_class, mref_class, name, sig, recv, args)
}

/// `RD_STR_SHADOW=1`: validação — compara o caminho direto com a cadeia completa.
fn shadow_string_checks() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RD_STR_SHADOW").is_some())
}

/// `charAt`/`length` de String, compartilhados entre o caminho direto e o braço do match.
fn string_hot_intrinsic(
    vm: &mut Engine,
    name: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    match name {
        "length" => string_length(vm, recv),
        _ => string_char_at(vm, recv, args),
    }
}

fn string_length(vm: &mut Engine, recv: crate::heap::ObjRef) -> Result<Option<Value>, VmExit> {
    let s = vm.heap.as_str(recv)?;
    // ASCII: 1 byte = 1 UTF-16 unit, sem re-codificar a string a cada chamada.
    let n = if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    };
    Ok(Some(Value::Int(n as i32)))
}

fn string_char_at(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    let s = vm.heap.as_str(recv)?;
    let idx = args[0].as_int()? as usize;
    let Some(unit) = utf16_unit_at(s, idx) else {
        let length = s.encode_utf16().count();
        return Err(exception(
            vm,
            "Ljava/lang/StringIndexOutOfBoundsException;",
            format!("index {idx}, length {length}"),
        )
        .into());
    };
    Ok(Some(Value::Int(unit as i32)))
}

fn instance_intrinsic_dispatch_full(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if mref_class == crate::java_util_logging::LOGGER {
        if let Some(value) =
            crate::java_util_logging::instance_intrinsic(vm, name, sig, recv, args)?
        {
            return Ok(Some(value));
        }
    }
    if mref_class == crate::java_util_logging::LEVEL {
        if let Some(value) =
            crate::java_util_logging::level_instance_intrinsic(vm, name, sig, recv)?
        {
            return Ok(Some(value));
        }
    }
    if mref_class == crate::java_util_logging::HANDLER {
        if let Some(value) =
            crate::java_util_logging::handler_instance_intrinsic(vm, name, sig, recv, args)?
        {
            return Ok(Some(value));
        }
    }
    if mref_class == crate::webkit_cookies::COOKIE_MANAGER {
        if let Some(value) = crate::webkit_cookies::instance_intrinsic(vm, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    if mref_class == crate::webkit_cookies::COOKIE_SYNC_MANAGER {
        if let Some(value) = crate::webkit_cookies::sync_manager_instance(name, sig) {
            return Ok(Some(value));
        }
    }
    if mref_class == crate::resbundle::RESOURCE_BUNDLE
        || mref_class == crate::resbundle::LIST_BUNDLE
    {
        if let Some(value) = crate::resbundle::instance_intrinsic(vm, recv, name, sig, args)? {
            return Ok(Some(value));
        }
    }
    // Virtual dispatch for Object's overridable methods: `invoke-virtual
    // Object.equals/hashCode/toString` on a host-state receiver (a host
    // List/Map/Set, …) must reach that receiver's own implementation, not
    // Object's identity semantics.
    if mref_class == OBJECT
        && recv_class != OBJECT
        && matches!(
            (name, sig),
            ("equals", "(Ljava/lang/Object;)Z")
                | ("hashCode", "()I")
                | ("toString", "()Ljava/lang/String;")
        )
        && vm.fw.objects.contains_key(&recv)
    {
        if let Some(v) =
            call_instance_intrinsic_mref(vm, recv_class, recv_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // java.io.ObjectStreamField (metadados de serialização): a classe não
    // está no DEX de APK nenhum e é usada apenas como descritor de campo.
    if recv_class == "Ljava/io/ObjectStreamField;" {
        match (name, sig) {
            ("<init>", "(Ljava/lang/String;Ljava/lang/Class;)V")
            | ("<init>", "(Ljava/lang/String;Ljava/lang/Class;Z)V") => {
                let fname = args.first().cloned().unwrap_or(Value::Null);
                let ftype = args.get(1).cloned().unwrap_or(Value::Null);
                let _ = vm.heap.put_field(recv, "name", fname);
                let _ = vm.heap.put_field(recv, "type", ftype);
                let _ = vm.heap.put_field(recv, "primitive", Value::Int(0));
                return Ok(Some(Value::Null));
            }
            ("getName", "()Ljava/lang/String;") => {
                return Ok(Some(vm.heap.get_field(recv, "name").unwrap_or(Value::Null)))
            }
            ("getType", "()Ljava/lang/Class;") => {
                return Ok(Some(vm.heap.get_field(recv, "type").unwrap_or(Value::Null)))
            }
            ("isPrimitive", "()Z") => {
                return Ok(Some(Value::Int(0)));
            }
            ("getOffset", "()I") => return Ok(Some(Value::Int(0))),
            _ => {}
        }
    }
    if let Some(v) = crate::jhttp::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // javax.net factories and bounded TCP/TLS sockets (jnet.rs).
    if let Some(v) = crate::jnet::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.util.Collections reverse comparators (collections.rs).
    if let Some(v) = crate::collections::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.nio ByteBuffer/Buffer (heap-backed).
    if let Some(v) =
        crate::jnio::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // javax.crypto / MessageDigest (jcrypto.rs)
    if let Some(v) = crate::jcrypto::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.security.Permission / java.lang.RuntimePermission.
    if let Some(v) =
        crate::jsecurity::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // ClassLoader resources and APK-backed URL streams (jresources.rs).
    if let Some(v) =
        crate::jresources::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // org.xml.sax.InputSource stores streams and source identifiers.
    if let Some(v) =
        crate::jxml::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // MotionEvent (android_motion.rs)
    if recv_class.starts_with("Landroid/view/MotionEvent") {
        if let Some(v) =
            crate::android_motion::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // VelocityTracker (android_velocity.rs)
    if recv_class == crate::android_velocity::VT {
        if let Some(v) =
            crate::android_velocity::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // java.util.PriorityQueue (jpriorityqueue.rs)
    if let Some(v) =
        crate::jpriorityqueue::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.util.Random / ThreadLocalRandom (jrandom.rs)
    if let Some(v) =
        crate::jrandom::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.math.BigDecimal / BigInteger (jbigdecimal.rs)
    if recv_class == crate::jbigdecimal::BD
        || recv_class == crate::jbigdecimal::BI
        || vm.bignums.contains_key(&recv)
    {
        if let Some(v) =
            crate::jbigdecimal::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // java.text.BreakIterator (jbreakiter.rs)
    if recv_class == crate::jbreakiter::BI || vm.break_iters.contains_key(&recv) {
        if let Some(v) = crate::jbreakiter::instance_intrinsic(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
    }
    // ColorSpace (android_colorspace.rs)
    if recv_class == crate::android_colorspace::CS || recv_class == crate::android_colorspace::RGB {
        if let Some(v) =
            crate::android_colorspace::instance_intrinsic(vm, recv_class, name, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // SpannableString / SpannableStringBuilder (android_spannable.rs)
    if crate::android_spannable::is_spannable(recv_class) {
        if let Some(v) =
            crate::android_spannable::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // the default Display, Display.Mode, and DisplayManager (android_display.rs)
    if matches!(name, "getDisplay" | "getDefaultDisplay")
        || matches!(
            recv_class,
            crate::android_display::DISPLAY
                | crate::android_display::DISPLAY_MODE
                | crate::android_display::DISPLAY_MANAGER
                | crate::android_display::WINDOW_MANAGER
                | crate::android_display::WINDOW_METRICS
        )
    {
        if let Some(v) = crate::android_display::instance_intrinsic(
            vm, recv_class, mref_class, name, sig, recv, args,
        )? {
            return Ok(Some(v));
        }
    }
    if recv_class == crate::android_pm::PACKAGE_INFO_FLAGS
        && vm.runtime_sdk >= 33
        && name == "getValue"
        && sig == "()J"
    {
        return Ok(Some(vm.heap.get_field(recv, "value")?));
    }
    // PackageManager backed by the manifest, plus the install sessions it
    // hands out (android_pm.rs)
    if name == "getPackageManager"
        || (name == "getApplicationInfo"
            && args.is_empty()
            && vm.cp.is_subtype(recv_class, "Landroid/content/Context;"))
        || recv_class == crate::android_pm::APM
        || recv_class == "Landroid/content/pm/PackageInfo;"
        || recv_class == "Landroid/content/pm/ApplicationInfo;"
        || recv_class == "Landroid/content/pm/PackageInstaller;"
        || recv_class == "Landroid/content/pm/PackageInstaller$Session;"
        || recv_class == "Landroid/content/pm/PackageInstaller$SessionParams;"
    {
        if let Some(v) =
            crate::android_pm::instance_intrinsic(vm, recv_class, mref_class, name, recv, args)?
        {
            return Ok(Some(v));
        }
    }
    // equals/hashCode/toString of host List/Set state (jcollections.rs)
    if vm.fw.objects.contains_key(&recv) {
        if let Some(v) =
            crate::jcollections::host_object_method(vm, recv_class, recv, name, sig, args)?
        {
            return Ok(Some(v));
        }
    }
    // annotation instances from Class.getAnnotation (jannotations.rs)
    if let Some(v) = crate::jannotations::instance_intrinsic(vm, recv_class, name, sig, recv)? {
        return Ok(Some(v));
    }
    // StringBuilder/StringBuffer full surface (jsb.rs)
    if let Some(v) = crate::jsb::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.lang primitive wrappers (boxes.rs): xxxValue/equals/hashCode/…
    if let Some(v) = crate::boxes::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // green threads (threads.rs): Thread ctors/start/join/name/daemon/…
    if let Some(v) =
        crate::threads::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // runtime permissions (perms.rs): check*/requestPermissions
    if let Some(v) =
        crate::perms::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Window decor/insets (window.rs) and View system-UI flags
    if let Some(v) = crate::window::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::window::layout_params_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // android.graphics recording pipeline + text layouts (graphics.rs)
    if let Some(v) =
        crate::graphics::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Resources/Configuration/DisplayMetrics/Theme/TypedArray/Locale + Context family (android_res.rs)
    if let Some(v) =
        crate::xml_res::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    if let Some(v) =
        crate::android_res::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // ClassLoader.loadClass (jlsystem.rs) — Issue #271: guarda de
    // descritor ANTES de montar os argumentos. A forma anterior alocava
    // um Vec<Value> via .concat() em TODA invoke que chegava aqui, só
    // para class_loader_intrinsic devolver None fora destes 5
    // descritores (os únicos que ela trata; subclasses não listadas
    // também recebiam None — semântica preservada).
    if matches!(
        mref_class,
        "Ljava/lang/Class;"
            | "Ljava/lang/Package;"
            | "Ljava/lang/ClassLoader;"
            | "Ldalvik/system/BaseDexClassLoader;"
            | "Ldalvik/system/PathClassLoader;"
    ) {
        let full;
        let call_args: &[Value] =
            if matches!(mref_class, "Ljava/lang/Class;" | "Ljava/lang/Package;") {
                full = [&[Value::Obj(recv)][..], args].concat();
                &full
            } else {
                args
            };
        if let Some(v) =
            crate::jlsystem::class_loader_intrinsic(vm, mref_class, name, sig, call_args)?
        {
            return Ok(Some(v));
        }
    }
    // java.io.File + Context directory getters (jfile.rs)
    if let Some(v) = crate::juuid::instance_intrinsic(vm, recv_class, name, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jkeystore::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) =
        crate::jio_chars::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.text.Collator / CollationKey (jtext_collator.rs)
    if let Some(v) =
        crate::jtext_collator::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // android.net connectivity (android_net.rs)
    if let Some(v) = crate::android_net::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.util.concurrent (CountDownLatch) — threads.rs
    if let Some(v) = crate::threads::concurrent_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // org.json documents (org_json.rs)
    if let Some(v) = crate::org_json::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.nio.charset coders + CharBuffer (jcharset.rs)
    if let Some(v) = crate::jcharset::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jtext_format::instance_intrinsic(vm, recv_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    #[cfg(feature = "virtual-devices")]
    if vm.fw.vdev.virtual_hardware_enabled {
        if let Some(v) = crate::m10::call_instance(vm, recv_class, name, sig, recv, args)? {
            return Ok(Some(v));
        }
        if mref_class != recv_class {
            if let Some(v) = crate::m10::call_instance(vm, mref_class, name, sig, recv, args)? {
                return Ok(Some(v));
            }
        }
    }
    if let Some(v) = crate::android_sysservices::instance_intrinsic(
        vm, recv_class, mref_class, name, sig, recv, args,
    )? {
        return Ok(Some(v));
    }
    if let Some(v) =
        crate::android_anim::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_async_task::instance_intrinsic(
        vm, recv_class, mref_class, name, sig, recv, args,
    )? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_stub_surfaces::instance_intrinsic(
        vm, recv_class, mref_class, name, sig, recv, args,
    )? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jregex::instance_intrinsic(vm, recv_class, name, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jtimer::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jraf::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::jfile::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if matches!(
        name,
        "getFilesDir"
            | "getCacheDir"
            | "getCodeCacheDir"
            | "getNoBackupFilesDir"
            | "getDataDir"
            | "getDatabasePath"
            | "getDir"
            | "openFileInput"
            | "openFileOutput"
            | "getExternalFilesDir"
            | "getExternalCacheDir"
            | "databaseList"
            | "fileList"
            | "deleteDatabase"
    ) && (mref_class.starts_with("Landroid/")
        || vm.cp.is_subtype(recv_class, "Landroid/content/Context;"))
    {
        if let Some(v) = crate::jfile::context_dirs(vm, name, sig, args)? {
            return Ok(Some(v));
        }
    }
    // java.time values + DateTimeFormatter (jtime.rs)
    if let Some(v) = crate::jtime::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.util.concurrent.locks (jlocks.rs)
    if let Some(v) =
        crate::jlocks::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // TreeMap / TreeSet (jsorted.rs)
    if let Some(v) =
        crate::jsorted::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.util.StringTokenizer (jstring_tokenizer.rs)
    if let Some(v) =
        crate::jstring_tokenizer::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Interface calls can mutate the backing List in the bulk handler below.
    if recv_class == UNMODIFIABLE_SET && set_mutation_supported(name, sig) {
        let class = "Ljava/lang/UnsupportedOperationException;";
        return Err(vm
            .vm_exception(class, "Collections.unmodifiableSet")?
            .into());
    }
    // collection bulk ops + AbstractList/AbstractCollection templates (jcollections.rs)
    if let Some(v) = crate::jcollections::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // reflective member lookup: Class.getMethod / Method.invoke (reflect.rs)
    if let Some(v) = crate::reflect::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // platform UncaughtExceptionHandler (threads.rs)
    if let Some(v) = crate::threads::ueh_intrinsic(vm, name, recv, args)? {
        return Ok(Some(v));
    }
    // Throwable cause/suppressed/stack (throwable.rs)
    if let Some(v) = crate::throwable::instance_intrinsic(vm, recv_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // ContentResolver/ContentObserver/Uri (content.rs)
    if let Some(v) = crate::content::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // Handler messaging / Message (handler_msg.rs)
    if let Some(v) = crate::handler_msg::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.lang.Class type introspection (jlclass.rs)
    if let Some(v) = crate::jlclass::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // java.lang.String extended surface (jlstring.rs)
    if let Some(v) = crate::jlstring::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // Parcel/Parcelable/Binder local transport (parcel.rs)
    if let Some(v) =
        crate::parcel::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Bundle/BaseBundle/PersistableBundle + Intent data (bundle.rs)
    if let Some(v) = crate::bundle::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // Activity config/results/back dispatch (activity_extras.rs)
    if let Some(v) =
        crate::activity_extras::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // ActivityLifecycleCallbacks (activity_callbacks.rs)
    if let Some(v) =
        crate::activity_callbacks::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Choreographer frame callbacks (choreographer.rs)
    if let Some(v) = crate::choreographer::instance_intrinsic(vm, mref_class, name, sig, args)? {
        return Ok(Some(v));
    }
    // ViewTreeObserver (vto.rs)
    if let Some(v) = crate::vto::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // attach-to-window lifecycle (view_attach.rs)
    if let Some(v) = crate::view_attach::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // View measure/layout/location, ViewConfiguration (view_layout.rs)
    if let Some(v) = crate::view_layout::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    if let Some(v) = crate::android_region::call(vm, mref_class, name, recv, args)? {
        return Ok(Some(v));
    }
    // DataSetObservable / Observable callbacks used by PagerAdapter and ViewPager.
    if let Some(v) =
        crate::android_observable::instance_intrinsic(vm, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // Stateless platform base defaults are only reached when no DEX override
    // exists. Otherwise an invoke-virtual whose symbolic owner is the base
    // class (e.g. DataSetObserver.onChanged) must dispatch to the guest method.
    // issue #228: AbsSavedState/BaseSavedState state is consulted BEFORE that
    // gate — the `super(Parcelable)` ctor is invoke-direct on the platform
    // base while the receiver class declares its own <init> (the gate would
    // otherwise hide the superState storage).
    if let Some(v) = crate::platform_base::saved_state_instance(
        vm, recv_class, mref_class, name, sig, recv, args,
    )? {
        return Ok(Some(v));
    }
    // Issue #271: o match de platform_base é quase grátis; só pagamos a
    // resolução DEX completa quando ele realmente casa. Antes,
    // resolve_method rodava em TODA chamada que chegava aqui (~40k
    // resoluções desperdiçadas num cold launch típico).
    if let Some(v) = crate::platform_base::instance_intrinsic(mref_class, name, sig) {
        if vm.cp.resolve_method(recv_class, name, sig).is_none() {
            return Ok(Some(v));
        }
    }
    if let Some(v) = crate::platform_base::a11y_manager(vm, mref_class, name, sig, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::platform_base::vibrator(vm, mref_class, name, args)? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::platform_base::value_builder(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    if let Some(v) =
        crate::platform_base::insets_controller(vm, recv_class, mref_class, name, recv, args)?
    {
        return Ok(Some(v));
    }
    if let Some(v) = crate::platform_base::activity_manager(vm, mref_class, name, args)? {
        return Ok(Some(v));
    }
    // android.util sparse arrays / Size / Pair / Range / Rational (android_util.rs)
    if let Some(v) =
        crate::android_util::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    // java.util.BitSet (jbitset.rs) — JDK-fiel sobre heap longs
    if let Some(v) =
        crate::jbitset::instance_intrinsic(vm, recv_class, mref_class, name, sig, recv, args)?
    {
        return Ok(Some(v));
    }
    if mref_class.starts_with("Landroid/view/") {
        if let Some(v) = crate::window::view_intrinsic(vm, name, sig, recv, args)? {
            return Ok(Some(v));
        }
    }
    // AtomicBoolean/AtomicLong (atomics.rs), keyed on the declaring class
    if let Some(v) = crate::atomics::instance_intrinsic(vm, mref_class, name, sig, recv, args)? {
        return Ok(Some(v));
    }
    // DEX subclasses of AtomicInteger/AtomicReference (Compose's AtomicInt,
    // …) dispatch through the declaring class: the state field is the same
    instance_intrinsic_core(vm, recv_class, mref_class, name, sig, recv, args)
}

fn instance_intrinsic_core(
    vm: &mut Engine,
    recv_class: &str,
    mref_class: &str,
    name: &str,
    sig: &str,
    recv: crate::heap::ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    // Construtor da superclasse abstrata (sem estado próprio), chamado por `super()` de
    // subclasses do app, como o `HandlerScheduledExecutorService` do CameraX. Casa pela
    // classe declarante (`mref_class`), não pelo receiver. Os métodos não sobrescritos
    // (ex.: `submit`) seguem sem modelo e falham tipados (NOT_FOUND).
    if mref_class == ABSTRACT_EXECUTOR_SERVICE && name == "<init>" && sig == "()V" {
        return Ok(Some(Value::Null));
    }
    // ContentProvider(): base dos providers do app, sem estado próprio.
    // BluetoothGattCallback(): base abstrata sem estado. Sem BLE no device
    // virtual os callbacks nunca disparam; o construtor precisa existir para
    // o SDK instanciar a subclasse (BlueParrott) sem falhar.
    if mref_class == "Landroid/bluetooth/BluetoothGattCallback;" && name == "<init>" && sig == "()V"
    {
        return Ok(Some(Value::Null));
    }
    if mref_class == "Landroid/content/ContentProvider;" && name == "<init>" && sig == "()V" {
        return Ok(Some(Value::Null));
    }
    // OutputStream (base JDK) não modela close/flush: subclasses DEX (ex.:
    // `zzaf` do ML Kit, que estende OutputStream) herdam os no-ops da JDK.
    if matches!(name, "close" | "flush")
        && sig == "()V"
        && vm.cp.is_subtype(recv_class, OUTPUT_STREAM)
        && vm.cp.resolve_method(recv_class, name, sig).is_none()
    {
        return Ok(Some(Value::Null));
    }
    // RunningAppProcessInfo(): `importance` começa em 0 (como o Java).
    if recv_class == RUNNING_APP_PROCESS_INFO && name == "<init>" && sig == "()V" {
        crate::err::put_field_result(vm.heap.put_field(recv, "importance", Value::Int(0)))?;
        return Ok(Some(Value::Null));
    }
    let atomic_key = if mref_class == ATOMIC_INT {
        vm.qualified_field_key(recv, mref_class, "value")?
    } else {
        None
    };
    let atomic_value_field = atomic_key.as_deref().unwrap_or("value");
    let recv_class = if mref_class == ATOMIC_INT || mref_class == ATOMIC_REF {
        mref_class
    } else {
        recv_class
    };
    match (recv_class, name, sig) {
        (OBJECT, "<init>", "()V") => Ok(Some(Value::Null)), // ctor de Object = no-op

        // ── <init>()V de coleções abstratas da plataforma (M8, 37º gap) ─────
        // Classe DEX estendendo DIRETAMENTE uma coleção abstrata host (ex.:
        // guava estende AbstractList) chama o super ctor via invoke-direct.
        // O corpo real é trivial (contadores em zero) e o estado vive no
        // nosso modelo — no-op correto, na linha do <init> de Object/
        // Activity/Application/Context/Fragment. Casa por mref.class: o
        // receiver é subclasse DEX, então recv_class nunca bate o nome.
        // ShortcutManager / ShortcutInfo.Builder: NÃO há intrínseco aqui. O modelo
        // M9 (`m9/shortcuts.rs`) implementa setDynamicShortcuts, enable/disable,
        // removeAll e o builder, e grava o atalho que `shortcuts` e
        // `requestPinShortcut` listam. Um no-op aqui (vindo do merge do Zoom)
        // engolia essas chamadas: `setDynamicShortcuts` devolvia 1 sem gravar, e
        // `build()` devolvia um ShortcutInfo fantasma. Smoke do app C: shortcuts == [].
        // StrictMode.{Thread,Vm}Policy.Builder: o device virtual não impõe
        // StrictMode (como o AOSP com a checagem desligada), então os métodos
        // fluentes (detect*/permit*/penalty*) não mudam nada e devolvem o
        // próprio builder; build() devolve uma policy nova.
        (_, "<init>", "()V") if STRICT_POLICY_BUILDERS.contains(&mref_class) => {
            Ok(Some(Value::Null))
        }
        (_, "build", sig)
            if STRICT_POLICY_BUILDERS.contains(&mref_class) && sig.starts_with("()") =>
        {
            let policy = if mref_class.contains("ThreadPolicy") {
                "Landroid/os/StrictMode$ThreadPolicy;"
            } else {
                "Landroid/os/StrictMode$VmPolicy;"
            };
            Ok(Some(Value::Obj(
                vm.heap.alloc_instance(policy.to_string(), Vec::new())?,
            )))
        }
        (_, _, _) if STRICT_POLICY_BUILDERS.contains(&mref_class) => Ok(Some(Value::Obj(recv))),
        (_, "<init>", "()V") if ABSTRACT_COLLECTION_CTORS.contains(&mref_class) => {
            Ok(Some(Value::Null))
        }

        // ── Object.getClass (M8, 16º gap real) ──────────────────────────────
        // final: nenhuma classe DEX pode declará-lo ⇒ captura irrestrita é
        // correta. Devolve o objeto Class canônico da classe do receiver
        // (identidade estável por descritor — como na JVM).
        (_, "getClass", "()Ljava/lang/Class;") => {
            let cls = vm.heap.class_of(recv)?.to_string();
            let c = vm.class_object_for(&cls)?;
            Ok(Some(Value::Obj(c)))
        }
        // ── Object.clone (protected, implementado por Object): cópia rasa,
        // como a JVM. Instâncias precisam ser Cloneable; arrays sempre. Estado
        // de host (`fw.objects`) não é copiado: sem interceptar, segue o
        // caminho de antes.
        (_, "clone", "()Ljava/lang/Object;")
            if (mref_class == OBJECT || mref_class.starts_with('['))
                && !vm.fw.objects.contains_key(&recv) =>
        {
            Ok(Some(Value::Obj(object_shallow_clone(vm, recv)?)))
        }
        // ── Object monitor methods: final on Object, so no DEX class can
        // declare them. The VM is single-threaded: notify/notifyAll have no
        // waiter to wake, and wait(..) returns at once (a spurious wakeup,
        // which the JLS allows; callers re-check their condition in a loop).
        (_, "notify" | "notifyAll", "()V") | (_, "wait", "()V" | "(J)V" | "(JI)V") => {
            Ok(Some(Value::Null))
        }
        // Context.getClassLoader: single class loader per VM (the app's)
        (_, "getClassLoader", "()Ljava/lang/ClassLoader;")
            if vm.cp.is_subtype(recv_class, "Landroid/content/Context;")
                || vm.cp.is_subtype(mref_class, "Landroid/content/Context;") =>
        {
            Ok(Some(Value::Obj(vm.class_loader_obj()?)))
        }
        // ── Activity.getApplication (M8, 38º gap real): final na plataforma;
        // o DEX do app referencia o método pela PRÓPRIA classe do receiver
        // (mref_class = ex.: Lorg/primftpd/ui/MainTabsActivity;), que não é
        // Landroid/ e por isso nunca alcançaria o braço do framework. A
        // identidade vive em `Engine::application_obj` (framework.rs) —
        // criada no launch com a classe android:name do manifest. Captura
        // irrestrita correta: getApplication é final — nada em DEX a
        // reimplementa.
        (_, "getApplication", "()Landroid/app/Application;")
            if vm.cp.is_subtype(recv_class, crate::framework::ACTIVITY)
                || vm.cp.is_subtype(recv_class, crate::framework::APPLICATION) =>
        {
            Ok(Some(Value::Obj(vm.application_obj()?)))
        }
        // ── Activity.getTaskId: task id sintético (1). Apps usam para
        // agrupar activities na mesma task; VM executa uma activity por vez.
        (_, "getTaskId", "()I") if vm.cp.is_subtype(recv_class, crate::framework::ACTIVITY) => {
            Ok(Some(Value::Int(1)))
        }
        // ── Activity.isFinishing/isDestroyed: estado do lifecycle host.
        (_, "isFinishing", "()Z") | (_, "isDestroyed", "()Z")
            if vm.cp.is_subtype(recv_class, crate::framework::ACTIVITY) =>
        {
            Ok(Some(Value::Int(0)))
        }
        // ── Context.getApplicationContext (M8, 39º gap real): final na
        // plataforma (ContextWrapper delega ao base); para Activities é o
        // MESMO objeto de getApplication (o app registra si mesmo como base).
        (.., "getApplicationContext", "()Landroid/content/Context;")
            if vm.cp.is_subtype(recv_class, crate::framework::ACTIVITY)
                || vm.cp.is_subtype(recv_class, crate::framework::APPLICATION)
                || vm.cp.is_subtype(recv_class, crate::framework::CONTEXT) =>
        {
            Ok(Some(Value::Obj(vm.application_obj()?)))
        }
        // ── android.content.UriMatcher ─────────────────────────────────────
        // addURI(authority, path, code) registra padrão; match(uri) devolve
        // o code do primeiro padrão que casa (authority + segmentos de path;
        // `*` = qualquer segmento, `#` = segmento numérico) ou NO_MATCH (-1).
        (_, name, sig) if mref_class == "Landroid/content/UriMatcher;" => {
            uri_matcher_intrinsic(vm, recv, name, sig, args)
        }
        // ── java.lang.StackTraceElement ────────────────────────────────────
        // Getters sobre os campos de heap (declaringClass/methodName/fileName/
        // lineNumber) gravados pelo Thread.getStackTrace host.
        (_, name, sig) if mref_class == "Ljava/lang/StackTraceElement;" => {
            stack_trace_element_intrinsic(vm, recv, name, sig)
        }
        // ── android.util.AttributeSet (vazio) ──────────────────────────────
        // getAttributeCount=0, getAttributeValue=null, getClassAttribute=null.
        // Views customizadas leem attrs no ctor; vazio é honesto.
        (_, name, sig)
            if mref_class == "Landroid/util/AttributeSet;"
                && matches!(
                    vm.fw.objects.get(&recv),
                    Some(crate::framework::HostObj::EmptyAttributeSet)
                ) =>
        {
            attribute_set_intrinsic(vm, name, sig, args)
        }
        // sun.misc.Unsafe (and Android's jdk.internal alias) use deterministic
        // synthetic offsets backed by per-object heap fields.
        (_, name, sig)
            if mref_class == UNSAFE_CLASS || mref_class == "Ljdk/internal/misc/Unsafe;" =>
        {
            unsafe_intrinsic(vm, name, sig, args)
        }
        // java.lang.reflect.Field/AccessibleObject metadata captured by Class.
        // AccessibleObject on a Method/Constructor: no runtime-visible
        // annotations are modelled (documented deviation); access is granted
        (_, name, sig)
            if mref_class == "Ljava/lang/reflect/AccessibleObject;"
                && !matches!(
                    vm.fw.objects.get(&recv),
                    Some(crate::framework::HostObj::ReflectField { .. })
                ) =>
        {
            Ok(Some(match name {
                "getAnnotations" | "getDeclaredAnnotations" => crate::arrays::new_array(
                    vm,
                    "[Ljava/lang/annotation/Annotation;",
                    crate::heap::ElemKind::Obj,
                    Vec::new(),
                )?,
                "getAnnotation" | "getDeclaredAnnotation" => Value::Null,
                "getAnnotationsByType" | "getDeclaredAnnotationsByType" => {
                    crate::arrays::new_array(
                        vm,
                        "[Ljava/lang/annotation/Annotation;",
                        crate::heap::ElemKind::Obj,
                        Vec::new(),
                    )?
                }
                "isAnnotationPresent" => Value::Int(0),
                "isAccessible" | "trySetAccessible" | "canAccess" => Value::Int(1),
                "setAccessible" => Value::Null,
                _ => {
                    let _ = sig;
                    return Ok(None);
                }
            }))
        }
        (_, name, sig)
            if (mref_class == REFLECT_FIELD
                || mref_class == "Ljava/lang/reflect/AccessibleObject;") =>
        {
            reflect_field_intrinsic(vm, recv, name, sig, args)
        }
        (_, "toNanos", "(J)J") if mref_class == TIME_UNIT => {
            let scale = vm
                .heap
                .get_field(recv, "nanos_per_unit")
                .unwrap_or(Value::Long(1))
                .as_long()
                .unwrap_or(1);
            Ok(Some(Value::Long(args[0].as_long()?.saturating_mul(scale))))
        }
        (_, "toMillis", "(J)J") if mref_class == TIME_UNIT => {
            let scale = vm
                .heap
                .get_field(recv, "nanos_per_unit")
                .unwrap_or(Value::Long(1))
                .as_long()
                .unwrap_or(1);
            Ok(Some(Value::Long(
                args[0].as_long()?.saturating_mul(scale) / 1_000_000,
            )))
        }
        (_, "toSeconds", "(J)J") if mref_class == TIME_UNIT => {
            let scale = vm
                .heap
                .get_field(recv, "nanos_per_unit")
                .unwrap_or(Value::Long(1))
                .as_long()
                .unwrap_or(1);
            Ok(Some(Value::Long(
                args[0].as_long()?.saturating_mul(scale) / 1_000_000_000,
            )))
        }
        (_, "convert", "(JLjava/util/concurrent/TimeUnit;)J") if mref_class == TIME_UNIT => {
            let target_scale = vm
                .heap
                .get_field(recv, "nanos_per_unit")
                .unwrap_or(Value::Long(1))
                .as_long()
                .unwrap_or(1);
            // The unit is the last reference argument: `args` is raw slots on
            // the interpreter path (a `long` occupies two, the second being
            // `WideHi`) but already normalised on the host `invoke_instance`
            // path, so scan for it instead of indexing a fixed slot.
            let source = args
                .iter()
                .rev()
                .find_map(|v| v.as_ref().ok().flatten())
                .ok_or_else(|| {
                    VmExit::Exception(Throwable::new(
                        "Ljava/lang/NullPointerException;",
                        "TimeUnit.convert source null",
                    ))
                })?;
            let source_scale = vm
                .heap
                .get_field(source, "nanos_per_unit")
                .unwrap_or(Value::Long(1))
                .as_long()
                .unwrap_or(1);
            let value = args[0].as_long()?;
            let nanos = value.saturating_mul(source_scale);
            Ok(Some(Value::Long(if target_scale == 0 {
                0
            } else {
                nanos / target_scale
            })))
        }
        // `Runtime.exec`: o VM não executa comandos do host. Lança IOException, como
        // um `exec` que falha ao iniciar (apps testam root com `su`/`sh` e tratam isso).
        (_, "exec", _) if mref_class == "Ljava/lang/Runtime;" => {
            Err(VmExit::Exception(crate::err::Throwable::new(
                "Ljava/io/IOException;",
                "Cannot run program: processos do host não são executados pelo VM",
            )))
        }
        (_, "availableProcessors", "()I") if mref_class == "Ljava/lang/Runtime;" => {
            Ok(Some(Value::Int(1)))
        }
        (_, "maxMemory", "()J") if mref_class == "Ljava/lang/Runtime;" => {
            Ok(Some(Value::Long(vm.config.heap_budget as i64)))
        }
        (_, "totalMemory", "()J") if mref_class == "Ljava/lang/Runtime;" => {
            Ok(Some(Value::Long(vm.heap.budget() as i64)))
        }
        (_, "freeMemory", "()J") if mref_class == "Ljava/lang/Runtime;" => Ok(Some(Value::Long(
            vm.heap.budget().saturating_sub(vm.heap.used()) as i64,
        ))),
        (_, "gc", "()V") if mref_class == "Ljava/lang/Runtime;" => {
            vm.request_guest_gc();
            Ok(Some(Value::Null))
        }
        (_, "runFinalization", "()V") if mref_class == "Ljava/lang/Runtime;" => {
            Ok(Some(Value::Null))
        }
        // Métodos de Class host: só sem declaração DEX (app não define
        // java.lang.Class; guarda defensiva contra shadowing).
        (c, name, sig)
            if c == CLASS
                && class_supported(name, sig)
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            class_intrinsic(vm, recv, name, args)
        }

        // ── java.lang.Enum (M8) ─────────────────────────────────────────────
        // Só quando o method ref DECLARA Enum: <init>/name/ordinal são finais
        // (ou direct), então não há override de usuário a respeitar. toString
        // é virtual: só cai aqui se ninguém na cadeia DEX o declara.
        (_, name, sig)
            if mref_class == ENUM
                && matches!(
                    (name, sig),
                    ("<init>", "(Ljava/lang/String;I)V")
                        | ("name", "()Ljava/lang/String;")
                        | ("ordinal", "()I")
                        | ("compareTo", "(Ljava/lang/Enum;)I")
                        | ("clone", "()Ljava/lang/Object;")
                ) =>
        {
            enum_intrinsic(vm, recv, name, args)
        }
        (_, "toString", "()Ljava/lang/String;")
            if mref_class == ENUM
                && vm
                    .cp
                    .resolve_method(recv_class, "toString", "()Ljava/lang/String;")
                    .is_none() =>
        {
            enum_intrinsic(vm, recv, "toString", args)
        }
        // M8 (12º gap real): enums do APP herdam os métodos do Enum host —
        // Enum não tem DEX, então a resolução falha quando o method ref
        // declara a SUBCLASSE (ex.: Lifecycle$State.compareTo). Fallback:
        // recv <: Enum e ninguém na cadeia DEX declara (name,sig) → host.
        // Override de usuário (toString próprio etc.) vence — resolve Some.
        (_, name, sig)
            if mref_class != ENUM
                && matches!(
                    (name, sig),
                    ("name", "()Ljava/lang/String;")
                        | ("ordinal", "()I")
                        | ("toString", "()Ljava/lang/String;")
                        | ("compareTo", "(Ljava/lang/Enum;)I")
                        | ("compareTo", "(Ljava/lang/Object;)I")
                        | ("clone", "()Ljava/lang/Object;")
                )
                && vm.cp.is_subtype(recv_class, ENUM)
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            enum_intrinsic(vm, recv, name, args)
        }

        // ── java.lang.ref (M8) ──────────────────────────────────────────────
        // WeakReference/SoftReference host. <init> é direct: só casa quando o
        // method ref DECLARA a classe (super-chamada de subclasse inclusa) —
        // construtor de subclasse do app segue para o DEX. get/clear só são
        // capturados sem declaração na cadeia DEX (override de usuário vence).
        (_, name, sig)
            if (mref_class == WEAK_REF || mref_class == SOFT_REF)
                && matches!(
                    (name, sig),
                    ("<init>", "()V")
                        | ("<init>", "(Ljava/lang/Object;)V")
                        | (
                            "<init>",
                            "(Ljava/lang/Object;Ljava/lang/ref/ReferenceQueue;)V"
                        )
                ) =>
        {
            ref_init(vm, recv, sig, args)
        }
        // java.lang.ref.Reference (the abstract base) — same referent field
        (_, name, sig)
            if mref_class == "Ljava/lang/ref/Reference;"
                && matches!(
                    (name, sig),
                    ("refersTo", "(Ljava/lang/Object;)Z")
                        | ("enqueue", "()Z")
                        | ("isEnqueued", "()Z")
                ) =>
        {
            Ok(Some(match name {
                "refersTo" => {
                    let cur = vm.heap.get_field(recv, "referent").unwrap_or(Value::Null);
                    Value::Int(values_equal(&vm.heap, &cur, &args[0])? as i32)
                }
                // isEnqueued: sitting on its queue (cleared by the GC, not polled)
                _ => Value::Int(matches!(
                    vm.heap.get_field(recv, "rd$enq").unwrap_or(Value::Null),
                    Value::Int(1)
                ) as i32),
            }))
        }
        (c, name, sig)
            if (mref_class == WEAK_REF
                || mref_class == SOFT_REF
                || mref_class == "Ljava/lang/ref/Reference;"
                || c == WEAK_REF
                || c == SOFT_REF)
                && matches!(
                    (name, sig),
                    ("get", "()Ljava/lang/Object;") | ("clear", "()V")
                )
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            ref_get_clear(vm, recv, name)
        }
        // ReferenceQueue: o GC enfileira referências fracas limpas; poll/remove
        // desempilham (não bloqueante — remove() vazio devolve null).
        (c, name, sig)
            if (mref_class == REF_QUEUE || c == REF_QUEUE)
                && matches!(
                    (name, sig),
                    ("<init>", "()V")
                        | ("poll", "()Ljava/lang/ref/Reference;")
                        | ("remove", "()Ljava/lang/ref/Reference;")
                        | ("remove", "(J)Ljava/lang/ref/Reference;")
                ) =>
        {
            if name == "<init>" {
                Ok(Some(Value::Null))
            } else if name == "remove"
                && sig == "()Ljava/lang/ref/Reference;"
                && vm.threads.worker_blocks()
                && !matches!(vm.heap.get_field(recv, "rd$head"), Ok(Value::Obj(_)))
            {
                // remove() sem timeout bloqueia até haver referência pendente.
                // Num worker, o bloqueio é um park (o GC não acorda o worker:
                // desvio documentado em compat_gaps); fora de worker, null.
                Err(crate::err::vm_error(
                    crate::threads::PARK_SIGNAL,
                    "ReferenceQueue.remove() bloqueia: nenhuma referência pendente",
                )
                .into())
            } else {
                ref_queue_poll(vm, recv)
            }
        }

        // ── AtomicReferenceArray (M8) ──────────────────────────────────────
        (_, name, sig) if mref_class == ATOMIC_REF_ARRAY => {
            atomic_ref_array_intrinsic(vm, recv, name, sig, args)
        }
        // ── AtomicLongFieldUpdater / AtomicIntegerFieldUpdater (M8) ────────
        (_, name, _sig) if mref_class == ALFU => alfu_intrinsic(vm, recv, name, args),
        (_, name, _sig) if mref_class == AIFU => aifu_intrinsic(vm, recv, name, args),

        // ── AtomicReferenceFieldUpdater (M8) ───────────────────────────────
        // Instância criada por newUpdater (classe concreta = ARFU); métodos
        // operam no campo capturado do objeto alvo.
        (c, name, sig) if (c == ARFU || mref_class == ARFU) && arfu_supported(name, sig) => {
            arfu_intrinsic(vm, recv, name, args)
        }

        // ── AtomicReference (M8) ────────────────────────────────────────────
        // Estado no campo "value" da instância (mesmo padrão do StringBuilder).
        // VM single-threaded: CAS é EXATO (não há concorrência) e a igualdade
        // é identidade de referência (Null == Null; Obj(i) == Obj(i)).
        (ATOMIC_REF, "<init>", "()V") => {
            crate::err::put_field_result(vm.heap.put_field(recv, "value", Value::Null))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_REF, "<init>", "(Ljava/lang/Object;)V") => {
            crate::err::put_field_result(vm.heap.put_field(recv, "value", args[0].clone()))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_REF, "get", "()Ljava/lang/Object;") => Ok(Some(
            vm.heap.get_field(recv, "value").unwrap_or(Value::Null),
        )),
        // lazySet: ordenação só de publicação; na VM single-threaded é igual a set.
        (ATOMIC_REF, "set" | "lazySet", "(Ljava/lang/Object;)V") => {
            crate::err::put_field_result(vm.heap.put_field(recv, "value", args[0].clone()))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_REF, "getAndSet", "(Ljava/lang/Object;)Ljava/lang/Object;") => {
            let old = vm.heap.get_field(recv, "value").unwrap_or(Value::Null);
            crate::err::put_field_result(vm.heap.put_field(recv, "value", args[0].clone()))?;
            Ok(Some(old))
        }
        (ATOMIC_REF, "compareAndSet", "(Ljava/lang/Object;Ljava/lang/Object;)Z")
        | (ATOMIC_REF, "weakCompareAndSet", "(Ljava/lang/Object;Ljava/lang/Object;)Z") => {
            let cur = vm.heap.get_field(recv, "value").unwrap_or(Value::Null);
            if ref_identity_eq(&cur, &args[0]) {
                crate::err::put_field_result(vm.heap.put_field(recv, "value", args[1].clone()))?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        (
            ATOMIC_REF,
            "compareAndExchange",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ) => {
            let cur = vm.heap.get_field(recv, "value").unwrap_or(Value::Null);
            if ref_identity_eq(&cur, &args[0]) {
                crate::err::put_field_result(vm.heap.put_field(recv, "value", args[1].clone()))?;
            }
            Ok(Some(cur))
        }

        // ── AtomicInteger (M8) ──────────────────────────────────────────────
        // Estado no campo "value" (Int). Overflow i32 segue a semântica Java
        // (silencioso/wrapping); longValue/floatValue/doubleValue alargam.
        // Subclasses DEX de ThreadPoolExecutor (ex.: Lry2; no Gallery): o
        // receiver é a subclasse, mas o mref declara ThreadPoolExecutor —
        // casa por mref.class como os ctors de coleções abstratas.
        (_, "<init>", sig) if mref_class == THREAD_POOL_EXECUTOR && thread_pool_ctor(sig) => {
            if sig.contains("ThreadFactory;") {
                if let Some(f @ Value::Obj(_)) = args.get(5) {
                    crate::err::put_field_result(vm.heap.put_field(recv, "rd_factory", f.clone()))?;
                }
            }
            Ok(Some(Value::Null))
        }
        (THREAD_POOL_EXECUTOR, "<init>", sig) if thread_pool_ctor(sig) => {
            // ThreadFactory (índice 5) é guardada e usada em execute/submit.
            if sig.contains("ThreadFactory;") {
                if let Some(f @ Value::Obj(_)) = args.get(5) {
                    crate::err::put_field_result(vm.heap.put_field(recv, "rd_factory", f.clone()))?;
                }
            }
            Ok(Some(Value::Null))
        }
        (THREAD_POOL_EXECUTOR, "setThreadFactory", "(Ljava/util/concurrent/ThreadFactory;)V") => {
            if let Some(f @ Value::Obj(_)) = args.first() {
                crate::err::put_field_result(vm.heap.put_field(recv, "rd_factory", f.clone()))?;
            }
            Ok(Some(Value::Null))
        }
        (_, "<init>", SCHEDULED_POOL_FACTORY_CTOR) if mref_class == SCHEDULED_POOL => {
            if let Some(factory @ Value::Obj(_)) = args.get(1) {
                crate::err::put_field_result(vm.heap.put_field(
                    recv,
                    "rd_factory",
                    factory.clone(),
                ))?;
            }
            Ok(Some(Value::Null))
        }
        (recv_class, "setRemoveOnCancelPolicy", "(Z)V")
            if vm.cp.resolve_method(recv_class, name, sig).is_none()
                && vm.cp.is_subtype(mref_class, SCHEDULED_POOL)
                && vm.cp.is_subtype(recv_class, SCHEDULED_POOL) =>
        {
            Ok(Some(Value::Null))
        }
        // Configuration setters are accepted and not applied (inline executor).
        // Their getters are not modelled, so a read of the value stays a typed
        // NOT_FOUND instead of a guess.
        (THREAD_POOL_EXECUTOR, name, sig) if thread_pool_config(name, sig) => Ok(Some(Value::Null)),
        (ATOMIC_INT, "<init>", "()V") => {
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(0),
            ))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_INT, "<init>", "(I)V") => {
            let v = arg_i32(&args[0]);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_INT, "get", "()I") | (ATOMIC_INT, "intValue", "()I") => Ok(Some(Value::Int(
            atomic_int_cur(vm, recv, atomic_value_field),
        ))),
        (ATOMIC_INT, "set" | "lazySet", "(I)V") => {
            let v = arg_i32(&args[0]);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Null))
        }
        (ATOMIC_INT, "getAndSet", "(I)I") => {
            let cur = atomic_int_cur(vm, recv, atomic_value_field);
            let v = arg_i32(&args[0]);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Int(cur)))
        }
        (ATOMIC_INT, "compareAndSet", "(II)Z") | (ATOMIC_INT, "weakCompareAndSet", "(II)Z") => {
            let cur = atomic_int_cur(vm, recv, atomic_value_field);
            let expect = arg_i32(&args[0]);
            if cur == expect {
                let v = arg_i32(&args[1]);
                crate::err::put_field_result(vm.heap.put_field(
                    recv,
                    atomic_value_field,
                    Value::Int(v),
                ))?;
                Ok(Some(Value::Int(1)))
            } else {
                Ok(Some(Value::Int(0)))
            }
        }
        (ATOMIC_INT, "incrementAndGet", "()I") => {
            let v = atomic_int_cur(vm, recv, atomic_value_field).wrapping_add(1);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Int(v)))
        }
        (ATOMIC_INT, "decrementAndGet", "()I") => {
            let v = atomic_int_cur(vm, recv, atomic_value_field).wrapping_sub(1);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Int(v)))
        }
        (ATOMIC_INT, "getAndIncrement", "()I") => {
            let cur = atomic_int_cur(vm, recv, atomic_value_field);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(cur.wrapping_add(1)),
            ))?;
            Ok(Some(Value::Int(cur)))
        }
        (ATOMIC_INT, "getAndDecrement", "()I") => {
            let cur = atomic_int_cur(vm, recv, atomic_value_field);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(cur.wrapping_sub(1)),
            ))?;
            Ok(Some(Value::Int(cur)))
        }
        (ATOMIC_INT, "addAndGet", "(I)I") => {
            let v = atomic_int_cur(vm, recv, atomic_value_field).wrapping_add(arg_i32(&args[0]));
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(v),
            ))?;
            Ok(Some(Value::Int(v)))
        }
        (ATOMIC_INT, "getAndAdd", "(I)I") => {
            let cur = atomic_int_cur(vm, recv, atomic_value_field);
            crate::err::put_field_result(vm.heap.put_field(
                recv,
                atomic_value_field,
                Value::Int(cur.wrapping_add(arg_i32(&args[0]))),
            ))?;
            Ok(Some(Value::Int(cur)))
        }
        (ATOMIC_INT, "longValue", "()J") => {
            Ok(Some(Value::Long(
                atomic_int_cur(vm, recv, atomic_value_field) as i64,
            )))
        }
        (ATOMIC_INT, "floatValue", "()F") => {
            Ok(Some(Value::Float(
                atomic_int_cur(vm, recv, atomic_value_field) as f32,
            )))
        }
        (ATOMIC_INT, "doubleValue", "()D") => {
            Ok(Some(Value::Double(
                atomic_int_cur(vm, recv, atomic_value_field) as f64,
            )))
        }
        (ATOMIC_INT, "toString", "()Ljava/lang/String;") => {
            let t = atomic_int_cur(vm, recv, atomic_value_field).to_string();
            Ok(Some(Value::Obj(alloc_string(vm, t)?)))
        }

        // ── ExecutorService/Future host (M8) ────────────────────────────────
        // `execute` reentrante entra na fila do mesmo executor. `submit`
        // permanece síncrono porque o Future host já nasce concluído.
        // `HandlerExecutor` (Context.getMainExecutor) não roda inline: enfileira no
        // main looper (braço em `framework.rs`). Rodar inline aqui trocaria
        // `Thread.currentThread()` para a thread de worker, e
        // `PreviewView.getSurfaceProvider()` (checkMainThread) lançaria
        // IllegalStateException no listener do CameraX.
        // Override DEX vence (dispatch virtual da JVM): um executor do APK que
        // declara `execute` (ex.: CameraX `HandlerScheduledExecutorService`, que
        // posta no Handler do main looper) não pode rodar inline aqui.
        (c, "newThread", "(Ljava/lang/Runnable;)Ljava/lang/Thread;") if c == DEFAULT_TF => {
            let t = vm
                .heap
                .alloc_instance(crate::threads::THREAD.to_string(), vec![])?;
            vm.invoke_instance(t, "<init>", "(Ljava/lang/Runnable;)V", &[args[0].clone()])?;
            Ok(Some(Value::Obj(t)))
        }
        (c, name, sig)
            if c != crate::framework::HANDLER_EXECUTOR
                && (vm.cp.is_subtype(c, EXECUTOR_SVC)
                    || vm.cp.is_subtype(mref_class, EXECUTOR_SVC)
                    || mref_class == EXECUTOR)
                && exec_supported(name, sig)
                && vm.cp.resolve_method(c, name, sig).is_none() =>
        {
            // Task de Executor roda inline, mas fora do main thread (Room/WorkManager
            // checam isso): conta a profundidade para `currentThread`/`myLooper`.
            vm.fw.inline_task_depth += 1;
            let r = exec_intrinsic(vm, recv, name, sig, args);
            vm.fw.inline_task_depth -= 1;
            r
        }
        // Só futures criados pelo host (classe exata `FUTURE`, com `future_result`).
        // Um `Future` em bytecode (ex.: `AbstractFuture` do Guava, usado pelo CameraX)
        // tem `get()` próprio; responder aqui com `future_result` devolvia null.
        (c, name, sig) if c == FUTURE && future_supported(name, sig) => {
            future_intrinsic(vm, recv, name)
        }

        // ── Thread host (M8) ────────────────────────────────────────────────
        // Single-threaded: a instância é sempre a "main" sintética (nome fixo;
        // setName é ignorado). start()/interrupt() seguem fora (não sondados).
        (c, name, sig) if c == THREAD && thread_supported(name, sig) => {
            thread_intrinsic(vm, name, sig)
        }

        // ── coleções java.util (M8) ─────────────────────────────────────────
        // Só os (name, sig) suportados casam aqui; o resto segue o fluxo
        // normal (Object fallback / DEX / NOT_FOUND tipado).
        (c, name, sig) if c == UNMODIFIABLE_SET && set_supported(name, sig) => {
            set_intrinsic(vm, recv, name, sig, args)
        }
        // ── Collections.unmodifiableMap (M8, 40º gap): mutações pela view →
        // UOE como na JDK (throwable Java materializado); leituras delegam.
        (c, name, sig) if c == UNMODIFIABLE_MAP && map_mutation_supported(name, sig) => {
            Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/UnsupportedOperationException;",
                "mapa imutável host (Collections.unmodifiableMap)",
            )))
        }
        (c, name, sig) if c == UNMODIFIABLE_MAP && map_supported(name, sig) => {
            map_intrinsic(vm, recv, name, sig, args)
        }
        // Subclasse DEX de LinkedHashMap (ex.: LRU caches): o `<init>` direto
        // referencia LinkedHashMap, mas o receptor é a subclasse. Constrói o
        // estado host do mapa mesmo assim (antes: NOT_FOUND).
        (_, "<init>", sig) if mref_class == LINKED_MAP && map_supported("<init>", sig) => {
            map_intrinsic(vm, recv, "<init>", sig, args)
        }
        // ── java.util.Properties (M8): estado de Map host + getProperty/
        // setProperty/load. Chaves e valores são Strings; `load` lê o
        // InputStream inteiro (ISO-8859-1, formato de `Properties.load`).
        (PROPERTIES, "<init>", "(Ljava/util/Properties;)V") => {
            let [arg] = args else {
                return Ok(None);
            };
            let defaults = arg.as_ref()?.map_or(Value::Null, Value::Obj);
            crate::err::put_field_result(vm.heap.put_field(recv, "defaults", defaults))?;
            map_intrinsic(vm, recv, "<init>", "()V", &[])
        }
        (PROPERTIES, "stringPropertyNames", "()Ljava/util/Set;") => {
            string_property_names(vm, recv).map(Some)
        }
        (c, "getProperty", sig)
            if c == PROPERTIES
                && matches!(
                    sig,
                    "(Ljava/lang/String;)Ljava/lang/String;"
                        | "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
                ) =>
        {
            let key = args.first().cloned().unwrap_or(Value::Null);
            let get = "(Ljava/lang/Object;)Ljava/lang/Object;";
            for props in property_chain(vm, recv) {
                let input = std::slice::from_ref(&key);
                if let Some(Value::Obj(v)) = map_intrinsic(vm, props, "get", get, input)? {
                    if vm.heap.class_of(v)? == STRING {
                        return Ok(Some(Value::Obj(v)));
                    }
                }
            }
            Ok(Some(args.get(1).cloned().unwrap_or(Value::Null)))
        }
        (c, "setProperty", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/Object;")
            if c == PROPERTIES =>
        {
            map_intrinsic(
                vm,
                recv,
                "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                args,
            )
        }
        (c, "load", "(Ljava/io/InputStream;)V") if c == PROPERTIES => {
            let Some(Value::Obj(stream)) = args.first().cloned() else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "Properties.load(null)",
                )));
            };
            let bytes = read_stream_bytes(vm, stream)?;
            for (k, v) in properties_parse(&bytes) {
                let kr = alloc_string(vm, k)?;
                let vr = alloc_string(vm, v)?;
                map_intrinsic(
                    vm,
                    recv,
                    "put",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                    &[Value::Obj(kr), Value::Obj(vr)],
                )?;
            }
            Ok(Some(Value::Null))
        }
        (c, name, sig)
            if (c == HASH_MAP
                || c == ENUM_MAP
                || c == WEAK_MAP
                || c == "Ljava/util/IdentityHashMap;"
                || c == LINKED_MAP
                || c == CONCURRENT_MAP
                || c == PROPERTIES)
                && map_supported(name, sig) =>
        {
            map_intrinsic(vm, recv, name, sig, args)
        }
        // ── Collections.singletonList (M8, 41º gap): mutações pela view →
        // UOE como na JDK; leituras delegam ao estado List normal.
        (c, name, sig) if c == SINGLETON_LIST && list_mutation_supported(name, sig) => {
            Err(VmExit::Exception(Throwable::new(
                "Ljava/lang/UnsupportedOperationException;",
                "lista imutável host (Collections.singletonList)",
            )))
        }
        (c, name, sig) if c == SINGLETON_LIST && list_supported(name, sig) => {
            list_intrinsic(vm, recv, name, sig, args)
        }
        (c, name, sig)
            if (c == ARRAY_LIST
                || c == LINKED_LIST
                || c == COW_LIST
                || c == VECTOR
                || c == STACK)
                && list_supported(name, sig) =>
        {
            list_intrinsic(vm, recv, name, sig, args)
        }
        // `Vector` and `Stack` host state shares the List representation while
        // retaining their legacy enumeration and stack-specific operations.
        (c, name, sig) if c == STACK && stack_supported(name, sig) => {
            stack_intrinsic(vm, recv, name, args)
        }
        (c, name, sig) if matches!(c, VECTOR | STACK) && vector_supported(name, sig) => {
            vector_intrinsic(vm, recv, name, sig, args)
        }
        // Concrete host lists may have DEX subclasses (e.g. logback's
        // TurboFilterList extends CopyOnWriteArrayList). The direct super
        // constructor must initialize HostObj::List on the subclass receiver;
        // later inherited calls must reach the same host state, but only when
        // the subclass has no DEX override (virtual dispatch remains DEX-first).
        (_, "<init>", sig)
            if matches!(
                mref_class,
                ARRAY_LIST | LINKED_LIST | COW_LIST | VECTOR | STACK
            ) && list_supported("<init>", sig)
                && vm.cp.is_subtype(recv_class, mref_class) =>
        {
            list_intrinsic(vm, recv, "<init>", sig, args)
        }
        (_, name, sig)
            if matches!(
                mref_class,
                ARRAY_LIST
                    | LINKED_LIST
                    | COW_LIST
                    | VECTOR
                    | STACK
                    | "Ljava/util/List;"
                    | "Ljava/util/Collection;"
                    | "Ljava/util/AbstractList;"
                    | "Ljava/util/AbstractCollection;"
                    | "Ljava/util/AbstractSequentialList;"
            ) && list_supported(name, sig)
                && vm.cp.is_subtype(recv_class, mref_class)
                && matches!(
                    vm.fw.objects.get(&recv),
                    Some(crate::framework::HostObj::List { .. })
                )
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            list_intrinsic(vm, recv, name, sig, args)
        }
        // Sets host (M8): mesmo estado List, mas add DEDUPLICA por igualdade
        // Java (values_equal) e devolve false se já presente. LinkedHashSet
        // preserva ordem de inserção porque o estado é Vec.
        (c, name, sig)
            if (c == COW_SET || c == VIEW_SET || c == LINKED_SET) && set_supported(name, sig) =>
        {
            set_intrinsic(vm, recv, name, sig, args)
        }
        // ArrayDeque (M8): Deque host sobre o estado List (frente = índice 0)
        // LinkedList é List e Deque: as operações de deque usam o mesmo estado
        // List; nulls são aceitos (diferente de ArrayDeque).
        (c, name, sig) if (c == ARRAY_DEQUE || c == LINKED_LIST) && deque_supported(name, sig) => {
            deque_intrinsic(vm, recv, name, sig, args, c == LINKED_LIST)
        }
        // ValueAnimator: deterministic — animations do not tick with
        // wall time here. start() jumps straight to the final value and
        // fires update listeners once, so end-state UI is what renders.
        (c, name, sig) if vm.cp.is_subtype(c, VALUE_ANIMATOR) => {
            match (name, sig) {
                ("<init>", "()V") => Ok(Some(Value::Null)),
                ("setFloatValues", "([F)V") | ("setIntValues", "([I)V") => {
                    if let Some(v) = args.first() {
                        let _ = vm.heap.put_field(recv, "anim_values", v.clone());
                    }
                    Ok(Some(Value::Null))
                }
                ("setDuration", "(J)Landroid/animation/ValueAnimator;")
                | ("setStartDelay", "(J)Landroid/animation/ValueAnimator;") => {
                    Ok(Some(Value::Obj(recv)))
                }
                ("setInterpolator", "(Landroid/animation/TimeInterpolator;)V")
                | ("setEvaluator", "(Landroid/animation/TypeEvaluator;)V")
                | ("setRepeatCount", "(I)V")
                | ("setRepeatMode", "(I)V")
                | ("setCurrentPlayTime", "(J)V")
                | ("setCurrentFraction", "(F)V")
                | ("addPauseListener", "(Landroid/animation/Animator$AnimatorPauseListener;)V") => {
                    Ok(Some(Value::Null))
                }
                (
                    "addUpdateListener",
                    "(Landroid/animation/ValueAnimator$AnimatorUpdateListener;)V",
                )
                | ("addListener", "(Landroid/animation/Animator$AnimatorListener;)V") => {
                    let key = if name == "addUpdateListener" {
                        "anim_update_listeners"
                    } else {
                        "anim_listeners"
                    };
                    let list = match vm.heap.get_field(recv, key) {
                        Ok(Value::Obj(l)) => l,
                        _ => {
                            let l = vm
                                .heap
                                .alloc_instance("Ljava/util/ArrayList;".to_string(), vec![])?;
                            vm.fw
                                .objects
                                .insert(l, crate::framework::HostObj::List { elems: Vec::new() });
                            let _ = vm.heap.put_field(recv, key, Value::Obj(l));
                            l
                        }
                    };
                    if let Some(l) = args.first() {
                        if let Some(crate::framework::HostObj::List { elems }) =
                            vm.fw.objects.get_mut(&list)
                        {
                            elems.push(l.clone());
                        }
                    }
                    Ok(Some(Value::Null))
                }
                ("start", "()V") | ("end", "()V") => {
                    // Jump to the end state and notify update listeners.
                    let _ = vm.heap.put_field(recv, "anim_fraction", Value::Float(1.0));
                    let listeners = match vm.heap.get_field(recv, "anim_update_listeners") {
                        Ok(Value::Obj(l)) => match vm.fw.objects.get(&l) {
                            Some(crate::framework::HostObj::List { elems }) => elems.clone(),
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    };
                    for l in listeners {
                        if let Ok(Some(listener)) = l.as_ref() {
                            let _ = vm.invoke_instance(
                                listener,
                                "onAnimationUpdate",
                                "(Landroid/animation/ValueAnimator;)V",
                                &[Value::Obj(recv)],
                            );
                        }
                    }
                    Ok(Some(Value::Null))
                }
                ("cancel", "()V") | ("pause", "()V") | ("resume", "()V") => Ok(Some(Value::Null)),
                ("isRunning", "()Z") | ("isStarted", "()Z") => Ok(Some(Value::Int(0))),
                ("getAnimatedFraction", "()F") => Ok(Some(
                    vm.heap
                        .get_field(recv, "anim_fraction")
                        .unwrap_or(Value::Float(0.0)),
                )),
                ("getAnimatedValue", "()Ljava/lang/Object;") => {
                    // Last configured float/int value, boxed; null when
                    // none was set (matches a fresh animator).
                    let v = match vm.heap.get_field(recv, "anim_values") {
                        Ok(Value::Obj(a)) => vm
                            .heap
                            .as_array_elems(a)
                            .ok()
                            .and_then(|(elems, _)| elems.last().cloned())
                            .unwrap_or(Value::Null),
                        _ => Value::Null,
                    };
                    match v {
                        Value::Float(f) => Ok(Some(Value::Obj(vm.heap.alloc_instance(
                            "Ljava/lang/Float;".to_string(),
                            vec![("value".to_string(), Value::Float(f))],
                        )?))),
                        Value::Int(i) => Ok(Some(Value::Obj(vm.heap.alloc_instance(
                            "Ljava/lang/Integer;".to_string(),
                            vec![("value".to_string(), Value::Int(i))],
                        )?))),
                        other => Ok(Some(other)),
                    }
                }
                ("getDuration", "()J")
                | ("getStartDelay", "()J")
                | ("getCurrentPlayTime", "()J") => Ok(Some(Value::Long(0))),
                _ => Ok(None),
            }
        }
        // BitSet: words stored as a host list of Longs on the receiver.
        (c, name, sig) if c == BIT_SET => {
            fn words(
                vm: &mut Engine,
                recv: crate::heap::ObjRef,
            ) -> Result<&mut Vec<Value>, VmExit> {
                if !matches!(
                    vm.fw.objects.get(&recv),
                    Some(crate::framework::HostObj::List { .. })
                ) {
                    vm.fw
                        .objects
                        .insert(recv, crate::framework::HostObj::List { elems: Vec::new() });
                }
                match vm.fw.objects.get_mut(&recv) {
                    Some(crate::framework::HostObj::List { elems }) => Ok(elems),
                    _ => Err(crate::err::vm_error("VM_TYPE_ERROR", "BitSet sem estado").into()),
                }
            }
            fn bit(words: &[Value], i: i32) -> bool {
                if i < 0 {
                    return false;
                }
                let w = (i / 64) as usize;
                words
                    .get(w)
                    .and_then(|v| v.as_long().ok())
                    .map(|word| (word >> (i % 64)) & 1 == 1)
                    .unwrap_or(false)
            }
            let ai = |i: usize| args.get(i).and_then(|v| v.as_int().ok()).unwrap_or(0);
            match (name, sig) {
                ("<init>", "()V") | ("<init>", "(I)V") => {
                    let _ = words(vm, recv)?;
                    Ok(Some(Value::Null))
                }
                ("set", "(I)V") | ("set", "(IZ)V") => {
                    let i = ai(0);
                    let on = sig == "(I)V" || ai(1) != 0;
                    let ws = words(vm, recv)?;
                    let w = (i / 64).max(0) as usize;
                    while ws.len() <= w {
                        ws.push(Value::Long(0));
                    }
                    let cur = ws[w].as_long().unwrap_or(0);
                    ws[w] = Value::Long(if on {
                        cur | (1i64 << (i % 64))
                    } else {
                        cur & !(1i64 << (i % 64))
                    });
                    Ok(Some(Value::Null))
                }
                ("clear", "(I)V") | ("flip", "(I)V") => {
                    let i = ai(0);
                    let ws = words(vm, recv)?;
                    let w = (i / 64).max(0) as usize;
                    while ws.len() <= w {
                        ws.push(Value::Long(0));
                    }
                    let cur = ws[w].as_long().unwrap_or(0);
                    ws[w] = Value::Long(if name == "clear" {
                        cur & !(1i64 << (i % 64))
                    } else {
                        cur ^ (1i64 << (i % 64))
                    });
                    Ok(Some(Value::Null))
                }
                ("clear", "()V") => {
                    words(vm, recv)?.clear();
                    Ok(Some(Value::Null))
                }
                ("get", "(I)Z") => {
                    let ws = words(vm, recv)?.clone();
                    Ok(Some(Value::Int(bit(&ws, ai(0)) as i32)))
                }
                ("cardinality", "()I") => {
                    let n: i32 = words(vm, recv)?
                        .iter()
                        .map(|v| v.as_long().unwrap_or(0).count_ones() as i32)
                        .sum();
                    Ok(Some(Value::Int(n)))
                }
                ("isEmpty", "()Z") => {
                    let e = words(vm, recv)?
                        .iter()
                        .all(|v| v.as_long().unwrap_or(0) == 0);
                    Ok(Some(Value::Int(e as i32)))
                }
                ("length", "()I") => {
                    let ws = words(vm, recv)?;
                    let mut hi = 0i32;
                    for (wi, v) in ws.iter().enumerate() {
                        let word = v.as_long().unwrap_or(0);
                        if word != 0 {
                            hi = wi as i32 * 64 + (63 - word.leading_zeros() as i32) + 1;
                        }
                    }
                    Ok(Some(Value::Int(hi)))
                }
                ("size", "()I") => Ok(Some(Value::Int(words(vm, recv)?.len() as i32 * 64))),
                _ => Ok(None),
            }
        }
        // java.util.logging.Logger: output discarded, nothing loggable.
        ("Ljava/util/logging/Logger;", name, _sig) => match name {
            "log"
            | "severe"
            | "warning"
            | "info"
            | "config"
            | "fine"
            | "finer"
            | "finest"
            | "entering"
            | "exiting"
            | "throwing"
            | "addHandler"
            | "removeHandler"
            | "setLevel"
            | "setParent"
            | "setUseParentHandlers"
            | "addFilter"
            | "setFilter" => Ok(Some(Value::Null)),
            "isLoggable" => Ok(Some(Value::Int(0))),
            "getName" => Ok(Some(vm.heap.get_field(recv, "name").unwrap_or(Value::Null))),
            "getLevel" | "getParent" | "getFilter" => Ok(Some(Value::Null)),
            "getUseParentHandlers" => Ok(Some(Value::Int(1))),
            "getHandlers" => Ok(Some(crate::arrays::new_array(
                vm,
                "[Ljava/util/logging/Handler;",
                crate::heap::ElemKind::Obj,
                Vec::new(),
            )?)),
            _ => Ok(None),
        },
        // LinkedBlockingQueue (M8): FIFO; bloqueantes fail-fast (sem deadlock)
        (c, name, sig)
            if (c == BLOCKING_Q || c == SYNC_QUEUE || c == CONCURRENT_LINKED_QUEUE)
                && queue_supported(name, sig) =>
        {
            queue_intrinsic(vm, recv, name, sig, args)
        }
        // PriorityBlockingQueue: min-heap ordenado; bloqueantes fail-fast
        (c, name, sig) if c == PRIORITY_Q && priority_queue_supported(name, sig) => {
            priority_queue_intrinsic(vm, recv, name, sig, args)
        }
        // ThreadLocal (M8): um valor por VM. <init> só quando o mref DECLARA
        // ThreadLocal (super() de subclasse inclusa; ctor da subclasse segue o
        // DEX). get/set/remove por subtipagem e só sem declaração DEX
        // (override de usuário vence).
        (c, name, sig)
            if thread_local_supported(name, sig)
                && ((name == "<init>"
                    && (mref_class == THREAD_LOCAL || mref_class == INHERITABLE_TL))
                    || (name != "<init>"
                        && (c == THREAD_LOCAL || vm.cp.is_subtype(recv_class, THREAD_LOCAL))
                        && vm.cp.resolve_method(recv_class, name, sig).is_none())) =>
        {
            thread_local_intrinsic(vm, recv, recv_class, name, args)
        }
        // M8 (34º gap real): array.clone() — arrays são Cloneable (JLS 10.7)
        // e o clone é uma SHALLOW COPY com o mesmo descritor/ElemKind. É o
        // rastro clássico de `values()`/`$VALUES.clone()` de enums (ex.:
        // androidx Lifecycle$Event): o method ref declara o TIPO DO ARRAY
        // (`[L...;`), não Enum. Enum.clone segue regra própria (CNSE) acima.
        (c, name, sig)
            if c.starts_with('[') && (name, sig) == ("clone", "()Ljava/lang/Object;") =>
        {
            let (elem, elems, elem_class) = match vm.heap.get(recv)? {
                crate::heap::HeapObj::Array {
                    elem,
                    elems,
                    elem_class,
                } => (*elem, elems.clone(), elem_class.clone()),
                // receiver não-array com method ref de array é ilegal — mas
                // não é daqui: deixa o fluxo seguir para o erro de resolução.
                _ => return Ok(None),
            };
            let dst = vm.heap.alloc_array(elem, elems.len(), &elem_class)?;
            vm.heap.array_elems_mut(dst)?.extend(elems);
            Ok(Some(Value::Obj(dst)))
        }
        // ServiceLoader (M8, 45º gap): iterator() instancia os providers
        // descobertos em META-INF/services (ver service_loader_intrinsic).
        (c, name, sig) if c == SERVICE_LOADER && service_loader_supported(name, sig) => {
            service_loader_intrinsic(vm, recv)
        }
        // Enumeration host (M8): cursor legado ≡ Iterator (nomes JDK 1.0).
        (c, name, sig) if c == ENUMERATION && enumeration_supported(name, sig) => {
            enumeration_intrinsic(vm, recv, name)
        }
        // iterator() de List/Set host (incl. views de Map) — M8
        (c, name, sig)
            if (c == ARRAY_LIST
                || c == LINKED_LIST
                || c == COW_LIST
                || c == VECTOR
                || c == STACK
                || c == COW_SET
                || c == VIEW_SET
                || c == LINKED_SET
                || c == SINGLETON_LIST
                || c == UNMODIFIABLE_SET
                || c == ARRAY_DEQUE)
                && name == "iterator"
                && sig == "()Ljava/util/Iterator;" =>
        {
            let elems = list_elems(vm, recv)?.clone();
            let it = vm.heap.alloc_instance(ITERATOR.to_string(), vec![])?;
            vm.fw
                .objects
                .insert(it, crate::framework::HostObj::Iter { elems, pos: 0 });
            if !matches!(c, COW_LIST | COW_SET | SINGLETON_LIST) {
                crate::jiterator::bind(vm, it, recv)?;
            }
            Ok(Some(Value::Obj(it)))
        }
        // Iterator host: deterministic snapshot traversal, bound removal writes through
        (c, name, sig) if c == ITERATOR && iterator_supported(name, sig) => {
            iterator_intrinsic(vm, recv, name)
        }
        (MAP_ENTRY | SIMPLE_ENTRY | IMMUTABLE_ENTRY, name, sig) => {
            entry_intrinsic(vm, recv, name, sig, args)
        }

        (SB, "<init>", "()V") => {
            let buf = vm.heap.alloc_string(String::new())?;
            crate::err::put_field_result(vm.heap.put_field(recv, "buf", Value::Obj(buf)))?;
            Ok(Some(Value::Null))
        }
        (SB, "<init>", "(Ljava/lang/String;)V") => {
            let s = string_arg(vm, &args[0])?;
            let buf = vm.heap.alloc_string(s)?;
            crate::err::put_field_result(vm.heap.put_field(recv, "buf", Value::Obj(buf)))?;
            Ok(Some(Value::Null))
        }
        (SB, "append", "(I)Ljava/lang/StringBuilder;") => {
            sb_append(vm, recv, &args[0].as_int()?.to_string())?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(J)Ljava/lang/StringBuilder;") => {
            sb_append(vm, recv, &args[0].as_long()?.to_string())?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(Z)Ljava/lang/StringBuilder;") => {
            sb_append(vm, recv, &(args[0].as_int()? != 0).to_string())?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(C)Ljava/lang/StringBuilder;") => {
            let c = char::from_u32(args[0].as_int()? as u32).unwrap_or('\u{FFFD}');
            sb_append(vm, recv, &c.to_string())?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(F)Ljava/lang/StringBuilder;") => {
            sb_append(vm, recv, &repr::java_float(args[0].as_float()?))?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(D)Ljava/lang/StringBuilder;") => {
            sb_append(vm, recv, &repr::java_double(args[0].as_double()?))?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;") => {
            // issue #27: Java apendeja o literal "null" (não NPE) — StringBuilder.append((String)null)
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(_) => string_arg(vm, &args[0])?,
            };
            sb_append(vm, recv, &s)?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "append", "(Ljava/lang/Object;)Ljava/lang/StringBuilder;") => {
            // issues #43/#48: append(Object) — null → "null"; String → conteúdo;
            // boxes → valor; toString do usuário EXECUTA (antes caía no default)
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(r) => object_to_string(vm, r)?,
            };
            sb_append(vm, recv, &s)?;
            Ok(Some(Value::Obj(recv)))
        }
        (SB, "toString", "()Ljava/lang/String;") => {
            let s = sb_buf(vm, recv)?;
            let out = vm.heap.alloc_string(s)?;
            Ok(Some(Value::Obj(out)))
        }
        (SB, "length", "()I") => {
            let s = sb_buf(vm, recv)?;
            Ok(Some(Value::Int(s.encode_utf16().count() as i32)))
        }

        (STRING, "<init>", "([CII)V") => {
            let array = args[0].as_ref()?.ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "String char array null",
                ))
            })?;
            let chars: Vec<u16> = vm
                .heap
                .as_array_elems(array)?
                .0
                .iter()
                .map(|v| v.as_int().unwrap_or(0) as u16)
                .collect();
            let start = args[1].as_int()?;
            let count = args[2].as_int()?;
            if start < 0
                || count < 0
                || (start as usize).saturating_add(count as usize) > chars.len()
            {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/StringIndexOutOfBoundsException;",
                    format!("offset {start}, count {count}, length {}", chars.len()),
                )));
            }
            let text = String::from_utf16_lossy(&chars[start as usize..(start + count) as usize]);
            vm.heap
                .initialize_string(recv, text)
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Null))
        }
        (STRING, "<init>", "([C)V") => {
            let array = args[0].as_ref()?.ok_or_else(|| {
                VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "String char array null",
                ))
            })?;
            let chars: Vec<u16> = vm
                .heap
                .as_array_elems(array)?
                .0
                .iter()
                .map(|v| v.as_int().unwrap_or(0) as u16)
                .collect();
            vm.heap
                .initialize_string(recv, String::from_utf16_lossy(&chars))
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Null))
        }
        (STRING, "<init>", "(Ljava/lang/String;)V") => {
            let text = string_arg(vm, &args[0])?;
            vm.heap
                .initialize_string(recv, text)
                .map_err(crate::err::oom_throwable)?;
            Ok(Some(Value::Null))
        }
        (STRING, "length", "()I") => string_length(vm, recv),
        (STRING, "isEmpty", "()Z") => {
            let s = vm.heap.as_str(recv)?;
            Ok(Some(Value::Int(s.is_empty() as i32)))
        }
        (STRING, "getChars", "(II[CI)V") => {
            let source: Vec<u16> = vm.heap.as_str(recv)?.encode_utf16().collect();
            let start = args[0].as_int()?;
            let end = args[1].as_int()?;
            let Some(destination) = args[2].as_ref()? else {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/NullPointerException;",
                    "String.getChars destination null",
                )));
            };
            let destination_start = args[3].as_int()?;
            if start < 0 || end < start || end as usize > source.len() {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/StringIndexOutOfBoundsException;",
                    format!("start {start}, end {end}, length {}", source.len()),
                )));
            }
            let count = (end - start) as usize;
            let dest_len = vm.heap.as_array_elems(destination)?.0.len();
            if destination_start < 0 || destination_start as usize + count > dest_len {
                return Err(VmExit::Exception(Throwable::new(
                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                    format!("destination index {destination_start}, length {dest_len}"),
                )));
            }
            let dest = vm.heap.array_elems_mut(destination)?;
            for (offset, ch) in source[start as usize..end as usize].iter().enumerate() {
                dest[destination_start as usize + offset] = Value::Int(*ch as i32);
            }
            Ok(Some(Value::Null))
        }
        (STRING, "charAt", "(I)C") => string_char_at(vm, recv, args),
        (STRING, "hashCode", "()I") => {
            // algoritmo especificado em java.lang.String.hashCode (unidades UTF-16)
            let s = vm.heap.as_str(recv)?;
            let mut h: i32 = 0;
            for u in s.encode_utf16() {
                h = h.wrapping_mul(31).wrapping_add(u as i32);
            }
            Ok(Some(Value::Int(h)))
        }
        (STRING, "equals", "(Ljava/lang/Object;)Z") => {
            let other = args[0].as_ref()?;
            let v = match other {
                None => false,
                Some(r) => match vm.heap.get(r) {
                    Ok(HeapObj::Str(s)) => vm.heap.as_str(recv)? == s,
                    _ => false,
                },
            };
            Ok(Some(Value::Int(v as i32)))
        }
        (STRING, "concat", "(Ljava/lang/String;)Ljava/lang/String;") => {
            let a = vm.heap.as_str(recv)?.to_string();
            let b = string_arg(vm, &args[0])?;
            let out = vm.heap.alloc_string(format!("{a}{b}"))?;
            Ok(Some(Value::Obj(out)))
        }
        (STRING, "substring", "(I)Ljava/lang/String;") => {
            substring(vm, recv, args[0].as_int()?, None)
        }
        (STRING, "substring", "(II)Ljava/lang/String;") => {
            substring(vm, recv, args[0].as_int()?, Some(args[1].as_int()?))
        }
        // issue #27: cobre usados rotineiramente por d8/código real
        (STRING, "indexOf", "(Ljava/lang/String;)I") => {
            let hay = vm.heap.as_str(recv)?.to_string();
            let needle = string_arg(vm, &args[0])?;
            // índice em unidades UTF-16 (semântica Java)
            Ok(Some(Value::Int(match hay.find(&needle) {
                Some(byte_pos) => hay[..byte_pos].encode_utf16().count() as i32,
                None => -1,
            })))
        }
        (STRING, "startsWith", "(Ljava/lang/String;)Z") => {
            let hay = vm.heap.as_str(recv)?.to_string();
            let needle = string_arg(vm, &args[0])?;
            Ok(Some(Value::Int(hay.starts_with(&needle) as i32)))
        }
        (STRING, "endsWith", "(Ljava/lang/String;)Z") => {
            let hay = vm.heap.as_str(recv)?.to_string();
            let needle = string_arg(vm, &args[0])?;
            Ok(Some(Value::Int(hay.ends_with(&needle) as i32)))
        }
        (STRING, "replace", "(CC)Ljava/lang/String;") => {
            let hay = vm.heap.as_str(recv)?.to_string();
            let from = char::from_u32(args[0].as_int()? as u32).unwrap_or('\u{FFFD}');
            let to = char::from_u32(args[1].as_int()? as u32).unwrap_or('\u{FFFD}');
            let out = hay.replace(from, &to.to_string());
            Ok(Some(Value::Obj(alloc_string(vm, out)?)))
        }

        // exceções construídas por `new` no bytecode do usuário
        ("Ljava/lang/Throwable;", "<init>", "()V") | (_, "<init>", "()V")
            if is_throwable_class(vm, recv_class) =>
        {
            Ok(Some(Value::Null))
        }
        ("Ljava/lang/Throwable;", "<init>", "(Ljava/lang/String;)V")
        | (_, "<init>", "(Ljava/lang/String;)V")
            if is_throwable_class(vm, recv_class) =>
        {
            let msg = match args[0].as_ref()? {
                None => Value::Null,
                Some(_) => Value::Obj(vm.heap.alloc_string(string_arg(vm, &args[0])?)?),
            };
            crate::err::put_field_result(vm.heap.put_field(recv, "message", msg))?;
            Ok(Some(Value::Null))
        }
        (_, "getMessage", "()Ljava/lang/String;")
            if is_throwable_class(vm, recv_class)
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            Ok(Some(
                vm.heap.get_field(recv, "message").unwrap_or(Value::Null),
            ))
        }
        (_, "getLocalizedMessage", "()Ljava/lang/String;")
            if is_throwable_class(vm, recv_class)
                && vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            Ok(Some(
                match throwable_localized_message(vm, recv_class, recv)? {
                    Some(message) => Value::Obj(alloc_string(vm, message)?),
                    None => Value::Null,
                },
            ))
        }

        // issue #27: unboxing (contraparte do valueOf que d8 emite)
        (INTEGER, "intValue", "()I") => {
            let v = vm.heap.get_field(recv, "value")?;
            Ok(Some(Value::Int(v.as_int()?)))
        }
        (LONG, "longValue", "()J") => {
            let v = vm.heap.get_field(recv, "value")?;
            Ok(Some(Value::Long(v.as_long()?)))
        }
        // issue #43: equals/hashCode POR VALOR para as boxes — sem isto,
        // Integer(1000).equals(Integer(1000)) caía no fallback de identidade
        // de Object e dava false (List.contains/Map/Objects.equals errados).
        // Cross-type: Integer(1).equals(Long(1)) = false (spec de Integer.equals).
        (INTEGER, "equals", "(Ljava/lang/Object;)Z") => {
            let mine = vm.heap.get_field(recv, "value")?.as_int()?;
            let v = match args[0].as_ref()? {
                Some(r) => {
                    vm.heap.class_of(r)? == INTEGER
                        && vm.heap.get_field(r, "value")?.as_int()? == mine
                }
                None => false,
            };
            Ok(Some(Value::Int(v as i32)))
        }
        (LONG, "equals", "(Ljava/lang/Object;)Z") => {
            let mine = vm.heap.get_field(recv, "value")?.as_long()?;
            let v = match args[0].as_ref()? {
                Some(r) => {
                    vm.heap.class_of(r)? == LONG
                        && vm.heap.get_field(r, "value")?.as_long()? == mine
                }
                None => false,
            };
            Ok(Some(Value::Int(v as i32)))
        }
        (INTEGER, "hashCode", "()I") => Ok(Some(Value::Int(
            vm.heap.get_field(recv, "value")?.as_int()?,
        ))),
        (LONG, "hashCode", "()I") => {
            // spec Long.hashCode: (int)(value ^ (value >>> 32))
            let v = vm.heap.get_field(recv, "value")?.as_long()? as u64;
            Ok(Some(Value::Int((v ^ (v >> 32)) as i32)))
        }
        // issues #43/#48: System.out/.err — println/print sobre o PrintStream
        // embutido (objeto alocado pelo sget de System.out; interp.rs). PrintStream
        // nunca lança — falha de E/S é engolida (host_print).
        (PRINTSTREAM, "println", "()V") => {
            host_print(vm, ps_fd(vm, recv)?, "\n");
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(I)V") => {
            let s = format!("{}\n", args[0].as_int()?);
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(J)V") => {
            let s = format!("{}\n", args[0].as_long()?);
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(Z)V") => {
            let s = format!("{}\n", args[0].as_int()? != 0);
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(C)V") => {
            let c = char::from_u32(args[0].as_int()? as u32).unwrap_or('\u{FFFD}');
            let s = format!("{c}\n");
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(Ljava/lang/String;)V") => {
            let mut s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(_) => string_arg(vm, &args[0])?,
            };
            s.push('\n');
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "println", "(Ljava/lang/Object;)V") => {
            let mut s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(r) => object_to_string(vm, r)?,
            };
            s.push('\n');
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(Ljava/lang/String;)V") => {
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(_) => string_arg(vm, &args[0])?,
            };
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(Ljava/lang/Object;)V") => {
            let s = match args[0].as_ref()? {
                None => "null".to_string(),
                Some(r) => object_to_string(vm, r)?,
            };
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(I)V") => {
            let s = args[0].as_int()?.to_string();
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(J)V") => {
            let s = args[0].as_long()?.to_string();
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(Z)V") => {
            let s = (args[0].as_int()? != 0).to_string();
            host_print(vm, ps_fd(vm, recv)?, &s);
            Ok(Some(Value::Null))
        }
        (PRINTSTREAM, "print", "(C)V") => {
            let c = char::from_u32(args[0].as_int()? as u32).unwrap_or('\u{FFFD}');
            host_print(vm, ps_fd(vm, recv)?, &c.to_string());
            Ok(Some(Value::Null))
        }
        (INTEGER, "toString", "()Ljava/lang/String;") => {
            let v = vm.heap.get_field(recv, "value")?;
            Ok(Some(Value::Obj(alloc_string(vm, v.as_int()?.to_string())?)))
        }
        (LONG, "toString", "()Ljava/lang/String;") => {
            let v = vm.heap.get_field(recv, "value")?;
            Ok(Some(Value::Obj(alloc_string(
                vm,
                v.as_long()?.to_string(),
            )?)))
        }
        (STRING, "toString", "()Ljava/lang/String;") => {
            // toString de String retorna a própria string (antes do fallback
            // de identidade de Object, que seria errado aqui)
            let s = vm.heap.as_str(recv)?.to_string();
            Ok(Some(Value::Obj(alloc_string(vm, s)?)))
        }

        // issue #27: métodos de Object para classes de usuário — o dispatch
        // antigo morria com NOT_FOUND em java/lang/Object. Verifica primeiro
        // se a classe do usuário NÃO declara o método (aí usa a identidade;
        // se declara, cai no dispatch DEX normal)
        (_, "equals", "(Ljava/lang/Object;)Z")
        | (_, "hashCode", "()I")
        | (_, "toString", "()Ljava/lang/String;")
            if vm.cp.resolve_method(recv_class, name, sig).is_none() =>
        {
            match (name, sig) {
                ("equals", "(Ljava/lang/Object;)Z") => {
                    let other = args[0].as_ref()?;
                    Ok(Some(Value::Int((other == Some(recv)) as i32)))
                }
                ("hashCode", "()I") => Ok(Some(Value::Int(recv as i32))),
                ("toString", "()Ljava/lang/String;") => {
                    let text = if is_throwable_class(vm, recv_class) {
                        throwable_to_string(vm, recv_class, recv)?
                    } else {
                        default_to_string(recv_class, recv)
                    };
                    Ok(Some(Value::Obj(alloc_string(vm, text)?)))
                }
                _ => Ok(None),
            }
        }

        _ => Ok(None),
    }
}

/// fd embutido no objeto PrintStream (1 = stdout, 2 = stderr).
fn ps_fd(vm: &Engine, recv: crate::heap::ObjRef) -> Result<i32, VmExit> {
    Ok(vm.heap.get_field(recv, "fd")?.as_int()?)
}

/// toString default da JVM: `Classe@hash` (hex da identidade).
pub(crate) fn default_to_string(class_desc: &str, r: crate::heap::ObjRef) -> String {
    // Só o `L` inicial do descritor: `trim_start_matches` apagaria `LLogger;`.
    let name = class_desc
        .strip_prefix('L')
        .unwrap_or(class_desc)
        .trim_end_matches(';')
        .replace('/', ".");
    format!("{name}@{r:x}")
}

/// Java's `Throwable.toString()`: binary class name, followed by the localized
/// message when present. A DEX override of `getLocalizedMessage` is real app
/// code and must not be bypassed by the host fallback.
fn throwable_to_string(
    vm: &mut Engine,
    class: &str,
    recv: crate::heap::ObjRef,
) -> Result<String, VmExit> {
    let class_name = class
        .strip_prefix('L')
        .unwrap_or(class)
        .trim_end_matches(';')
        .replace('/', ".");
    Ok(match throwable_localized_message(vm, class, recv)? {
        Some(message) => format!("{class_name}: {message}"),
        None => class_name,
    })
}

/// Implements `Throwable.getLocalizedMessage()`: dispatch an app override,
/// otherwise inherit the base implementation's virtual call to `getMessage()`.
fn throwable_localized_message(
    vm: &mut Engine,
    class: &str,
    recv: crate::heap::ObjRef,
) -> Result<Option<String>, VmExit> {
    let sig = "()Ljava/lang/String;";
    let (name, dex_method) = match vm.cp.resolve_method(class, "getLocalizedMessage", sig) {
        Some(method) => ("getLocalizedMessage", Some(method)),
        None => ("getMessage", vm.cp.resolve_method(class, "getMessage", sig)),
    };
    if let Some((dex_idx, def, method)) = dex_method {
        return match vm.call(dex_idx, def, &method, vec![Value::Obj(recv)])? {
            Value::Obj(text) => Ok(Some(vm.heap.as_str(text)?.to_string())),
            Value::Null => Ok(None),
            _ => Err(crate::err::vm_error(
                "INVALID_FORMAT",
                format!("{class}->{name}() retornou não-string"),
            )
            .into()),
        };
    }
    match vm.heap.get_field(recv, "message") {
        Ok(Value::Obj(text)) => Ok(Some(vm.heap.as_str(text)?.to_string())),
        _ => Ok(None),
    }
}

pub(crate) fn is_throwable_class(vm: &Engine, class: &str) -> bool {
    vm.cp.is_subtype(class, "Ljava/lang/Throwable;")
}

fn substring(
    vm: &mut Engine,
    recv: crate::heap::ObjRef,
    start: i32,
    end: Option<i32>,
) -> Result<Option<Value>, VmExit> {
    let s = vm.heap.as_str(recv)?.to_string();
    let units: Vec<u16> = s.encode_utf16().collect();
    let e = end.unwrap_or(units.len() as i32);
    if start < 0 || e > units.len() as i32 || start > e {
        return Err(exception(
            vm,
            "Ljava/lang/StringIndexOutOfBoundsException;",
            format!("begin {start}, end {e}, length {}", units.len()),
        )
        .into());
    }
    let sub: String = String::from_utf16_lossy(&units[start as usize..e as usize]);
    Ok(Some(Value::Obj(vm.heap.alloc_string(sub)?)))
}

fn sb_buf(vm: &Engine, recv: crate::heap::ObjRef) -> Result<String, VmExit> {
    match vm.heap.get_field(recv, "buf")? {
        Value::Obj(r) => Ok(vm.heap.as_str(r)?.to_string()),
        _ => Err(crate::err::vm_error("INVALID_FORMAT", "StringBuilder sem buffer").into()),
    }
}

fn sb_append(vm: &mut Engine, recv: crate::heap::ObjRef, s: &str) -> Result<(), VmExit> {
    let mut buf = sb_buf(vm, recv)?;
    buf.push_str(s);
    let r = vm.heap.alloc_string(buf)?;
    crate::err::put_field_result(vm.heap.put_field(recv, "buf", Value::Obj(r)))
}

pub fn alloc_string(vm: &mut Engine, s: String) -> Result<crate::heap::ObjRef, VmExit> {
    vm.heap.alloc_string(s).map_err(|oom| {
        // issue #37: OOM de string também é OutOfMemoryError capturável
        VmExit::Exception(Throwable::new(
            "Ljava/lang/OutOfMemoryError;",
            format!(
                "alocação de {} bytes excede o heap de {} bytes",
                oom.requested, oom.budget
            ),
        ))
    })
}

pub fn string_arg(vm: &Engine, v: &Value) -> Result<String, VmExit> {
    match v.as_ref()? {
        None => Err(VmExit::Exception(Throwable::new(
            "Ljava/lang/NullPointerException;",
            "argumento String é null",
        ))),
        Some(r) => Ok(vm.heap.as_str(r)?.to_string()),
    }
}

pub fn exception(vm: &mut Engine, class: &str, message: String) -> Throwable {
    // melhor esforço para materializar; se o heap estourar, devolve sem objeto
    match vm.vm_exception(class, &message) {
        Ok(t) => t,
        Err(_) => Throwable::new(class, message),
    }
}

fn parse_int(s: &str) -> Result<i32, String> {
    parse_long(s)?
        .try_into()
        .map_err(|_| format!("For input string: \"{s}\""))
}

fn parse_long(s: &str) -> Result<i64, String> {
    let (neg, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("For input string: \"{s}\""));
    }
    let mut acc: i64 = 0;
    for b in digits.bytes() {
        acc = acc
            .checked_mul(10)
            .and_then(|v| {
                if neg {
                    v.checked_sub((b - b'0') as i64)
                } else {
                    v.checked_add((b - b'0') as i64)
                }
            })
            .ok_or_else(|| format!("For input string: \"{s}\""))?;
    }
    Ok(acc)
}

/// min/max/pow do Java: NaN em qualquer arg → NaN (diferente do Rust, que
/// ignora NaN em min/max); ±0.0 decide por sinal (issue #37 — Rust deixa
/// não-especificado, Java retorna -0.0 no min e +0.0 no max).
fn java_min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            a
        } else {
            b
        } // -0.0 vence no min
    } else {
        a.min(b)
    }
}
fn java_max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() {
            a
        } else {
            b
        } // +0.0 vence no max
    } else {
        a.max(b)
    }
}
fn java_min_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else {
        a.min(b)
    }
}
fn java_max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() {
            a
        } else {
            b
        }
    } else {
        a.max(b)
    }
}

/// Math.round: floor(x + 0.5) com saturação nos limites do tipo (semântica
/// Java — o `as` do Rust já satura, mas NaN → 0 e meio-ponto para cima).
fn java_round_f32(v: f32) -> i32 {
    if v.is_nan() {
        0
    } else {
        (v + 0.5).floor() as i32
    }
}
fn java_round_f64(v: f64) -> i64 {
    if v.is_nan() {
        0
    } else {
        (v + 0.5).floor() as i64
    }
}
fn java_pow(a: f64, b: f64) -> f64 {
    // Java Math.pow casos especiais mínimos cobertos por pow do Rust
    a.powf(b)
}

/// Native loading is never silently ignored, including in minimal builds.
pub(crate) fn call_native_loader(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    vm.with_host_roots(|vm| call_native_loader_rooted(vm, class, name, sig, args))
}

fn call_native_loader_rooted(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if class != "Ljava/lang/System;"
        || !matches!(name, "loadLibrary" | "load")
        || sig != "(Ljava/lang/String;)V"
    {
        return Ok(None);
    }
    let name = match args.first() {
        Some(Value::Obj(r)) => vm.heap.as_str(*r)?.to_string(),
        _ => {
            return Err(crate::err::Throwable::new(
                "Ljava/lang/NullPointerException;",
                "native library name",
            )
            .into())
        }
    };
    #[cfg(feature = "native")]
    {
        crate::native::load(vm, &name)?;
        Ok(Some(Value::Null))
    }
    #[cfg(not(feature = "native"))]
    {
        let _ = name;
        Err(crate::err::Throwable::new(
            "Ljava/lang/UnsatisfiedLinkError;",
            "LANG-02 disabled: rebuild with --features native",
        )
        .into())
    }
}

/// Entries of any `java.util.Map` (host or DEX) via the interface contract:
/// `entrySet().iterator()`, then `getKey`/`getValue` on each entry, all
/// through virtual dispatch.
fn map_entries_via_iteration(
    vm: &mut Engine,
    map: crate::heap::ObjRef,
) -> Result<Vec<(Value, Value)>, VmExit> {
    let set = vm.invoke_instance(map, "entrySet", "()Ljava/util/Set;", &[])?;
    let Value::Obj(set) = set else {
        return Ok(Vec::new());
    };
    let it = vm.invoke_instance(set, "iterator", "()Ljava/util/Iterator;", &[])?;
    let Value::Obj(it) = it else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    while vm.invoke_instance(it, "hasNext", "()Z", &[])?.as_int()? != 0 {
        let e = vm.invoke_instance(it, "next", "()Ljava/lang/Object;", &[])?;
        let Value::Obj(e) = e else { continue };
        let k = vm.invoke_instance(e, "getKey", "()Ljava/lang/Object;", &[])?;
        let v = vm.invoke_instance(e, "getValue", "()Ljava/lang/Object;", &[])?;
        out.push((k, v));
    }
    Ok(out)
}

/// Java charAt addresses UTF-16 units, including either half of a surrogate
/// pair. An ASCII prefix maps byte positions directly; the general path is
/// an allocation-free UTF-16 iterator, not a Unicode-scalar approximation.
fn utf16_unit_at(s: &str, index: usize) -> Option<u16> {
    if index < s.len() && s.as_bytes()[..=index].is_ascii() {
        Some(u16::from(s.as_bytes()[index]))
    } else if s.len() < 64 {
        s.encode_utf16().nth(index)
    } else {
        utf16_units_cached(s, index)
    }
}

thread_local! {
    /// Último texto longo com prefixo não-ASCII e suas unidades UTF-16. Um
    /// laço `charAt(i)` sobre a mesma string deixa de decodificar do início a
    /// cada chamada. A chave é o próprio conteúdo (comparação exata), então
    /// nunca há resposta de outra string.
    static UTF16_LAST: std::cell::RefCell<Option<(String, Vec<u16>)>> =
        const { std::cell::RefCell::new(None) };
}

fn utf16_units_cached(s: &str, index: usize) -> Option<u16> {
    UTF16_LAST.with(|cell| {
        let mut slot = cell.borrow_mut();
        let hit = matches!(slot.as_ref(), Some((src, _)) if src == s);
        if !hit {
            *slot = Some((s.to_string(), s.encode_utf16().collect()));
        }
        slot.as_ref()
            .and_then(|(_, units)| units.get(index).copied())
    })
}

#[cfg(test)]
mod utf16_optimization_tests {
    use super::*;

    #[test]
    fn long_text_char_at_cache_matches_reference_and_tracks_string_changes() {
        let a: String = "ação 🌳 Ω ".repeat(40);
        let b: String = "abc".repeat(40);
        let ra: Vec<u16> = a.encode_utf16().collect();
        let rb: Vec<u16> = b.encode_utf16().collect();
        for index in (0..ra.len() + 2).chain([usize::MAX]) {
            assert_eq!(
                utf16_unit_at(&a, index),
                ra.get(index).copied(),
                "a {index}"
            );
            assert_eq!(
                utf16_unit_at(&b, index),
                rb.get(index).copied(),
                "b {index}"
            );
            assert_eq!(
                utf16_unit_at(&a, index),
                ra.get(index).copied(),
                "a again {index}"
            );
        }
    }

    #[test]
    fn allocation_free_char_at_matches_all_utf16_units_and_invalid_indices() {
        for text in [
            "",
            "ascii",
            "a🌳b",
            "αβ",
            "e\u{301}",
            "\0a\r\n",
            "𝄞漢字",
            "�",
            "ASCII followed by 🌳",
        ] {
            let reference: Vec<u16> = text.encode_utf16().collect();
            for index in (0..reference.len() + 2).chain([usize::MAX]) {
                assert_eq!(
                    utf16_unit_at(text, index),
                    reference.get(index).copied(),
                    "{text:?} {index}"
                );
            }
        }
    }

    #[test]
    fn allocation_free_char_at_differential_unicode_sequences() {
        let mut state = 0x7300_1020_2026u64;
        for _ in 0..2048 {
            let mut text = String::new();
            for _ in 0..48 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let value = if state.is_multiple_of(3) {
                    (state % 128) as u32
                } else {
                    (state % 0x110000) as u32
                };
                text.push(char::from_u32(value).unwrap_or('�'));
            }
            let reference: Vec<u16> = text.encode_utf16().collect();
            for index in 0..=reference.len() {
                assert_eq!(utf16_unit_at(&text, index), reference.get(index).copied());
            }
        }
    }
}

#[cfg(test)]
mod collection_ctor_tests {
    use super::*;

    fn new_obj(vm: &mut Engine, class: &str) -> crate::heap::ObjRef {
        vm.heap
            .alloc_instance(class.to_string(), Vec::new())
            .unwrap()
    }

    #[test]
    fn concurrent_hash_map_three_arg_ctor_validates_like_the_jdk() {
        let mut vm = Engine::new(vec![], Default::default());
        let m = new_obj(&mut vm, CONCURRENT_MAP);
        let ok = call_instance_intrinsic(
            &mut vm,
            CONCURRENT_MAP,
            "<init>",
            "(IFI)V",
            m,
            &[Value::Int(16), Value::Float(0.75), Value::Int(4)],
        );
        assert!(matches!(ok, Ok(Some(_))), "{ok:?}");
        for bad in [
            [Value::Int(-1), Value::Float(0.75), Value::Int(1)],
            [Value::Int(16), Value::Float(0.0), Value::Int(1)],
            [Value::Int(16), Value::Float(0.75), Value::Int(0)],
        ] {
            let m2 = new_obj(&mut vm, CONCURRENT_MAP);
            let r = call_instance_intrinsic(&mut vm, CONCURRENT_MAP, "<init>", "(IFI)V", m2, &bad);
            assert!(matches!(r, Err(VmExit::Exception(_))), "{bad:?} -> {r:?}");
        }
    }

    #[test]
    fn linked_list_deque_ops_accept_null_but_array_deque_rejects_it() {
        let mut vm = Engine::new(vec![], Default::default());
        let ll = new_obj(&mut vm, LINKED_LIST);
        call_instance_intrinsic(&mut vm, LINKED_LIST, "<init>", "()V", ll, &[])
            .unwrap()
            .unwrap();
        let add = call_instance_intrinsic(
            &mut vm,
            LINKED_LIST,
            "addFirst",
            "(Ljava/lang/Object;)V",
            ll,
            &[Value::Null],
        );
        assert!(matches!(add, Ok(Some(_))), "{add:?}");
        let got = call_instance_intrinsic(
            &mut vm,
            LINKED_LIST,
            "getFirst",
            "()Ljava/lang/Object;",
            ll,
            &[],
        );
        assert_eq!(got.unwrap(), Some(Value::Null));

        let ad = new_obj(&mut vm, ARRAY_DEQUE);
        call_instance_intrinsic(&mut vm, ARRAY_DEQUE, "<init>", "()V", ad, &[])
            .unwrap()
            .unwrap();
        let r = call_instance_intrinsic(
            &mut vm,
            ARRAY_DEQUE,
            "addFirst",
            "(Ljava/lang/Object;)V",
            ad,
            &[Value::Null],
        );
        assert!(matches!(r, Err(VmExit::Exception(_))), "{r:?}");
    }
}

#[cfg(test)]
mod launch_gap_tests {
    use super::*;

    fn call_class(
        vm: &mut Engine,
        class_obj: crate::heap::ObjRef,
        name: &str,
        sig: &str,
    ) -> Result<Option<Value>, VmExit> {
        call_instance_intrinsic(vm, CLASS, name, sig, class_obj, &[])
    }

    #[test]
    fn get_type_parameters_is_empty_for_non_generic_host_and_primitive_types() {
        let mut vm = Engine::new(vec![], Default::default());
        for desc in ["Ljava/lang/String;", "Ljava/lang/Cloneable;", "[I", "I"] {
            let c = vm.class_object_for(desc).unwrap();
            let got = call_class(
                &mut vm,
                c,
                "getTypeParameters",
                "()[Ljava/lang/reflect/TypeVariable;",
            )
            .unwrap_or_else(|e| panic!("{desc}: {e:?}"))
            .expect("tratado");
            let Value::Obj(arr) = got else {
                panic!("{desc}: esperava array")
            };
            assert_eq!(vm.heap.array_elems_mut(arr).unwrap().len(), 0, "{desc}");
        }
    }

    #[test]
    fn get_type_parameters_of_a_generic_platform_class_is_a_structured_gap_not_empty() {
        // `java.util.List` é genérica: devolver array vazio seria falsear o metadado.
        let mut vm = Engine::new(vec![], Default::default());
        let c = vm.class_object_for("Ljava/util/List;").unwrap();
        match call_class(
            &mut vm,
            c,
            "getTypeParameters",
            "()[Ljava/lang/reflect/TypeVariable;",
        ) {
            Err(VmExit::Error(e)) => assert_eq!(e.code, "NOT_IMPLEMENTED", "{e:?}"),
            other => panic!("esperava NOT_IMPLEMENTED, veio {other:?}"),
        }
    }

    fn assertion_message(vm: &mut Engine, e: crate::heap::ObjRef) -> String {
        let got = call_instance_intrinsic(
            vm,
            "Ljava/lang/AssertionError;",
            "getMessage",
            "()Ljava/lang/String;",
            e,
            &[],
        )
        .unwrap()
        .expect("getMessage tratado");
        match got {
            Value::Obj(s) => vm.heap.as_str(s).unwrap().to_string(),
            other => panic!("mensagem não é String: {other:?}"),
        }
    }

    #[test]
    fn assertion_error_detail_object_becomes_the_message_like_string_valueof() {
        let mut vm = Engine::new(vec![], Default::default());
        let e = vm
            .heap
            .alloc_instance("Ljava/lang/AssertionError;".to_string(), Vec::new())
            .unwrap();
        let text = alloc_string(&mut vm, "detalhe".to_string()).unwrap();
        call_instance_intrinsic(
            &mut vm,
            "Ljava/lang/AssertionError;",
            "<init>",
            "(Ljava/lang/Object;)V",
            e,
            &[Value::Obj(text)],
        )
        .unwrap()
        .expect("tratado");
        assert_eq!(assertion_message(&mut vm, e), "detalhe");

        let n = vm
            .heap
            .alloc_instance("Ljava/lang/AssertionError;".to_string(), Vec::new())
            .unwrap();
        call_instance_intrinsic(
            &mut vm,
            "Ljava/lang/AssertionError;",
            "<init>",
            "(Ljava/lang/Object;)V",
            n,
            &[Value::Null],
        )
        .unwrap()
        .expect("tratado");
        assert_eq!(assertion_message(&mut vm, n), "null");
    }
}

/// `Field.get` devolve Object: primitivo vem boxado conforme o tipo declarado do
/// campo (`I` -> Integer…). Sem isso, `instanceof`/`checkcast` no app falham
/// (ex.: `DebugMetadataKt.getLabel` do Kotlin, ciclo 66).
fn box_field_value(vm: &mut Engine, field_type: &str, v: Value) -> Result<Value, VmExit> {
    let wrapper = match field_type {
        "I" => Some("Ljava/lang/Integer;"),
        "J" => Some("Ljava/lang/Long;"),
        "Z" => Some("Ljava/lang/Boolean;"),
        "F" => Some("Ljava/lang/Float;"),
        "D" => Some("Ljava/lang/Double;"),
        "S" => Some("Ljava/lang/Short;"),
        "B" => Some("Ljava/lang/Byte;"),
        "C" => Some("Ljava/lang/Character;"),
        _ => None,
    };
    Ok(match (wrapper, &v) {
        (Some(w), Value::Int(_) | Value::Long(_) | Value::Float(_) | Value::Double(_)) => {
            Value::Obj(crate::boxes::box_value(vm, w, v)?)
        }
        _ => v,
    })
}
