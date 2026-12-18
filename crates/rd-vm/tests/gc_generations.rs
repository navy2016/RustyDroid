//! Generational barriers and collection within a single long DEX invocation.
mod common;
use common::*;
use rd_vm::heap::ElemKind;
use rd_vm::{Engine, Value, VmConfig};

#[test]
fn minor_remembers_old_fields_arrays_and_promotes_survivors() {
    let mut e = Engine::new(vec![], VmConfig::default());
    for _ in 0..64 {
        e.heap.alloc_string("padding".into()).unwrap();
    }
    let owner = e.heap.alloc_instance("LOwner;".into(), vec![]).unwrap();
    let arr = e
        .heap
        .alloc_array(ElemKind::Obj, 1, "Ljava/lang/Object;")
        .unwrap();
    *e.heap.array_elems_mut(arr).unwrap() = vec![Value::Null];
    e.statics
        .insert(("LRoot;".into(), "owner".into()), Value::Obj(owner));
    e.statics
        .insert(("LRoot;".into(), "array".into()), Value::Obj(arr));
    e.gc();
    let child = e.heap.alloc_string("field child".into()).unwrap();
    let array_child = e.heap.alloc_string("array child".into()).unwrap();
    let garbage = e.heap.alloc_string("garbage".into()).unwrap();
    e.heap.put_field(owner, "child", Value::Obj(child)).unwrap();
    e.heap.array_elems_mut(arr).unwrap()[0] = Value::Obj(array_child);
    let st = e.gc_minor();
    assert_eq!(st.last_kind, "minor");
    assert_eq!(e.heap.as_str(child).unwrap(), "field child");
    assert_eq!(e.heap.as_str(array_child).unwrap(), "array child");
    assert_eq!(e.heap.class_of(garbage).unwrap(), rd_vm::gc::FREED_CLASS);
    // No new writes: promoted old graph survives without tracing it again.
    let st = e.gc_minor();
    assert_eq!(st.last_traced_objects, 0);
    e.statics.clear();
    assert_eq!(
        e.gc_minor().last_freed_objects,
        0,
        "old garbage waits for major"
    );
    let st = e.gc();
    assert!(st.last_freed_objects >= 4, "{st:?}");
}

#[test]
fn old_host_list_writes_do_not_need_a_heap_write_barrier() {
    let mut e = Engine::new(vec![], VmConfig::default());
    let list = e
        .heap
        .alloc_instance("Ljava/util/ArrayList;".into(), vec![])
        .unwrap();
    e.invoke_instance(list, "<init>", "()V", &[]).unwrap();
    e.statics
        .insert(("LRoot;".into(), "list".into()), Value::Obj(list));
    e.gc();
    let child = e.heap.alloc_string("host child".into()).unwrap();
    e.invoke_instance(list, "add", "(Ljava/lang/Object;)Z", &[Value::Obj(child)])
        .unwrap();
    e.gc_minor();
    assert_eq!(e.heap.as_str(child).unwrap(), "host child");
}

#[test]
fn system_gc_in_on_resume_keeps_live_registers_and_the_launch_intent() {
    const OWNER: &str = "LResumeProbe;";
    const ACTIVITY: &str = "Landroid/app/Activity;";
    const INTENT: &str = "Landroid/content/Intent;";
    let mut b = DexBuilder::new();
    let cls = b.class(OWNER, ACTIVITY);
    b.instance_field(cls, "seenIntent", INTENT);
    b.instance_field(cls, "length", "I");
    let seen = b.field_idx(OWNER, INTENT, "seenIntent");
    let length = b.field_idx(OWNER, "I", "length");
    let bytes = b.type_idx("[B");
    let void = b.proto_idx("V", vec![]);
    let gc = b.method_idx("Ljava/lang/System;", void, "gc");
    let getter = b.proto_idx(INTENT, vec![]);
    let get_intent = b.method_idx(ACTIVITY, getter, "getIntent");

    // 在进入 DEX 后才分配，避免外层宿主对既有对象的保护掩盖寄存器丢失。
    let mut body = op21s(0x13, 0, 137);
    for _ in 0..32 {
        body.extend(op22c(0x23, 1, 0, bytes));
    }
    body.extend(op35c(0x71, 0, gc, [0; 5]));
    body.extend(op35c(0x6e, 1, get_intent, [3, 0, 0, 0, 0]));
    body.extend(op11x(0x0c, 2));
    body.extend(op22c(0x5b, 2, 3, seen));
    body.extend(op12x(0x21, 0, 1));
    body.extend(op22c(0x59, 0, 3, length));
    body.extend(op10x(0x0e));
    let code = b.code(4, 1, 1, body);
    b.r#virtual(cls, "onResume", "V", vec![], ACC_PUBLIC, Some(code));

    let mut vm = engine_of(&b);
    let activity = vm.launch_app(OWNER, "test.resume", vec![]).unwrap();
    let sig = "()Landroid/content/Intent;";
    let intent = vm.invoke_instance(activity, "getIntent", sig, &[]).unwrap();
    assert!(matches!(intent, Value::Obj(_)));
    assert_eq!(vm.heap.get_field(activity, "seenIntent").unwrap(), intent);
    let size = vm.heap.get_field(activity, "length").unwrap();
    assert_eq!(size, Value::Int(137));
    let stats = vm.gc_stats();
    assert_eq!(stats.major_collections, 1);
    assert!(stats.last_freed_objects > 0, "{stats:?}");
    assert!(stats.last_used_after < stats.last_used_before);
}

#[test]
fn runtime_gc_and_system_gc_share_a_deferred_request() {
    let mut vm = Engine::new(vec![], VmConfig::default());
    let system = "Ljava/lang/System;";
    let runtime = "Ljava/lang/Runtime;";
    let wrong = vm.invoke_static(system, "gc", "(I)V", &[Value::Int(0)]);
    assert!(matches!(wrong, Err(rd_vm::VmExit::Error(e)) if e.code == "NOT_IMPLEMENTED"));
    assert!(vm.maybe_gc().is_none());

    let sig = "()Ljava/lang/Runtime;";
    let result = vm.invoke_static(runtime, "getRuntime", sig, &[]).unwrap();
    let receiver = result.as_ref().unwrap().unwrap();
    let call = vm.invoke_instance(receiver, "gc", "()V", &[]);
    assert_eq!(call.unwrap(), Value::Null);
    assert_eq!(vm.gc_stats().collections, 0);
    assert_eq!(vm.maybe_gc().unwrap().major_collections, 1);
    let request = vm.invoke_static(system, "gc", "()V", &[]);
    assert_eq!(request.unwrap(), Value::Null);
    assert!(vm.maybe_gc().is_none());
    assert_eq!(vm.gc().major_collections, 2);
    assert_eq!(vm.heap.class_of(receiver).unwrap(), runtime);
}

#[test]
fn one_java_call_allocates_many_times_its_heap_budget() {
    let mut b = DexBuilder::new();
    let cls = b.class("LCaso;", "Ljava/lang/Object;");
    let array_type = b.type_idx("[B");
    // v0=0; v1=1000; v2=32767; do { v3=new byte[v2]; v0++; } while(v0<v1)
    // ~1 GiB allocated inside one call under a 4 MiB budget.
    let mut units = op11n(0x12, 0, 0);
    units.extend(op21s(0x13, 1, 1000));
    units.extend(op21s(0x13, 2, 32767));
    let start = units.len();
    units.extend(op22c(0x23, 3, 2, array_type));
    units.extend(op22b(0xD8, 0, 0, 1));
    let branch = units.len();
    units.extend(op22t(0x34, 0, 1, start as i16 - branch as i16));
    units.extend(op11x(0x0F, 0));
    b.direct(
        cls,
        "run",
        "I",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 0, 0, units)),
    );
    let dex = rd_dex::Dex::parse(b.finish()).unwrap();
    let cfg = VmConfig {
        heap_budget: 4 << 20,
        fuel: 100_000,
        ..VmConfig::default()
    };
    let mut e = Engine::new(vec![dex], cfg);
    let sentinel = e
        .heap
        .alloc_string("Rust caller local survives".into())
        .unwrap();
    assert_eq!(
        e.invoke_static("LCaso;", "run", "()I", &[]).unwrap(),
        Value::Int(1000)
    );
    assert!(e.gc_stats().collections > 100, "{:?}", e.gc_stats());
    assert_eq!(
        e.heap.as_str(sentinel).unwrap(),
        "Rust caller local survives"
    );
    assert!(e.heap_peak() <= 4 << 20);
}

#[test]
fn fuel_window_is_bounded_but_not_a_session_lifetime_limit() {
    let mut b = DexBuilder::new();
    let cls = b.class("LCaso;", "Ljava/lang/Object;");
    b.direct(
        cls,
        "run",
        "I",
        vec!["I"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 1, 0, op11x(0x0f, 0))),
    );
    let mut e = engine_of(&b);
    e.config.fuel = 5;
    for _ in 0..5 {
        assert_eq!(
            e.invoke_static("LCaso;", "run", "(I)I", &[Value::Int(7)])
                .unwrap(),
            Value::Int(7)
        );
    }
    assert!(e
        .invoke_static("LCaso;", "run", "(I)I", &[Value::Int(7)])
        .is_err());
    e.reset_fuel_window();
    assert_eq!(e.fuel_remaining(), 5);
    assert_eq!(
        e.invoke_static("LCaso;", "run", "(I)I", &[Value::Int(7)])
            .unwrap(),
        Value::Int(7)
    );
    assert_eq!(e.fuel_used(), 7);
}
