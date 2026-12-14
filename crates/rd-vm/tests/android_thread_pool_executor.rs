//! `java.util.concurrent.ThreadPoolExecutor` (CameraX constructs one directly).
//!
//! Regression (2026-11-06, Comprix v1.6.0, tab Scanner): after the camera
//! configuration was found, `new ThreadPoolExecutor(...)` answered `NOT_FOUND`
//! because the class had no model. The VM is single-threaded, so the instance
//! is the same inline `ExecutorService` the `Executors` factories return; these
//! tests pin the constructor overloads and the subtype relation, and check that
//! a non-JDK signature is still refused.

mod common;

use common::*;
use rd_vm::{Engine, ObjRef, Value, VmExit};

const TPE: &str = "Ljava/util/concurrent/ThreadPoolExecutor;";
const SCHEDULED_TPE: &str = "Ljava/util/concurrent/ScheduledThreadPoolExecutor;";
const SCHEDULED_TASK: &str = "LScheduledExecutorTask;";
const VIEW: &str = "Landroid/view/View;";
const VIEW_ANIMATOR: &str = "Landroid/view/ViewPropertyAnimator;";
const VIEW_ANIMATOR_LISTENER: &str = "LViewAnimatorListener;";
const HIDDEN_ATOMIC_INT: &str = "LHiddenAtomicIntProbe;";
const ATOMIC_INTEGER: &str = "Ljava/util/concurrent/atomic/AtomicInteger;";
const THREAD_FACTORY: &str = "Ljava/util/concurrent/ThreadFactory;";
const CTOR_JDK: &str = "(IIJLjava/util/concurrent/TimeUnit;Ljava/util/concurrent/BlockingQueue;)V";

/// `static boolean isExecutor(Object)`: `return arg instanceof ExecutorService;`
fn probe_engine() -> rd_vm::Engine {
    let mut b = DexBuilder::new();
    let cls = b.class("LTpeProbe;", "Ljava/lang/Object;");
    let scheduled_cls = b.class("LScheduledExecutorProbe;", "Ljava/lang/Object;");
    let svc_t = b.type_idx("Ljava/util/concurrent/ExecutorService;");
    let mut code = op22c(0x20, 0, 0, svc_t); // instance-of v0, v0, ExecutorService
    code.extend(op11x(0x0f, 0)); // return v0
    b.direct(
        cls,
        "isExecutor",
        "Z",
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 1, 1, code)),
    );
    let view_probe_cls = b.class("LViewAnimatorProbe;", "Ljava/lang/Object;");
    let hidden_atomic_cls = b.class(HIDDEN_ATOMIC_INT, ATOMIC_INTEGER);
    b.instance_field(hidden_atomic_cls, "value", "Ljava/lang/Object;");
    let hidden_value = b.field_idx(HIDDEN_ATOMIC_INT, "Ljava/lang/Object;", "value");
    let atomic_ctor_proto = b.proto_idx("V", vec!["I".into()]);
    let atomic_ctor = b.method_idx(ATOMIC_INTEGER, atomic_ctor_proto, "<init>");
    let atomic_cas_proto = b.proto_idx("Z", vec!["I".into(), "I".into()]);
    let atomic_cas = b.method_idx(ATOMIC_INTEGER, atomic_cas_proto, "compareAndSet");
    let mut atomic_code = op21c(0x22, 0, b.type_idx(HIDDEN_ATOMIC_INT));
    atomic_code.extend(op35c(0x70, 1, atomic_ctor, [0, 0, 0, 0, 0]));
    atomic_code.extend(op22c(0x5b, 3, 0, hidden_value));
    atomic_code.extend(op11n(0x12, 1, 0));
    atomic_code.extend(op11n(0x12, 2, 1));
    atomic_code.extend(op35c(0x6e, 3, atomic_cas, [0, 1, 2, 0, 0]));
    atomic_code.extend(op22c(0x54, 1, 0, hidden_value));
    atomic_code.extend(op11x(0x11, 1));
    b.direct(
        "LViewAnimatorProbe;",
        "atomicValue",
        HIDDEN_ATOMIC_INT,
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 1, 3, atomic_code)),
    );
    let atomic_get_proto = b.proto_idx("I", vec![]);
    let atomic_get = b.method_idx(ATOMIC_INTEGER, atomic_get_proto, "get");
    let mut atomic_get_code = op35c(0x6e, 1, atomic_get, [1, 0, 0, 0, 0]);
    atomic_get_code.extend(op11x(0x0a, 0));
    atomic_get_code.extend(op11x(0x0f, 0));
    b.direct(
        "LViewAnimatorProbe;",
        "atomicCount",
        "I",
        vec![HIDDEN_ATOMIC_INT],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(2, 1, 1, atomic_get_code)),
    );
    let listener_cls = b.class(
        VIEW_ANIMATOR_LISTENER,
        "Landroid/animation/AnimatorListenerAdapter;",
    );
    b.static_field(listener_cls, "ended", "I", SVal::Int(0));
    let ended = b.field_idx(VIEW_ANIMATOR_LISTENER, "I", "ended");
    let mut listener_code = op21c(0x60, 0, ended);
    listener_code.extend(op22b(0xd8, 0, 0, 1));
    listener_code.extend(op21c(0x67, 0, ended));
    listener_code.extend(op10x(0x0e));
    b.r#virtual(
        listener_cls,
        "onAnimationEnd",
        "V",
        vec!["Landroid/animation/Animator;"],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, listener_code)),
    );
    let animate_proto = b.proto_idx(VIEW_ANIMATOR, vec![]);
    let animate = b.method_idx(VIEW, animate_proto, "animate");
    let alpha_proto = b.proto_idx(VIEW_ANIMATOR, vec!["F".into()]);
    let alpha = b.method_idx(VIEW_ANIMATOR, alpha_proto, "alpha");
    let listener_proto = b.proto_idx(
        VIEW_ANIMATOR,
        vec!["Landroid/animation/Animator$AnimatorListener;".into()],
    );
    let set_listener = b.method_idx(VIEW_ANIMATOR, listener_proto, "setListener");
    let start_proto = b.proto_idx("V", vec![]);
    let start = b.method_idx(VIEW_ANIMATOR, start_proto, "start");
    let mut animator_code = op35c(0x6e, 1, animate, [1, 0, 0, 0, 0]);
    animator_code.extend(op11x(0x0c, 0));
    animator_code.extend(op35c(0x6e, 2, alpha, [0, 3, 0, 0, 0]));
    animator_code.extend(op11x(0x0c, 0));
    animator_code.extend(op35c(0x6e, 2, set_listener, [0, 2, 0, 0, 0]));
    animator_code.extend(op11x(0x0c, 0));
    animator_code.extend(op35c(0x6e, 1, start, [0, 0, 0, 0, 0]));
    animator_code.extend(op10x(0x0e));
    b.direct(
        view_probe_cls,
        "run",
        "V",
        vec![VIEW, VIEW_ANIMATOR_LISTENER, "F"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 3, 2, animator_code)),
    );
    let task_cls = b.class(SCHEDULED_TASK, "Ljava/lang/Object;");
    b.static_field(task_cls, "runs", "I", SVal::Int(0));
    let runs = b.field_idx(SCHEDULED_TASK, "I", "runs");
    let mut task_code = op21c(0x60, 0, runs);
    task_code.extend(op11n(0x12, 1, 1));
    task_code.extend(op22b(0xd8, 0, 0, 1));
    task_code.extend(op21c(0x67, 0, runs));
    task_code.extend(op10x(0x0e));
    b.r#virtual(
        task_cls,
        "run",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(2, 1, 0, task_code)),
    );
    let scheduled_type = b.type_idx(SCHEDULED_TPE);
    let ctor_proto = b.proto_idx("V", vec!["I".into(), THREAD_FACTORY.into()]);
    let ctor = b.method_idx(SCHEDULED_TPE, ctor_proto, "<init>");
    let schedule_proto = b.proto_idx(
        "Ljava/util/concurrent/ScheduledFuture;",
        vec![
            "Ljava/lang/Runnable;".into(),
            "J".into(),
            "J".into(),
            "Ljava/util/concurrent/TimeUnit;".into(),
        ],
    );
    let schedule = b.method_idx(SCHEDULED_TPE, schedule_proto, "scheduleWithFixedDelay");
    let setter_proto = b.proto_idx("V", vec!["Z".into()]);
    let setter = b.method_idx(SCHEDULED_TPE, setter_proto, "setRemoveOnCancelPolicy");
    let object_proto = b.proto_idx("V", vec![]);
    let object_ctor = b.method_idx("Ljava/lang/Object;", object_proto, "<init>");
    let mut code = op21c(0x22, 0, scheduled_type);
    code.extend(op35c(0x70, 1, object_ctor, [0, 0, 0, 0, 0]));
    code.extend(op35c(0x70, 3, ctor, [0, 7, 8, 0, 0]));
    code.extend(op12x(0x07, 7, 0));
    code.extend([0x0778, schedule, 0]);
    code.extend(op11x(0x0c, 1));
    code.extend(op11n(0x12, 8, 1));
    code.extend(op35c(0x6e, 2, setter, [0, 8, 0, 0, 0]));
    code.extend(op11x(0x11, 7));
    b.direct(
        scheduled_cls,
        "create",
        SCHEDULED_TPE,
        vec![
            "Ljava/lang/Runnable;",
            "J",
            "J",
            "Ljava/util/concurrent/TimeUnit;",
            "I",
            THREAD_FACTORY,
        ],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(9, 8, 7, code)),
    );
    engine_of(&b)
}

#[test]
fn jdk_constructor_builds_an_executor_service() {
    let mut e = probe_engine();
    let tpe = e
        .heap
        .alloc_instance(TPE.to_string(), Vec::new())
        .expect("alloc ThreadPoolExecutor");
    e.invoke_instance(
        tpe,
        "<init>",
        CTOR_JDK,
        &[
            Value::Int(1),
            Value::Int(4),
            Value::Long(60),
            Value::Null,
            Value::Null,
        ],
    )
    .expect("ThreadPoolExecutor(int,int,long,TimeUnit,BlockingQueue)");
    let is = e
        .invoke_static(
            "LTpeProbe;",
            "isExecutor",
            "(Ljava/lang/Object;)Z",
            &[Value::Obj(tpe)],
        )
        .expect("instance-of through bytecode");
    assert_eq!(
        is,
        Value::Int(1),
        "ThreadPoolExecutor is an ExecutorService"
    );
}

#[test]
fn atomic_integer_intrinsic_preserves_a_hidden_reference_value_field() {
    let mut e = probe_engine();
    let payload = e
        .heap
        .alloc_instance("Ljava/lang/Object;".to_string(), Vec::new())
        .unwrap();
    let Value::Obj(atomic) = e
        .invoke_static(
            "LViewAnimatorProbe;",
            "atomicValue",
            "(Ljava/lang/Object;)LHiddenAtomicIntProbe;",
            &[Value::Obj(payload)],
        )
        .unwrap()
    else {
        panic!("atomic subclass factory should return its receiver");
    };
    assert_eq!(
        e.heap.get_field(atomic, "value").unwrap(),
        Value::Obj(payload)
    );
    assert_eq!(
        e.invoke_static(
            "LViewAnimatorProbe;",
            "atomicCount",
            "(LHiddenAtomicIntProbe;)I",
            &[Value::Obj(atomic)],
        )
        .unwrap(),
        Value::Int(1)
    );
}

#[test]
fn view_property_animator_applies_the_end_state_and_dispatches_listener() {
    let mut e = probe_engine();
    let view = e.heap.alloc_instance(VIEW.to_string(), Vec::new()).unwrap();
    e.attach_host_state(VIEW, view).unwrap();
    let listener = e
        .heap
        .alloc_instance(VIEW_ANIMATOR_LISTENER.to_string(), Vec::new())
        .unwrap();
    e.invoke_static(
        "LViewAnimatorProbe;",
        "run",
        "(Landroid/view/View;LViewAnimatorListener;F)V",
        &[Value::Obj(view), Value::Obj(listener), Value::Float(0.25)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getAlpha", "()F", &[]).unwrap(),
        Value::Float(0.25)
    );
    assert_eq!(
        e.statics
            .get(&(VIEW_ANIMATOR_LISTENER.into(), "ended".into())),
        Some(&Value::Int(1))
    );
}

#[test]
fn scheduled_executor_factory_constructor_and_cancel_policy_are_supported() {
    let mut e = probe_engine();
    let factory = e
        .heap
        .alloc_instance(THREAD_FACTORY.to_string(), Vec::new())
        .unwrap();
    let task = e
        .heap
        .alloc_instance(SCHEDULED_TASK.to_string(), Vec::new())
        .unwrap();
    let Value::Obj(executor) = e
        .invoke_static(
            "LScheduledExecutorProbe;",
            "create",
            &format!(
                "(Ljava/lang/Runnable;JJLjava/util/concurrent/TimeUnit;I{THREAD_FACTORY}){SCHEDULED_TPE}"
            ),
            &[
                Value::Obj(task),
                Value::Long(10),
                Value::Long(10),
                Value::Null,
                Value::Int(1),
                Value::Obj(factory),
            ],
        )
        .unwrap()
    else {
        panic!("scheduled executor constructor helper should return its object");
    };
    assert_eq!(
        e.heap.get_field(executor, "rd_factory").unwrap(),
        Value::Obj(factory)
    );
    assert_eq!(
        e.statics.get(&(SCHEDULED_TASK.into(), "runs".into())),
        Some(&Value::Int(1))
    );
    assert_eq!(
        e.invoke_static(
            "LTpeProbe;",
            "isExecutor",
            "(Ljava/lang/Object;)Z",
            &[Value::Obj(executor)],
        )
        .unwrap(),
        Value::Int(1)
    );
}

/// The configuration setters CameraX calls are accepted (the inline executor
/// does not apply them), and their getters are not invented.
#[test]
fn configuration_setters_are_accepted_and_getters_are_not_invented() {
    let mut e = probe_engine();
    let tpe = e
        .heap
        .alloc_instance(TPE.to_string(), Vec::new())
        .expect("alloc ThreadPoolExecutor");
    e.invoke_instance(
        tpe,
        "<init>",
        CTOR_JDK,
        &[
            Value::Int(1),
            Value::Int(4),
            Value::Long(60),
            Value::Null,
            Value::Null,
        ],
    )
    .expect("ctor");
    e.invoke_instance(
        tpe,
        "setRejectedExecutionHandler",
        "(Ljava/util/concurrent/RejectedExecutionHandler;)V",
        &[Value::Null],
    )
    .expect("setRejectedExecutionHandler");
    e.invoke_instance(tpe, "allowCoreThreadTimeOut", "(Z)V", &[Value::Int(1)])
        .expect("allowCoreThreadTimeOut");
    assert!(
        e.invoke_instance(tpe, "getCorePoolSize", "()I", &[])
            .is_err(),
        "the getter is not modelled and must not return a guessed value"
    );
}

const TASK: &str = "LExecutorChainTask;";
const EXECUTOR: &str = "Ljava/util/concurrent/Executor;";
const RUNNABLE: &str = "Ljava/lang/Runnable;";
const THROWING: &str = "LThrowingTask;";
const PARKING: &str = "LParkingTask;";
const SERVICE: &str = "Ljava/util/concurrent/ExecutorService;";
const SUBMIT: &str = "(Ljava/lang/Runnable;)Ljava/util/concurrent/Future;";
const STOP: &str = "LStopTask;";
const STOP_NOW: &str = "LStopNowTask;";

fn chain_engine() -> Engine {
    let mut b = DexBuilder::new();
    let task = b.class(TASK, "Ljava/lang/Object;");
    b.static_field(task, "completed", "I", SVal::Int(0));
    let completed = b.field_idx(TASK, "I", "completed");
    b.instance_field(task, "order", "I");
    let order = b.field_idx(TASK, "I", "order");
    b.instance_field(task, "executor", EXECUTOR);
    let executor = b.field_idx(TASK, EXECUTOR, "executor");
    let proto = b.proto_idx("V", vec![RUNNABLE.into()]);
    let execute = b.method_idx(EXECUTOR, proto, "execute");

    // Record completion *after* both submissions, so inline recursion reverses the order.
    let mut run = op22c(0x54, 1, 2, executor);
    for name in ["first", "second"] {
        b.instance_field(task, name, RUNNABLE);
        let child = b.field_idx(TASK, RUNNABLE, name);
        run.extend(op22c(0x54, 0, 2, child));
        run.extend([0x0038, 5]); // if-eqz v0, skip the three-unit invoke-interface
        run.extend(op35c(0x72, 2, execute, [1, 0, 0, 0, 0]));
    }
    run.extend(op21c(0x60, 0, completed));
    run.extend(op22b(0xd8, 0, 0, 1));
    run.extend(op21c(0x67, 0, completed));
    run.extend(op22c(0x59, 0, 2, order));
    run.extend(op10x(0x0e));
    b.r#virtual(
        task,
        "run",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(3, 1, 2, run)),
    );
    let throwing = b.class(THROWING, "Ljava/lang/Object;");
    let fail = [op11n(0x12, 0, 0), op11x(0x27, 0)].concat();
    b.r#virtual(
        throwing,
        "run",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(2, 1, 0, fail)),
    );
    let parking = b.class(PARKING, "Ljava/lang/Object;");
    let void = b.proto_idx("V", vec![]);
    let park = b.method_idx("Ljava/util/concurrent/locks/LockSupport;", void, "park");
    let mut wait = op35c(0x71, 0, park, [0; 5]);
    wait.extend(op10x(0x0e));
    b.r#virtual(
        parking,
        "run",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(1, 1, 0, wait)),
    );
    for class in [STOP, STOP_NOW] {
        let stop = b.class(class, "Ljava/lang/Object;");
        b.instance_field(stop, "pool", SERVICE);
        let pool = b.field_idx(class, SERVICE, "pool");
        let mut code = op22c(0x54, 1, 2, pool);
        for name in ["a", "b"] {
            b.instance_field(stop, name, RUNNABLE);
            let child = b.field_idx(class, RUNNABLE, name);
            code.extend(op22c(0x54, 0, 2, child));
            code.extend(op35c(0x72, 2, execute, [1, 0, 0, 0, 0]));
        }
        if class == STOP_NOW {
            let list = "Ljava/util/List;";
            b.instance_field(stop, "pending", list);
            let pending = b.field_idx(class, list, "pending");
            let proto = b.proto_idx(list, vec![]);
            let now = b.method_idx(SERVICE, proto, "shutdownNow");
            code.extend(op35c(0x72, 1, now, [1, 0, 0, 0, 0]));
            code.extend(op11x(0x0c, 0));
            code.extend(op22c(0x5b, 0, 2, pending));
        } else {
            let shutdown = b.method_idx(SERVICE, void, "shutdown");
            code.extend(op35c(0x72, 1, shutdown, [1, 0, 0, 0, 0]));
        }
        let boolean = b.proto_idx("Z", vec![]);
        for name in ["isShutdown", "isTerminated"] {
            b.instance_field(stop, name, "Z");
            let field = b.field_idx(class, "Z", name);
            let query = b.method_idx(SERVICE, boolean, name);
            code.extend(op35c(0x72, 1, query, [1, 0, 0, 0, 0]));
            code.extend(op11x(0x0a, 0));
            code.extend(op22c(0x5c, 0, 2, field));
        }
        code.extend(op10x(0x0e));
        b.r#virtual(
            stop,
            "run",
            "V",
            vec![],
            ACC_PUBLIC,
            Some(b.code(3, 1, 2, code)),
        );
    }
    engine_of(&b)
}

fn single_executor(vm: &mut Engine) -> ObjRef {
    let value = vm
        .invoke_static(
            "Ljava/util/concurrent/Executors;",
            "newSingleThreadExecutor",
            "()Ljava/util/concurrent/ExecutorService;",
            &[],
        )
        .unwrap();
    value.as_ref().unwrap().unwrap()
}

fn task(vm: &mut Engine, executor: ObjRef) -> ObjRef {
    let fields = vec![("executor".into(), Value::Obj(executor))];
    vm.heap.alloc_instance(TASK.into(), fields).unwrap()
}

fn link(vm: &mut Engine, parent: ObjRef, field: &str, child: ObjRef) {
    let value = Value::Obj(child);
    vm.heap.put_field(parent, field, value).unwrap();
}

fn execute(vm: &mut Engine, executor: ObjRef, task: ObjRef) -> Result<Value, VmExit> {
    vm.invoke_instance(
        executor,
        "execute",
        "(Ljava/lang/Runnable;)V",
        &[Value::Obj(task)],
    )
}

fn assert_order(vm: &Engine, tasks: &[ObjRef]) {
    let count = vm.statics.get(&(TASK.into(), "completed".into()));
    assert_eq!(count, Some(&Value::Int(tasks.len() as i32)));
    for (i, &r) in tasks.iter().enumerate() {
        let order = vm.heap.get_field(r, "order").unwrap();
        assert_eq!(order, Value::Int(i as i32 + 1), "task {i}");
    }
}

#[test]
fn serial_executor_drains_chained_tasks_without_nested_guest_calls() {
    let mut vm = chain_engine();
    vm.config.max_depth = 16;
    let pool = single_executor(&mut vm);
    let tasks: Vec<_> = (0..512).map(|_| task(&mut vm, pool)).collect();
    for pair in tasks.windows(2) {
        link(&mut vm, pair[0], "first", pair[1]);
    }
    execute(&mut vm, pool, tasks[0]).unwrap();
    assert_order(&vm, &tasks);
}

#[test]
fn reentrant_execute_is_fifo_even_when_a_child_posts_more_work() {
    let mut vm = chain_engine();
    let pool = single_executor(&mut vm);
    let [root, a, b, c] = std::array::from_fn(|_| task(&mut vm, pool));
    link(&mut vm, root, "first", a);
    link(&mut vm, root, "second", b);
    link(&mut vm, a, "first", c);
    execute(&mut vm, pool, root).unwrap();
    assert_order(&vm, &[root, a, b, c]);
}

#[test]
fn a_different_executor_can_run_before_the_current_task_returns() {
    let mut vm = chain_engine();
    let pool = single_executor(&mut vm);
    let other = single_executor(&mut vm);
    let root = task(&mut vm, other);
    let child = task(&mut vm, other);
    link(&mut vm, root, "first", child);
    execute(&mut vm, pool, root).unwrap();
    assert_order(&vm, &[child, root]);
}

#[test]
fn guest_exception_preserves_accepted_work_and_releases_the_executor() {
    let mut vm = chain_engine();
    let pool = single_executor(&mut vm);
    let root = task(&mut vm, pool);
    let fail = vm.heap.alloc_instance(THROWING.into(), vec![]).unwrap();
    let pending = task(&mut vm, pool);
    link(&mut vm, root, "first", fail);
    link(&mut vm, root, "second", pending);
    let err = execute(&mut vm, pool, root).unwrap_err();
    let VmExit::Exception(t) = err else {
        panic!("expected a guest exception, got {err:?}");
    };
    assert_eq!(t.class, "Ljava/lang/NullPointerException;");
    assert_order(&vm, &[root, pending]);
    let fresh = task(&mut vm, pool);
    execute(&mut vm, pool, fresh).unwrap();
    assert_order(&vm, &[root, pending, fresh]);
}

#[test]
fn shutdown_drains_but_shutdown_now_returns_pending_tasks_in_order() {
    for class in [STOP, STOP_NOW] {
        let mut vm = chain_engine();
        let pool = single_executor(&mut vm);
        let [a, b] = std::array::from_fn(|_| task(&mut vm, pool));
        let fields = vec![
            ("pool".into(), Value::Obj(pool)),
            ("a".into(), Value::Obj(a)),
            ("b".into(), Value::Obj(b)),
        ];
        let stop = vm.heap.alloc_instance(class.into(), fields).unwrap();
        if class == STOP {
            let future = vm
                .invoke_instance(pool, "submit", SUBMIT, &[Value::Obj(stop)])
                .unwrap();
            let f = future.as_ref().unwrap().unwrap();
            let done = vm.invoke_instance(f, "isDone", "()Z", &[]).unwrap();
            assert_eq!(done, Value::Int(1));
            assert_order(&vm, &[a, b]);
        } else {
            execute(&mut vm, pool, stop).unwrap();
            let pending = vm.heap.get_field(stop, "pending").unwrap();
            let list = pending.as_ref().unwrap().unwrap();
            let size = vm.invoke_instance(list, "size", "()I", &[]).unwrap();
            assert_eq!(size, Value::Int(2));
            for (index, child) in [a, b].into_iter().enumerate() {
                let args = [Value::Int(index as i32)];
                let item = vm
                    .invoke_instance(list, "get", "(I)Ljava/lang/Object;", &args)
                    .unwrap();
                assert_eq!(item, Value::Obj(child));
                assert!(vm.heap.get_field(child, "order").is_err());
            }
        }
        for (name, during) in [("isShutdown", 1), ("isTerminated", 0)] {
            let observed = vm.heap.get_field(stop, name).unwrap();
            assert_eq!(observed, Value::Int(during));
            let after = vm.invoke_instance(pool, name, "()Z", &[]).unwrap();
            assert_eq!(after, Value::Int(1));
        }
        let rejected = "Ljava/util/concurrent/RejectedExecutionException;";
        assert!(vm.cp.is_subtype(rejected, "Ljava/lang/RuntimeException;"));
        for (name, sig) in [("execute", "(Ljava/lang/Runnable;)V"), ("submit", SUBMIT)] {
            let err = vm.invoke_instance(pool, name, sig, &[Value::Obj(a)]);
            assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == rejected));
        }
    }
}

#[test]
fn self_resubmission_stops_at_fuel_and_releases_the_executor() {
    let mut vm = chain_engine();
    let pool = single_executor(&mut vm);
    let root = task(&mut vm, pool);
    link(&mut vm, root, "first", root);
    vm.config.max_depth = 16;
    vm.config.fuel = 1024;
    let err = execute(&mut vm, pool, root).unwrap_err();
    assert!(matches!(err, VmExit::Error(e) if e.code == "VM_FUEL"));
    vm.reset_fuel_window();
    let fresh = task(&mut vm, pool);
    execute(&mut vm, pool, fresh).unwrap();
    let order = vm.heap.get_field(fresh, "order").unwrap();
    assert!(matches!(order, Value::Int(i) if i > 1));
}

#[test]
fn park_during_drain_reaches_the_green_thread_scheduler() {
    use rd_vm::threads::ThreadState;

    let mut vm = chain_engine();
    let pool = single_executor(&mut vm);
    let starter = task(&mut vm, pool);
    let root = task(&mut vm, pool);
    let park = vm.heap.alloc_instance(PARKING.into(), vec![]).unwrap();
    let pending = task(&mut vm, pool);
    link(&mut vm, starter, "first", root);
    link(&mut vm, root, "first", park);
    link(&mut vm, root, "second", pending);
    let thread = vm
        .heap
        .alloc_instance("Ljava/lang/Thread;".into(), vec![])
        .unwrap();
    let sig = "(Ljava/lang/Runnable;)V";
    let args = [Value::Obj(starter)];
    vm.invoke_instance(thread, "<init>", sig, &args).unwrap();
    vm.invoke_instance(thread, "start", "()V", &[]).unwrap();
    vm.invoke_instance(thread, "join", "()V", &[]).unwrap();
    assert_eq!(vm.threads.table[&thread].state, ThreadState::Parked);
    assert_order(&vm, &[root]);
    let fresh = task(&mut vm, pool);
    execute(&mut vm, pool, fresh).unwrap();
    assert_order(&vm, &[root, fresh]);
}

#[test]
fn non_jdk_constructor_signature_is_not_invented() {
    let mut e = probe_engine();
    let tpe = e
        .heap
        .alloc_instance(TPE.to_string(), Vec::new())
        .expect("alloc ThreadPoolExecutor");
    let r = e.invoke_instance(tpe, "<init>", "(I)V", &[Value::Int(1)]);
    assert!(r.is_err(), "a signature the JDK does not declare must fail");
}
