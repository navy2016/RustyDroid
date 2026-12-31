//! Iterator removal and weak-key map regression contracts.
use rd_vm::err::VmExit;
use rd_vm::heap::ElemKind;
use rd_vm::{Engine, Value, VmConfig};

fn obj(e: &mut Engine, class: &str) -> u32 {
    e.heap.alloc_instance(class.into(), vec![]).unwrap()
}
fn call(e: &mut Engine, r: u32, n: &str, sig: &str, args: &[Value]) -> Value {
    e.invoke_instance(r, n, sig, args).unwrap()
}
fn reference(v: Value) -> u32 {
    if let Value::Obj(r) = v {
        r
    } else {
        panic!("{v:?}")
    }
}
fn exception(e: &mut Engine, r: u32, expected: &str) {
    match e.invoke_instance(r, "remove", "()V", &[]) {
        Err(VmExit::Exception(t)) => assert_eq!(t.class, expected),
        other => panic!("{other:?}"),
    }
}

#[test]
fn iterator_remove_updates_source_and_cursor() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let list = obj(&mut e, "Ljava/util/ArrayList;");
    call(&mut e, list, "<init>", "()V", &[]);
    for i in [1, 1, 2] {
        call(
            &mut e,
            list,
            "add",
            "(Ljava/lang/Object;)Z",
            &[Value::Int(i)],
        );
    }
    let it = reference(call(
        &mut e,
        list,
        "iterator",
        "()Ljava/util/Iterator;",
        &[],
    ));
    exception(&mut e, it, "Ljava/lang/IllegalStateException;");
    assert_eq!(
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]),
        Value::Int(1)
    );
    call(&mut e, it, "remove", "()V", &[]);
    exception(&mut e, it, "Ljava/lang/IllegalStateException;");
    assert_eq!(call(&mut e, list, "size", "()I", &[]), Value::Int(2));
    assert_eq!(
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]),
        Value::Int(1)
    );
    call(&mut e, it, "remove", "()V", &[]);
    assert_eq!(
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]),
        Value::Int(2)
    );
    call(&mut e, it, "remove", "()V", &[]);
    assert_eq!(call(&mut e, list, "size", "()I", &[]), Value::Int(0));
    assert_eq!(call(&mut e, it, "hasNext", "()Z", &[]), Value::Int(0));
}

#[test]
fn list_iterator_previous_remove_does_not_skip() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let list = obj(&mut e, "Ljava/util/ArrayList;");
    call(&mut e, list, "<init>", "()V", &[]);
    for i in 0..3 {
        call(
            &mut e,
            list,
            "add",
            "(Ljava/lang/Object;)Z",
            &[Value::Int(i)],
        );
    }
    let it = reference(call(
        &mut e,
        list,
        "listIterator",
        "(I)Ljava/util/ListIterator;",
        &[Value::Int(3)],
    ));
    assert_eq!(
        call(&mut e, it, "previous", "()Ljava/lang/Object;", &[]),
        Value::Int(2)
    );
    call(&mut e, it, "remove", "()V", &[]);
    assert_eq!(call(&mut e, it, "nextIndex", "()I", &[]), Value::Int(2));
    assert_eq!(
        call(&mut e, it, "previous", "()Ljava/lang/Object;", &[]),
        Value::Int(1)
    );
    call(&mut e, it, "remove", "()V", &[]);
    assert_eq!(call(&mut e, list, "size", "()I", &[]), Value::Int(1));
}

#[test]
fn map_view_iterators_remove_the_correct_entry_even_for_duplicate_values() {
    for method in ["keySet", "values", "entrySet"] {
        let mut e = Engine::new(vec![], VmConfig::default());
        let map = obj(&mut e, "Ljava/util/HashMap;");
        call(&mut e, map, "<init>", "()V", &[]);
        for i in 1..=3 {
            call(
                &mut e,
                map,
                "put",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                &[Value::Int(i), Value::Int(9)],
            );
        }
        let sig = if method == "values" {
            "()Ljava/util/Collection;"
        } else {
            "()Ljava/util/Set;"
        };
        let view = reference(call(&mut e, map, method, sig, &[]));
        let it = reference(call(
            &mut e,
            view,
            "iterator",
            "()Ljava/util/Iterator;",
            &[],
        ));
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
        call(&mut e, it, "remove", "()V", &[]);
        assert_eq!(
            call(
                &mut e,
                map,
                "containsKey",
                "(Ljava/lang/Object;)Z",
                &[Value::Int(2)]
            ),
            Value::Int(0)
        );
        assert_eq!(call(&mut e, map, "size", "()I", &[]), Value::Int(2));
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
        call(&mut e, it, "remove", "()V", &[]);
        assert_eq!(call(&mut e, map, "size", "()I", &[]), Value::Int(1));
    }
}

#[test]
fn weak_map_keys_are_weak_but_values_and_null_keys_are_strong() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let map = obj(&mut e, "Ljava/util/WeakHashMap;");
    call(&mut e, map, "<init>", "()V", &[]);
    let dead_key = obj(&mut e, "LKey;");
    let live_key = obj(&mut e, "LKey;");
    let back_key = obj(&mut e, "LKey;");
    let value = obj(&mut e, "LValue;");
    e.heap
        .put_field(value, "key", Value::Obj(back_key))
        .unwrap();
    for (k, v) in [
        (Value::Obj(dead_key), Value::Null),
        (Value::Obj(live_key), Value::Null),
        (Value::Obj(back_key), Value::Obj(value)),
        (Value::Null, Value::Int(77)),
    ] {
        call(
            &mut e,
            map,
            "put",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[k, v],
        );
    }
    e.statics
        .insert(("LRoot;".into(), "map".into()), Value::Obj(map));
    e.statics
        .insert(("LRoot;".into(), "key".into()), Value::Obj(live_key));
    let stats = e.gc();
    assert_eq!(stats.last_cleared_weak_keys, 1);
    assert_eq!(e.heap.class_of(dead_key).unwrap(), rd_vm::gc::FREED_CLASS);
    assert_eq!(call(&mut e, map, "size", "()I", &[]), Value::Int(3));
    assert_eq!(
        call(
            &mut e,
            map,
            "get",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Null]
        ),
        Value::Int(77)
    );
    assert_ne!(e.heap.class_of(back_key).unwrap(), rd_vm::gc::FREED_CLASS);
}

#[test]
fn cow_and_unmodifiable_iterators_still_reject_removal() {
    for class in [
        "Ljava/util/concurrent/CopyOnWriteArrayList;",
        "Ljava/util/concurrent/CopyOnWriteArraySet;",
    ] {
        let mut e = Engine::new(vec![], VmConfig::default());
        let list = obj(&mut e, class);
        call(&mut e, list, "<init>", "()V", &[]);
        call(
            &mut e,
            list,
            "add",
            "(Ljava/lang/Object;)Z",
            &[Value::Int(1)],
        );
        let it = reference(call(
            &mut e,
            list,
            "iterator",
            "()Ljava/util/Iterator;",
            &[],
        ));
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
        exception(&mut e, it, "Ljava/lang/UnsupportedOperationException;");
        assert_eq!(call(&mut e, list, "size", "()I", &[]), Value::Int(1));
    }
    let mut e = Engine::new(vec![], VmConfig::default());
    let map = obj(&mut e, "Ljava/util/HashMap;");
    call(&mut e, map, "<init>", "()V", &[]);
    call(
        &mut e,
        map,
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[Value::Int(1), Value::Int(2)],
    );
    let readonly = reference(
        e.invoke_static(
            "Ljava/util/Collections;",
            "unmodifiableMap",
            "(Ljava/util/Map;)Ljava/util/Map;",
            &[Value::Obj(map)],
        )
        .unwrap(),
    );
    for (method, sig) in [
        ("keySet", "()Ljava/util/Set;"),
        ("values", "()Ljava/util/Collection;"),
        ("entrySet", "()Ljava/util/Set;"),
    ] {
        let view = reference(call(&mut e, readonly, method, sig, &[]));
        let it = reference(call(
            &mut e,
            view,
            "iterator",
            "()Ljava/util/Iterator;",
            &[],
        ));
        call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
        exception(&mut e, it, "Ljava/lang/UnsupportedOperationException;");
        assert_eq!(call(&mut e, readonly, "size", "()I", &[]), Value::Int(1));
    }
}

#[test]
fn stale_map_view_remove_is_atomic() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let map = obj(&mut e, "Ljava/util/HashMap;");
    call(&mut e, map, "<init>", "()V", &[]);
    call(
        &mut e,
        map,
        "put",
        "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        &[Value::Int(1), Value::Int(2)],
    );
    let view = reference(call(&mut e, map, "keySet", "()Ljava/util/Set;", &[]));
    let it = reference(call(
        &mut e,
        view,
        "iterator",
        "()Ljava/util/Iterator;",
        &[],
    ));
    call(&mut e, it, "next", "()Ljava/lang/Object;", &[]);
    call(&mut e, view, "clear", "()V", &[]);
    exception(&mut e, it, "Ljava/util/ConcurrentModificationException;");
    assert_eq!(call(&mut e, map, "size", "()I", &[]), Value::Int(1));
}

const ARRAYS: &str = "Ljava/util/Arrays;";
const ARRAY_STREAM: &str = "([Ljava/lang/Object;)Ljava/util/stream/Stream;";
const STREAM: &str = "()Ljava/util/stream/Stream;";
const MAP: &str = "(Ljava/util/function/Function;)Ljava/util/stream/Stream;";
const COLLECT: &str = "(Ljava/util/stream/Collector;)Ljava/lang/Object;";

fn to_set(e: &mut Engine) -> Value {
    e.invoke_static(
        "Ljava/util/stream/Collectors;",
        "toSet",
        "()Ljava/util/stream/Collector;",
        &[],
    )
    .unwrap()
}

fn joining(e: &mut Engine, delimiter: Value) -> Value {
    e.invoke_static(
        "Ljava/util/stream/Collectors;",
        "joining",
        "(Ljava/lang/CharSequence;)Ljava/util/stream/Collector;",
        &[delimiter],
    )
    .unwrap()
}

fn array_stream(e: &mut Engine, array: u32) -> u32 {
    let args = [Value::Obj(array)];
    let stream = e.invoke_static(ARRAYS, "stream", ARRAY_STREAM, &args);
    reference(stream.unwrap())
}

fn key_mapper() -> (Engine, Value) {
    use rd_testsupport::vm::{op11x, op21c, op22c, DexBuilder, ACC_PUBLIC};

    let mut b = DexBuilder::new();
    let key = b.class("LKey;", "Ljava/lang/Object;");
    b.instance_field(key, "label", "Ljava/lang/String;");
    let field = b.field_idx("LKey;", "Ljava/lang/String;", "label");
    let mapper = b.class("LKeyMapper;", "Ljava/lang/Object;");
    let mut code = op21c(0x1f, 1, b.type_idx("LKey;"));
    code.extend(op22c(0x54, 0, 1, field));
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        mapper,
        "apply",
        "Ljava/lang/Object;",
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, code)),
    );
    let dex = rd_dex::Dex::parse(b.finish()).unwrap();
    let mut e = Engine::new(vec![dex], VmConfig::default());
    let mapper = Value::Obj(obj(&mut e, "LKeyMapper;"));
    (e, mapper)
}

#[test]
fn key_set_stream_retains_lazy_dex_mapper_and_handles_hash_collisions() {
    let (mut e, mapper) = key_mapper();
    let map = e.new_instance("Ljava/util/HashMap;").unwrap();
    let put = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    // Aa 和 BB 的 Java 字符串哈希相同，两个 Aa 则是不同引用。
    for label in ["Aa", "BB", "Aa"] {
        let key = obj(&mut e, "LKey;");
        let text = e.heap.alloc_string(label.into()).unwrap();
        e.heap.put_field(key, "label", Value::Obj(text)).unwrap();
        call(&mut e, map, "put", put, &[Value::Obj(key), Value::Null]);
    }
    let keys = reference(call(&mut e, map, "keySet", "()Ljava/util/Set;", &[]));
    let stream = rd_vm::intrinsics::call_instance_intrinsic_mref(
        &mut e,
        "Ljava/util/HashSet;",
        "Ljava/util/Set;",
        "stream",
        STREAM,
        keys,
        &[],
    )
    .unwrap()
    .unwrap();
    let mapped = call(&mut e, reference(stream), "map", MAP, &[mapper]);
    assert!(e.executed_labels().is_empty());
    let stage = reference(mapped);
    e.statics
        .insert(("LRoot;".into(), "stream".into()), Value::Obj(stage));
    e.gc();

    let collector = [to_set(&mut e)];
    let set = reference(call(&mut e, stage, "collect", COLLECT, &collector));
    let apply = "LKeyMapper;->apply(Ljava/lang/Object;)Ljava/lang/Object;";
    assert_eq!(e.executed_labels(), [apply]);
    assert_eq!(e.heap.class_of(set).unwrap(), "Ljava/util/HashSet;");
    assert_eq!(call(&mut e, set, "size", "()I", &[]), Value::Int(2));
    for label in ["Aa", "BB"] {
        let arg = [Value::Obj(e.heap.alloc_string(label.into()).unwrap())];
        let found = call(&mut e, set, "contains", "(Ljava/lang/Object;)Z", &arg);
        assert_eq!(found, Value::Int(1));
    }
    assert_eq!(call(&mut e, keys, "size", "()I", &[]), Value::Int(3));
    let again = e.invoke_instance(stage, "collect", COLLECT, &collector);
    let used = "Ljava/lang/IllegalStateException;";
    assert!(matches!(again, Err(VmExit::Exception(t)) if t.class == used));
}

#[test]
fn failed_dex_mapper_consumes_the_pipeline_and_propagates_its_exception() {
    let (mut e, mapper) = key_mapper();
    let list = e.new_instance("Ljava/util/ArrayList;").unwrap();
    let stream = reference(call(&mut e, list, "stream", STREAM, &[]));
    let mapped = reference(call(&mut e, stream, "map", MAP, &[mapper]));
    let collector = [to_set(&mut e)];
    let used = "Ljava/lang/IllegalStateException;";
    let upstream = e.invoke_instance(stream, "collect", COLLECT, &collector);
    assert!(matches!(upstream, Err(VmExit::Exception(t)) if t.class == used));

    let bad = Value::Obj(e.heap.alloc_string("not a key".into()).unwrap());
    call(&mut e, list, "add", "(Ljava/lang/Object;)Z", &[bad]);
    let result = e.invoke_instance(mapped, "collect", COLLECT, &collector);
    let cast = "Ljava/lang/ClassCastException;";
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == cast));
    let again = e.invoke_instance(mapped, "collect", COLLECT, &collector);
    assert!(matches!(again, Err(VmExit::Exception(t)) if t.class == used));
}

#[test]
fn stream_validates_arguments_and_rejects_unknown_collectors() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let list = e.new_instance("Ljava/util/ArrayList;").unwrap();
    let stream = reference(call(&mut e, list, "stream", STREAM, &[]));
    let npe = "Ljava/lang/NullPointerException;";
    for (name, sig) in [("map", MAP), ("collect", COLLECT)] {
        for null in [Value::Null, Value::Int(0)] {
            let result = e.invoke_instance(stream, name, sig, &[null]);
            assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == npe));
        }
    }
    let unknown = [Value::Obj(obj(&mut e, "Ljava/util/stream/Collector;"))];
    let result = e.invoke_instance(stream, "collect", COLLECT, &unknown);
    assert!(matches!(result, Err(VmExit::Error(err)) if err.code == "NOT_FOUND"));

    let collector = [to_set(&mut e)];
    let empty = reference(call(&mut e, stream, "collect", COLLECT, &collector));
    assert_eq!(call(&mut e, empty, "size", "()I", &[]), Value::Int(0));
    for null in [Value::Null, Value::Int(0)] {
        call(&mut e, list, "add", "(Ljava/lang/Object;)Z", &[null]);
    }
    let next = reference(call(&mut e, list, "stream", STREAM, &[]));
    let set = reference(call(&mut e, next, "collect", COLLECT, &collector));
    assert_eq!(call(&mut e, set, "size", "()I", &[]), Value::Int(1));
    let arg = [Value::Null];
    let has_null = call(&mut e, set, "contains", "(Ljava/lang/Object;)Z", &arg);
    assert_eq!(has_null, Value::Int(1));
}

#[test]
fn array_stream_joins_lazy_mapped_values_in_order_across_gc() {
    let (mut e, mapper) = key_mapper();
    let array = e
        .heap
        .alloc_array_zeroed(ElemKind::Obj, 5, "LKey;")
        .unwrap();
    let stream = array_stream(&mut e, array);
    let stage = reference(call(&mut e, stream, "map", MAP, &[mapper]));
    assert!(e.executed_labels().is_empty());
    for (i, label) in ["", "B", "A", "B"].into_iter().enumerate() {
        let key = obj(&mut e, "LKey;");
        let text = e.heap.alloc_string(label.into()).unwrap();
        e.heap.put_field(key, "label", Value::Obj(text)).unwrap();
        e.heap.array_elems_mut(array).unwrap()[i] = Value::Obj(key);
    }
    let missing = obj(&mut e, "LKey;");
    e.heap.array_elems_mut(array).unwrap()[4] = Value::Obj(missing);
    let sep = Value::Obj(e.heap.alloc_string("::".into()).unwrap());
    let collector = [joining(&mut e, sep)];
    e.statics
        .insert(("LRoot;".into(), "stage".into()), Value::Obj(stage));
    e.statics
        .insert(("LRoot;".into(), "collector".into()), collector[0].clone());
    e.gc();
    let text = reference(call(&mut e, stage, "collect", COLLECT, &collector));
    assert_eq!(e.heap.as_str(text).unwrap(), "::B::A::B::null");
    let empty = e.new_instance("Ljava/util/ArrayList;").unwrap();
    let next = reference(call(&mut e, empty, "stream", STREAM, &[]));
    let text = reference(call(&mut e, next, "collect", COLLECT, &collector));
    assert_eq!(e.heap.as_str(text).unwrap(), "");
}

#[test]
fn joining_propagates_type_and_null_errors_and_consumes_failed_stages() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let npe = "Ljava/lang/NullPointerException;";
    for null in [Value::Null, Value::Int(0)] {
        let result = e.invoke_static(ARRAYS, "stream", ARRAY_STREAM, &[null]);
        assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == npe));
    }
    let cast = "Ljava/lang/ClassCastException;";
    let ints = e.heap.alloc_array(ElemKind::Int, 0, "[I").unwrap();
    let result = e.invoke_static(ARRAYS, "stream", ARRAY_STREAM, &[Value::Obj(ints)]);
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == cast));
    let array = e
        .heap
        .alloc_array(ElemKind::Obj, 1, "Ljava/lang/Object;")
        .unwrap();
    let bad = obj(&mut e, "Ljava/lang/Object;");
    e.heap.array_elems_mut(array).unwrap().push(Value::Obj(bad));
    let sep = Value::Obj(e.heap.alloc_string(",".into()).unwrap());
    let collector = [joining(&mut e, sep)];
    let stage = array_stream(&mut e, array);
    let result = e.invoke_instance(stage, "collect", COLLECT, &collector);
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == cast));
    let again = e.invoke_instance(stage, "collect", COLLECT, &collector);
    let used = "Ljava/lang/IllegalStateException;";
    assert!(matches!(again, Err(VmExit::Exception(t)) if t.class == used));
    let next = array_stream(&mut e, array);
    let null_sep = [joining(&mut e, Value::Null)];
    let result = e.invoke_instance(next, "collect", COLLECT, &null_sep);
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == npe));
}

#[test]
fn joining_rejects_an_oversized_result_with_a_java_exception() {
    let config = VmConfig {
        heap_budget: 4096,
        ..VmConfig::default()
    };
    let mut e = Engine::new(vec![], config);
    let array = e
        .heap
        .alloc_array_zeroed(ElemKind::Obj, 8, "Ljava/lang/String;")
        .unwrap();
    let stage = array_stream(&mut e, array);
    let sep = Value::Obj(e.heap.alloc_string("-".repeat(512)).unwrap());
    let collector = [joining(&mut e, sep)];
    let result = e.invoke_instance(stage, "collect", COLLECT, &collector);
    let oom = "Ljava/lang/OutOfMemoryError;";
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == oom));
}

#[test]
fn dex_collection_stream_override_can_delegate_to_super() {
    use rd_dex::fields::ACC_CONSTRUCTOR;
    use rd_testsupport::vm::{op10x, op11x, op35c, DexBuilder, ACC_PUBLIC};

    const BASE: &str = "Ljava/util/ArrayList;";
    const SUB: &str = "LStreamList;";
    const RET: &str = "Ljava/util/stream/Stream;";
    let mut b = DexBuilder::new();
    let cls = b.class(SUB, BASE);
    let init = b.method_idx(BASE, 0, "<init>");
    let mut code = op35c(0x70, 1, init, [0; 5]);
    code.extend(op10x(0x0e));
    b.direct(
        cls,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 1, code)),
    );
    let proto = b.proto_idx(RET, vec![]);
    for (name, owner, op) in [
        ("viaCollection", "Ljava/util/Collection;", 0x72),
        ("stream", BASE, 0x6f),
    ] {
        let target = b.method_idx(owner, proto, "stream");
        let mut code = op35c(op, 1, target, [0; 5]);
        code.extend(op11x(0x0c, 0));
        code.extend(op11x(0x11, 0));
        let body = b.code(1, 1, 1, code);
        b.r#virtual(cls, name, RET, vec![], ACC_PUBLIC, Some(body));
    }
    let dex = rd_dex::Dex::parse(b.finish()).unwrap();
    let mut e = Engine::new(vec![dex], VmConfig::default());
    let list = e.new_instance(SUB).unwrap();
    let arg = [Value::Null];
    call(&mut e, list, "add", "(Ljava/lang/Object;)Z", &arg);
    let stream = reference(call(&mut e, list, "viaCollection", STREAM, &[]));
    let label = format!("{SUB}->stream{STREAM}");
    assert!(e.executed_labels().contains(&label));
    let collector = [to_set(&mut e)];
    let set = reference(call(&mut e, stream, "collect", COLLECT, &collector));
    assert_eq!(call(&mut e, set, "size", "()I", &[]), Value::Int(1));
}

#[test]
fn stream_result_allocation_throws_catchable_oom() {
    // 堆只容纳源集合、流和收集器，恰好无法分配结果集。
    let config = VmConfig {
        heap_budget: 3 * 32,
        ..VmConfig::default()
    };
    let mut e = Engine::new(vec![], config);
    let list = e.new_instance("Ljava/util/ArrayList;").unwrap();
    let stream = reference(call(&mut e, list, "stream", STREAM, &[]));
    let collector = [to_set(&mut e)];
    let result = e.invoke_instance(stream, "collect", COLLECT, &collector);
    let oom = "Ljava/lang/OutOfMemoryError;";
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == oom));
}
