//! Guest-visible `android.util.StateSet`: DEX `sget-object` materializes
//! the shared WILD_CARD/NOTHING arrays and `invoke-static` reaches the
//! AOSP state-spec matching implementation.

mod common;

use common::*;
use rd_vm::framework::VIEW;
use rd_vm::heap::ElemKind;
use rd_vm::value::Value;
use rd_vm::{Engine, ObjRef, VmExit};

const STATE_SET: &str = "Landroid/util/StateSet;";
const PROBE: &str = "LStateSetProbe;";
const PRESSED: i32 = 0x0101_00a7;
const FOCUSED: i32 = 0x0101_009c;
const ENABLED: i32 = 0x0101_009e;

fn build_probe() -> DexBuilder {
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    let state_set_type = b.type_idx(STATE_SET);
    let wild = b.field_idx(STATE_SET, "[I", "WILD_CARD");
    let nothing = b.field_idx(STATE_SET, "[I", "NOTHING");
    let matches_proto = b.proto_idx("Z", vec!["[I".to_string(), "[I".to_string()]);
    let matches = b.method_idx(STATE_SET, matches_proto, "stateSetMatches");
    let init_proto = b.proto_idx("V", vec![]);
    let init = b.method_idx(STATE_SET, init_proto, "<init>");

    b.direct(
        probe,
        "wildCard",
        "[I",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 0, {
            let mut code = op21c(0x62, 0, wild); // sget-object v0, WILD_CARD
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );
    b.direct(
        probe,
        "nothing",
        "[I",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 0, {
            let mut code = op21c(0x62, 0, nothing); // sget-object v0, NOTHING
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );
    b.direct(
        probe,
        "matches",
        "Z",
        vec!["[I", "[I"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 2, 2, {
            // regs=4, ins=2: v2=spec, v3=set.
            let mut code = op35c(0x71, 2, matches, [2, 3, 0, 0, 0]);
            code.extend(op11x(0x0a, 0)); // move-result v0
            code.extend(op11x(0x0f, 0)); // return v0
            code
        })),
    );
    b.direct(
        probe,
        "make",
        STATE_SET,
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, {
            let mut code = op21c(0x22, 0, state_set_type); // new-instance v0, StateSet
            code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0])); // <init> {v0}
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );
    b
}

fn int_array(engine: &mut Engine, values: &[i32]) -> Value {
    let array = engine
        .heap
        .alloc_array_zeroed(ElemKind::Int, values.len(), "[I")
        .unwrap();
    *engine.heap.array_elems_mut(array).unwrap() = values.iter().map(|v| Value::Int(*v)).collect();
    Value::Obj(array)
}

fn ints(engine: &Engine, value: &Value) -> Vec<i32> {
    let Value::Obj(array) = value else {
        panic!("expected int array, got {value:?}");
    };
    engine
        .heap
        .as_array_elems(*array)
        .unwrap()
        .0
        .iter()
        .map(|v| v.as_int().unwrap())
        .collect()
}

#[test]
fn guest_state_set_sget_and_static_matching() {
    let mut engine = engine_of(&build_probe());

    let wild_first = engine
        .invoke_static(PROBE, "wildCard", "()[I", &[])
        .unwrap();
    let wild_second = engine
        .invoke_static(PROBE, "wildCard", "()[I", &[])
        .unwrap();
    assert_eq!(wild_first, wild_second, "WILD_CARD is one shared array");
    assert_eq!(ints(&engine, &wild_first), Vec::<i32>::new());
    let nothing = engine.invoke_static(PROBE, "nothing", "()[I", &[]).unwrap();
    assert_eq!(ints(&engine, &nothing), vec![0]);

    let spec = int_array(&mut engine, &[PRESSED, -FOCUSED]);
    let matching = int_array(&mut engine, &[PRESSED, ENABLED]);
    assert_eq!(
        engine
            .invoke_static(PROBE, "matches", "([I[I)Z", &[spec.clone(), matching])
            .unwrap(),
        Value::Int(1)
    );
    let prohibited = int_array(&mut engine, &[PRESSED, FOCUSED]);
    assert_eq!(
        engine
            .invoke_static(PROBE, "matches", "([I[I)Z", &[spec, prohibited])
            .unwrap(),
        Value::Int(0)
    );

    let Value::Obj(state_set) = engine
        .invoke_static(PROBE, "make", "()Landroid/util/StateSet;", &[])
        .unwrap()
    else {
        panic!("StateSet.<init> should produce an object");
    };
    assert_eq!(engine.heap.class_of(state_set).unwrap(), STATE_SET);
}

const CHECKED: i32 = 0x0101_00a0;
const SELECTED: i32 = 0x0101_00a1;
const ACTIVATED: i32 = 0x0101_02fe;
const CREATE_STATE: &str = "onCreateDrawableState";
const MERGE: &str = "mergeDrawableStates";

fn view(vm: &mut Engine, class: &str) -> ObjRef {
    let r = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, r).unwrap();
    r
}

fn drawable_state(vm: &mut Engine, r: ObjRef) -> Vec<i32> {
    let value = vm.invoke_instance(r, "getDrawableState", "()[I", &[]);
    ints(vm, &value.unwrap())
}

fn flag(vm: &mut Engine, r: ObjRef, name: &str, on: bool) {
    let args = [Value::Int(i32::from(on))];
    vm.invoke_instance(r, name, "(Z)V", &args).unwrap();
}

#[test]
fn drawable_state_tracks_view_flags_and_focus() {
    let mut vm = Engine::new(vec![], Default::default());
    let r = view(&mut vm, VIEW);
    assert_eq!(drawable_state(&mut vm, r), [ENABLED]);
    flag(&mut vm, r, "setSelected", true);
    flag(&mut vm, r, "setPressed", true);
    flag(&mut vm, r, "setActivated", true);
    vm.invoke_instance(r, "requestFocus", "()Z", &[]).unwrap();
    let expected = [FOCUSED, ENABLED, SELECTED, PRESSED, ACTIVATED];
    assert_eq!(drawable_state(&mut vm, r), expected);
    vm.invoke_instance(r, "clearFocus", "()V", &[]).unwrap();
    for name in ["setEnabled", "setSelected", "setPressed", "setActivated"] {
        flag(&mut vm, r, name, false);
    }
    assert!(drawable_state(&mut vm, r).is_empty());
    let pressed = vm.invoke_instance(r, "isPressed", "()Z", &[]).unwrap();
    assert_eq!(pressed, Value::Int(0));
}

#[test]
fn drawable_state_merge_uses_tail_room_and_preserves_identity() {
    let mut vm = Engine::new(vec![], Default::default());
    let base = int_array(&mut vm, &[ENABLED, 0, PRESSED, 0, 0]);
    let more = int_array(&mut vm, &[SELECTED, CHECKED]);
    let args = [base.clone(), more.clone()];
    let result = vm.invoke_static(VIEW, MERGE, "([I[I)[I", &args).unwrap();
    assert_eq!(result, base);
    let expected = [ENABLED, 0, PRESSED, SELECTED, CHECKED];
    assert_eq!(ints(&vm, &base), expected);
    assert_eq!(ints(&vm, &more), [SELECTED, CHECKED]);
    let error = vm.invoke_static(VIEW, MERGE, "([I[I)[I", &args);
    let bounds = "Ljava/lang/ArrayIndexOutOfBoundsException;";
    assert!(matches!(error, Err(VmExit::Exception(e)) if e.class == bounds));
    assert_eq!(ints(&vm, &base), expected);
    let args = [base, Value::Int(0)];
    let error = vm.invoke_static(VIEW, MERGE, "([I[I)[I", &args);
    let null = "Ljava/lang/NullPointerException;";
    assert!(matches!(error, Err(VmExit::Exception(e)) if e.class == null));
    let wrong = vm.heap.alloc_array_zeroed(ElemKind::Int, 1, "[Z").unwrap();
    let args = [int_array(&mut vm, &[0]), Value::Obj(wrong)];
    let error = vm.invoke_static(VIEW, MERGE, "([I[I)[I", &args);
    let store = "Ljava/lang/ArrayStoreException;";
    assert!(matches!(error, Err(VmExit::Exception(e)) if e.class == store));
}

#[test]
fn drawable_state_extra_space_is_charged_before_allocation() {
    let mut vm = Engine::new(vec![], Default::default());
    let r = view(&mut vm, "Landroid/widget/CheckBox;");
    assert_eq!(drawable_state(&mut vm, r), [ENABLED, 0]);
    flag(&mut vm, r, "setChecked", true);
    let args = [Value::Int(2)];
    let result = vm.invoke_instance(r, CREATE_STATE, "(I)[I", &args);
    assert_eq!(ints(&vm, &result.unwrap()), [ENABLED, CHECKED, 0, 0]);
    for (extra, class) in [
        (-1, "Ljava/lang/NegativeArraySizeException;"),
        (i32::MAX, "Ljava/lang/OutOfMemoryError;"),
    ] {
        let args = [Value::Int(extra)];
        let error = vm.invoke_instance(r, CREATE_STATE, "(I)[I", &args);
        assert!(matches!(error, Err(VmExit::Exception(e)) if e.class == class));
    }
    assert_eq!(drawable_state(&mut vm, r), [ENABLED, CHECKED]);
}

#[test]
fn dex_drawable_state_override_merges_after_compound_button_super() {
    let mut b = DexBuilder::new();
    let class = "LStateSwitch;";
    let parent = "Landroid/widget/CompoundButton;";
    let cls = b.class(class, parent);
    b.instance_field(cls, "custom", "[I");
    let custom = b.field_idx(class, "[I", "custom");
    let proto = b.proto_idx("[I", vec!["I".into()]);
    let create = b.method_idx(parent, proto, CREATE_STATE);
    let proto = b.proto_idx("[I", vec!["[I".into(), "[I".into()]);
    let merge = b.method_idx(VIEW, proto, MERGE);
    // 与 SwitchCompat 一样，先让父类预留空间，再原地合并，忽略 merge 的返回值。
    let mut body = op22b(0xd8, 2, 2, 1);
    body.extend(op35c(0x6f, 2, create, [1, 2, 0, 0, 0]));
    body.extend(op11x(0x0c, 2));
    body.extend(op22c(0x54, 0, 1, custom));
    body.extend(op35c(0x71, 2, merge, [2, 0, 0, 0, 0]));
    body.extend(op11x(0x11, 2));
    let code = b.code(3, 2, 2, body);
    b.r#virtual(cls, CREATE_STATE, "[I", vec!["I"], ACC_PUBLIC, Some(code));
    let mut vm = engine_of(&b);
    let r = view(&mut vm, class);
    let extra = int_array(&mut vm, &[0x7f01_0001]);
    vm.heap.put_field(r, "custom", extra).unwrap();
    flag(&mut vm, r, "setChecked", true);
    let expected = [ENABLED, CHECKED, 0x7f01_0001];
    assert_eq!(drawable_state(&mut vm, r), expected);
    flag(&mut vm, r, "setChecked", false);
    assert_eq!(drawable_state(&mut vm, r), [ENABLED, 0x7f01_0001, 0]);
}
