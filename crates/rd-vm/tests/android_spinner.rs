mod common;
use common::apkfix::{a, build_apk, build_axml, ArscFix, AxNode, AxVal};
use common::*;
use rd_vm::framework::{ACTIVITY, CONTEXT, VIEW};
use rd_vm::heap::ElemKind;
use rd_vm::{Engine, ObjRef, Value, VmExit};

const SPINNER: &str = "Landroid/widget/Spinner;";
const ADAPTER: &str = "Landroid/widget/ArrayAdapter;";
const PARENT: &str = "Landroid/widget/AdapterView;";
const SET: &str = "(Landroid/widget/SpinnerAdapter;)V";
const GET: &str = "()Landroid/widget/SpinnerAdapter;";
const LISTEN: &str = "(Landroid/widget/AdapterView$OnItemSelectedListener;)V";
const FACTORY: &str = "(Landroid/content/Context;II)Landroid/widget/ArrayAdapter;";
const ITEM: &str = "()Ljava/lang/Object;";
const ROW: i32 = 0x0109_0008;

fn alloc(vm: &mut Engine, class: &str) -> ObjRef {
    let r = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, r).unwrap();
    r
}

fn get(vm: &mut Engine, recv: ObjRef, name: &str, sig: &str) -> Value {
    vm.invoke_instance(recv, name, sig, &[]).unwrap()
}

fn set(vm: &mut Engine, recv: ObjRef, name: &str, sig: &str, value: Value) {
    let result = vm.invoke_instance(recv, name, sig, &[value]);
    assert_eq!(result.unwrap(), Value::Null);
}

fn select(vm: &mut Engine, view: ObjRef, pos: i32) {
    set(vm, view, "setSelection", "(I)V", Value::Int(pos));
}

fn selected_text(vm: &mut Engine, view: ObjRef) -> String {
    let value = get(vm, view, "getSelectedItem", ITEM);
    let r = value.as_ref().unwrap().unwrap();
    vm.heap.as_str(r).unwrap().to_string()
}

fn from_resource(vm: &mut Engine, ctx: ObjRef, id: i32) -> Result<Value, VmExit> {
    let args = [Value::Obj(ctx), Value::Int(id), Value::Int(ROW)];
    vm.invoke_static(ADAPTER, "createFromResource", FACTORY, &args)
}

#[cfg(feature = "advanced-components")]
#[test]
fn ime_selection_does_not_capture_spinner_selection() {
    let mut vm = Engine::new(vec![], Default::default());
    let spinner = alloc(&mut vm, SPINNER);
    let editor = "Landroid/widget/EditText;";
    let edit = alloc(&mut vm, editor);
    let text = Value::Obj(vm.heap.alloc_string("abc".into()).unwrap());
    let chars = "(Ljava/lang/CharSequence;)V";
    set(&mut vm, edit, "setText", chars, text);
    let name = "setSelection";
    let range = [Value::Int(1), Value::Int(2)];
    vm.invoke_instance(edit, name, "(II)V", &range).unwrap();
    select(&mut vm, spinner, 1);
    let animated = [Value::Int(0), Value::Int(1)];
    let result = vm.invoke_instance(spinner, name, "(IZ)V", &animated);
    assert_eq!(result.unwrap(), Value::Null);
    assert_eq!(vm.fw.m9.focused, Some(edit));
    let start = "getSelectionStart";
    let end = "getSelectionEnd";
    assert_eq!(get(&mut vm, edit, start, "()I"), Value::Int(1));
    assert_eq!(get(&mut vm, edit, end, "()I"), Value::Int(2));
    for query in [start, end] {
        let result = rd_vm::m9::call_instance(&mut vm, SPINNER, query, "()I", spinner, &[]);
        assert_eq!(result.unwrap(), None);
    }
    let other = rd_vm::m9::call_instance(&mut vm, editor, name, "(IZ)V", edit, &animated);
    assert_eq!(other.unwrap(), None);

    let connection = "Landroid/view/inputmethod/BaseInputConnection;";
    let conn = alloc(&mut vm, connection);
    let args = [Value::Obj(edit), Value::Int(1)];
    let init = "(Landroid/view/View;Z)V";
    vm.invoke_instance(conn, "<init>", init, &args).unwrap();
    let selection = [Value::Int(0), Value::Int(1)];
    let ok = vm.invoke_instance(conn, name, "(II)Z", &selection);
    assert_eq!(ok.unwrap(), Value::Int(1));
    assert_eq!(get(&mut vm, edit, start, "()I"), Value::Int(0));
    set(&mut vm, edit, name, "(I)V", Value::Int(2));
    assert_eq!(get(&mut vm, edit, start, "()I"), Value::Int(2));
    assert_eq!(get(&mut vm, edit, end, "()I"), Value::Int(2));
}

#[test]
fn spinner_xml_resolves_localized_entries_and_exposes_a_single_row() {
    let mut res = ArscFix::new();
    let layout = res.add_layout_file("main");
    let first = res.add_string("first", "Red");
    res.add_string_lang("first", "Rot", "de");
    let second = res.add_string("second", "Blue");
    let choices = res.add_string_array_refs("colors", &[first, second]);
    let attrs = vec![a(true, "entries", AxVal::Ref(choices))];
    let xml = build_axml(&AxNode::new("Spinner", attrs, vec![]));
    let extras = vec![("res/layout/main.xml", xml)];
    let bytes = build_apk("com.test", "LMain;", res.build(), extras);
    let mut vm = Engine::new(vec![], Default::default());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    vm.m10_set_locale("de-DE").unwrap();
    let ctx = alloc(&mut vm, ACTIVITY);
    vm.fw.current_activity = Some(ctx);
    let view = rd_vm::inflate::inflate_resource(&mut vm, layout).unwrap();
    assert_eq!(vm.heap.class_of(view).unwrap(), SPINNER);
    let sig = "(Landroid/view/View;)V";
    set(&mut vm, ctx, "setContentView", sig, Value::Obj(view));
    assert_eq!(get(&mut vm, view, "getCount", "()I"), Value::Int(2));
    assert_eq!(selected_text(&mut vm, view), "Rot");
    assert_eq!(vm.view_tree().unwrap().text, "Rot");
    let args = [Value::Int(0x4000_0120), Value::Int(0x8000_0200u32 as i32)];
    vm.invoke_instance(view, "measure", "(II)V", &args).unwrap();
    let height = get(&mut vm, view, "getMeasuredHeight", "()I");
    assert_eq!(height, Value::Int(48));
    select(&mut vm, view, 1);
    assert_eq!(vm.view_tree().unwrap().text, "Blue");
    let result = from_resource(&mut vm, ctx, first as i32);
    let missing = "Landroid/content/res/Resources$NotFoundException;";
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == missing));
    assert_eq!(selected_text(&mut vm, view), "Blue");
}

#[test]
fn spinner_list_tracks_selection_replacement_and_no_selection() {
    let mut vm = Engine::new(vec![], Default::default());
    let ctx = alloc(&mut vm, CONTEXT);
    let view = alloc(&mut vm, SPINNER);
    let adapter = alloc(&mut vm, ADAPTER);
    let list = vm.new_instance("Ljava/util/ArrayList;").unwrap();
    let sig = "(Landroid/content/Context;ILjava/util/List;)V";
    let args = [Value::Obj(ctx), Value::Int(ROW), Value::Obj(list)];
    vm.invoke_instance(adapter, "<init>", sig, &args).unwrap();
    let dropdown = Value::Int(0x0109_0009);
    set(
        &mut vm,
        adapter,
        "setDropDownViewResource",
        "(I)V",
        dropdown,
    );
    set(&mut vm, view, "setAdapter", SET, Value::Obj(adapter));
    let position = "getSelectedItemPosition";
    assert_eq!(get(&mut vm, view, position, "()I"), Value::Int(-1));
    assert_eq!(get(&mut vm, view, "getSelectedItem", ITEM), Value::Null);
    let add = "(Ljava/lang/Object;)Z";
    for label in ["One", "Two"] {
        let args = [Value::Obj(vm.heap.alloc_string(label.into()).unwrap())];
        vm.invoke_instance(list, "add", add, &args).unwrap();
    }
    assert_eq!(get(&mut vm, adapter, "getCount", "()I"), Value::Int(2));
    let args = [Value::Int(1), Value::Int(0)];
    vm.invoke_instance(view, "setSelection", "(IZ)V", &args)
        .unwrap();
    assert_eq!(selected_text(&mut vm, view), "Two");
    assert_eq!(get(&mut vm, view, position, "()I"), Value::Int(1));
    let current = get(&mut vm, view, "getAdapter", GET);
    assert_eq!(current, Value::Obj(adapter));
    let invalid = alloc(&mut vm, "Ljava/lang/Object;");
    let args = [Value::Obj(invalid)];
    let result = vm.invoke_instance(view, "setAdapter", SET, &args);
    assert!(matches!(result, Err(VmExit::Error(e)) if e.code == "NOT_IMPLEMENTED"));
    assert_eq!(selected_text(&mut vm, view), "Two");
    select(&mut vm, view, i32::MAX);
    assert_eq!(get(&mut vm, view, position, "()I"), Value::Int(-1));
    let id = get(&mut vm, view, "getSelectedItemId", "()J");
    assert_eq!(id, Value::Long(i64::MIN));
    set(&mut vm, view, "setAdapter", SET, Value::Int(0));
    assert_eq!(get(&mut vm, view, "getAdapter", GET), Value::Null);
    assert_eq!(get(&mut vm, view, "getCount", "()I"), Value::Int(0));
}

const OBSERVER: &str = "LSelectionObserver;";

fn listener_dex() -> DexBuilder {
    let mut b = DexBuilder::new();
    let cls = b.class(OBSERVER, "Ljava/lang/Object;");
    b.instance_field(cls, "pos", "I");
    b.instance_field(cls, "id", "J");
    b.instance_field(cls, "row", VIEW);
    b.instance_field(cls, "calls", "I");
    let pos = b.field_idx(OBSERVER, "I", "pos");
    let id = b.field_idx(OBSERVER, "J", "id");
    let row = b.field_idx(OBSERVER, VIEW, "row");
    let calls = b.field_idx(OBSERVER, "I", "calls");
    let proto = b.proto_idx("V", vec!["I".into()]);
    let select = b.method_idx(PARENT, proto, "setSelection");
    // v1 是监听器，v2..v6 依次为父控件、选中视图、位置和占两槽的行 ID。
    let mut body = op22c(0x59, 4, 1, pos);
    body.extend(op22c(0x5a, 5, 1, id));
    body.extend(op22c(0x5b, 3, 1, row));
    body.extend(op22c(0x52, 0, 1, calls));
    body.extend(op22b(0xd8, 0, 0, 1));
    body.extend(op22c(0x59, 0, 1, calls));
    body.extend(op35c(0x6e, 2, select, [2, 4, 0, 0, 0]));
    body.extend(op10x(0x0e));
    let code = b.code(7, 6, 2, body);
    let args = vec![PARENT, VIEW, "I", "J"];
    b.r#virtual(cls, "onItemSelected", "V", args, ACC_PUBLIC, Some(code));
    let mut empty = op11n(0x12, 0, -1);
    empty.extend(op22c(0x59, 0, 1, pos));
    empty.extend(op10x(0x0e));
    let code = b.code(3, 2, 0, empty);
    let args = vec![PARENT];
    b.r#virtual(cls, "onNothingSelected", "V", args, ACC_PUBLIC, Some(code));
    b
}

#[test]
fn spinner_dispatches_coalesced_dex_selection_and_releases_pending_roots() {
    let mut vm = engine_of(&listener_dex());
    for _ in 0..96 {
        vm.heap.alloc_string("padding".into()).unwrap();
    }
    let view = alloc(&mut vm, SPINNER);
    let ctx = alloc(&mut vm, CONTEXT);
    let adapter = alloc(&mut vm, ADAPTER);
    let listener = alloc(&mut vm, OBSERVER);
    vm.heap.put_field(listener, "calls", Value::Int(0)).unwrap();
    let data = vm
        .heap
        .alloc_array(ElemKind::Obj, 2, "Ljava/lang/String;")
        .unwrap();
    for text in ["Alpha", "Beta"] {
        let label = Value::Obj(vm.heap.alloc_string(text.into()).unwrap());
        vm.heap.array_elems_mut(data).unwrap().push(label);
    }
    let args = [Value::Obj(ctx), Value::Int(ROW), Value::Obj(data)];
    let sig = "(Landroid/content/Context;I[Ljava/lang/Object;)V";
    vm.invoke_instance(adapter, "<init>", sig, &args).unwrap();
    set(&mut vm, view, "setAdapter", SET, Value::Obj(adapter));
    let register = "setOnItemSelectedListener";
    set(&mut vm, view, register, LISTEN, Value::Obj(listener));
    select(&mut vm, view, 1);
    select(&mut vm, view, 1);
    assert_eq!(vm.looper_pending(), 1);
    vm.gc();
    let read = |vm: &Engine, key| vm.heap.get_field(listener, key).unwrap();
    assert_eq!(read(&vm, "calls"), Value::Int(0));
    vm.drain_looper().unwrap();
    assert_eq!(read(&vm, "calls"), Value::Int(1));
    assert_eq!(read(&vm, "pos"), Value::Int(1));
    assert_eq!(read(&vm, "id"), Value::Long(1));
    let row = read(&vm, "row").as_ref().unwrap().unwrap();
    let text = get(&mut vm, row, "getText", "()Ljava/lang/CharSequence;");
    let text = text.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.as_str(text).unwrap(), "Beta");
    assert_eq!(vm.looper_pending(), 0);
    select(&mut vm, view, 0);
    assert_eq!(vm.looper_pending(), 1);
    select(&mut vm, view, 1);
    assert_eq!(vm.looper_pending(), 0);
    assert_eq!(vm.drain_looper().unwrap(), 0);
    assert_eq!(read(&vm, "calls"), Value::Int(1));
    set(&mut vm, view, "setAdapter", SET, Value::Null);
    vm.drain_looper().unwrap();
    assert_eq!(read(&vm, "pos"), Value::Int(-1));
    set(&mut vm, view, "setAdapter", SET, Value::Obj(adapter));
    set(&mut vm, view, register, LISTEN, Value::Null);
    vm.drain_looper().unwrap();
    assert_eq!(read(&vm, "calls"), Value::Int(1));
    vm.gc();
    for r in [view, adapter, data, listener] {
        assert_eq!(vm.heap.class_of(r).unwrap(), rd_vm::gc::FREED_CLASS);
    }
}

#[test]
fn spinner_dex_callback_binds_a_second_adapter_before_its_selection_is_delivered() {
    let mut res = ArscFix::new();
    let low = res.add_string("low", "Low");
    let high = res.add_string("high", "High");
    let choices = res.add_string_array_refs("levels", &[low, high]);
    let apk = build_apk("com.test", "LMain;", res.build(), vec![]);
    let mut b = listener_dex();
    let binder = "LBindLevels;";
    let cls = b.class(binder, "Ljava/lang/Object;");
    b.instance_field(cls, "levels", SPINNER);
    let levels = b.field_idx(binder, SPINNER, "levels");
    let ctx = b.proto_idx(CONTEXT, vec![]);
    let context = b.method_idx(VIEW, ctx, "getContext");
    let factory = b.proto_idx(ADAPTER, vec![CONTEXT.into(), "I".into(), "I".into()]);
    let create = b.method_idx(ADAPTER, factory, "createFromResource");
    let adapter = "Landroid/widget/SpinnerAdapter;";
    let setter = b.proto_idx("V", vec![adapter.into()]);
    let bind = b.method_idx(SPINNER, setter, "setAdapter");
    let getter = b.proto_idx(adapter, vec![]);
    let read = b.method_idx("Landroid/widget/AbsSpinner;", getter, "getAdapter");
    let int = b.proto_idx("I", vec![]);
    let count = b.method_idx("Landroid/widget/Adapter;", int, "getCount");
    let index = b.proto_idx("V", vec!["I".into()]);
    let choose = b.method_idx(PARENT, index, "setSelection");
    // v4 是监听器。子控件默认选中第 0 项，回调返回前改为最后一项，只应通知一次。
    let mut body = op22c(0x54, 0, 4, levels);
    body.extend(op35c(0x6e, 1, context, [0; 5]));
    body.extend(op11x(0x0c, 1));
    body.extend(op31t(0x14, 2, choices as i32));
    body.extend(op31t(0x14, 3, ROW));
    body.extend(op35c(0x71, 3, create, [1, 2, 3, 0, 0]));
    body.extend(op11x(0x0c, 1));
    body.extend(op35c(0x6e, 2, bind, [0, 1, 0, 0, 0]));
    body.extend(op35c(0x6e, 1, read, [0; 5]));
    body.extend(op11x(0x0c, 1));
    body.extend(op35c(0x72, 1, count, [1, 0, 0, 0, 0]));
    body.extend(op11x(0x0a, 1));
    body.extend(op22b(0xd8, 1, 1, -1));
    body.extend(op35c(0x6e, 2, choose, [0, 1, 0, 0, 0]));
    body.extend(op10x(0x0e));
    let code = b.code(10, 6, 3, body);
    let params = vec![PARENT, VIEW, "I", "J"];
    b.r#virtual(cls, "onItemSelected", "V", params, ACC_PUBLIC, Some(code));

    let mut vm = engine_of(&b);
    vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
    let activity = alloc(&mut vm, ACTIVITY);
    vm.fw.current_activity = Some(activity);
    let format = alloc(&mut vm, SPINNER);
    let levels = alloc(&mut vm, SPINNER);
    let binder = alloc(&mut vm, binder);
    let observer = alloc(&mut vm, OBSERVER);
    vm.heap.put_field(observer, "calls", Value::Int(0)).unwrap();
    let register = "setOnItemSelectedListener";
    let adapter = from_resource(&mut vm, activity, choices as i32).unwrap();
    set(&mut vm, format, "setAdapter", SET, adapter);
    set(&mut vm, format, register, LISTEN, Value::Obj(binder));
    vm.heap
        .put_field(binder, "levels", Value::Obj(levels))
        .unwrap();
    set(&mut vm, levels, register, LISTEN, Value::Obj(observer));
    assert_eq!(get(&mut vm, levels, "getAdapter", GET), Value::Null);
    vm.gc();
    assert_eq!(vm.drain_looper().unwrap(), 2);
    assert_eq!(selected_text(&mut vm, levels), "High");
    let calls = vm.heap.get_field(observer, "calls").unwrap();
    assert_eq!(calls, Value::Int(1));
    assert_eq!(vm.heap.get_field(observer, "pos").unwrap(), Value::Int(1));
    assert_eq!(vm.looper_pending(), 0);
}

#[test]
#[ignore = "需要经 SHA-256 校验的 Binary Eye APK"]
fn binaryeye_spinner_resource_entries() {
    let path = std::env::var_os("RD_BINARYEYE_APK").unwrap();
    let apk = rd_apk::Apk::open(std::path::Path::new(&path)).unwrap();
    let mut vm = Engine::new(vec![], Default::default());
    vm.set_resources(apk);
    vm.set_runtime_sdk(34);
    let ctx = alloc(&mut vm, ACTIVITY);
    let view = alloc(&mut vm, SPINNER);
    for (id, count, label) in [
        (0x7f03_000d, 4, "Black on white"),
        (0x7f03_0018, 4, "Low (~7% correction)"),
        (0x7f03_0000, 9, "0%"),
    ] {
        let adapter = from_resource(&mut vm, ctx, id).unwrap();
        set(&mut vm, view, "setAdapter", SET, adapter);
        assert_eq!(get(&mut vm, view, "getCount", "()I"), Value::Int(count));
        assert_eq!(selected_text(&mut vm, view), label);
    }
}
