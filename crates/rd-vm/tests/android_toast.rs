mod common;
use common::apkfix::{build_apk_sdk, ArscFix};
use common::*;
use rd_vm::framework::{ACTIVITY, APPLICATION, CONTEXT, VIEW};
use rd_vm::{Engine, ObjRef, Value, VmExit};

const TOAST: &str = "Landroid/widget/Toast;";
const RES: &str = "(Landroid/content/Context;II)Landroid/widget/Toast;";
const CS: &str = "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;";
const NOT_FOUND: &str = "Landroid/content/res/Resources$NotFoundException;";

fn object(vm: &mut Engine, class: &str) -> ObjRef {
    let r = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, r).unwrap();
    r
}

fn string(vm: &mut Engine, text: &str) -> Value {
    Value::Obj(vm.heap.alloc_string(text.into()).unwrap())
}

fn make(vm: &mut Engine, ctx: ObjRef, sig: &str, text: Value, duration: i32) -> ObjRef {
    let args = [Value::Obj(ctx), text, Value::Int(duration)];
    let result = vm.invoke_static(TOAST, "makeText", sig, &args).unwrap();
    let toast = result.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.class_of(toast).unwrap(), TOAST);
    toast
}

fn action(vm: &mut Engine, toast: ObjRef, name: &str) {
    let result = vm.invoke_instance(toast, name, "()V", &[]);
    assert_eq!(result.unwrap(), Value::Null);
}

fn expect_exception(result: Result<Value, VmExit>, expected: &str) {
    match result {
        Err(VmExit::Exception(t)) => assert_eq!(t.class, expected),
        other => panic!("expected {expected}, got {other:?}"),
    }
}

fn expect_text(vm: &Engine, text: &str) {
    let model = vm.screen_model();
    assert_eq!(model.texts.len(), 1, "{model:?}");
    assert_eq!(model.texts[0].text, text);
    assert!(model.texts[0].pass_through);
    assert!(model.targets.is_empty());
}

#[test]
fn toast_resources_are_resolved_at_assignment_and_fail_atomically() {
    let mut arsc = ArscFix::new();
    let id = arsc.add_string("warning", "Try again") as i32;
    arsc.add_string_lang("warning", "Erneut versuchen", "de");
    let wrong = arsc.add_id("button") as i32;
    let bytes = build_apk_sdk("test.toast", "LMain;", arsc.build(), vec![], 26, 37);
    let mut vm = Engine::new(vec![], Default::default());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let ctx = object(&mut vm, APPLICATION);
    let toast = make(&mut vm, ctx, RES, Value::Int(id), 0);
    vm.m10_set_locale("de-DE").unwrap();
    assert!(!vm.has_frame());
    action(&mut vm, toast, "show");
    expect_text(&vm, "Try again");
    vm.invoke_instance(toast, "setText", "(I)V", &[Value::Int(id)])
        .unwrap();
    for invalid in [0, wrong, 0x7f01_ffff] {
        let args = [Value::Obj(ctx), Value::Int(invalid), Value::Int(0)];
        let call = vm.invoke_static(TOAST, "makeText", RES, &args);
        expect_exception(call, NOT_FOUND);
        let set = vm.invoke_instance(toast, "setText", "(I)V", &args[1..2]);
        expect_exception(set, NOT_FOUND);
    }
    expect_text(&vm, "Try again");
    action(&mut vm, toast, "show");
    expect_text(&vm, "Erneut versuchen");
}

#[test]
fn toast_rejects_bad_signatures_and_invalid_arguments() {
    let mut vm = Engine::new(vec![], Default::default());
    vm.set_runtime_sdk(34);
    vm.set_target_sdk(37);
    let ctx = object(&mut vm, APPLICATION);
    let args = [Value::Null, Value::Int(1), Value::Int(0)];
    let call = vm.invoke_static(TOAST, "makeText", RES, &args);
    expect_exception(call, "Ljava/lang/NullPointerException;");
    let wrong = "(Landroid/content/Context;II)Ljava/lang/Object;";
    let call = vm.invoke_static(TOAST, "makeText", wrong, &args);
    assert!(matches!(call, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
    let args = [Value::Obj(ctx), Value::Obj(ctx), Value::Int(1)];
    let call = vm.invoke_static(TOAST, "makeText", CS, &args);
    expect_exception(call, "Ljava/lang/ClassCastException;");
    let toast = make(&mut vm, ctx, CS, Value::Int(0), 0);
    let bad = vm.invoke_instance(toast, "show", "(I)V", &[Value::Int(0)]);
    assert!(matches!(bad, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
    let show = vm.invoke_instance(toast, "show", "()V", &[]);
    expect_exception(show, "Ljava/lang/IllegalStateException;");
    assert!(!vm.has_frame());
}

#[test]
fn toast_snapshots_char_sequence_and_replaces_only_in_its_engine() {
    let mut vm = Engine::new(vec![], Default::default());
    let ctx = object(&mut vm, ACTIVITY);
    let sb = vm.new_instance("Ljava/lang/StringBuilder;").unwrap();
    let append = "(I)Ljava/lang/StringBuilder;";
    let first = make(&mut vm, ctx, CS, Value::Obj(sb), 0);
    vm.invoke_instance(sb, "append", append, &[Value::Int(12)])
        .unwrap();
    action(&mut vm, first, "show");
    vm.invoke_instance(sb, "append", append, &[Value::Int(34)])
        .unwrap();
    vm.advance_clock(1_999).unwrap();
    expect_text(&vm, "12");
    action(&mut vm, first, "show");
    vm.advance_clock(1).unwrap();
    expect_text(&vm, "1234");
    let mut other = Engine::new(vec![], Default::default());
    assert!(!other.has_frame());
    let ctx2 = object(&mut other, APPLICATION);
    let label = string(&mut other, "other");
    let independent = make(&mut other, ctx2, CS, label, 0);
    action(&mut other, independent, "show");
    let label = string(&mut vm, "next");
    let second = make(&mut vm, ctx, CS, label, 0);
    vm.invoke_instance(second, "setDuration", "(I)V", &[Value::Int(1)])
        .unwrap();
    let duration = vm.invoke_instance(second, "getDuration", "()I", &[]);
    assert_eq!(duration.unwrap(), Value::Int(1));
    action(&mut vm, second, "show");
    action(&mut vm, first, "cancel");
    vm.advance_clock(3_499).unwrap();
    expect_text(&vm, "next");
    vm.advance_clock(1).unwrap();
    assert!(!vm.has_frame());
    expect_text(&other, "other");
    action(&mut other, independent, "cancel");
    action(&mut other, independent, "cancel");
    assert!(!other.has_frame());
}

#[test]
fn toast_gc_roots_cover_the_displayed_snapshot_until_expiry() {
    let mut vm = Engine::new(vec![], Default::default());
    for _ in 0..64 {
        vm.heap.alloc_string("padding".into()).unwrap();
    }
    let ctx = object(&mut vm, APPLICATION);
    let old = vm.heap.alloc_string("old".into()).unwrap();
    let toast = make(&mut vm, ctx, CS, Value::Obj(old), 0);
    action(&mut vm, toast, "show");
    let next = string(&mut vm, "replacement");
    let sig = "(Ljava/lang/CharSequence;)V";
    vm.invoke_instance(toast, "setText", sig, &[next]).unwrap();
    vm.gc_minor();
    vm.gc();
    expect_text(&vm, "old");
    action(&mut vm, toast, "show");
    vm.gc();
    assert_eq!(vm.heap.class_of(old).unwrap(), rd_vm::gc::FREED_CLASS);
    vm.advance_clock(1_999).unwrap();
    expect_text(&vm, "replacement");
    vm.advance_clock(1).unwrap();
    vm.gc();
    assert_eq!(vm.heap.class_of(toast).unwrap(), rd_vm::gc::FREED_CLASS);
    assert!(!vm.has_frame());
}

#[test]
fn toast_overlay_changes_pixels_but_not_window_targets_or_back() {
    let mut vm = Engine::new(vec![], Default::default());
    vm.set_runtime_sdk(34);
    vm.set_target_sdk(37);
    let activity = object(&mut vm, ACTIVITY);
    vm.fw.current_activity = Some(activity);
    let root = object(&mut vm, VIEW);
    let sig = "(Landroid/view/View;)V";
    vm.invoke_instance(activity, "setContentView", sig, &[Value::Obj(root)])
        .unwrap();
    vm.invoke_instance(root, "setClickable", "(Z)V", &[Value::Int(1)])
        .unwrap();
    let (w, h) = vm.viewport_px();
    let bounds = [0, 0, w, h].map(Value::Int);
    vm.invoke_instance(root, "layout", "(IIII)V", &bounds)
        .unwrap();
    assert_eq!(vm.draw_frame().unwrap(), 0);
    let tree = vm.dump_ui();
    let before = vm.screen_model().fingerprint;
    let input = format!("first\nsecond\n{}", "长".repeat(1_024));
    let text = string(&mut vm, &input);
    let toast = make(&mut vm, activity, CS, text, 0);
    action(&mut vm, toast, "show");
    assert_eq!(vm.draw_frame().unwrap(), 3);
    assert!(vm.has_frame());
    let model = vm.screen_model();
    assert_ne!(before, model.fingerprint);
    assert_eq!(model.texts.len(), 2);
    assert_eq!(model.texts[0].text, "first");
    assert_eq!(model.texts[1].text, "second…");
    assert!(model.targets.is_empty());
    let (x, y) = model.texts[0].center();
    assert!(vm.view_at_point(x, y).unwrap().clickable);
    assert_eq!(vm.dump_ui(), tree);
    let mut rgb = vec![0; w as usize * h as usize * 3];
    vm.rasterize_frame(&mut rgb, w as usize, h as usize);
    assert!(rgb.iter().any(|&v| v > 200));
    assert!(rgb.iter().any(|&v| (30..60).contains(&v)));
    assert_eq!(rgb[0], 0);
    action(&mut vm, toast, "cancel");
    assert_eq!(vm.screen_model().fingerprint, before);
    rgb.fill(0);
    vm.rasterize_frame(&mut rgb, w as usize, h as usize);
    assert!(rgb.iter().all(|&v| v == 0));
    action(&mut vm, toast, "show");
    assert!(vm.key_event("BACK").unwrap().delivered);
    assert!(vm.activity_is_finished());
}

#[test]
fn toast_dex_permission_denial_runs_through_the_main_looper() {
    const OWNER: &str = "LPermissionActivity;";
    const CAMERA: &str = "android.permission.CAMERA";
    let mut arsc = ArscFix::new();
    let id = arsc.add_string("denied", "Permission denied") as i32;
    let bytes = build_apk_sdk("test.toast", OWNER, arsc.build(), vec![], 26, 37);
    let mut b = DexBuilder::new();
    let cls = b.class(OWNER, ACTIVITY);
    let strings = "[Ljava/lang/String;";
    let array = b.type_idx(strings);
    let camera = b.intern(CAMERA) as u16;
    let proto = b.proto_idx("V", vec![strings.into(), "I".into()]);
    let request = b.method_idx(ACTIVITY, proto, "requestPermissions");
    let mut resume = op21c(0x1a, 0, camera);
    resume.extend(op35c(0x24, 1, array, [0; 5]));
    resume.extend(op11x(0x0c, 0));
    resume.extend(op11n(0x12, 1, 1));
    resume.extend(op35c(0x6e, 3, request, [2, 0, 1, 0, 0]));
    resume.extend(op10x(0x0e));
    let code = b.code(3, 1, 3, resume);
    b.r#virtual(cls, "onResume", "V", vec![], ACC_PUBLIC, Some(code));

    let no_args = b.proto_idx(CONTEXT, vec![]);
    let app = b.method_idx(CONTEXT, no_args, "getApplicationContext");
    let proto = b.proto_idx(TOAST, vec![CONTEXT.into(), "I".into(), "I".into()]);
    let factory = b.method_idx(TOAST, proto, "makeText");
    let long = b.field_idx(TOAST, "I", "LENGTH_LONG");
    let void = b.proto_idx("V", vec![]);
    let show = b.method_idx(TOAST, void, "show");
    // 只有 grantResults[0] 非零时才能进入提示分支，避免授权结果错误时误通过。
    let mut result = op11n(0x12, 0, 0);
    result.extend(op23x(0x44, 0, 6, 0));
    result.extend(op21s(0x39, 0, 3));
    result.extend(op10x(0x0e));
    result.extend(op35c(0x6e, 1, app, [3, 0, 0, 0, 0]));
    result.extend(op11x(0x0c, 0));
    result.extend(op31t(0x14, 1, id));
    result.extend(op21c(0x60, 2, long));
    result.extend(op35c(0x71, 3, factory, [0, 1, 2, 0, 0]));
    result.extend(op11x(0x0c, 0));
    result.extend(op35c(0x6e, 1, show, [0; 5]));
    result.extend(op10x(0x0e));
    let code = b.code(7, 4, 3, result);
    let params = vec!["I", strings, "[I"];
    let callback = "onRequestPermissionsResult";
    b.r#virtual(cls, callback, "V", params, ACC_PUBLIC, Some(code));

    let mut vm = engine_of(&b);
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    vm.set_granted_permissions([]);
    let activity = vm.launch_app(OWNER, "test.toast", vec![]).unwrap();
    let args = [string(&mut vm, CAMERA)];
    let sig = "(Ljava/lang/String;)I";
    let granted = vm.invoke_instance(activity, "checkSelfPermission", sig, &args);
    assert_eq!(granted.unwrap(), Value::Int(-1));
    vm.advance_clock(3_499).unwrap();
    expect_text(&vm, "Permission denied");
    vm.advance_clock(1).unwrap();
    assert!(!vm.has_frame());
}

#[test]
#[ignore = "需要经 SHA-256 校验的 Binary Eye APK"]
fn binaryeye_toast_dex_and_resources() {
    let path = std::env::var_os("RD_BINARYEYE_APK").unwrap();
    let apk = rd_apk::Apk::open(std::path::Path::new(&path)).unwrap();
    let id = 0x7f11_005e;
    let res = apk.arsc.as_ref().unwrap();
    assert_eq!(res.resolve_name(id).unwrap(), "@string/camera_error");
    let bytes = apk.zip.read("classes.dex").unwrap();
    let dex = rd_dex::Dex::parse(bytes).unwrap();
    let mut vm = Engine::new(vec![dex], Default::default());
    vm.set_resources(apk);
    vm.set_runtime_sdk(34);
    vm.set_granted_permissions([]);
    let ctx = object(&mut vm, APPLICATION);
    let args = [Value::Int(id as i32)];
    let integer = "Ljava/lang/Integer;";
    let sig = "(I)Ljava/lang/Integer;";
    let boxed = vm.invoke_static(integer, "valueOf", sig, &args).unwrap();
    // 仅验证原包提示方法及其静态字段；启动与交互必须另由同进程 MCP 场景验证。
    let display = |vm: &mut Engine, arg: Value| {
        let sig = "(Landroid/content/Context;Ljava/lang/Object;)V";
        let args = [Value::Obj(ctx), arg];
        vm.invoke_static("Lps0;", "E", sig, &args).unwrap();
    };
    display(&mut vm, boxed.clone());
    expect_text(&vm, "Can't access camera, please try again");
    let literal = string(&mut vm, "Literal");
    display(&mut vm, literal);
    expect_text(&vm, "Literal");
    vm.m10_set_locale("zh-CN").unwrap();
    display(&mut vm, boxed);
    expect_text(&vm, "无法访问相机，请重试");
    display(&mut vm, Value::Null);
    assert!(!vm.has_frame());
}
