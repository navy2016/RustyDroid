//! D8 may declare an inherited Android method on an app subclass.
#[macro_use]
mod common;
use common::*;
use rd_vm::{framework::HostObj, heap::HeapObj, Value, VmExit};
const ACC_CONSTRUCTOR: u32 = 0x1_0000;
fn fixture(override_id: bool) -> rd_vm::Engine {
    let mut b = DexBuilder::new();
    let custom = b.class("LCustomEdit;", "Landroid/widget/EditText;");
    let caller = b.class("LCaso;", "Ljava/lang/Object;");
    let pi = b.proto_idx("V", vec!["I".into()]);
    let pt = b.proto_idx("V", vec!["Ljava/lang/CharSequence;".into()]);
    let setid = b.method_idx(
        if override_id {
            "Landroid/view/View;"
        } else {
            "LCustomEdit;"
        },
        pi,
        "setId",
    );
    let settext = b.method_idx("LCustomEdit;", pt, "setText");
    if override_id {
        let super_id = b.method_idx("Landroid/view/View;", pi, "setId");
        let mut code = op22b(0xd8, 2, 2, 1);
        code.extend(op35c(0x6f, 2, super_id, [1, 2, 0, 0, 0]));
        code.extend(op10x(0x0e));
        b.r#virtual(
            custom,
            "setId",
            "V",
            vec!["I"],
            ACC_PUBLIC,
            Some(b.code(3, 2, 2, code)),
        );
    }
    let text = b.intern("actual text") as u16;
    let mut code = op11n(0x12, 0, 7);
    code.extend(op35c(0x6e, 2, setid, [2, 0, 0, 0, 0]));
    code.extend(op21c(0x1a, 1, text));
    code.extend(op35c(0x6e, 2, settext, [2, 1, 0, 0, 0]));
    code.extend(op10x(0x0e));
    b.direct(
        caller,
        "run",
        "V",
        vec!["LCustomEdit;"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(3, 1, 2, code)),
    );
    engine_of(&b)
}
fn run(override_id: bool) {
    let mut e = fixture(override_id);
    let view = e
        .heap
        .alloc_instance("LCustomEdit;".into(), vec![])
        .unwrap();
    e.attach_host_state("LCustomEdit;", view).unwrap();
    e.invoke_static("LCaso;", "run", "(LCustomEdit;)V", &[Value::Obj(view)])
        .unwrap();
    let expected = if override_id { 8 } else { 7 };
    assert!(matches!(e.fw.get(view),Some(HostObj::View{id,..}) if *id==expected));
    assert_eq!(
        e.invoke_instance(view, "getId", "()I", &[]).unwrap(),
        Value::Int(expected)
    );
    let text = e
        .invoke_instance(view, "getText", "()Ljava/lang/CharSequence;", &[])
        .unwrap();
    assert!(
        matches!(text,Value::Obj(r) if matches!(e.heap.get(r),Ok(HeapObj::Str(s)) if s=="actual text"))
    );
    let error = e
        .invoke_instance(view, "unrecognizedCall", "()V", &[])
        .unwrap_err();
    assert!(matches!(error,VmExit::Error(e) if e.code=="NOT_FOUND"));
}
#[test]
fn inherited_ids_and_text_use_concrete_models_not_generic_properties() {
    run(false);
}
#[test]
fn virtual_dex_override_wins_and_invoke_super_does_not_recurse() {
    run(true);
}
#[test]
fn inherited_android_view_nullable_property_defaults_apply_to_dex_subclasses() {
    let mut e = fixture(false);
    let view = e
        .heap
        .alloc_instance("LCustomEdit;".into(), vec![])
        .unwrap();
    e.attach_host_state("LCustomEdit;", view).unwrap();
    assert_eq!(
        e.invoke_instance(
            view,
            "getForeground",
            "()Landroid/graphics/drawable/Drawable;",
            &[],
        )
        .unwrap(),
        Value::Null
    );
}

#[test]
fn link_movement_method_is_canonical_and_round_trips_through_textview() {
    let mut e = engine_of(&DexBuilder::new());
    let class = "Landroid/text/method/LinkMovementMethod;";
    let sig = "()Landroid/text/method/MovementMethod;";
    let first = e.invoke_static(class, "getInstance", sig, &[]).unwrap();
    let second = e.invoke_static(class, "getInstance", sig, &[]).unwrap();
    assert_eq!(
        first, second,
        "getInstance returns a canonical platform object"
    );
    assert!(e
        .cp
        .is_subtype(class, "Landroid/text/method/MovementMethod;"));

    let view = e
        .heap
        .alloc_instance("Landroid/widget/TextView;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/TextView;", view)
        .unwrap();
    assert_eq!(
        e.invoke_instance(
            view,
            "setMovementMethod",
            "(Landroid/text/method/MovementMethod;)V",
            std::slice::from_ref(&first),
        )
        .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(view, "getMovementMethod", sig, &[])
            .unwrap(),
        first
    );
}

#[test]
fn platform_underline_span_constructor_is_available_and_has_character_style_type() {
    let mut e = engine_of(&DexBuilder::new());
    let class = "Landroid/text/style/UnderlineSpan;";
    let span = e.heap.alloc_instance(class.into(), vec![]).unwrap();
    assert_eq!(
        e.invoke_instance(span, "<init>", "()V", &[]).unwrap(),
        Value::Null
    );
    assert!(e
        .cp
        .is_subtype(class, "Landroid/text/style/CharacterStyle;"));
}

#[test]
fn textview_typeface_defaults_and_round_trips_for_platform_and_inherited_views() {
    const TEXTVIEW: &str = "Landroid/widget/TextView;";
    const CHECKED: &str = "Landroid/widget/CheckedTextView;";
    const APPCOMPAT: &str = "Landroidx/appcompat/widget/AppCompatTextView;";
    for receiver in [TEXTVIEW, CHECKED, APPCOMPAT, "LCustomText;"] {
        let mut dex = DexBuilder::new();
        dex.class(APPCOMPAT, TEXTVIEW);
        dex.class("LCustomText;", APPCOMPAT);
        let mut e = engine_of(&dex);
        let view = e.heap.alloc_instance(receiver.into(), vec![]).unwrap();
        e.attach_host_state(receiver, view).unwrap();
        assert_eq!(
            e.invoke_instance(view, "getTypeface", "()Landroid/graphics/Typeface;", &[],)
                .unwrap(),
            Value::Null
        );
        let bold = e
            .invoke_static(
                "Landroid/graphics/Typeface;",
                "create",
                "(Ljava/lang/String;I)Landroid/graphics/Typeface;",
                &[Value::Null, Value::Int(1)],
            )
            .unwrap();
        assert_eq!(
            e.invoke_instance(
                view,
                "setTypeface",
                "(Landroid/graphics/Typeface;)V",
                std::slice::from_ref(&bold),
            )
            .unwrap(),
            Value::Null
        );
        assert_eq!(
            e.invoke_instance(view, "getTypeface", "()Landroid/graphics/Typeface;", &[],)
                .unwrap(),
            bold
        );
        assert_eq!(
            e.invoke_instance(
                view,
                "setTypeface",
                "(Landroid/graphics/Typeface;)V",
                &[Value::Null],
            )
            .unwrap(),
            Value::Null
        );
        assert_eq!(
            e.invoke_instance(view, "getTypeface", "()Landroid/graphics/Typeface;", &[],)
                .unwrap(),
            Value::Null
        );
    }
}

#[test]
fn textview_compound_drawables_relative_and_absolute_map_through_layout_direction() {
    const TEXTVIEW: &str = "Landroid/widget/TextView;";
    const CHECKED: &str = "Landroid/widget/CheckedTextView;";
    const APPCOMPAT: &str = "Landroidx/appcompat/widget/AppCompatTextView;";
    for receiver in [TEXTVIEW, CHECKED, APPCOMPAT, "LCustomText;"] {
        let mut dex = DexBuilder::new();
        dex.class(APPCOMPAT, TEXTVIEW);
        dex.class("LCustomText;", APPCOMPAT);
        let mut e = engine_of(&dex);
        let view = e.heap.alloc_instance(receiver.into(), vec![]).unwrap();
        e.attach_host_state(receiver, view).unwrap();
        let drawables = (0..4)
            .map(|_| {
                e.heap
                    .alloc_instance("Landroid/graphics/drawable/ColorDrawable;".into(), vec![])
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let drawable = "Landroid/graphics/drawable/Drawable;";
        let setter_sig = format!("({drawable}{drawable}{drawable}{drawable})V");
        let relative: Vec<Value> = drawables.iter().copied().map(Value::Obj).collect();
        e.invoke_instance(view, "setCompoundDrawablesRelative", &setter_sig, &relative)
            .unwrap();
        let get_relative = "()[Landroid/graphics/drawable/Drawable;";
        let Value::Obj(relative_array) = e
            .invoke_instance(view, "getCompoundDrawablesRelative", get_relative, &[])
            .unwrap()
        else {
            panic!("relative compound drawable getter must return an array")
        };
        assert_eq!(
            e.heap.as_array_elems(relative_array).unwrap().0,
            relative.as_slice()
        );
        assert_eq!(
            e.invoke_instance(view, "getLayoutDirection", "()I", &[])
                .unwrap(),
            Value::Int(0)
        );
        e.invoke_instance(view, "setLayoutDirection", "(I)V", &[Value::Int(1)])
            .unwrap();
        let Value::Obj(rtl_array) = e
            .invoke_instance(view, "getCompoundDrawablesRelative", get_relative, &[])
            .unwrap()
        else {
            panic!("RTL relative drawable getter must return an array")
        };
        assert_eq!(
            e.heap.as_array_elems(rtl_array).unwrap().0,
            relative.as_slice()
        );
        let Value::Obj(absolute_array) = e
            .invoke_instance(view, "getCompoundDrawables", get_relative, &[])
            .unwrap()
        else {
            panic!("absolute compound drawable getter must return an array")
        };
        assert_eq!(
            e.heap.as_array_elems(absolute_array).unwrap().0,
            [
                Value::Obj(drawables[2]),
                Value::Obj(drawables[1]),
                Value::Obj(drawables[0]),
                Value::Obj(drawables[3])
            ]
        );
        e.invoke_instance(view, "setCompoundDrawables", &setter_sig, &relative)
            .unwrap();
        let Value::Obj(relative_array) = e
            .invoke_instance(view, "getCompoundDrawablesRelative", get_relative, &[])
            .unwrap()
        else {
            panic!("absolute setter must clear previous relative start/end")
        };
        assert_eq!(
            e.heap.as_array_elems(relative_array).unwrap().0,
            &[
                Value::Null,
                Value::Obj(drawables[1]),
                Value::Null,
                Value::Obj(drawables[3])
            ]
        );
        let Value::Obj(absolute_array) = e
            .invoke_instance(view, "getCompoundDrawables", get_relative, &[])
            .unwrap()
        else {
            panic!("absolute compound drawable getter must return an array")
        };
        assert_eq!(
            e.heap.as_array_elems(absolute_array).unwrap().0,
            relative.as_slice()
        );
    }
}

#[test]
fn textview_wrap_content_respects_at_most_measure_specs() {
    let mut e = engine_of(&DexBuilder::new());
    let view = e
        .heap
        .alloc_instance("Landroid/widget/TextView;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/TextView;", view)
        .unwrap();
    let text = Value::Obj(e.heap.alloc_string("first\nsecond".into()).unwrap());
    e.invoke_instance(view, "setText", "(Ljava/lang/CharSequence;)V", &[text])
        .unwrap();
    e.invoke_instance(
        view,
        "measure",
        "(II)V",
        &[
            Value::Int(0x4000_0000 | 720),
            Value::Int(0x8000_0000u32 as i32 | 1000),
        ],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(96),
        "two explicit lines at wrap-content height must not consume the AT_MOST bound"
    );
}

#[test]
fn textview_single_line_overloads_share_state_and_limit_inherited_measurement() {
    const TEXTVIEW: &str = "Landroid/widget/TextView;";
    const APPCOMPAT: &str = "Landroidx/appcompat/widget/AppCompatTextView;";
    for (receiver, owner) in [
        (TEXTVIEW, TEXTVIEW),
        (APPCOMPAT, TEXTVIEW),
        ("LCustomText;", "LCustomText;"),
    ] {
        let mut dex = DexBuilder::new();
        dex.class(APPCOMPAT, TEXTVIEW);
        dex.class("LCustomText;", APPCOMPAT);
        let caller = dex.class("LCaller;", "Ljava/lang/Object;");
        let void = dex.proto_idx("V", vec![]);
        let single_line = dex.method_idx(owner, void, "setSingleLine");
        let mut code = op35c(0x6e, 1, single_line, [0, 0, 0, 0, 0]);
        code.extend(op10x(0x0e));
        dex.direct(
            caller,
            "run",
            "V",
            vec![receiver],
            ACC_PUBLIC | ACC_STATIC,
            Some(dex.code(1, 1, 1, code)),
        );
        let mut e = engine_of(&dex);
        let view = e.heap.alloc_instance(receiver.into(), vec![]).unwrap();
        e.attach_host_state(receiver, view).unwrap();
        assert_eq!(
            e.invoke_instance(view, "isSingleLine", "()Z", &[]).unwrap(),
            Value::Int(0)
        );
        assert_eq!(
            e.invoke_instance(view, "getMinLines", "()I", &[]).unwrap(),
            Value::Int(0)
        );
        assert_eq!(
            e.invoke_instance(view, "getMaxLines", "()I", &[]).unwrap(),
            Value::Int(i32::MAX)
        );
        let text = Value::Obj(e.heap.alloc_string("first\nsecond".into()).unwrap());
        e.invoke_instance(view, "setText", "(Ljava/lang/CharSequence;)V", &[text])
            .unwrap();
        let specs = [
            Value::Int(0x4000_0000 | 64),
            Value::Int(0x8000_0000u32 as i32 | 1000),
        ];
        e.invoke_instance(view, "measure", "(II)V", &specs).unwrap();
        assert_eq!(
            e.invoke_instance(view, "getMeasuredHeight", "()I", &[])
                .unwrap(),
            Value::Int(192)
        );
        e.invoke_static(
            "LCaller;",
            "run",
            &format!("({receiver})V"),
            &[Value::Obj(view)],
        )
        .unwrap();
        for (method, expected) in [
            ("isSingleLine", 1),
            ("getMinLines", 1),
            ("getMaxLines", 1),
            ("isHorizontallyScrollable", 1),
        ] {
            let sig = if method.starts_with("is") {
                "()Z"
            } else {
                "()I"
            };
            assert_eq!(
                e.invoke_instance(view, method, sig, &[]).unwrap(),
                Value::Int(expected)
            );
        }
        e.invoke_instance(view, "measure", "(II)V", &specs).unwrap();
        assert_eq!(
            e.invoke_instance(view, "getMeasuredHeight", "()I", &[])
                .unwrap(),
            Value::Int(48)
        );
        let Value::Obj(text) = e
            .invoke_instance(view, "getText", "()Ljava/lang/CharSequence;", &[])
            .unwrap()
        else {
            panic!("TextView must preserve its source text")
        };
        assert_eq!(e.heap.as_str(text).unwrap(), "first\nsecond");
        for single in [false, true] {
            e.invoke_instance(
                view,
                "setSingleLine",
                "(Z)V",
                &[Value::Int(i32::from(single))],
            )
            .unwrap();
            assert_eq!(
                e.invoke_instance(view, "isSingleLine", "()Z", &[]).unwrap(),
                Value::Int(i32::from(single))
            );
            assert_eq!(
                e.invoke_instance(view, "isHorizontallyScrollable", "()Z", &[])
                    .unwrap(),
                Value::Int(i32::from(single))
            );
            assert_eq!(
                e.invoke_instance(view, "getMaxLines", "()I", &[]).unwrap(),
                Value::Int(if single { 1 } else { i32::MAX })
            );
            assert_eq!(
                e.invoke_instance(view, "getMinLines", "()I", &[]).unwrap(),
                Value::Int(if single { 1 } else { 0 })
            );
            assert_eq!(
                e.invoke_instance(view, "isLayoutRequested", "()Z", &[])
                    .unwrap(),
                Value::Int(1)
            );
            e.invoke_instance(view, "measure", "(II)V", &specs).unwrap();
            assert_eq!(
                e.invoke_instance(view, "isLayoutRequested", "()Z", &[])
                    .unwrap(),
                Value::Int(0)
            );
            assert_eq!(
                e.invoke_instance(view, "getMeasuredHeight", "()I", &[])
                    .unwrap(),
                Value::Int(if single { 48 } else { 192 })
            );
        }
        e.invoke_instance(view, "setSingleLine", "()V", &[])
            .unwrap();
        assert_eq!(
            e.invoke_instance(view, "isSingleLine", "()Z", &[]).unwrap(),
            Value::Int(1)
        );
    }
}

#[test]
fn progressbar_wrap_content_respects_at_most_measure_specs() {
    let mut e = engine_of(&DexBuilder::new());
    let view = e
        .heap
        .alloc_instance("Landroid/widget/ProgressBar;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/ProgressBar;", view)
        .unwrap();
    e.invoke_instance(
        view,
        "measure",
        "(II)V",
        &[
            Value::Int(0x4000_0000 | 720),
            Value::Int(0x8000_0000u32 as i32 | 1000),
        ],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(48),
        "a wrap-content ProgressBar uses its compact intrinsic height"
    );
}

#[test]
fn inherited_activity_layout_inflater_uses_context_service() {
    let mut b = DexBuilder::new();
    b.class("LMyActivity;", "Landroid/app/Activity;");
    let mut e = engine_of(&b);
    let activity = e
        .heap
        .alloc_instance("LMyActivity;".into(), vec![])
        .unwrap();

    let inflater = e
        .invoke_instance(
            activity,
            "getLayoutInflater",
            "()Landroid/view/LayoutInflater;",
            &[],
        )
        .unwrap();
    let Value::Obj(inflater) = inflater else {
        panic!("Activity.getLayoutInflater must return a LayoutInflater")
    };
    assert_eq!(
        e.heap.get_field(inflater, "mContext").unwrap(),
        Value::Obj(activity),
        "the inflater must be associated with the requesting Activity"
    );
}

#[test]
fn reflect_modifier_predicates_and_string_use_java_flag_bits() {
    let mut e = engine_of(&DexBuilder::new());
    let class = "Ljava/lang/reflect/Modifier;";
    for (method, flags) in [
        ("isPublic", 0x0001),
        ("isPrivate", 0x0002),
        ("isProtected", 0x0004),
        ("isStatic", 0x0008),
        ("isFinal", 0x0010),
        ("isSynchronized", 0x0020),
        ("isVolatile", 0x0040),
        ("isTransient", 0x0080),
        ("isNative", 0x0100),
        ("isInterface", 0x0200),
        ("isAbstract", 0x0400),
        ("isStrict", 0x0800),
        ("isSynthetic", 0x1000),
        ("isAnnotation", 0x2000),
        ("isEnum", 0x4000),
        ("isMandated", 0x8000),
    ] {
        assert_eq!(
            e.invoke_static(class, method, "(I)Z", &[Value::Int(flags)])
                .unwrap(),
            Value::Int(1),
            "{method} must recognize {flags:#x}"
        );
        assert_eq!(
            e.invoke_static(class, method, "(I)Z", &[Value::Int(0)])
                .unwrap(),
            Value::Int(0),
            "{method} must reject zero flags"
        );
    }
    let text = e
        .invoke_static(
            class,
            "toString",
            "(I)Ljava/lang/String;",
            &[Value::Int(0x0411)],
        )
        .unwrap();
    let Value::Obj(text) = text else {
        panic!("Modifier.toString must return a String")
    };
    assert_eq!(e.heap.as_str(text).unwrap(), "public abstract final");
}

#[test]
fn string_tokenizer_handles_returned_delimiters_and_enumeration() {
    let mut e = engine_of(&DexBuilder::new());
    let tokenizer = e
        .heap
        .alloc_instance("Ljava/util/StringTokenizer;".into(), Vec::new())
        .unwrap();
    e.invoke_instance(
        tokenizer,
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;Z)V",
        &[
            Value::StrPlaceholder(Box::new("1,2-4".into())),
            Value::StrPlaceholder(Box::new(",;-".into())),
            Value::Int(1),
        ],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(tokenizer, "countTokens", "()I", &[])
            .unwrap(),
        Value::Int(5)
    );

    for (method, expected, signature) in [
        ("nextToken", "1", "()Ljava/lang/String;"),
        ("nextToken", ",", "()Ljava/lang/String;"),
        ("nextElement", "2", "()Ljava/lang/Object;"),
        ("nextToken", "-", "()Ljava/lang/String;"),
        ("nextToken", "4", "()Ljava/lang/String;"),
    ] {
        let Value::Obj(token) = e
            .invoke_instance(tokenizer, method, signature, &[])
            .unwrap()
        else {
            panic!("{method} should return a String token");
        };
        assert_eq!(e.heap.as_str(token).unwrap(), expected);
    }
    assert_eq!(
        e.invoke_instance(tokenizer, "hasMoreElements", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(tokenizer, "countTokens", "()I", &[])
            .unwrap(),
        Value::Int(0)
    );

    let changing = e
        .heap
        .alloc_instance("Ljava/util/StringTokenizer;".into(), Vec::new())
        .unwrap();
    e.invoke_instance(
        changing,
        "<init>",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[
            Value::StrPlaceholder(Box::new("a,b;c".into())),
            Value::StrPlaceholder(Box::new(",".into())),
        ],
    )
    .unwrap();
    let Value::Obj(first) = e
        .invoke_instance(changing, "nextToken", "()Ljava/lang/String;", &[])
        .unwrap()
    else {
        panic!("nextToken should return a String");
    };
    assert_eq!(e.heap.as_str(first).unwrap(), "a");
    let Value::Obj(rest) = e
        .invoke_instance(
            changing,
            "nextToken",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[Value::StrPlaceholder(Box::new("|".into()))],
        )
        .unwrap()
    else {
        panic!("nextToken(delimiters) should return a String");
    };
    assert_eq!(e.heap.as_str(rest).unwrap(), ",b;c");
}

#[test]
fn broadcast_receiver_subclass_calls_platform_super_constructor() {
    let mut b = DexBuilder::new();
    let receiver_class = b.class("LCustomReceiver;", "Landroid/content/BroadcastReceiver;");
    let proto = b.proto_idx("V", vec![]);
    let super_ctor = b.method_idx("Landroid/content/BroadcastReceiver;", proto, "<init>");
    let mut code = op35c(0x70, 1, super_ctor, [0, 0, 0, 0, 0]);
    code.extend(op10x(0x0e));
    b.direct(
        receiver_class,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 0, code)),
    );

    let mut e = engine_of(&b);
    let receiver = e
        .heap
        .alloc_instance("LCustomReceiver;".into(), Vec::new())
        .unwrap();
    e.invoke_instance(receiver, "<init>", "()V", &[]).unwrap();
}

const FILTER_ARRAY: &str = "[Landroid/text/InputFilter;";
const GET_FILTERS: &str = "()[Landroid/text/InputFilter;";
const SET_FILTERS: &str = "([Landroid/text/InputFilter;)V";

#[test]
fn inherited_textview_filters_round_trip_through_dex_override_and_super() {
    const BASE: &str = "Landroid/widget/TextView;";
    const COMPAT: &str = "Landroidx/appcompat/widget/AppCompatTextView;";
    const CUSTOM: &str = "LCustomLabel;";
    let mut b = DexBuilder::new();
    let compat = b.class(COMPAT, BASE);
    b.class(CUSTOM, COMPAT);
    let caller = b.class("LFilterCaller;", "Ljava/lang/Object;");
    let getter = b.proto_idx(FILTER_ARRAY, vec![]);
    let get = b.method_idx(BASE, getter, "getFilters");
    let setter = b.proto_idx("V", vec![FILTER_ARRAY.into()]);
    let set = b.method_idx(BASE, setter, "setFilters");
    b.instance_field(compat, "seen", FILTER_ARRAY);
    let seen = b.field_idx(COMPAT, FILTER_ARRAY, "seen");
    let mut code = op35c(0x6f, 2, set, [0, 1, 0, 0, 0]);
    code.extend(op22c(0x5b, 1, 0, seen));
    code.extend(op10x(0x0e));
    b.r#virtual(
        compat,
        "setFilters",
        "V",
        vec![FILTER_ARRAY],
        ACC_PUBLIC,
        Some(b.code(2, 2, 2, code)),
    );
    let mut code = op35c(0x6e, 2, set, [0, 1, 0, 0, 0]);
    code.extend(op35c(0x6e, 1, get, [0; 5]));
    code.extend(op11x(0x0c, 1));
    code.extend(op11x(0x11, 1));
    b.direct(
        caller,
        "replace",
        FILTER_ARRAY,
        vec![BASE, FILTER_ARRAY],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(2, 2, 2, code)),
    );
    let mut vm = engine_of(&b);
    let view = vm.heap.alloc_instance(CUSTOM.into(), vec![]).unwrap();
    vm.attach_host_state(CUSTOM, view).unwrap();
    let other = vm.heap.alloc_instance(BASE.into(), vec![]).unwrap();
    vm.attach_host_state(BASE, other).unwrap();
    let read = |vm: &mut rd_vm::Engine, r| {
        let result = vm.invoke_instance(r, "getFilters", GET_FILTERS, &[]);
        result.unwrap()
    };
    let empty = read(&mut vm, view);
    let id = empty.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.class_of(id).unwrap(), FILTER_ARRAY);
    assert!(vm.heap.as_array_elems(id).unwrap().0.is_empty());
    assert_eq!(read(&mut vm, other), empty);
    let filters = vm
        .heap
        .alloc_array_zeroed(rd_vm::heap::ElemKind::Obj, 1, FILTER_ARRAY)
        .unwrap();
    let sig = format!("({BASE}{FILTER_ARRAY}){FILTER_ARRAY}");
    let args = [Value::Obj(view), Value::Obj(filters)];
    let got = vm
        .invoke_static("LFilterCaller;", "replace", &sig, &args)
        .unwrap();
    assert_eq!(got, Value::Obj(filters));
    assert_eq!(vm.heap.get_field(view, "seen").unwrap(), got);
    for null in [Value::Null, Value::Int(0)] {
        let args = [null];
        let err = vm.invoke_instance(view, "setFilters", SET_FILTERS, &args);
        let expected = "Ljava/lang/IllegalArgumentException;";
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == expected));
        assert_eq!(read(&mut vm, view), got);
    }
    assert_eq!(read(&mut vm, other), empty);
    let args = std::slice::from_ref(&empty);
    vm.invoke_instance(view, "setFilters", SET_FILTERS, args)
        .unwrap();
    assert_eq!(read(&mut vm, view), empty);
}

#[test]
fn textview_set_text_chains_dex_filters_with_utf16_ranges_and_null_passthrough() {
    const PROBE: &str = "LInputFilterProbe;";
    const SEQ: &str = "Ljava/lang/CharSequence;";
    const SPANNED: &str = "Landroid/text/Spanned;";
    const SET_TEXT: &str = "(Ljava/lang/CharSequence;)V";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    let mut code = Vec::new();
    for (reg, name, ty) in [
        (1, "source", SEQ),
        (2, "start", "I"),
        (3, "end", "I"),
        (4, "dest", SPANNED),
        (5, "dstart", "I"),
        (6, "dend", "I"),
    ] {
        b.instance_field(probe, name, ty);
        let field = b.field_idx(PROBE, ty, name);
        let store = if ty == "I" { 0x59 } else { 0x5b };
        code.extend(op22c(store, reg, 0, field));
    }
    b.instance_field(probe, "replacement", SEQ);
    let replacement = b.field_idx(PROBE, SEQ, "replacement");
    code.extend(op22c(0x54, 1, 0, replacement));
    code.extend(op11x(0x11, 1));
    let params = vec![SEQ, "I", "I", SPANNED, "I", "I"];
    b.r#virtual(
        probe,
        "filter",
        SEQ,
        params.clone(),
        ACC_PUBLIC,
        Some(b.code(7, 7, 0, code)),
    );
    let fail = b.class("LFailingFilter;", "Ljava/lang/Object;");
    let throwing = [op11n(0x12, 1, 0), op11x(0x27, 1)].concat();
    b.r#virtual(
        fail,
        "filter",
        SEQ,
        params,
        ACC_PUBLIC,
        Some(b.code(7, 7, 0, throwing)),
    );
    let mut vm = engine_of(&b);
    let class = "Landroid/widget/EditText;";
    let view = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, view).unwrap();
    let first = vm.heap.alloc_instance(PROBE.into(), vec![]).unwrap();
    let second = vm.heap.alloc_instance(PROBE.into(), vec![]).unwrap();
    let source = vm.heap.alloc_string("input".into()).unwrap();
    let next = vm.heap.alloc_string("A\u{1f642}".into()).unwrap();
    let output = Value::Obj(next);
    vm.heap.put_field(first, "replacement", output).unwrap();
    let array = vm
        .heap
        .alloc_array_zeroed(rd_vm::heap::ElemKind::Obj, 2, FILTER_ARRAY)
        .unwrap();
    vm.heap.array_elems_mut(array).unwrap()[0] = Value::Obj(first);
    vm.heap.array_elems_mut(array).unwrap()[1] = Value::Obj(second);
    let args = [Value::Obj(array)];
    vm.invoke_instance(view, "setFilters", SET_FILTERS, &args)
        .unwrap();
    let text = [Value::Obj(source)];
    vm.invoke_instance(view, "setText", SET_TEXT, &text)
        .unwrap();
    for (filter, input, end) in [(first, source, 5), (second, next, 3)] {
        let field = |name| vm.heap.get_field(filter, name).unwrap();
        assert_eq!(field("source"), Value::Obj(input));
        assert_eq!(field("end"), Value::Int(end));
        for name in ["start", "dstart", "dend"] {
            assert_eq!(field(name), Value::Int(0));
        }
        let dest = field("dest").as_ref().unwrap().unwrap();
        assert!(vm.cp.is_subtype(vm.heap.class_of(dest).unwrap(), SPANNED));
        let len = vm.invoke_instance(dest, "length", "()I", &[]).unwrap();
        assert_eq!(len, Value::Int(0));
    }
    let fail = vm
        .heap
        .alloc_instance("LFailingFilter;".into(), vec![])
        .unwrap();
    for bad in [Value::Obj(fail), Value::Null] {
        vm.heap.array_elems_mut(array).unwrap()[1] = bad;
        let args = [Value::Null];
        let err = vm.invoke_instance(view, "setText", SET_TEXT, &args);
        let expected = "Ljava/lang/NullPointerException;";
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == expected));
        let value = vm
            .invoke_instance(view, "getText", "()Ljava/lang/CharSequence;", &[])
            .unwrap();
        let id = value.as_ref().unwrap().unwrap();
        assert_eq!(vm.heap.as_str(id).unwrap(), "A\u{1f642}");
    }
}

#[test]
fn inherited_textview_key_listener_round_trips_for_dex_subclass() {
    let mut b = DexBuilder::new();
    b.class("LCustomEdit;", "Landroid/widget/EditText;");
    b.class("LKeyListenerProbe;", "Ljava/lang/Object;");
    let mut vm = engine_of(&b);
    let edit = vm
        .heap
        .alloc_instance("LCustomEdit;".into(), vec![])
        .unwrap();
    vm.attach_host_state("LCustomEdit;", edit).unwrap();

    assert_eq!(
        vm.invoke_instance(
            edit,
            "getKeyListener",
            "()Landroid/text/method/KeyListener;",
            &[],
        )
        .unwrap(),
        Value::Null
    );
    let listener = vm
        .heap
        .alloc_instance("LKeyListenerProbe;".into(), vec![])
        .unwrap();
    vm.invoke_instance(
        edit,
        "setKeyListener",
        "(Landroid/text/method/KeyListener;)V",
        &[Value::Obj(listener)],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_instance(
            edit,
            "getKeyListener",
            "()Landroid/text/method/KeyListener;",
            &[],
        )
        .unwrap(),
        Value::Obj(listener)
    );
    vm.invoke_instance(
        edit,
        "setKeyListener",
        "(Landroid/text/method/KeyListener;)V",
        &[Value::Null],
    )
    .unwrap();
    assert_eq!(
        vm.invoke_instance(
            edit,
            "getKeyListener",
            "()Landroid/text/method/KeyListener;",
            &[],
        )
        .unwrap(),
        Value::Null
    );
}

#[test]
fn androidx_layout_params_subclass_calls_margin_layout_params_constructor() {
    let mut b = DexBuilder::new();
    let params_class = b.class(
        "LNewPipeDrawerParams;",
        "Landroidx/drawerlayout/widget/DrawerLayout$LayoutParams;",
    );
    let proto = b.proto_idx("V", vec!["I".into(), "I".into()]);
    let super_ctor = b.method_idx(
        "Landroidx/drawerlayout/widget/DrawerLayout$LayoutParams;",
        proto,
        "<init>",
    );
    let mut code = op35c(0x70, 3, super_ctor, [0, 1, 2, 0, 0]);
    code.extend(op10x(0x0e));
    b.direct(
        params_class,
        "<init>",
        "V",
        vec!["I", "I"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 3, 0, code)),
    );

    let mut vm = engine_of(&b);
    let params = vm
        .heap
        .alloc_instance("LNewPipeDrawerParams;".into(), Vec::new())
        .unwrap();
    vm.invoke_instance(params, "<init>", "(II)V", &[Value::Int(32), Value::Int(48)])
        .unwrap();
    assert_eq!(vm.heap.get_field(params, "width").unwrap(), Value::Int(32));
    assert_eq!(vm.heap.get_field(params, "height").unwrap(), Value::Int(48));
    assert_eq!(
        vm.heap.get_field(params, "leftMargin").unwrap(),
        Value::Int(0)
    );
}

#[test]
fn editable_factory_subclass_calls_platform_super_constructor() {
    let mut b = DexBuilder::new();
    let factory = b.class("LEmojiEditableFactory;", "Landroid/text/Editable$Factory;");
    let proto = b.proto_idx("V", vec![]);
    let super_ctor = b.method_idx("Landroid/text/Editable$Factory;", proto, "<init>");
    let mut code = op35c(0x70, 1, super_ctor, [0, 0, 0, 0, 0]);
    code.extend(op10x(0x0e));
    b.direct(
        factory,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 0, code)),
    );

    let mut vm = engine_of(&b);
    let factory = vm
        .heap
        .alloc_instance("LEmojiEditableFactory;".into(), Vec::new())
        .unwrap();
    vm.invoke_instance(factory, "<init>", "()V", &[]).unwrap();
}

#[test]
fn direct_object_constructor_reference_in_singleton_initializer() {
    const SINGLETON: &str = "LListSingleton;";
    let mut b = DexBuilder::new();
    let cls = b.class(SINGLETON, "Ljava/lang/Object;");
    let proto = b.proto_idx("V", vec![]);
    let init = b.method_idx(SINGLETON, proto, "<init>");
    b.static_field(cls, "ready", "I", SVal::Int(0));
    let ready = b.field_idx(SINGLETON, "I", "ready");
    let mut code = op21c(0x22, 0, b.type_idx(SINGLETON));
    code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0]));
    code.extend(op11n(0x12, 0, 1));
    code.extend(op21c(0x67, 0, ready));
    code.extend(op10x(0x0e));
    b.direct(
        cls,
        "<clinit>",
        "V",
        vec![],
        ACC_STATIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 0, 1, code)),
    );
    let mut read = op21c(0x60, 0, ready);
    read.extend(op11x(0x0f, 0));
    b.direct(
        cls,
        "ready",
        "I",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 0, read)),
    );
    let mut vm = engine_of(&b);
    let result = vm.invoke_static(SINGLETON, "ready", "()I", &[]).unwrap();
    assert_eq!(result, Value::Int(1));
    assert!(vm.cp.find_own_method(SINGLETON, "<init>", "()V").is_none());
}

fn singleton_dex(case: &str) -> rd_dex::Dex {
    use rd_dex::fields::{ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE};
    const OBJECT: &str = "Ljava/lang/Object;";
    const BASE: &str = "Lcommon/Base;";
    const LEAF: &str = "Lwidget/Leaf;";
    const HOLDER: &str = "Lwidget/Holder;";
    let mut b = DexBuilder::new();
    let base = b.class(BASE, OBJECT);
    let leaf = b.class(LEAF, BASE);
    b.set_access(leaf, ACC_FINAL);
    let owner = if case == "cross_package" {
        "Lother/Holder;"
    } else {
        HOLDER
    };
    let holder = b.class(owner, OBJECT);
    let field_type = if case == "wrong_type" { BASE } else { LEAF };
    b.static_field(holder, "instance", field_type, SVal::Int(0));
    let field = b.field_idx(owner, field_type, "instance");
    let store = if case == "foreign_field" {
        b.field_idx("Lwidget/Other;", field_type, "instance")
    } else {
        field
    };
    match case {
        "not_final" => b.set_access(leaf, ACC_PUBLIC),
        "abstract" => b.set_access(base, ACC_PUBLIC | ACC_ABSTRACT),
        "interface" => b.set_access(base, ACC_PUBLIC | ACC_INTERFACE),
        "final_base" => b.set_access(base, ACC_PUBLIC | ACC_FINAL),
        "base_state" => {
            b.instance_field(base, "state", "I");
            b.field_idx(BASE, "I", "state");
        }
        "leaf_state" => {
            b.instance_field(leaf, "state", "I");
            b.field_idx(LEAF, "I", "state");
        }
        "declared" => {
            let parent = b.method_idx(BASE, 0, "<init>");
            let mut code = op35c(0x70, 1, parent, [0, 0, 0, 0, 0]);
            code.extend(op10x(0x0e));
            let body = b.code(1, 1, 1, code);
            b.direct(leaf, "<init>", "V", vec![], ACC_CONSTRUCTOR, Some(body));
        }
        "other_constructor" => {
            let code = b.code(2, 2, 0, op10x(0x0e));
            let access = ACC_PUBLIC | ACC_CONSTRUCTOR;
            b.direct(base, "<init>", "V", vec!["I"], access, Some(code));
        }
        _ => {}
    }
    let body = b.code(1, 1, 0, op10x(0x0e));
    b.r#virtual(base, "run", "V", vec![], ACC_PUBLIC, Some(body));
    let init = b.method_idx(LEAF, 0, "<init>");
    let ty = b.type_idx(LEAF);
    let mut code = op21c(0x22, 0, ty);
    if case == "old_receiver" {
        code.extend(op21c(0x22, 1, ty));
    }
    if case == "branch" {
        code.extend(op10t(0x28, 3));
        code.extend(op21c(0x22, 0, ty));
    }
    if case == "range" {
        code.extend([0x0176, init, 0]);
    } else {
        code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0]));
    }
    if case == "delayed_store" {
        code.extend(op10x(0x00));
    }
    let src = u8::from(case == "wrong_source");
    code.extend(op21c(0x69, src, store));
    code.extend(op10x(0x0e));
    let (method, flags) = if case == "ordinary" {
        ("make", ACC_STATIC)
    } else {
        ("<clinit>", ACC_STATIC | ACC_CONSTRUCTOR)
    };
    let body = b.code(2, 0, 1, code);
    b.direct(holder, method, "V", vec![], flags, Some(body));
    let mut dex = rd_dex::Dex::parse(b.finish()).unwrap();
    if case != "mutable_field" {
        // DexBuilder 只生成 public static 字段；首个字段索引和新标志均占一个 ULEB 字节。
        let data = dex.class_data(&dex.class_defs[holder]).unwrap().unwrap();
        let offset = data.static_fields[0].offset;
        assert_eq!(&dex.data[offset..offset + 2], &[0, 9]);
        dex.data[offset + 1] = (ACC_STATIC | ACC_FINAL) as u8;
        let checksum = adler32(&dex.data[12..]);
        dex.data[8..12].copy_from_slice(&checksum.to_le_bytes());
        return rd_dex::Dex::parse(dex.data).unwrap();
    }
    dex
}

#[test]
fn static_initializer_constructs_a_stateless_final_leaf_once() {
    let holder = "Lwidget/Holder;";
    let leaf = "Lwidget/Leaf;";
    for case in ["direct", "range", "declared"] {
        let dex = singleton_dex(case);
        let mut vm = rd_vm::Engine::new(vec![dex], Default::default());
        vm.ensure_initialized(holder).unwrap();
        let key = (holder.to_string(), "instance".to_string());
        let value = vm.statics[&key].clone();
        let receiver = value.as_ref().unwrap().unwrap();
        assert_eq!(vm.heap.class_of(receiver).unwrap(), leaf);
        vm.ensure_initialized(holder).unwrap();
        assert_eq!(vm.statics[&key], value);
        let ctor = format!("{leaf}-><init>()V");
        assert_eq!(vm.executed_labels().contains(&ctor), case == "declared");
        if case == "declared" {
            continue;
        }
        assert!(vm.cp.declared_methods(leaf).is_empty());
        let result = vm.invoke_instance(receiver, "<init>", "()V", &[]);
        assert!(matches!(result, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
        let repeated = vm.invoke_static(holder, "<clinit>", "()V", &[]);
        assert!(matches!(repeated, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
        assert_eq!(vm.statics[&key], value);
    }
}

#[test]
fn unresolved_singleton_constructor_preserves_initializer_failures() {
    for case in [
        "cross_package",
        "cross_dex",
        "not_final",
        "abstract",
        "interface",
        "final_base",
        "base_state",
        "leaf_state",
        "other_constructor",
        "mutable_field",
        "foreign_field",
        "wrong_type",
        "wrong_source",
        "old_receiver",
        "branch",
        "delayed_store",
        "ordinary",
    ] {
        let dex = singleton_dex(case);
        let holder = if case == "cross_package" {
            "Lother/Holder;"
        } else {
            "Lwidget/Holder;"
        };
        let mut dexes = Vec::new();
        if case == "cross_dex" {
            let mut first = DexBuilder::new();
            first.class("Lcommon/Base;", "Ljava/lang/Object;");
            dexes.push(rd_dex::Dex::parse(first.finish()).unwrap());
        }
        dexes.push(dex);
        let mut vm = rd_vm::Engine::new(dexes, Default::default());
        if case == "ordinary" {
            let result = vm.invoke_static(holder, "make", "()V", &[]);
            assert!(matches!(result, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
            continue;
        }
        let Err(VmExit::Exception(e)) = vm.ensure_initialized(holder) else {
            panic!("{case}: expected an initializer error");
        };
        assert_eq!(e.class, "Ljava/lang/ExceptionInInitializerError;", "{case}");
        let message = e.message.unwrap();
        assert!(message.contains("Lwidget/Leaf;-><init>()V"), "{case}");
        let Err(VmExit::Exception(next)) = vm.ensure_initialized(holder) else {
            panic!("{case}: failed initializer ran twice");
        };
        assert_eq!(next.class, "Ljava/lang/NoClassDefFoundError;", "{case}");
    }
}

#[test]
fn object_constructor_resolution_keeps_missing_direct_methods_unresolved() {
    const OBJECT: &str = "Ljava/lang/Object;";
    for (base, name, with_arg, declares_int_ctor) in [
        (OBJECT, "<init>", true, false),
        (OBJECT, "missing", false, false),
        ("LUnknownBase;", "<init>", false, false),
        (OBJECT, "<init>", false, true),
    ] {
        let mut b = DexBuilder::new();
        let child = b.class("LChild;", base);
        if declares_int_ctor {
            let void = b.proto_idx("V", vec![]);
            let init = b.method_idx(OBJECT, void, "<init>");
            let mut body = op35c(0x70, 1, init, [0, 0, 0, 0, 0]);
            body.extend(op10x(0x0e));
            b.direct(
                child,
                "<init>",
                "V",
                vec!["I"],
                ACC_PUBLIC | ACC_CONSTRUCTOR,
                Some(b.code(2, 2, 1, body)),
            );
        }
        let caller = b.class("LCaso;", OBJECT);
        let params = if with_arg { vec!["I".into()] } else { vec![] };
        let proto = b.proto_idx("V", params);
        let method = b.method_idx("LChild;", proto, name);
        let mut code = op21c(0x22, 0, b.type_idx("LChild;"));
        code.extend(op11n(0x12, 1, 3));
        let count = if with_arg { 2 } else { 1 };
        code.extend(op35c(0x70, count, method, [0, 1, 0, 0, 0]));
        code.extend(op10x(0x0e));
        b.direct(
            caller,
            "run",
            "V",
            vec![],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(2, 0, 2, code)),
        );
        let mut vm = engine_of(&b);
        let err = invoke(&mut vm, "run", "()V", &[]).unwrap_err();
        let VmExit::Error(error) = err else {
            panic!("expected unresolved method on LChild;");
        };
        assert_eq!(error.code, "NOT_FOUND");
        assert!(error.cause.contains(&format!("LChild;->{name}(")));
    }
}

#[test]
fn omitted_direct_super_constructor_uses_frame_this_without_exposing_reflection() {
    let mut b = DexBuilder::new();
    b.class("LBase;", "Ljava/lang/Object;");
    let child = b.class("LChild;", "LBase;");
    let init = b.method_idx("LBase;", 0, "<init>");
    let mut code = op12x(0x07, 0, 1);
    code.extend(op12x(0x07, 1, 2));
    code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0]));
    code.extend(op10x(0x0e));
    b.direct(
        child,
        "<init>",
        "V",
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 2, 1, code)),
    );
    let leaf = b.class("LLeaf;", "LChild;");
    let proto = b.proto_idx("V", vec!["Ljava/lang/Object;".into()]);
    let child_init = b.method_idx("LChild;", proto, "<init>");
    let mut code = op35c(0x70, 2, child_init, [0, 1, 0, 0, 0]);
    code.extend(op10x(0x0e));
    b.direct(
        leaf,
        "<init>",
        "V",
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 2, 2, code)),
    );
    let caller = b.class("LCaso;", "Ljava/lang/Object;");
    let proto = b.proto_idx("[Ljava/lang/reflect/Constructor;", vec![]);
    let declared = b.method_idx("Ljava/lang/Class;", proto, "getDeclaredConstructors");
    let mut code = op21c(0x1c, 0, b.type_idx("LBase;"));
    code.extend(op35c(0x6e, 1, declared, [0, 0, 0, 0, 0]));
    code.extend(op11x(0x0c, 0));
    code.extend(op12x(0x21, 0, 0));
    code.extend(op11x(0x0f, 0));
    b.direct(
        caller,
        "count",
        "I",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, code)),
    );
    let mut vm = engine_of(&b);
    for class in ["LChild;", "LLeaf;"] {
        let instance = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
        vm.invoke_instance(instance, "<init>", "(Ljava/lang/Object;)V", &[Value::Null])
            .unwrap();
    }
    assert_eq!(invoke(&mut vm, "count", "()I", &[]).unwrap(), Value::Int(0));
    assert!(vm.cp.find_own_method("LBase;", "<init>", "()V").is_none());
}

#[test]
fn omitted_abstract_super_requires_a_concrete_direct_implementation_on_this() {
    use rd_dex::fields::{ACC_ABSTRACT, ACC_INTERFACE, ACC_PROTECTED};
    const BASE: &str = "Lcollection/Base;";
    const CHILD: &str = "Lcollection/Entry;";
    const OBJECT: &str = "Ljava/lang/Object;";
    for case in [
        "complete",
        "incomplete",
        "wrong_proto",
        "static_method",
        "abstract_child",
        "interface",
        "other_constructor",
        "wrong_object",
        "ordinary_method",
        "same_class",
    ] {
        let mut b = DexBuilder::new();
        let base = b.class(BASE, OBJECT);
        let flags = if case == "interface" {
            ACC_INTERFACE
        } else {
            0
        };
        b.set_access(base, ACC_ABSTRACT | flags);
        for method in ["clear", "reset"] {
            let access = ACC_PROTECTED | ACC_ABSTRACT;
            b.r#virtual(base, method, "V", vec![], access, None);
        }
        if case == "other_constructor" {
            b.direct(
                base,
                "<init>",
                "V",
                vec!["I"],
                ACC_CONSTRUCTOR,
                Some(b.code(2, 2, 0, op10x(0x0e))),
            );
        }
        let child = b.class(CHILD, BASE);
        if case == "abstract_child" {
            b.set_access(child, ACC_ABSTRACT);
        }
        for method in ["clear", "reset"] {
            if method == "reset" && case == "incomplete" {
                continue;
            }
            let (params, n) = if method == "reset" && case == "wrong_proto" {
                (vec!["I"], 2)
            } else {
                (vec![], 1)
            };
            if method == "reset" && case == "static_method" {
                let body = b.code(0, 0, 0, op10x(0x0e));
                b.direct(child, method, "V", vec![], ACC_STATIC, Some(body));
                continue;
            }
            let body = b.code(n, n, 0, op10x(0x0e));
            b.r#virtual(child, method, "V", params, ACC_PROTECTED, Some(body));
        }
        b.instance_field(child, "owner", OBJECT);
        let field = b.field_idx(CHILD, OBJECT, "owner");
        let init = b.method_idx(BASE, 0, "<init>");
        let mut code = op22c(0x5b, 1, 0, field);
        if case == "wrong_object" || case == "same_class" {
            let target = if case == "same_class" { BASE } else { CHILD };
            code.extend(op21c(0x22, 0, b.type_idx(target)));
        }
        code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0]));
        code.extend(op10x(0x0e));
        let (name, flags) = if case == "ordinary_method" {
            ("run", ACC_PUBLIC)
        } else {
            ("<init>", ACC_CONSTRUCTOR)
        };
        let body = b.code(2, 2, 1, code);
        b.direct(child, name, "V", vec![OBJECT], flags, Some(body));
        let mut vm = engine_of(&b);
        let entry = vm.heap.alloc_instance(CHILD.into(), vec![]).unwrap();
        let owner = vm.heap.alloc_instance(OBJECT.into(), vec![]).unwrap();
        let args = [Value::Obj(owner)];
        let result = vm.invoke_instance(entry, name, "(Ljava/lang/Object;)V", &args);
        if case == "complete" {
            assert_eq!(result.unwrap(), Value::Null);
            assert_eq!(vm.heap.get_field(entry, "owner").unwrap(), args[0]);
            assert!(vm.cp.find_own_method(BASE, "<init>", "()V").is_none());
        } else {
            let Err(VmExit::Error(error)) = result else {
                panic!("{case}: expected unresolved constructor");
            };
            assert_eq!(error.code, "NOT_FOUND", "{case}");
            let target = format!("{BASE}-><init>()V");
            assert!(error.cause.contains(&target), "{case}");
        }
    }
}

#[test]
fn omitted_super_constructor_rejects_non_constructor_wrong_object_and_invalid_bases() {
    use rd_dex::fields::{ACC_ABSTRACT, ACC_INTERFACE};
    for case in [
        "ordinary",
        "overwritten_this",
        "grandparent",
        "argument",
        "abstract",
        "interface",
        "declared_other",
        "missing_class",
    ] {
        let mut b = DexBuilder::new();
        if case != "missing_class" {
            let base = b.class("LBase;", "Ljava/lang/Object;");
            match case {
                "abstract" => b.set_access(base, ACC_PUBLIC | ACC_ABSTRACT),
                "interface" => b.set_access(base, ACC_PUBLIC | ACC_INTERFACE),
                "declared_other" => b.direct(
                    base,
                    "<init>",
                    "V",
                    vec!["I"],
                    ACC_PUBLIC | ACC_CONSTRUCTOR,
                    Some(b.code(2, 2, 0, op10x(0x0e))),
                ),
                _ => {}
            }
        }
        let parent = if case == "grandparent" {
            b.class("LMiddle;", "LBase;");
            "LMiddle;"
        } else {
            "LBase;"
        };
        let child = b.class("LChild;", parent);
        let mut code = Vec::new();
        if case == "overwritten_this" {
            code.extend(op21c(0x22, 0, b.type_idx("LChild;")));
        }
        let count = if case == "argument" { 2 } else { 1 };
        let proto = if count == 2 {
            b.proto_idx("V", vec!["I".into()])
        } else {
            0
        };
        let init = b.method_idx("LBase;", proto, "<init>");
        code.extend(op35c(0x70, count, init, [0, 1, 0, 0, 0]));
        code.extend(op10x(0x0e));
        let (name, flags) = if case == "ordinary" {
            ("run", ACC_PUBLIC)
        } else {
            ("<init>", ACC_PUBLIC | ACC_CONSTRUCTOR)
        };
        b.direct(
            child,
            name,
            "V",
            vec!["I"],
            flags,
            Some(b.code(2, 2, 2, code)),
        );
        let mut vm = engine_of(&b);
        let instance = vm.heap.alloc_instance("LChild;".into(), vec![]).unwrap();
        let err = vm
            .invoke_instance(instance, name, "(I)V", &[Value::Int(1)])
            .unwrap_err();
        let VmExit::Error(error) = err else {
            panic!("{case}: expected unresolved constructor");
        };
        assert_eq!(error.code, "NOT_FOUND", "{case}");
        assert!(error.cause.contains("LBase;-><init>("), "{case}");
    }
}

#[test]
fn androidx_fragment_super_constructor_executes_dex_initialization() {
    let mut b = DexBuilder::new();
    let fragment = b.class("Landroidx/fragment/app/Fragment;", "Ljava/lang/Object;");
    b.instance_field(fragment, "constructorMarker", "I");
    let marker = b.field_idx("Landroidx/fragment/app/Fragment;", "I", "constructorMarker");
    let mut fragment_ctor = op11n(0x12, 0, 7);
    fragment_ctor.extend(op22c(0x59, 0, 1, marker));
    fragment_ctor.extend(op10x(0x0e));
    b.direct(
        fragment,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 1, 0, fragment_ctor)),
    );

    let subclass = b.class("LCustomFragment;", "Landroidx/fragment/app/Fragment;");
    let proto = b.proto_idx("V", vec![]);
    let super_ctor = b.method_idx("Landroidx/fragment/app/Fragment;", proto, "<init>");
    let mut subclass_ctor = op35c(0x70, 1, super_ctor, [0, 0, 0, 0, 0]);
    subclass_ctor.extend(op10x(0x0e));
    b.direct(
        subclass,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 0, subclass_ctor)),
    );

    let mut e = engine_of(&b);
    let fragment = e
        .heap
        .alloc_instance("LCustomFragment;".into(), Vec::new())
        .unwrap();
    e.invoke_instance(fragment, "<init>", "()V", &[]).unwrap();
    assert_eq!(
        e.heap.get_field(fragment, "constructorMarker").unwrap(),
        Value::Int(7),
        "AndroidX Fragment's real DEX constructor must initialize its fields"
    );
}

#[test]
fn view_clickable_state_round_trips_independently_of_listeners() {
    let mut b = DexBuilder::new();
    b.class("LClickableView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LClickableView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LClickableView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "isClickable", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setClickable", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isClickable", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    assert!(matches!(
        e.fw.get(view),
        Some(HostObj::View {
            clickable: true,
            ..
        })
    ));

    e.invoke_instance(view, "setClickable", "(Z)V", &[Value::Int(0)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isClickable", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
}

#[test]
fn pointer_icon_get_system_icon_returns_a_platform_object() {
    let mut e = engine_of(&DexBuilder::new());
    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), Vec::new())
        .unwrap();
    let icon = rd_vm::framework::call_host_static(
        &mut e,
        "Landroid/view/PointerIcon;",
        "getSystemIcon",
        "(Landroid/content/Context;I)Landroid/view/PointerIcon;",
        &[Value::Obj(context), Value::Int(1000)],
    )
    .unwrap()
    .expect("PointerIcon factory should be handled by the Android host");
    let Value::Obj(icon) = icon else {
        panic!("PointerIcon.getSystemIcon should return a platform object");
    };
    assert_eq!(e.heap.class_of(icon).unwrap(), "Landroid/view/PointerIcon;");
}

#[test]
fn collections_empty_list_field_is_non_null_and_iterable() {
    let mut b = DexBuilder::new();
    let caller = b.class("LEmptyCollectionsField;", "Ljava/lang/Object;");
    let empty_list_field = b.field_idx("Ljava/util/Collections;", "Ljava/util/List;", "EMPTY_LIST");
    b.direct(
        caller,
        "emptyList",
        "Ljava/util/List;",
        vec![],
        ACC_PUBLIC | 0x0008,
        Some(b.code(1, 0, 0, {
            let mut code = op21c(0x62, 0, empty_list_field); // sget-object EMPTY_LIST
            code.extend(op11x(0x11, 0)); // return-object
            code
        })),
    );
    let mut e = engine_of(&b);
    let Value::Obj(empty_list) = e
        .invoke_static(
            "LEmptyCollectionsField;",
            "emptyList",
            "()Ljava/util/List;",
            &[],
        )
        .unwrap()
    else {
        panic!("Collections.EMPTY_LIST should be materialized as a List");
    };
    assert_eq!(
        e.invoke_instance(empty_list, "isEmpty", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    let Value::Obj(iterator) = e
        .invoke_instance(empty_list, "iterator", "()Ljava/util/Iterator;", &[])
        .unwrap()
    else {
        panic!("EMPTY_LIST.iterator should return an Iterator");
    };
    assert_eq!(
        e.invoke_instance(iterator, "hasNext", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
}

#[test]
fn dex_abstract_list_iterator_dispatches_through_iterable_interface() {
    let mut b = DexBuilder::new();
    let list = b.class("LTestAbstractList;", "Ljava/util/AbstractList;");
    let caller = b.class("LIterableInvoke;", "Ljava/lang/Object;");
    let p_iterator = b.proto_idx("Ljava/util/Iterator;", vec![]);
    let queued = b.intern("queued") as u16;

    b.r#virtual(
        list,
        "size",
        "I",
        vec![],
        ACC_PUBLIC,
        Some(b.code(1, 1, 0, {
            let mut code = op11n(0x12, 0, 1); // const/4 v0, 1
            code.extend(op11x(0x0f, 0)); // return v0
            code
        })),
    );
    b.r#virtual(
        list,
        "get",
        "Ljava/lang/Object;",
        vec!["I"],
        ACC_PUBLIC,
        Some(b.code(3, 2, 0, {
            let mut code = op21c(0x1a, 0, queued); // const-string v0, "queued"
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );

    let iterable_iterator = b.method_idx("Ljava/lang/Iterable;", p_iterator, "iterator");
    b.direct(
        caller,
        "iteratorViaInterface",
        "Ljava/util/Iterator;",
        vec!["Ljava/lang/Iterable;"],
        ACC_PUBLIC | 0x0008,
        Some(b.code(1, 1, 1, {
            let mut code = op35c(0x72, 1, iterable_iterator, [0, 0, 0, 0, 0]);
            code.extend(op11x(0x0c, 0)); // move-result-object v0
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );

    let mut e = engine_of(&b);
    let list = e
        .heap
        .alloc_instance("LTestAbstractList;".into(), vec![])
        .unwrap();
    let Value::Obj(iterator) = e
        .invoke_static(
            "LIterableInvoke;",
            "iteratorViaInterface",
            "(Ljava/lang/Iterable;)Ljava/util/Iterator;",
            &[Value::Obj(list)],
        )
        .expect("AbstractList template should handle Iterable.iterator")
    else {
        panic!("Iterable.iterator should return a host iterator");
    };
    assert_eq!(
        e.invoke_instance(iterator, "hasNext", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    let Value::Obj(item) = e
        .invoke_instance(iterator, "next", "()Ljava/lang/Object;", &[])
        .unwrap()
    else {
        panic!("iterator should contain the DEX list item");
    };
    assert!(matches!(e.heap.get(item), Ok(HeapObj::Str(value)) if value == "queued"));
    assert_eq!(
        e.invoke_instance(iterator, "hasNext", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
}

#[test]
fn view_group_default_check_layout_params_accepts_only_non_null() {
    let mut b = DexBuilder::new();
    b.class("LTestGroup;", "Landroid/view/ViewGroup;");
    let caller = b.class("LCheckLayoutParamsInvoke;", "Ljava/lang/Object;");
    let check_proto = b.proto_idx("Z", vec!["Landroid/view/ViewGroup$LayoutParams;".into()]);
    let check_method = b.method_idx("Landroid/view/ViewGroup;", check_proto, "checkLayoutParams");
    b.direct(
        caller,
        "isValid",
        "Z",
        vec![
            "Landroid/view/ViewGroup;",
            "Landroid/view/ViewGroup$LayoutParams;",
        ],
        ACC_PUBLIC | 0x0008,
        Some(b.code(2, 2, 2, {
            let mut code = op35c(0x6e, 2, check_method, [0, 1, 0, 0, 0]);
            code.extend(op11x(0x0a, 0)); // move-result v0
            code.extend(op11x(0x0f, 0)); // return v0
            code
        })),
    );

    let mut e = engine_of(&b);
    let group = e.heap.alloc_instance("LTestGroup;".into(), vec![]).unwrap();
    let params = e
        .heap
        .alloc_instance("Landroid/view/ViewGroup$LayoutParams;".into(), vec![])
        .unwrap();
    let call = |e: &mut rd_vm::Engine, params| {
        e.invoke_static(
            "LCheckLayoutParamsInvoke;",
            "isValid",
            "(Landroid/view/ViewGroup;Landroid/view/ViewGroup$LayoutParams;)Z",
            &[Value::Obj(group), params],
        )
        .unwrap()
    };
    assert_eq!(call(&mut e, Value::Obj(params)), Value::Int(1));
    assert_eq!(call(&mut e, Value::Null), Value::Int(0));
}

#[test]
fn view_group_add_view_generates_default_and_preserves_explicit_layout_params() {
    let mut b = DexBuilder::new();
    b.class("LTestAddGroup;", "Landroid/view/ViewGroup;");
    let caller = b.class("LAddViewInvoker;", "Ljava/lang/Object;");
    let add_proto = b.proto_idx("V", vec!["Landroid/view/View;".into()]);
    let add_method = b.method_idx("Landroid/view/ViewGroup;", add_proto, "addView");
    b.direct(
        caller,
        "add",
        "V",
        vec!["LTestAddGroup;", "Landroid/view/View;"],
        ACC_PUBLIC | 0x0008,
        Some(b.code(2, 2, 2, {
            let mut code = op35c(0x6e, 2, add_method, [0, 1, 0, 0, 0]);
            code.extend(op10x(0x0e));
            code
        })),
    );

    let mut e = engine_of(&b);
    let parent = e
        .heap
        .alloc_instance("LTestAddGroup;".into(), vec![])
        .unwrap();
    let child = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    e.attach_host_state("LTestAddGroup;", parent).unwrap();
    e.attach_host_state("Landroid/view/View;", child).unwrap();
    e.invoke_static(
        "LAddViewInvoker;",
        "add",
        "(LTestAddGroup;Landroid/view/View;)V",
        &[Value::Obj(parent), Value::Obj(child)],
    )
    .unwrap();
    let Value::Obj(default_params) = e
        .invoke_instance(
            child,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap()
    else {
        panic!("addView(child) should generate default LayoutParams");
    };
    assert_eq!(
        e.heap.class_of(default_params).unwrap(),
        "Landroid/view/ViewGroup$LayoutParams;"
    );

    let frame_layout = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout;".into(), vec![])
        .unwrap();
    let frame_child = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/FrameLayout;", frame_layout)
        .unwrap();
    e.attach_host_state("Landroid/view/View;", frame_child)
        .unwrap();
    e.invoke_instance(
        frame_layout,
        "addView",
        "(Landroid/view/View;)V",
        &[Value::Obj(frame_child)],
    )
    .unwrap();
    let Value::Obj(frame_params) = e
        .invoke_instance(
            frame_child,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap()
    else {
        panic!("FrameLayout should generate its default LayoutParams");
    };
    assert_eq!(
        e.heap.class_of(frame_params).unwrap(),
        "Landroid/widget/FrameLayout$LayoutParams;"
    );
    assert_eq!(
        e.heap.get_field(frame_params, "width").unwrap(),
        Value::Int(-1)
    );
    assert_eq!(
        e.heap.get_field(frame_params, "height").unwrap(),
        Value::Int(-1)
    );

    let explicit_child = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    let explicit_params = e
        .heap
        .alloc_instance("Landroid/view/ViewGroup$LayoutParams;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/view/View;", explicit_child)
        .unwrap();
    e.invoke_instance(
        parent,
        "addView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &[Value::Obj(explicit_child), Value::Obj(explicit_params)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(
            explicit_child,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap(),
        Value::Obj(explicit_params)
    );
}

#[test]
fn view_group_measure_child_with_margins_derives_android_measure_specs() {
    let mut b = DexBuilder::new();
    b.class("LTestMeasureGroup;", "Landroid/view/ViewGroup;");
    let caller = b.class("LMeasureChildInvoker;", "Ljava/lang/Object;");
    let measure_proto = b.proto_idx(
        "V",
        vec![
            "Landroid/view/View;".into(),
            "I".into(),
            "I".into(),
            "I".into(),
            "I".into(),
        ],
    );
    let measure_method = b.method_idx(
        "Landroid/view/ViewGroup;",
        measure_proto,
        "measureChildWithMargins",
    );
    b.direct(
        caller,
        "measure",
        "V",
        vec![
            "Landroid/view/ViewGroup;",
            "Landroid/view/View;",
            "I",
            "I",
            "I",
            "I",
        ],
        ACC_PUBLIC | 0x0008,
        Some(b.code(6, 6, 6, {
            // invoke-virtual/range {v0..v5}
            let mut code = vec![((6 << 8) | 0x74), measure_method as u16, 0];
            code.extend(op10x(0x0e));
            code
        })),
    );

    let mut e = engine_of(&b);
    let parent = e
        .heap
        .alloc_instance("LTestMeasureGroup;".into(), vec![])
        .unwrap();
    let child = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    let params = e
        .heap
        .alloc_instance("Landroid/view/ViewGroup$MarginLayoutParams;".into(), vec![])
        .unwrap();
    e.attach_host_state("LTestMeasureGroup;", parent).unwrap();
    e.attach_host_state("Landroid/view/View;", child).unwrap();
    e.invoke_instance(
        parent,
        "setPadding",
        "(IIII)V",
        &[Value::Int(10), Value::Int(3), Value::Int(14), Value::Int(5)],
    )
    .unwrap();
    for (field, value) in [
        ("width", -1),
        ("height", -2),
        ("leftMargin", 2),
        ("topMargin", 1),
        ("rightMargin", 4),
        ("bottomMargin", 3),
    ] {
        e.heap.put_field(params, field, Value::Int(value)).unwrap();
    }
    e.heap
        .put_field(child, "mLayoutParams", Value::Obj(params))
        .unwrap();

    e.invoke_static(
        "LMeasureChildInvoker;",
        "measure",
        "(Landroid/view/ViewGroup;Landroid/view/View;IIII)V",
        &[
            Value::Obj(parent),
            Value::Obj(child),
            Value::Int(0x4000_012c), // parent width: EXACTLY 300
            Value::Int(8),           // width already consumed by siblings
            Value::Int((0x8000_0000u32 | 200) as i32), // parent height: AT_MOST 200
            Value::Int(7),           // height already consumed
        ],
    )
    .unwrap();

    // Width: 300 - 10 - 14 - 2 - 4 - 8 = 262, MATCH_PARENT under EXACTLY.
    assert_eq!(
        e.invoke_instance(child, "getMeasuredWidth", "()I", &[])
            .unwrap(),
        Value::Int(262)
    );
    // Height: 200 - 3 - 5 - 1 - 3 - 7 = 181, WRAP_CONTENT under AT_MOST.
    assert_eq!(
        e.invoke_instance(child, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(181)
    );
}

#[test]
fn viewgroup_static_get_child_measure_spec_handles_inherited_owners() {
    let mut b = DexBuilder::new();
    b.class("LTestToolbar;", "Landroid/widget/FrameLayout;");
    let mut e = engine_of(&b);
    let at_most = (0x8000_0000u32 | 300) as i32;
    let cases = [
        (0x4000_012c, 20, -1, 0x4000_0118), // exact + match-parent
        (0x4000_012c, 20, -2, (0x8000_0000u32 | 280) as i32), // exact + wrap
        (at_most, 20, -1, (0x8000_0000u32 | 280) as i32), // at-most + match
        (0, 20, -1, 0),                     // unspecified + match-parent
        (at_most, 20, 42, 0x4000_002a),     // fixed child dimension
    ];
    for (parent_spec, padding, child_dimension, expected) in cases {
        assert_eq!(
            e.invoke_static(
                "LTestToolbar;",
                "getChildMeasureSpec",
                "(III)I",
                &[
                    Value::Int(parent_spec),
                    Value::Int(padding),
                    Value::Int(child_dimension),
                ],
            )
            .unwrap(),
            Value::Int(expected)
        );
    }
}

#[test]
fn view_static_measure_helpers_accept_custom_subclass_owners() {
    let mut b = DexBuilder::new();
    b.class("LTestView;", "Landroid/widget/FrameLayout;");
    let mut e = engine_of(&b);
    for (spec, expected) in [
        (0x4000_00c8, 200),
        ((0x8000_0000u32 | 200) as i32, 200),
        (0, 32),
    ] {
        assert_eq!(
            e.invoke_static(
                "LTestView;",
                "getDefaultSize",
                "(II)I",
                &[Value::Int(32), Value::Int(spec)],
            )
            .unwrap(),
            Value::Int(expected)
        );
    }
    assert_eq!(
        e.invoke_static(
            "LTestView;",
            "resolveSize",
            "(II)I",
            &[Value::Int(240), Value::Int((0x8000_0000u32 | 200) as i32)],
        )
        .unwrap(),
        Value::Int(200)
    );
    assert_eq!(
        e.invoke_static(
            "LTestView;",
            "combineMeasuredStates",
            "(II)I",
            &[Value::Int(0x100), Value::Int(0x200)],
        )
        .unwrap(),
        Value::Int(0x300)
    );
}

#[test]
fn fits_system_windows_defaults_false_and_round_trips_on_custom_views() {
    let mut b = DexBuilder::new();
    b.class("LTestFitsView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LTestFitsView;".into(), vec![])
        .unwrap();
    e.attach_host_state("LTestFitsView;", view).unwrap();
    assert_eq!(
        e.invoke_instance(view, "getFitsSystemWindows", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setFitsSystemWindows", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getFitsSystemWindows", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(view, "setFitsSystemWindows", "(Z)V", &[Value::Int(0)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getFitsSystemWindows", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
}

#[test]
fn typed_value_apply_dimension_uses_display_metrics_units() {
    let mut e = engine_of(&DexBuilder::new());
    let metrics = e
        .heap
        .alloc_instance("Landroid/util/DisplayMetrics;".into(), vec![])
        .unwrap();
    for (field, value) in [("density", 1.75), ("scaledDensity", 2.0), ("xdpi", 280.0)] {
        e.heap
            .put_field(metrics, field, Value::Float(value))
            .unwrap();
    }
    let cases = [
        (0, 12.0, 12.0),  // px
        (1, 12.0, 21.0),  // dp
        (2, 12.0, 24.0),  // sp
        (3, 72.0, 280.0), // points
        (4, 1.0, 280.0),  // inches
        (5, 25.4, 280.0), // millimetres
        (99, 12.0, 0.0),  // unknown unit
    ];
    for (unit, value, expected) in cases {
        let Value::Float(actual) = e
            .invoke_static(
                "Landroid/util/TypedValue;",
                "applyDimension",
                "(IFLandroid/util/DisplayMetrics;)F",
                &[Value::Int(unit), Value::Float(value), Value::Obj(metrics)],
            )
            .unwrap()
        else {
            panic!("applyDimension should return float");
        };
        assert!(
            (actual - expected).abs() < 0.001,
            "unit {unit}: {actual} != {expected}"
        );
    }
}

#[test]
fn typed_value_complex_dimension_methods_follow_aosp_rounding() {
    let mut e = engine_of(&DexBuilder::new());
    let metrics = e
        .heap
        .alloc_instance("Landroid/util/DisplayMetrics;".into(), vec![])
        .unwrap();
    for (field, value) in [("density", 2.0), ("scaledDensity", 1.5), ("xdpi", 320.0)] {
        e.heap
            .put_field(metrics, field, Value::Float(value))
            .unwrap();
    }
    // 48dp (radix 0, unit 1): 0x0000_3001 -> 48.0 * 2.0 = 96.0
    let dp48 = 0x0000_3001_i32;
    let Value::Float(raw) = e
        .invoke_static(
            "Landroid/util/TypedValue;",
            "complexToFloat",
            "(I)F",
            &[Value::Int(dp48)],
        )
        .unwrap()
    else {
        panic!("complexToFloat should return float");
    };
    assert!((raw - 48.0).abs() < 0.001);

    let Value::Float(dim) = e
        .invoke_static(
            "Landroid/util/TypedValue;",
            "complexToDimension",
            "(ILandroid/util/DisplayMetrics;)F",
            &[Value::Int(dp48), Value::Obj(metrics)],
        )
        .unwrap()
    else {
        panic!("complexToDimension should return float");
    };
    assert!((dim - 96.0).abs() < 0.001);

    // 0.25px (radix 1: 32 * 2^-7 = 0.25, unit 0): PixelSize 非零至少返回 1，PixelOffset 截断为 0。
    let tiny_pos = (32 << 8) | (1 << 4);
    let tiny_neg = (-32 << 8) | (1 << 4);
    let cases = [
        (0, 0, 0),
        (dp48, 96, 96),
        (tiny_pos, 1, 0),
        (tiny_neg, -1, 0),
        ((-48 << 8) | 1, -96, -96),
    ];
    for (complex, expected_size, expected_offset) in cases {
        let size = e
            .invoke_static(
                "Landroid/util/TypedValue;",
                "complexToDimensionPixelSize",
                "(ILandroid/util/DisplayMetrics;)I",
                &[Value::Int(complex), Value::Obj(metrics)],
            )
            .unwrap();
        assert_eq!(size, Value::Int(expected_size));
        let offset = e
            .invoke_static(
                "Landroid/util/TypedValue;",
                "complexToDimensionPixelOffset",
                "(ILandroid/util/DisplayMetrics;)I",
                &[Value::Int(complex), Value::Obj(metrics)],
            )
            .unwrap();
        assert_eq!(offset, Value::Int(expected_offset));
    }

    let tv = e
        .heap
        .alloc_instance("Landroid/util/TypedValue;".into(), vec![])
        .unwrap();
    e.heap.put_field(tv, "data", Value::Int(dp48)).unwrap();
    let Value::Float(inst_dim) = e
        .invoke_instance(
            tv,
            "getDimension",
            "(Landroid/util/DisplayMetrics;)F",
            &[Value::Obj(metrics)],
        )
        .unwrap()
    else {
        panic!("getDimension should return float");
    };
    assert!((inst_dim - 96.0).abs() < 0.001);
}

#[test]
fn gravity_get_absolute_gravity_resolves_start_and_end_for_layout_direction() {
    let mut e = engine_of(&DexBuilder::new());
    let cases = [
        (0x0080_0003, 0, 0x3),  // START in LTR -> LEFT
        (0x0080_0003, 1, 0x5),  // START in RTL -> RIGHT
        (0x0080_0005, 0, 0x5),  // END in LTR -> RIGHT
        (0x0080_0005, 1, 0x3),  // END in RTL -> LEFT
        (0x0080_0033, 1, 0x35), // preserve CENTER_VERTICAL
        (0x35, 1, 0x35),        // absolute gravity remains unchanged
    ];
    for (gravity, direction, expected) in cases {
        assert_eq!(
            e.invoke_static(
                "Landroid/view/Gravity;",
                "getAbsoluteGravity",
                "(II)I",
                &[Value::Int(gravity), Value::Int(direction)],
            )
            .unwrap(),
            Value::Int(expected)
        );
    }
}

#[test]
fn inherited_attach_queries_work_for_dex_owned_view_subclasses() {
    let mut b = DexBuilder::new();
    let main = b.class("LMain;", "Landroid/app/Activity;");
    let custom = b.class("LCustomView;", "Landroid/view/View;");
    let view_field = b.field_idx("LMain;", "LCustomView;", "view");
    b.instance_field(main, "view", "LCustomView;");
    let empty_proto = b.proto_idx("V", vec![]);
    let activity_view_proto = b.proto_idx("V", vec!["Landroid/view/View;".into()]);
    let view_ctor = b.method_idx("Landroid/view/View;", empty_proto, "<init>");
    let custom_ctor = b.method_idx("LCustomView;", empty_proto, "<init>");
    let set_content = b.method_idx(
        "Landroid/app/Activity;",
        activity_view_proto,
        "setContentView",
    );
    b.direct(
        custom,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 1, {
            let mut code = op35c(0x70, 1, view_ctor, [0, 0, 0, 0, 0]);
            code.extend(op10x(0x0E));
            code
        })),
    );
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut code = op21c(0x22, 0, b.type_idx_cached("LCustomView;"));
            code.extend(op35c(0x70, 1, custom_ctor, [0, 0, 0, 0, 0]));
            code.extend(op22c(0x5B, 0, 2, view_field));
            code.extend(op35c(0x6E, 2, set_content, [2, 0, 0, 0, 0]));
            code.extend(op10x(0x0E));
            code
        })),
    );
    let mut e = engine_of(&b);
    let activity = e.launch_app("LMain;", "org.example", Vec::new()).unwrap();
    let view = e
        .heap
        .get_field(activity, "view")
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isAttachedToWindow", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    assert!(matches!(
        e.invoke_instance(view, "getWindowToken", "()Landroid/os/IBinder;", &[])
            .unwrap(),
        Value::Obj(_)
    ));
}

#[test]
fn will_not_draw_uses_viewgroup_default_and_explicit_override() {
    let mut e = engine_of(&DexBuilder::new());
    let group = e
        .heap
        .alloc_instance("Landroid/widget/LinearLayout;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/LinearLayout;", group)
        .unwrap();
    assert_eq!(
        e.invoke_instance(group, "willNotDraw", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(group, "setWillNotDraw", "(Z)V", &[Value::Int(0)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(group, "willNotDraw", "()Z", &[]).unwrap(),
        Value::Int(0)
    );

    let view = e
        .heap
        .alloc_instance("Landroid/widget/TextView;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/TextView;", view)
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "willNotDraw", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
}

#[test]
fn gravity_apply_positions_and_fills_rects_in_ltr_and_rtl() {
    let mut e = engine_of(&DexBuilder::new());
    let container = e
        .heap
        .alloc_instance("Landroid/graphics/Rect;".into(), vec![])
        .unwrap();
    let out = e
        .heap
        .alloc_instance("Landroid/graphics/Rect;".into(), vec![])
        .unwrap();
    for (field, value) in [("left", 10), ("top", 20), ("right", 110), ("bottom", 220)] {
        e.heap
            .put_field(container, field, Value::Int(value))
            .unwrap();
    }
    let cases = [
        (0x0080_0013, 0, [10, 100, 30, 140]), // START + CENTER_VERTICAL, LTR
        (0x0080_0013, 1, [90, 100, 110, 140]), // START + CENTER_VERTICAL, RTL
        (0x77, 0, [10, 20, 110, 220]),        // FILL
    ];
    for (gravity, direction, expected) in cases {
        e.invoke_static(
            "Landroid/view/Gravity;",
            "apply",
            "(IIILandroid/graphics/Rect;Landroid/graphics/Rect;I)V",
            &[
                Value::Int(gravity),
                Value::Int(20),
                Value::Int(40),
                Value::Obj(container),
                Value::Obj(out),
                Value::Int(direction),
            ],
        )
        .unwrap();
        let actual = ["left", "top", "right", "bottom"]
            .map(|field| e.heap.get_field(out, field).unwrap().as_int().unwrap());
        assert_eq!(actual, expected);
    }
}

#[test]
fn relative_layout_rules_are_live_bounded_and_copied_independently() {
    const LP: &str = "Landroid/widget/RelativeLayout$LayoutParams;";
    let mut vm = engine_of(&DexBuilder::new());
    let a = vm.heap.alloc_instance(LP.into(), vec![]).unwrap();
    let b = vm.heap.alloc_instance(LP.into(), vec![]).unwrap();
    let size = [Value::Int(-1), Value::Int(-2)];
    vm.invoke_instance(a, "<init>", "(II)V", &size).unwrap();
    let live = vm.invoke_instance(a, "getRules", "()[I", &[]).unwrap();
    let array = live.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.class_of(array).unwrap(), "[I");
    let top = [Value::Int(10)];
    vm.invoke_instance(a, "addRule", "(I)V", &top).unwrap();
    let rules = vm.heap.as_array_elems(array).unwrap().0;
    assert_eq!(rules.len(), 22);
    assert_eq!(rules[10], Value::Int(-1));
    let copy = format!("({LP})V");
    let source = [Value::Obj(a)];
    vm.invoke_instance(b, "<init>", &copy, &source).unwrap();
    vm.invoke_instance(a, "removeRule", "(I)V", &top).unwrap();
    for (lp, expected) in [(a, 0), (b, -1)] {
        let result = vm.invoke_instance(lp, "getRule", "(I)I", &top);
        assert_eq!(result.unwrap(), Value::Int(expected));
    }
    let bounds = "Ljava/lang/ArrayIndexOutOfBoundsException;";
    for index in [-1, 22, i32::MAX] {
        let args = [Value::Int(index)];
        let err = vm.invoke_instance(a, "addRule", "(I)V", &args);
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == bounds));
    }
}

#[test]
fn frame_layout_measures_and_positions_children_with_padding_and_margins() {
    let mut e = engine_of(&DexBuilder::new());
    let parent = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout;".into(), vec![])
        .unwrap();
    let child = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    let params = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout$LayoutParams;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/FrameLayout;", parent)
        .unwrap();
    e.attach_host_state("Landroid/view/View;", child).unwrap();
    e.invoke_instance(
        parent,
        "setPadding",
        "(IIII)V",
        &[
            Value::Int(10),
            Value::Int(20),
            Value::Int(30),
            Value::Int(40),
        ],
    )
    .unwrap();
    for (field, value) in [
        ("width", 100),
        ("height", 80),
        ("leftMargin", 5),
        ("topMargin", 6),
        ("rightMargin", 7),
        ("bottomMargin", 8),
    ] {
        e.heap.put_field(params, field, Value::Int(value)).unwrap();
    }
    e.invoke_instance(
        parent,
        "addView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &[Value::Obj(child), Value::Obj(params)],
    )
    .unwrap();

    e.invoke_instance(
        parent,
        "measure",
        "(II)V",
        &[Value::Int(0x4000_012c), Value::Int(0x4000_00c8)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(parent, "getMeasuredWidth", "()I", &[])
            .unwrap(),
        Value::Int(300)
    );
    assert_eq!(
        e.invoke_instance(child, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(80)
    );

    e.invoke_instance(
        parent,
        "layout",
        "(IIII)V",
        &[
            Value::Int(0),
            Value::Int(0),
            Value::Int(300),
            Value::Int(200),
        ],
    )
    .unwrap();
    assert!(matches!(
        e.fw.get(child),
        Some(HostObj::View {
            x: 15,
            y: 26,
            w: 100,
            h: 80,
            ..
        })
    ));
}

#[test]
fn scroll_view_measures_content_beyond_its_viewport() {
    let mut e = engine_of(&DexBuilder::new());
    let scroll = e
        .heap
        .alloc_instance("Landroid/widget/ScrollView;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/ScrollView;", scroll)
        .unwrap();
    let content = e
        .heap
        .alloc_instance("Landroid/widget/LinearLayout;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/LinearLayout;", content)
        .unwrap();
    e.invoke_instance(content, "setOrientation", "(I)V", &[Value::Int(1)])
        .unwrap();

    for index in 0..12 {
        let row = e
            .heap
            .alloc_instance("Landroid/widget/TextView;".into(), vec![])
            .unwrap();
        e.attach_host_state("Landroid/widget/TextView;", row)
            .unwrap();
        let text = Value::Obj(e.heap.alloc_string(format!("row {index}")).unwrap());
        e.invoke_instance(row, "setText", "(Ljava/lang/CharSequence;)V", &[text])
            .unwrap();
        let params = e
            .heap
            .alloc_instance("Landroid/widget/LinearLayout$LayoutParams;".into(), vec![])
            .unwrap();
        e.heap.put_field(params, "width", Value::Int(-1)).unwrap();
        e.heap.put_field(params, "height", Value::Int(-2)).unwrap();
        e.invoke_instance(
            content,
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[Value::Obj(row), Value::Obj(params)],
        )
        .unwrap();
    }
    let content_params = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout$LayoutParams;".into(), vec![])
        .unwrap();
    e.heap
        .put_field(content_params, "width", Value::Int(-1))
        .unwrap();
    e.heap
        .put_field(content_params, "height", Value::Int(-2))
        .unwrap();
    e.invoke_instance(
        scroll,
        "addView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &[Value::Obj(content), Value::Obj(content_params)],
    )
    .unwrap();

    e.invoke_instance(
        scroll,
        "measure",
        "(II)V",
        &[Value::Int(0x4000_0000 | 720), Value::Int(0x4000_0000 | 400)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(scroll, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(400),
        "the ScrollView itself stays at the viewport height"
    );
    assert_eq!(
        e.invoke_instance(content, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(12 * 48),
        "the scroll child must receive an unspecified height and retain all rows"
    );
}

#[test]
fn linear_layout_measures_and_stacks_children_on_its_orientation_axis() {
    let mut e = engine_of(&DexBuilder::new());
    let parent = e
        .heap
        .alloc_instance("Landroid/widget/LinearLayout;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/LinearLayout;", parent)
        .unwrap();
    e.invoke_instance(parent, "setOrientation", "(I)V", &[Value::Int(1)])
        .unwrap();
    e.invoke_instance(
        parent,
        "setPadding",
        "(IIII)V",
        &[Value::Int(10), Value::Int(2), Value::Int(20), Value::Int(3)],
    )
    .unwrap();

    let mut children = Vec::new();
    for top_margin in [1, 2] {
        let child = e
            .heap
            .alloc_instance("Landroid/view/View;".into(), vec![])
            .unwrap();
        let params = e
            .heap
            .alloc_instance("Landroid/widget/LinearLayout$LayoutParams;".into(), vec![])
            .unwrap();
        e.attach_host_state("Landroid/view/View;", child).unwrap();
        for (field, value) in [
            ("width", -1),
            ("height", 30),
            ("leftMargin", 0),
            ("topMargin", top_margin),
            ("rightMargin", 0),
            ("bottomMargin", 0),
        ] {
            e.heap.put_field(params, field, Value::Int(value)).unwrap();
        }
        e.invoke_instance(
            parent,
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[Value::Obj(child), Value::Obj(params)],
        )
        .unwrap();
        children.push(child);
    }

    e.invoke_instance(
        parent,
        "measure",
        "(II)V",
        &[Value::Int(0x4000_012c), Value::Int(0x4000_00c8)],
    )
    .unwrap();
    for child in &children {
        assert_eq!(
            e.invoke_instance(*child, "getMeasuredWidth", "()I", &[])
                .unwrap(),
            Value::Int(270)
        );
        assert_eq!(
            e.invoke_instance(*child, "getMeasuredHeight", "()I", &[])
                .unwrap(),
            Value::Int(30)
        );
    }

    e.invoke_instance(
        parent,
        "layout",
        "(IIII)V",
        &[
            Value::Int(0),
            Value::Int(0),
            Value::Int(300),
            Value::Int(200),
        ],
    )
    .unwrap();
    assert!(matches!(
        e.fw.get(children[0]),
        Some(HostObj::View { x: 10, y: 3, .. })
    ));
    assert!(matches!(
        e.fw.get(children[1]),
        Some(HostObj::View { x: 10, y: 35, .. })
    ));
}

#[test]
fn linear_layout_distributes_weights_before_measuring_zero_width_children() {
    let mut e = engine_of(&DexBuilder::new());
    let parent = e
        .heap
        .alloc_instance("Landroid/widget/LinearLayout;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/LinearLayout;", parent)
        .unwrap();
    e.invoke_instance(parent, "setOrientation", "(I)V", &[Value::Int(0)])
        .unwrap();

    let mut columns = Vec::new();
    for (weight, text) in [
        (1.0f32, "Username: user"),
        (2.0f32, "Public key auth: false"),
    ] {
        let column = e
            .heap
            .alloc_instance("Landroid/widget/LinearLayout;".into(), vec![])
            .unwrap();
        e.attach_host_state("Landroid/widget/LinearLayout;", column)
            .unwrap();
        e.invoke_instance(column, "setOrientation", "(I)V", &[Value::Int(1)])
            .unwrap();

        let label = e
            .heap
            .alloc_instance("Landroid/widget/TextView;".into(), vec![])
            .unwrap();
        e.attach_host_state("Landroid/widget/TextView;", label)
            .unwrap();
        let text = Value::Obj(e.heap.alloc_string(text.into()).unwrap());
        e.invoke_instance(label, "setText", "(Ljava/lang/CharSequence;)V", &[text])
            .unwrap();
        let label_params = e
            .heap
            .alloc_instance("Landroid/widget/LinearLayout$LayoutParams;".into(), vec![])
            .unwrap();
        e.heap
            .put_field(label_params, "width", Value::Int(-1))
            .unwrap();
        e.heap
            .put_field(label_params, "height", Value::Int(-2))
            .unwrap();
        e.invoke_instance(
            column,
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[Value::Obj(label), Value::Obj(label_params)],
        )
        .unwrap();

        let column_params = e
            .heap
            .alloc_instance("Landroid/widget/LinearLayout$LayoutParams;".into(), vec![])
            .unwrap();
        e.heap
            .put_field(column_params, "width", Value::Int(0))
            .unwrap();
        e.heap
            .put_field(column_params, "height", Value::Int(-1))
            .unwrap();
        e.heap
            .put_field(column_params, "weight", Value::Float(weight))
            .unwrap();
        e.invoke_instance(
            parent,
            "addView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[Value::Obj(column), Value::Obj(column_params)],
        )
        .unwrap();
        columns.push(column);
    }

    e.invoke_instance(
        parent,
        "measure",
        "(II)V",
        &[
            Value::Int(0x4000_0000 | 720),
            Value::Int(0x8000_0000u32 as i32 | 1000),
        ],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(parent, "getMeasuredHeight", "()I", &[])
            .unwrap(),
        Value::Int(48),
        "weighted columns must receive width before their wrap-content labels are measured"
    );
    assert_eq!(
        e.invoke_instance(columns[0], "getMeasuredWidth", "()I", &[])
            .unwrap(),
        Value::Int(240)
    );
    assert_eq!(
        e.invoke_instance(columns[1], "getMeasuredWidth", "()I", &[])
            .unwrap(),
        Value::Int(480)
    );

    e.invoke_instance(
        parent,
        "layout",
        "(IIII)V",
        &[
            Value::Int(0),
            Value::Int(0),
            Value::Int(720),
            Value::Int(48),
        ],
    )
    .unwrap();
    assert!(matches!(
        e.fw.get(columns[0]),
        Some(HostObj::View {
            x: 0,
            w: 240,
            h: 48,
            ..
        })
    ));
    assert!(matches!(
        e.fw.get(columns[1]),
        Some(HostObj::View {
            x: 240,
            w: 480,
            h: 48,
            ..
        })
    ));
}

fn grid_fixture() -> (rd_vm::Engine, u32) {
    const GRID: &str = "Landroid/widget/GridLayout;";
    const PARAMS: &str = "Landroid/widget/GridLayout$LayoutParams;";
    const ALIGN: &str = "Landroid/widget/GridLayout$Alignment;";
    const SPEC: &str = "Landroid/widget/GridLayout$Spec;";
    let mut b = DexBuilder::new();
    let cls = b.class("LButtonGrid;", GRID);
    let fill = b.field_idx(GRID, ALIGN, "FILL");
    let types = vec!["I".into(), ALIGN.into(), "F".into()];
    let proto = b.proto_idx(SPEC, types);
    let spec = b.method_idx(GRID, proto, "spec");
    let init = b.method_idx(PARAMS, 0, "<init>");
    let mut code = op21c(0x22, 0, b.type_idx(PARAMS));
    code.extend(op35c(0x70, 1, init, [0; 5]));
    code.extend(op11n(0x12, 1, 0));
    for field in ["width", "height"] {
        let target = b.field_idx(PARAMS, "I", field);
        code.extend(op22c(0x59, 1, 0, target));
    }
    for (field, index, weight) in [("columnSpec", 2, 4), ("rowSpec", 3, 5)] {
        code.extend(op21c(0x62, 1, fill));
        code.extend(op35c(0x71, 3, spec, [index, 1, weight, 0, 0]));
        code.extend(op11x(0x0c, 1));
        let target = b.field_idx(PARAMS, SPEC, field);
        code.extend(op22c(0x5b, 1, 0, target));
    }
    code.extend(op11x(0x11, 0));
    b.direct(
        cls,
        "params",
        PARAMS,
        vec!["I", "I", "F", "F"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(6, 4, 3, code)),
    );
    let mut vm = engine_of(&b);
    let class = "LButtonGrid;";
    let grid = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, grid).unwrap();
    (vm, grid)
}

fn grid_params(vm: &mut rd_vm::Engine, col: i32, row: i32, weight: f32) -> Value {
    let sig = "(IIFF)Landroid/widget/GridLayout$LayoutParams;";
    let raw = Value::Int(weight.to_bits() as i32);
    let args = [Value::Int(col), Value::Int(row), raw, Value::Float(1.0)];
    let params = vm.invoke_static("LButtonGrid;", "params", sig, &args);
    params.unwrap()
}

fn place_grid(vm: &mut rd_vm::Engine, grid: u32, [x, y, w, h]: [i32; 4]) {
    let ms = [w, h].map(|n| Value::Int(0x4000_0000 | n));
    vm.invoke_instance(grid, "measure", "(II)V", &ms).unwrap();
    let bounds = [x, y, x + w, y + h].map(Value::Int);
    vm.invoke_instance(grid, "layout", "(IIII)V", &bounds)
        .unwrap();
}

#[test]
fn grid_layout_dex_specs_place_visible_buttons_by_row_and_column_across_gc() {
    let (mut vm, grid) = grid_fixture();
    let activity = vm.new_instance("Landroid/app/Activity;").unwrap();
    vm.fw.current_activity = Some(activity);
    let view = "(Landroid/view/View;)V";
    vm.invoke_instance(activity, "setContentView", view, &[Value::Obj(grid)])
        .unwrap();
    for (name, count) in [("setRowCount", 2), ("setColumnCount", 7)] {
        vm.invoke_instance(grid, name, "(I)V", &[Value::Int(count)])
            .unwrap();
    }
    for i in (0..14).rev() {
        let params = grid_params(&mut vm, i % 7, i / 7, 1.0);
        let key = vm.new_instance("Landroid/widget/Button;").unwrap();
        let label = Value::Obj(vm.heap.alloc_string(format!("K{i}")).unwrap());
        let text = "(Ljava/lang/CharSequence;)V";
        vm.invoke_instance(key, "setText", text, &[label]).unwrap();
        let set = "(Landroid/view/ViewGroup$LayoutParams;)V";
        let result = vm.invoke_instance(key, "setLayoutParams", set, &[params]);
        assert_eq!(result.unwrap(), Value::Null);
        vm.invoke_instance(grid, "addView", view, &[Value::Obj(key)])
            .unwrap();
    }
    vm.gc();
    place_grid(&mut vm, grid, [5, 7, 710, 151]);
    let mut tree = vm.view_tree().unwrap();
    assert_eq!(tree.children.len(), 14);
    let pixels = rd_render::render_snapshot_sized(&tree, 720, 160).px;
    for child in &mut tree.children {
        child.text.clear();
    }
    let blank = rd_render::render_snapshot_sized(&tree, 720, 160).px;
    for (i, key) in tree.children.iter().rev().enumerate() {
        let (x, y, w, h) = key.bounds;
        assert!((101..=102).contains(&w) && (75..=76).contains(&h));
        let col = i as i32 % 7;
        let row = i as i32 / 7;
        let edge = |c| 5 + (c * 710 + 3) / 7;
        assert_eq!((x, x + w), (edge(col), edge(col + 1)));
        assert_eq!((y, y + h), if row == 0 { (7, 83) } else { (83, 158) });
        let hit = vm.view_at_point(x + w / 2, y + h / 2).unwrap();
        assert_eq!(hit.view_ref, key.view_ref);
        assert_eq!(hit.text, format!("K{i}"));
        assert!((y..y + h).any(|line| {
            let start = ((line * 720 + x) * 3) as usize;
            let end = start + w as usize * 3;
            pixels[start..end] != blank[start..end]
        }));
    }
}

#[test]
fn grid_layout_shares_tracks_and_redistributes_after_replacing_params() {
    let (mut vm, grid) = grid_fixture();
    let padding = [7, 2, 11, 4].map(Value::Int);
    vm.invoke_instance(grid, "setPadding", "(IIII)V", &padding)
        .unwrap();
    let with_margins = |vm: &mut rd_vm::Engine, col, weight| {
        let params = grid_params(vm, col, 0, weight);
        let lp = params.as_ref().unwrap().unwrap();
        let margins = [2, 3, 4, 1].map(Value::Int);
        vm.invoke_instance(lp, "setMargins", "(IIII)V", &margins)
            .unwrap();
        params
    };
    let mut children = Vec::new();
    for (col, weight) in [(0, 1.0), (1, 3.0)] {
        let key = vm.new_instance("Landroid/widget/Button;").unwrap();
        let params = with_margins(&mut vm, col, weight);
        let sig = "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V";
        let args = [Value::Obj(key), params];
        vm.invoke_instance(grid, "addView", sig, &args).unwrap();
        children.push(key);
    }
    let check = |vm: &mut rd_vm::Engine, widths: [i32; 2]| {
        place_grid(vm, grid, [0, 0, 230, 70]);
        let mut left = 9;
        for (&key, width) in children.iter().zip(widths) {
            let measured = vm.invoke_instance(key, "getMeasuredWidth", "()I", &[]);
            assert_eq!(measured.unwrap(), Value::Int(width));
            let Some(HostObj::View { x, y, w, h, .. }) = vm.fw.get(key) else {
                panic!("expected button");
            };
            assert_eq!((*x, *y, *w, *h), (left, 5, width, 60));
            left += width + 6;
        }
    };
    check(&mut vm, [50, 150]);
    let params = with_margins(&mut vm, 1, 1.0);
    let sig = "(Landroid/view/ViewGroup$LayoutParams;)V";
    vm.invoke_instance(children[1], "setLayoutParams", sig, &[params])
        .unwrap();
    check(&mut vm, [100, 100]);
}

#[test]
fn grid_layout_reloads_at_the_same_size_and_skips_gone_tracks() {
    let (mut vm, grid) = grid_fixture();
    let check = |vm: &mut rd_vm::Engine, key, width| {
        place_grid(vm, grid, [0, 0, 240, 60]);
        let w = vm.invoke_instance(key, "getWidth", "()I", &[]);
        assert_eq!(w.unwrap(), Value::Int(width));
    };
    let add = |vm: &mut rd_vm::Engine, i| {
        let key = vm.new_instance("Landroid/widget/Button;").unwrap();
        let p = grid_params(vm, i, 0, 1.0);
        let sig = "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V";
        let args = [Value::Obj(key), p];
        vm.invoke_instance(grid, "addView", sig, &args).unwrap();
        key
    };
    let a = add(&mut vm, 0);
    check(&mut vm, a, 240);
    let b = add(&mut vm, 1);
    check(&mut vm, a, 120);
    for (visibility, expected) in [(8, 240), (4, 120)] {
        let args = [Value::Int(visibility)];
        vm.invoke_instance(b, "setVisibility", "(I)V", &args)
            .unwrap();
        check(&mut vm, a, expected);
    }
    let removed = vm.invoke_instance(grid, "removeAllViews", "()V", &[]);
    assert_eq!(removed.unwrap(), Value::Null);
    let replacement = add(&mut vm, 0);
    check(&mut vm, replacement, 240);
}

#[test]
fn grid_layout_specs_are_typed_and_fill_is_shared_across_copies() {
    let (mut vm, _) = grid_fixture();
    let grid = "Landroid/widget/GridLayout;";
    let params = "Landroid/widget/GridLayout$LayoutParams;";
    let value = grid_params(&mut vm, 1, 2, 0.5);
    let src = value.as_ref().unwrap().unwrap();
    let copy = vm.heap.alloc_instance(params.into(), vec![]).unwrap();
    let init = format!("({params})V");
    let result = vm.invoke_instance(copy, "<init>", &init, &[value]);
    assert_eq!(result.unwrap(), Value::Null);
    let fill = vm.statics[&(grid.into(), "FILL".into())].clone();
    let alignment = fill.as_ref().unwrap().unwrap();
    let class = "Landroid/widget/GridLayout$Alignment;";
    assert_eq!(vm.heap.class_of(alignment).unwrap(), class);
    for field in ["columnSpec", "rowSpec"] {
        let spec = vm.heap.get_field(src, field).unwrap();
        assert_eq!(vm.heap.get_field(copy, field).unwrap(), spec);
        let id = spec.as_ref().unwrap().unwrap();
        let class = "Landroid/widget/GridLayout$Spec;";
        assert_eq!(vm.heap.class_of(id).unwrap(), class);
        assert_eq!(vm.heap.get_field(id, "alignment").unwrap(), fill);
    }
    let args = [Value::Int(1), fill, Value::Float(0.5)];
    let sig = "(ILandroid/widget/GridLayout$Alignment;F)Ljava/lang/Object;";
    let err = vm.invoke_static(grid, "spec", sig, &args);
    assert!(matches!(err, Err(VmExit::Error(e)) if e.code == "NOT_FOUND"));
}

#[test]
fn view_compute_system_window_insets_clears_local_rect_and_returns_consumed_insets() {
    let mut b = DexBuilder::new();
    b.class("LTestInsetsView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LTestInsetsView;".into(), vec![])
        .unwrap();
    let insets = e
        .heap
        .alloc_instance("Landroid/view/WindowInsets;".into(), vec![])
        .unwrap();
    let local = e
        .heap
        .alloc_instance("Landroid/graphics/Rect;".into(), vec![])
        .unwrap();
    e.attach_host_state("LTestInsetsView;", view).unwrap();
    assert_eq!(
        e.invoke_instance(
            view,
            "getRootWindowInsets",
            "()Landroid/view/WindowInsets;",
            &[]
        )
        .unwrap(),
        Value::Null
    );
    for field in ["left", "top", "right", "bottom"] {
        e.heap.put_field(local, field, Value::Int(9)).unwrap();
    }
    assert_eq!(
        e.invoke_instance(
            view,
            "dispatchApplyWindowInsets",
            "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
            &[Value::Obj(insets)],
        )
        .unwrap(),
        Value::Obj(insets)
    );

    assert_eq!(
        e.invoke_instance(
            view,
            "computeSystemWindowInsets",
            "(Landroid/view/WindowInsets;Landroid/graphics/Rect;)Landroid/view/WindowInsets;",
            &[Value::Obj(insets), Value::Obj(local)],
        )
        .unwrap(),
        Value::Obj(insets)
    );
    for field in ["left", "top", "right", "bottom"] {
        assert_eq!(e.heap.get_field(local, field).unwrap(), Value::Int(0));
    }
}

#[test]
fn checkbox_dex_callbacks_run_in_order_and_recover_after_a_throw() {
    const BOX: &str = "Landroid/widget/CheckBox;";
    const BASE: &str = "Landroid/widget/CompoundButton;";
    const PROBE: &str = "LCheckedProbe;";
    const FAIL: &str = "LFailingProbe;";
    const LISTEN: &str = "setOnCheckedChangeListener";
    const SIG: &str = "(Landroid/widget/CompoundButton$OnCheckedChangeListener;)V";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    for field in ["calls", "atClick", "flag"] {
        b.instance_field(probe, field, "I");
    }
    let calls = b.field_idx(PROBE, "I", "calls");
    let at_click = b.field_idx(PROBE, "I", "atClick");
    let flag = b.field_idx(PROBE, "I", "flag");
    let toggle = b.method_idx(BASE, 0, "toggle");
    let mut code = op22c(0x52, 0, 1, calls);
    code.extend(op22b(0xd8, 0, 0, 1));
    code.extend(op22c(0x59, 0, 1, calls));
    code.extend(op22c(0x59, 3, 1, flag));
    // Undo the change from inside the callback. A second broadcast would recurse.
    code.extend(op35c(0x6e, 1, toggle, [2, 0, 0, 0, 0]));
    code.extend(op10x(0x0e));
    b.r#virtual(
        probe,
        "onCheckedChanged",
        "V",
        vec![BASE, "Z"],
        ACC_PUBLIC,
        Some(b.code(4, 3, 1, code)),
    );
    let mut code = op22c(0x52, 0, 1, calls);
    code.extend(op22c(0x59, 0, 1, at_click));
    code.extend(op10x(0x0e));
    b.r#virtual(
        probe,
        "onClick",
        "V",
        vec!["Landroid/view/View;"],
        ACC_PUBLIC,
        Some(b.code(3, 2, 0, code)),
    );
    let fail = b.class(FAIL, "Ljava/lang/Object;");
    let throwing = [op11n(0x12, 1, 0), op11x(0x27, 1)].concat();
    b.r#virtual(
        fail,
        "onCheckedChanged",
        "V",
        vec![BASE, "Z"],
        ACC_PUBLIC,
        Some(b.code(3, 3, 0, throwing)),
    );
    let mut vm = engine_of(&b);
    let view = vm.heap.alloc_instance(BOX.into(), vec![]).unwrap();
    vm.attach_host_state(BOX, view).unwrap();
    let probe = vm.heap.alloc_instance(PROBE.into(), vec![]).unwrap();
    let fail = vm.heap.alloc_instance(FAIL.into(), vec![]).unwrap();
    vm.heap.put_field(probe, "calls", Value::Int(0)).unwrap();
    let listener = [Value::Obj(probe)];
    let click = "(Landroid/view/View$OnClickListener;)V";
    vm.invoke_instance(view, "setOnClickListener", click, &listener)
        .unwrap();
    vm.invoke_instance(view, LISTEN, SIG, &listener).unwrap();
    let off = [Value::Int(0)];
    let set = "setChecked";
    vm.invoke_instance(view, set, "(Z)V", &off).unwrap();
    let hit = vm.invoke_instance(view, "performClick", "()Z", &[]);
    assert_eq!(hit.unwrap(), Value::Int(1));
    for field in ["calls", "atClick", "flag"] {
        assert_eq!(vm.heap.get_field(probe, field).unwrap(), Value::Int(1));
    }
    let state = vm.invoke_instance(view, "isChecked", "()Z", &[]).unwrap();
    assert_eq!(state, Value::Int(0));
    let failing = [Value::Obj(fail)];
    vm.invoke_instance(view, LISTEN, SIG, &failing).unwrap();
    let err = vm.invoke_instance(view, "toggle", "()V", &[]);
    let npe = "Ljava/lang/NullPointerException;";
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == npe));
    vm.invoke_instance(view, LISTEN, SIG, &listener).unwrap();
    vm.invoke_instance(view, "toggle", "()V", &[]).unwrap();
    assert_eq!(vm.heap.get_field(probe, "flag").unwrap(), Value::Int(0));
    vm.invoke_instance(view, LISTEN, SIG, &off).unwrap();
    vm.invoke_instance(view, "toggle", "()V", &[]).unwrap();
    assert_eq!(vm.heap.get_field(probe, "calls").unwrap(), Value::Int(2));
}

#[test]
fn dex_simple_entries_support_interface_access_copy_and_immutability() {
    const OBJ: &str = "Ljava/lang/Object;";
    const ENTRY: &str = "Ljava/util/Map$Entry;";
    const MUTABLE: &str = "Ljava/util/AbstractMap$SimpleEntry;";
    const FIXED: &str = "Ljava/util/AbstractMap$SimpleImmutableEntry;";
    const CALLER: &str = "LEntries;";
    const SET: &str = "(Ljava/lang/Object;)Ljava/lang/Object;";
    let mut b = DexBuilder::new();
    let caller = b.class(CALLER, OBJ);
    let init = b.proto_idx("V", vec![OBJ.into(), OBJ.into()]);
    let ctor = b.method_idx(FIXED, init, "<init>");
    let mut code = op21c(0x22, 0, b.type_idx(FIXED));
    code.extend(op35c(0x70, 3, ctor, [0, 1, 2, 0, 0]));
    code.extend(op21c(0x1f, 0, b.type_idx(ENTRY)));
    code.extend(op11x(0x11, 0));
    b.direct(
        caller,
        "pair",
        ENTRY,
        vec![OBJ, OBJ],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(3, 2, 3, code)),
    );
    let getter = b.proto_idx(OBJ, vec![]);
    for name in ["getKey", "getValue"] {
        let method = b.method_idx(ENTRY, getter, name);
        let mut code = op35c(0x72, 1, method, [0; 5]);
        code.extend(op11x(0x0c, 0));
        code.extend(op11x(0x11, 0));
        b.direct(
            caller,
            name,
            OBJ,
            vec![ENTRY],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(1, 1, 1, code)),
        );
    }
    let mut vm = engine_of(&b);
    let key = vm.heap.alloc_string("K".into()).unwrap();
    let val = vm.heap.alloc_string("V".into()).unwrap();
    let args = [Value::Obj(key), Value::Obj(val)];
    let sig = format!("({OBJ}{OBJ}){ENTRY}");
    let pair = vm.invoke_static(CALLER, "pair", &sig, &args).unwrap();
    let fixed = pair.as_ref().unwrap().unwrap();
    let src = std::slice::from_ref(&pair);
    let read = format!("({ENTRY}){OBJ}");
    for (name, expected) in [("getKey", key), ("getValue", val)] {
        let got = vm.invoke_static(CALLER, name, &read, src).unwrap();
        assert_eq!(got, Value::Obj(expected));
    }
    let copy = vm.heap.alloc_instance(MUTABLE.into(), vec![]).unwrap();
    let ctor = "(Ljava/util/Map$Entry;)V";
    vm.invoke_instance(copy, "<init>", ctor, src).unwrap();
    let equals = "(Ljava/lang/Object;)Z";
    let same = vm.invoke_instance(copy, "equals", equals, src).unwrap();
    assert_eq!(same, Value::Int(1));
    for obj in [fixed, copy] {
        let hash = vm.invoke_instance(obj, "hashCode", "()I", &[]).unwrap();
        assert_eq!(hash, Value::Int(75 ^ 86));
    }
    let null = [Value::Int(0)];
    let err = vm.invoke_instance(fixed, "setValue", SET, &null);
    let unsupported = "Ljava/lang/UnsupportedOperationException;";
    let Err(VmExit::Exception(t)) = err else {
        panic!("immutable entry accepted a write");
    };
    assert_eq!(t.class, unsupported);
    assert!(t.obj.is_some());
    let old = vm.invoke_instance(copy, "setValue", SET, &null).unwrap();
    assert_eq!(old, Value::Obj(val));
    let same = vm.invoke_instance(copy, "equals", equals, src).unwrap();
    assert_eq!(same, Value::Int(0));
    for (obj, expected) in [(fixed, "K=V"), (copy, "K=null")] {
        let sig = "()Ljava/lang/String;";
        let s = vm.invoke_instance(obj, "toString", sig, &[]).unwrap();
        let id = s.as_ref().unwrap().unwrap();
        assert_eq!(vm.heap.as_str(id).unwrap(), expected);
    }
    let empty = vm.heap.alloc_instance(FIXED.into(), vec![]).unwrap();
    let error = vm.invoke_instance(empty, "<init>", ctor, &null);
    let npe = "Ljava/lang/NullPointerException;";
    assert!(matches!(error, Err(VmExit::Exception(t)) if t.class == npe));
}

#[test]
fn dex_package_context_is_limited_to_the_running_package() {
    const CTX: &str = "Landroid/content/Context;";
    const STRING: &str = "Ljava/lang/String;";
    const APP: &str = "LMyApplication;";
    let mut b = DexBuilder::new();
    let app = b.class(APP, "Landroid/app/Application;");
    let proto = b.proto_idx(CTX, vec![STRING.into(), "I".into()]);
    let create = b.method_idx(CTX, proto, "createPackageContext");
    let mut code = op35c(0x6e, 3, create, [0, 1, 2, 0, 0]);
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        app,
        "open",
        CTX,
        vec![STRING, "I"],
        ACC_PUBLIC,
        Some(b.code(3, 3, 3, code)),
    );
    let mut vm = engine_of(&b);
    vm.fw.package_name = "org.example.app".into();
    let app = vm.heap.alloc_instance(APP.into(), vec![]).unwrap();
    vm.attach_host_state(APP, app).unwrap();
    let sig = format!("({STRING}I){CTX}");
    let own = vm.heap.alloc_string(vm.fw.package_name.clone()).unwrap();
    let args = [Value::Obj(own), Value::Int(3)];
    let result = vm.invoke_instance(app, "open", &sig, &args).unwrap();
    let ctx = result.as_ref().unwrap().unwrap();
    assert_ne!(app, ctx);
    assert!(vm.cp.is_subtype(vm.heap.class_of(ctx).unwrap(), CTX));
    let get = "()Ljava/lang/String;";
    let name = vm.invoke_instance(ctx, "getPackageName", get, &[]).unwrap();
    let actual = vm.heap.as_str(name.as_ref().unwrap().unwrap()).unwrap();
    assert_eq!(actual, "org.example.app");
    let other = vm.heap.alloc_string("org.example.other".into()).unwrap();
    let missing = "Landroid/content/pm/PackageManager$NameNotFoundException;";
    let npe = "Ljava/lang/NullPointerException;";
    for (pkg, expected) in [(Value::Obj(other), missing), (Value::Int(0), npe)] {
        let args = [pkg, Value::Int(3)];
        let result = vm.invoke_instance(app, "open", &sig, &args);
        let Err(VmExit::Exception(t)) = result else {
            panic!("expected {expected}");
        };
        assert_eq!(t.class, expected);
    }
}

#[test]
fn dex_user_serial_distinguishes_the_owner_from_unknown_profiles() {
    const MANAGER: &str = "Landroid/os/UserManager;";
    const USER: &str = "Landroid/os/UserHandle;";
    const PROBE: &str = "LUserProbe;";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    let proto = b.proto_idx("J", vec![USER.into()]);
    let serial = b.method_idx(MANAGER, proto, "getSerialNumberForUser");
    let mut code = op35c(0x6e, 2, serial, [2, 3, 0, 0, 0]);
    code.extend(op11x(0x0b, 0));
    code.extend(op11x(0x10, 0));
    b.direct(
        probe,
        "serial",
        "J",
        vec![MANAGER, USER],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 2, 2, code)),
    );
    let mut vm = engine_of(&b);
    let manager = vm.heap.alloc_instance(MANAGER.into(), vec![]).unwrap();
    let sig = format!("({MANAGER}{USER})J");
    let process = "Landroid/os/Process;";
    let current = format!("(){USER}");
    let me = vm.invoke_static(process, "myUserHandle", &current, &[]);
    let args = [Value::Obj(manager), me.unwrap()];
    let result = vm.invoke_static(PROBE, "serial", &sig, &args);
    assert_eq!(result.unwrap(), Value::Long(0));
    let of = format!("(I){USER}");
    for (id, expected) in [(0, 0), (10, -1), (-1, -1)] {
        let arg = [Value::Int(id)];
        let handle = vm.invoke_static(USER, "of", &of, &arg).unwrap();
        let args = [Value::Obj(manager), handle];
        let serial = vm.invoke_static(PROBE, "serial", &sig, &args);
        assert_eq!(serial.unwrap(), Value::Long(expected));
    }
    let args = [Value::Obj(manager), Value::Int(0)];
    let err = vm.invoke_static(PROBE, "serial", &sig, &args);
    let npe = "Ljava/lang/NullPointerException;";
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == npe));
}

#[test]
fn dex_activity_sets_task_color_with_null_label_and_bitmap() {
    const TASK: &str = "Landroid/app/ActivityManager$TaskDescription;";
    const ACTIVITY: &str = "Landroid/app/Activity;";
    const SCREEN: &str = "LTaskScreen;";
    let mut b = DexBuilder::new();
    let activity = b.class(SCREEN, ACTIVITY);
    let params = vec![
        "Ljava/lang/String;".into(),
        "Landroid/graphics/Bitmap;".into(),
        "I".into(),
    ];
    let ctor_proto = b.proto_idx("V", params);
    let ctor = b.method_idx(TASK, ctor_proto, "<init>");
    let set_proto = b.proto_idx("V", vec![TASK.into()]);
    let set = b.method_idx(ACTIVITY, set_proto, "setTaskDescription");
    let mut code = op21c(0x22, 0, b.type_idx(TASK));
    code.extend(op11n(0x12, 1, 0));
    code.extend(op35c(0x70, 4, ctor, [0, 1, 1, 3, 0]));
    code.extend(op35c(0x6e, 2, set, [2, 0, 0, 0, 0]));
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        activity,
        "configure",
        TASK,
        vec!["I"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 4, code)),
    );
    let mut vm = engine_of(&b);
    let screen = vm.heap.alloc_instance(SCREEN.into(), vec![]).unwrap();
    vm.attach_host_state(SCREEN, screen).unwrap();
    let sig = format!("(I){TASK}");
    let color = Value::Int(0xff12_3456u32 as i32);
    let args = std::slice::from_ref(&color);
    let result = vm.invoke_instance(screen, "configure", &sig, args);
    let Value::Obj(task) = result.unwrap() else {
        panic!("expected a task description");
    };
    assert!(vm.cp.is_subtype(TASK, "Landroid/os/Parcelable;"));
    let label = vm.invoke_instance(task, "getLabel", "()Ljava/lang/String;", &[]);
    let icon = vm.invoke_instance(task, "getIcon", "()Landroid/graphics/Bitmap;", &[]);
    assert_eq!(label.unwrap(), Value::Null);
    assert_eq!(icon.unwrap(), Value::Null);
    let primary = vm.invoke_instance(task, "getPrimaryColor", "()I", &[]);
    assert_eq!(primary.unwrap(), color);
    let result = vm.invoke_instance(screen, "configure", &sig, &[Value::Int(0x7f00_0000)]);
    let illegal = "Ljava/lang/IllegalArgumentException;";
    assert!(matches!(result, Err(VmExit::Exception(t)) if t.class == illegal));
}

#[test]
fn dex_activity_accepts_inherited_window_requests() {
    const BASE: &str = "Landroid/app/Activity;";
    const CAMERA: &str = "LCameraActivity;";
    let mut b = DexBuilder::new();
    let activity = b.class(CAMERA, BASE);
    let proto = b.proto_idx("V", vec!["Z".into()]);
    let mut code = Vec::new();
    for name in [
        "setShowWhenLocked",
        "setTurnScreenOn",
        "setInheritShowWhenLocked",
    ] {
        let method = b.method_idx(BASE, proto, name);
        code.extend(op35c(0x6e, 2, method, [0, 1, 0, 0, 0]));
    }
    code.extend(op10x(0x0e));
    b.r#virtual(
        activity,
        "configure",
        "V",
        vec!["Z"],
        ACC_PUBLIC,
        Some(b.code(2, 2, 2, code)),
    );
    let mut vm = engine_of(&b);
    let view = vm.heap.alloc_instance(CAMERA.into(), vec![]).unwrap();
    vm.attach_host_state(CAMERA, view).unwrap();
    for flag in [1, 0] {
        let args = [Value::Int(flag)];
        let result = vm.invoke_instance(view, "configure", "(Z)V", &args);
        assert_eq!(result.unwrap(), Value::Null);
    }
}

#[test]
fn dex_audio_manager_reads_output_properties_from_static_keys() {
    const AUDIO: &str = "Landroid/media/AudioManager;";
    const STR: &str = "Ljava/lang/String;";
    const CALLER: &str = "LAudioProbe;";
    let mut b = DexBuilder::new();
    let caller = b.class(CALLER, "Ljava/lang/Object;");
    let proto = b.proto_idx(STR, vec![STR.into()]);
    let get = b.method_idx(AUDIO, proto, "getProperty");
    let fields = [
        ("rate", "PROPERTY_OUTPUT_SAMPLE_RATE", "48000"),
        ("frames", "PROPERTY_OUTPUT_FRAMES_PER_BUFFER", "192"),
    ];
    for (name, field, _) in fields {
        let key = b.field_idx(AUDIO, STR, field);
        let mut code = op21c(0x62, 0, key);
        code.extend(op35c(0x6e, 2, get, [1, 0, 0, 0, 0]));
        code.extend(op11x(0x0c, 0));
        code.extend(op11x(0x11, 0));
        b.direct(
            caller,
            name,
            STR,
            vec![AUDIO],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(2, 1, 2, code)),
        );
    }
    let mut vm = engine_of(&b);
    let audio = vm.heap.alloc_instance(AUDIO.into(), vec![]).unwrap();
    let sig = format!("({AUDIO}){STR}");
    let args = [Value::Obj(audio)];
    for (name, _, expected) in fields {
        let result = vm.invoke_static(CALLER, name, &sig, &args).unwrap();
        let id = result.as_ref().unwrap().unwrap();
        assert_eq!(vm.heap.as_str(id).unwrap(), expected);
    }
    let unknown = vm.heap.alloc_string("unknown".into()).unwrap();
    let sig = format!("({STR}){STR}");
    for key in [Value::Obj(unknown), Value::Null] {
        let result = vm.invoke_instance(audio, "getProperty", &sig, &[key]);
        assert_eq!(result.unwrap(), Value::Null);
    }
}

#[test]
fn recycler_constructor_executes_its_dex_field_initialization() {
    const RECYCLER: &str = "Landroidx/recyclerview/widget/RecyclerView;";
    const BACKING: &str = "Landroidx/recyclerview/widget/RecyclerView$Recycler;";
    const CONTEXT: &str = "Landroid/content/Context;";
    const ATTRS: &str = "Landroid/util/AttributeSet;";
    const PROBE: &str = "LRecyclerCtorProbe;";
    let mut b = DexBuilder::new();
    let recycler = b.class(RECYCLER, "Landroid/view/ViewGroup;");
    b.instance_field(recycler, "mRecycler", BACKING);
    let backing = b.class(BACKING, "Ljava/lang/Object;");
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    b.instance_field(backing, "initialized", "I");
    let field = b.field_idx(BACKING, "I", "initialized");
    let m_recycler = b.field_idx(RECYCLER, BACKING, "mRecycler");
    let recycler_type = b.type_idx(RECYCLER);
    let proto = b.proto_idx("V", vec![RECYCLER.into()]);
    let backing_ctor = b.method_idx(BACKING, proto, "<init>");
    let mut code = op11n(0x12, 0, 1);
    code.extend(op22c(0x59, 0, 1, field));
    code.extend(op10x(0x0e));
    b.direct(
        backing,
        "<init>",
        "V",
        vec![RECYCLER],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 2, 0, code)),
    );
    let proto = b.proto_idx("V", vec![]);
    let pooling = b.method_idx(BACKING, proto, "maybeSendPoolingContainerAttach");
    let mut code = op11n(0x12, 0, 2);
    code.extend(op22c(0x59, 0, 1, field));
    code.extend(op10x(0x0e));
    b.r#virtual(
        backing,
        "maybeSendPoolingContainerAttach",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(2, 1, 0, code)),
    );

    let proto = b.proto_idx("V", vec![CONTEXT.into(), ATTRS.into(), "I".into()]);
    let recycler_ctor = b.method_idx(RECYCLER, proto, "<init>");
    let mut code = op21c(0x22, 0, b.type_idx(BACKING));
    code.extend(op35c(0x70, 2, backing_ctor, [0, 1, 0, 0, 0]));
    code.extend(op22c(0x5b, 0, 1, m_recycler));
    code.extend(op10x(0x0e));
    b.direct(
        recycler,
        "<init>",
        "V",
        vec![CONTEXT, ATTRS, "I"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(5, 4, 2, code)),
    );
    let mut code = op22c(0x54, 0, 1, m_recycler);
    code.extend(op35c(0x6e, 1, pooling, [0, 0, 0, 0, 0]));
    code.extend(op10x(0x0e));
    b.r#virtual(
        recycler,
        "onAttachedToWindow",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(2, 1, 1, code)),
    );
    let mut code = op21c(0x22, 0, recycler_type);
    code.extend(op11n(0x12, 1, 0));
    code.extend(op35c(0x70, 4, recycler_ctor, [0, 2, 3, 1, 0]));
    code.extend(op11x(0x11, 0));
    b.direct(
        probe,
        "create",
        RECYCLER,
        vec![CONTEXT, ATTRS],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(4, 2, 4, code)),
    );
    let mut vm = engine_of(&b);
    let context = vm.heap.alloc_instance(CONTEXT.into(), vec![]).unwrap();
    let attrs = vm.heap.alloc_instance(ATTRS.into(), vec![]).unwrap();
    let sig = format!("({CONTEXT}{ATTRS}){RECYCLER}");
    let args = [Value::Obj(context), Value::Obj(attrs)];
    let result = vm.invoke_static(PROBE, "create", &sig, &args).unwrap();
    let recycler = result.as_ref().unwrap().unwrap();
    let backing = vm.heap.get_field(recycler, "mRecycler").unwrap();
    let backing = backing.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.class_of(backing).unwrap(), BACKING);
    assert_eq!(
        vm.heap.get_field(backing, "initialized").unwrap(),
        Value::Int(1)
    );
    vm.invoke_instance(recycler, "onAttachedToWindow", "()V", &[])
        .unwrap();
    assert_eq!(
        vm.heap.get_field(backing, "initialized").unwrap(),
        Value::Int(2)
    );
}

#[test]
fn recycler_layout_manager_is_visible_to_its_dex_layout_factory() {
    const RECYCLER: &str = "Landroidx/recyclerview/widget/RecyclerView;";
    const MANAGER: &str = "Landroidx/recyclerview/widget/RecyclerView$LayoutManager;";
    const LINEAR: &str = "Landroidx/recyclerview/widget/LinearLayoutManager;";
    const PARAMS: &str = "Landroidx/recyclerview/widget/RecyclerView$LayoutParams;";
    const ATTRS: &str = "Landroid/util/AttributeSet;";
    const CONTEXT: &str = "Landroid/content/Context;";
    const MENU: &str = "Lsample/MenuList;";
    let mut b = DexBuilder::new();
    let recycler_class = b.class(RECYCLER, "Landroid/view/ViewGroup;");
    b.instance_field(recycler_class, "mLayout", MANAGER);
    let layout = b.field_idx(RECYCLER, MANAGER, "mLayout");
    let menu = b.class(MENU, RECYCLER);
    let manager_class = b.class(MANAGER, "Ljava/lang/Object;");
    b.instance_field(manager_class, "initialized", "I");
    let initialized = b.field_idx(MANAGER, "I", "initialized");
    let base_proto = b.proto_idx("V", vec![]);
    let mut code = op11n(0x12, 0, 1);
    code.extend(op22c(0x59, 0, 1, initialized));
    code.extend(op10x(0x0e));
    b.direct(
        manager_class,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 1, 0, code)),
    );
    let linear_class = b.class(LINEAR, MANAGER);
    b.instance_field(linear_class, "orientation", "I");
    let orientation = b.field_idx(LINEAR, "I", "orientation");
    let super_ctor = b.method_idx(MANAGER, base_proto, "<init>");
    let linear_proto = b.proto_idx("V", vec![CONTEXT.into()]);
    let linear_ctor = b.method_idx(LINEAR, linear_proto, "<init>");
    let mut code = op35c(0x70, 1, super_ctor, [1, 0, 0, 0, 0]);
    code.extend(op11n(0x12, 0, 1));
    code.extend(op22c(0x59, 0, 1, orientation));
    code.extend(op10x(0x0e));
    b.direct(
        linear_class,
        "<init>",
        "V",
        vec![CONTEXT],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 2, 1, code)),
    );
    let mut code = op35c(0x70, 2, linear_ctor, [1, 2, 0, 0, 0]);
    code.extend(op10x(0x0e));
    b.r#virtual(
        menu,
        "initializeLayoutManager",
        "V",
        vec![LINEAR, CONTEXT],
        ACC_PUBLIC,
        Some(b.code(3, 3, 2, code)),
    );
    let mut code = op22c(0x5b, 1, 0, layout);
    code.extend(op10x(0x0e));
    b.r#virtual(
        recycler_class,
        "setLayoutManager",
        "V",
        vec![MANAGER],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, code)),
    );
    let mut code = op22c(0x54, 0, 1, layout);
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        recycler_class,
        "getLayoutManager",
        MANAGER,
        vec![],
        ACC_PUBLIC,
        Some(b.code(2, 1, 0, code)),
    );
    let params_class = b.class(PARAMS, "Landroid/view/ViewGroup$MarginLayoutParams;");
    b.instance_field(params_class, "attrs", ATTRS);
    let attrs_field = b.field_idx(PARAMS, ATTRS, "attrs");
    let params_type = b.type_idx(PARAMS);
    let ctor_proto = b.proto_idx("V", vec![CONTEXT.into(), ATTRS.into()]);
    let params_ctor = b.method_idx(PARAMS, ctor_proto, "<init>");
    let mut ctor = op22c(0x5b, 2, 0, attrs_field);
    ctor.extend(op10x(0x0e));
    b.direct(
        params_class,
        "<init>",
        "V",
        vec![CONTEXT, ATTRS],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 3, 0, ctor)),
    );
    let factory_proto = b.proto_idx(PARAMS, vec![CONTEXT.into(), ATTRS.into()]);
    let factory = b.method_idx(MANAGER, factory_proto, "generateLayoutParams");
    let mut factory_code = op21c(0x22, 0, params_type);
    factory_code.extend(op35c(0x70, 3, params_ctor, [0, 2, 3, 0, 0]));
    factory_code.extend(op11x(0x11, 0));
    b.r#virtual(
        manager_class,
        "generateLayoutParams",
        PARAMS,
        vec![CONTEXT, ATTRS],
        ACC_PUBLIC,
        Some(b.code(4, 3, 3, factory_code)),
    );
    let context_proto = b.proto_idx(CONTEXT, vec![]);
    let get_context = b.method_idx("Landroid/view/View;", context_proto, "getContext");
    let mut code = op22c(0x54, 0, 2, layout);
    code.extend(op35c(0x6e, 1, get_context, [2, 0, 0, 0, 0]));
    code.extend(op11x(0x0c, 1));
    code.extend(op35c(0x6e, 3, factory, [0, 1, 3, 0, 0]));
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        recycler_class,
        "generateLayoutParams",
        "Landroid/view/ViewGroup$LayoutParams;",
        vec![ATTRS],
        ACC_PUBLIC,
        Some(b.code(4, 2, 3, code)),
    );
    let proto = b.proto_idx("V", vec![MANAGER.into()]);
    let setter = b.method_idx(RECYCLER, proto, "setLayoutManager");
    let mut code = op35c(0x6e, 2, setter, [0, 1, 0, 0, 0]);
    code.extend(op10x(0x0e));
    let body = b.code(2, 2, 2, code);
    b.r#virtual(menu, "install", "V", vec![MANAGER], ACC_PUBLIC, Some(body));

    let mut vm = engine_of(&b);
    let recycler = vm.heap.alloc_instance(MENU.into(), vec![]).unwrap();
    vm.attach_host_state(MENU, recycler).unwrap();
    let context = vm.heap.alloc_instance(CONTEXT.into(), vec![]).unwrap();
    vm.fw.current_activity = Some(context);
    let manager = vm.heap.alloc_instance(LINEAR.into(), vec![]).unwrap();
    let init_sig = format!("({LINEAR}{CONTEXT})V");
    let init_args = [Value::Obj(manager), Value::Obj(context)];
    vm.invoke_instance(recycler, "initializeLayoutManager", &init_sig, &init_args)
        .unwrap();
    assert_eq!(
        vm.heap.get_field(manager, "initialized").unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        vm.heap.get_field(manager, "orientation").unwrap(),
        Value::Int(1)
    );
    let set = format!("({MANAGER})V");
    let args = [Value::Obj(manager)];
    let install = vm.invoke_instance(recycler, "install", &set, &args);
    assert_eq!(install.unwrap(), Value::Null);
    assert_eq!(
        vm.invoke_instance(recycler, "getLayoutManager", &format!("(){MANAGER}"), &[],)
            .unwrap(),
        Value::Obj(manager)
    );
    assert_eq!(
        vm.heap.get_field(manager, "initialized").unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        vm.heap.get_field(manager, "orientation").unwrap(),
        Value::Int(1)
    );
    let attrs = vm.heap.alloc_instance(ATTRS.into(), vec![]).unwrap();
    let sig = format!("({ATTRS})Landroid/view/ViewGroup$LayoutParams;");
    let args = [Value::Obj(attrs)];
    let result = vm.invoke_instance(recycler, "generateLayoutParams", &sig, &args);
    let params = result.unwrap().as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.class_of(params).unwrap(), PARAMS);
    let actual = vm.heap.get_field(params, "attrs").unwrap();
    assert_eq!(actual, Value::Obj(attrs));
    let clear = vm.invoke_instance(recycler, "install", &set, &[Value::Int(0)]);
    assert_eq!(clear.unwrap(), Value::Null);
    let result = vm.invoke_instance(recycler, "generateLayoutParams", &sig, &args);
    let VmExit::Exception(error) = result.unwrap_err() else {
        panic!("expected the DEX call on the cleared manager to fail");
    };
    assert_eq!(error.class, "Ljava/lang/NullPointerException;");
}

#[test]
fn dex_audio_types_are_reflectable_before_static_reads() {
    const DEVICE: &str = "Landroid/media/AudioDeviceInfo;";
    const CLASS: &str = "Ljava/lang/Class;";
    const FIELD: &str = "Ljava/lang/reflect/Field;";
    const FIELDS: &str = "[Ljava/lang/reflect/Field;";
    const PROBE: &str = "LAudioTypes;";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    let ty = b.type_idx(DEVICE);
    let proto = b.proto_idx(FIELDS, vec![]);
    let fields = b.method_idx(CLASS, proto, "getDeclaredFields");
    let mut code = op21c(0x1c, 0, ty);
    code.extend(op35c(0x6e, 1, fields, [0, 0, 0, 0, 0]));
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    let flags = ACC_PUBLIC | ACC_STATIC;
    let body = b.code(1, 0, 1, code);
    b.direct(probe, "fields", FIELDS, vec![], flags, Some(body));
    let proto = b.proto_idx("I", vec!["Ljava/lang/Object;".into()]);
    let get = b.method_idx(FIELD, proto, "getInt");
    let mut code = op11n(0x12, 0, 0);
    code.extend(op35c(0x6e, 2, get, [1, 0, 0, 0, 0]));
    code.extend(op11x(0x0a, 0));
    code.extend(op11x(0x0f, 0));
    let body = b.code(2, 1, 2, code);
    b.direct(probe, "read", "I", vec![FIELD], flags, Some(body));
    let mic = b.field_idx(DEVICE, "I", "TYPE_BUILTIN_MIC");
    let mut code = op21c(0x60, 0, mic);
    code.extend(op11x(0x0f, 0));
    let body = b.code(1, 0, 0, code);
    b.direct(probe, "mic", "I", vec![], flags, Some(body));

    for sdk in 26..=37 {
        let mut vm = engine_of(&b);
        vm.set_runtime_sdk(sdk);
        let sig = format!("(){FIELDS}");
        let result = vm.invoke_static(PROBE, "fields", &sig, &[]).unwrap();
        let array = result.as_ref().unwrap().unwrap();
        let fields = vm.heap.as_array_elems(array).unwrap().0.to_vec();
        let mut types = std::collections::BTreeMap::new();
        let read = format!("({FIELD})I");
        for field in &fields {
            let obj = field.as_ref().unwrap().unwrap();
            let name = vm
                .invoke_instance(obj, "getName", "()Ljava/lang/String;", &[])
                .unwrap();
            let name = vm.heap.as_str(name.as_ref().unwrap().unwrap()).unwrap();
            let name = name.to_string();
            let key = (DEVICE.to_string(), name.clone());
            assert!(!vm.statics.contains_key(&key));
            let args = std::slice::from_ref(field);
            let value = vm.invoke_static(PROBE, "read", &read, args).unwrap();
            assert_eq!(vm.statics.get(&key), Some(&value));
            let mods = vm.invoke_instance(obj, "getModifiers", "()I", &[]);
            assert_eq!(mods.unwrap(), Value::Int(0x19));
            assert!(types.insert(name, value.as_int().unwrap()).is_none());
        }
        assert_eq!(types["TYPE_BUILTIN_MIC"], 15);
        assert_eq!(types["TYPE_BUILTIN_SPEAKER"], 2);
        assert_eq!(types.contains_key("TYPE_HEARING_AID"), sdk >= 28);
        assert_eq!(types.contains_key("TYPE_BLE_HEADSET"), sdk >= 31);
        assert_eq!(types.contains_key("TYPE_DOCK_ANALOG"), sdk >= 34);
        assert_eq!(types.contains_key("TYPE_BLE_HEARING_AID"), sdk >= 37);
        let direct = vm.invoke_static(PROBE, "mic", "()I", &[]).unwrap();
        assert_eq!(direct, Value::Int(types["TYPE_BUILTIN_MIC"]));
        let binary = "android.media.AudioDeviceInfo";
        let device_name = vm.heap.alloc_string(binary.into()).unwrap();
        let by_name = "(Ljava/lang/String;)Ljava/lang/Class;";
        let args = [Value::Obj(device_name)];
        let class = vm.invoke_static(CLASS, "forName", by_name, &args).unwrap();
        let class = class.as_ref().unwrap().unwrap();
        let public = vm.invoke_instance(class, "getFields", &sig, &[]).unwrap();
        let public = public.as_ref().unwrap().unwrap();
        let count = vm.heap.as_array_elems(public).unwrap().0.len();
        assert_eq!(count, fields.len());
        let lookup = format!("(Ljava/lang/String;){FIELD}");
        for method in ["getDeclaredField", "getField"] {
            let name = vm.heap.alloc_string("TYPE_BUILTIN_MIC".into()).unwrap();
            let args = [Value::Obj(name)];
            let field = vm.invoke_instance(class, method, &lookup, &args).unwrap();
            let field = field.as_ref().unwrap().unwrap();
            let wide_sig = "(Ljava/lang/Object;)J";
            let wide = vm.invoke_instance(field, "getLong", wide_sig, &[Value::Null]);
            assert_eq!(wide.unwrap(), Value::Long(15));
        }
        if sdk == 37 {
            let name = vm.heap.alloc_string("TYPE_BLE_HEARING_AID".into()).unwrap();
            let args = [Value::Obj(name)];
            vm.set_runtime_sdk(26);
            for method in ["getDeclaredField", "getField"] {
                let error = vm
                    .invoke_instance(class, method, &lookup, &args)
                    .unwrap_err();
                let VmExit::Exception(t) = error else {
                    panic!("expected NoSuchFieldException");
                };
                assert_eq!(t.class, "Ljava/lang/NoSuchFieldException;");
            }
            vm.set_runtime_sdk(37);
            let restored = vm
                .invoke_instance(class, "getField", &lookup, &args)
                .unwrap();
            let result = vm.invoke_static(PROBE, "read", &read, &[restored]);
            assert_eq!(result.unwrap(), Value::Int(33));
        }
    }
}

#[test]
fn dex_audio_device_enumeration_respects_the_hardware_profile_and_masks() {
    const AUDIO: &str = "Landroid/media/AudioManager;";
    const ARRAY: &str = "[Landroid/media/AudioDeviceInfo;";
    const CALLER: &str = "LDeviceProbe;";
    let mut b = DexBuilder::new();
    let caller = b.class(CALLER, "Ljava/lang/Object;");
    let proto = b.proto_idx(ARRAY, vec!["I".into()]);
    let get = b.method_idx(AUDIO, proto, "getDevices");
    let mut code = op35c(0x6e, 2, get, [0, 1, 0, 0, 0]);
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    b.direct(
        caller,
        "list",
        ARRAY,
        vec![AUDIO, "I"],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(2, 2, 2, code)),
    );
    let mut vm = engine_of(&b);
    let audio = vm.heap.alloc_instance(AUDIO.into(), vec![]).unwrap();
    let sig = format!("({AUDIO}I){ARRAY}");
    let list = |vm: &mut rd_vm::Engine, flags| {
        let args = [Value::Obj(audio), Value::Int(flags)];
        let result = vm.invoke_static(CALLER, "list", &sig, &args).unwrap();
        let array = result.as_ref().unwrap().unwrap();
        assert_eq!(vm.heap.class_of(array).unwrap(), ARRAY);
        vm.heap.as_array_elems(array).unwrap().0.to_vec()
    };
    assert!(list(&mut vm, 3).is_empty());
    #[cfg(feature = "virtual-devices")]
    {
        vm.m10_enable_virtual_devices();
        assert!(list(&mut vm, 0).is_empty());
        assert!(list(&mut vm, 4).is_empty());
        let all = list(&mut vm, 3);
        assert_eq!(all.len(), 2);
        for (mask, kind, source) in [(1, 15, 1), (2, 2, 0)] {
            let devices = list(&mut vm, mask);
            assert_eq!(devices.len(), 1);
            let device = devices[0].as_ref().unwrap().unwrap();
            let both = all[mask as usize - 1].as_ref().unwrap().unwrap();
            for obj in [device, both] {
                let id = vm.invoke_instance(obj, "getId", "()I", &[]).unwrap();
                assert_eq!(id, Value::Int(mask));
                let ty = vm.invoke_instance(obj, "getType", "()I", &[]).unwrap();
                assert_eq!(ty, Value::Int(kind));
                let src = vm.invoke_instance(obj, "isSource", "()Z", &[]).unwrap();
                assert_eq!(src, Value::Int(source));
                let sink = vm.invoke_instance(obj, "isSink", "()Z", &[]).unwrap();
                assert_eq!(sink, Value::Int(1 - source));
                let rates = vm.invoke_instance(obj, "getSampleRates", "()[I", &[]);
                let r = rates.unwrap().as_ref().unwrap().unwrap();
                assert_eq!(vm.heap.class_of(r).unwrap(), "[I");
                let samples = vm.heap.as_array_elems(r).unwrap().0;
                assert!(samples.contains(&Value::Int(48_000)));
            }
        }
        vm.m10_disable_virtual_devices();
        assert!(list(&mut vm, 3).is_empty());
    }
}

#[test]
fn dex_string_property_names_is_a_read_only_snapshot_including_defaults() {
    const PROPS: &str = "Ljava/util/Properties;";
    const SET: &str = "Ljava/util/Set;";
    const CALLER: &str = "LNamesProbe;";
    let mut b = DexBuilder::new();
    let caller = b.class(CALLER, "Ljava/lang/Object;");
    let proto = b.proto_idx(SET, vec![]);
    let names = b.method_idx(PROPS, proto, "stringPropertyNames");
    let mut code = op35c(0x6e, 1, names, [0, 0, 0, 0, 0]);
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    b.direct(
        caller,
        "names",
        SET,
        vec![PROPS],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 1, 1, code)),
    );
    let bulk = b.proto_idx("Z", vec!["Ljava/util/Collection;".into()]);
    for method in ["addAll", "removeAll", "retainAll"] {
        let target = b.method_idx(SET, bulk, method);
        let mut code = op35c(0x72, 2, target, [0, 1, 0, 0, 0]);
        code.extend(op11x(0x0a, 0));
        code.extend(op11x(0x0f, 0));
        b.direct(
            caller,
            method,
            "Z",
            vec![SET, SET],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(2, 2, 2, code)),
        );
    }
    let mut vm = engine_of(&b);
    let parent = vm.heap.alloc_instance(PROPS.into(), vec![]).unwrap();
    let child = vm.heap.alloc_instance(PROPS.into(), vec![]).unwrap();
    vm.invoke_instance(parent, "<init>", "()V", &[]).unwrap();
    let init = format!("({PROPS})V");
    let args = [Value::Obj(parent)];
    vm.invoke_instance(child, "<init>", &init, &args).unwrap();
    fn string(vm: &mut rd_vm::Engine, s: &str) -> Value {
        Value::Obj(vm.heap.alloc_string(s.into()).unwrap())
    }
    let common = string(&mut vm, "shared");
    let same = string(&mut vm, "shared");
    let inherited = string(&mut vm, "inherited");
    let skipped = string(&mut vm, "skipped");
    let outer = string(&mut vm, "default");
    let inner = string(&mut vm, "local");
    let put = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    let obj = "Ljava/lang/Object;";
    let other = vm.heap.alloc_instance(obj.into(), vec![]).unwrap();
    let object = Value::Obj(other);
    for (map, key, value) in [
        (parent, common.clone(), outer.clone()),
        (parent, inherited.clone(), outer.clone()),
        (child, same, inner.clone()),
        (child, inherited.clone(), object.clone()),
        (child, skipped.clone(), object.clone()),
        (child, object, inner.clone()),
    ] {
        let args = [key, value];
        vm.invoke_instance(map, "put", put, &args).unwrap();
    }
    let get = "(Ljava/lang/String;)Ljava/lang/String;";
    for (key, expected) in [(common, inner), (inherited, outer)] {
        let got = vm.invoke_instance(child, "getProperty", get, &[key]);
        assert_eq!(got.unwrap(), expected);
    }
    let sig = format!("({PROPS}){SET}");
    let args = [Value::Obj(child)];
    let snapshot = vm.invoke_static(CALLER, "names", &sig, &args).unwrap();
    let set = snapshot.as_ref().unwrap().unwrap();
    assert!(vm.cp.is_subtype(vm.heap.class_of(set).unwrap(), SET));
    for map in [child, parent] {
        vm.invoke_instance(map, "clear", "()V", &[]).unwrap();
    }
    let fresh = vm.invoke_static(CALLER, "names", &sig, &args).unwrap();
    let empty = fresh.as_ref().unwrap().unwrap();
    let uoe = "Ljava/lang/UnsupportedOperationException;";
    let bulk = format!("({SET}{SET})Z");
    let operations = [
        ("addAll", empty, set),
        ("removeAll", set, set),
        ("retainAll", set, empty),
    ];
    for (method, target, other) in operations {
        let args = [Value::Obj(target), Value::Obj(other)];
        let err = vm.invoke_static(CALLER, method, &bulk, &args);
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == uoe));
    }
    for (id, n) in [(empty, 0), (set, 2)] {
        let size = vm.invoke_instance(id, "size", "()I", &[]).unwrap();
        assert_eq!(size, Value::Int(n));
    }
    let iter = "()Ljava/util/Iterator;";
    let result = vm.invoke_instance(set, "iterator", iter, &[]).unwrap();
    let it = result.as_ref().unwrap().unwrap();
    let next = "()Ljava/lang/Object;";
    let mut keys = Vec::new();
    for _ in 0..2 {
        let key = vm.invoke_instance(it, "next", next, &[]).unwrap();
        let id = key.as_ref().unwrap().unwrap();
        keys.push(vm.heap.as_str(id).unwrap().to_string());
    }
    keys.sort();
    assert_eq!(keys, ["inherited", "shared"]);
    let add = "(Ljava/lang/Object;)Z";
    let err = vm.invoke_instance(set, "add", add, &[skipped]);
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == uoe));
    let err = vm.invoke_instance(it, "remove", "()V", &[]);
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == uoe));
}

#[test]
fn objects_equals_uses_guest_equals_and_handles_null_references() {
    let mut b = DexBuilder::new();
    let equals_class = b.class("LGuestEqualsValue;", "Ljava/lang/Object;");
    b.r#virtual(
        equals_class,
        "equals",
        "Z",
        vec!["Ljava/lang/Object;"],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, {
            let mut code = op11n(0x12, 0, 1); // const/4 v0, true
            code.extend(op11x(0x0f, 0)); // return v0
            code
        })),
    );
    let mut e = engine_of(&b);
    let left = e
        .heap
        .alloc_instance("LGuestEqualsValue;".into(), vec![])
        .unwrap();
    let right = e
        .heap
        .alloc_instance("LGuestEqualsValue;".into(), vec![])
        .unwrap();
    assert_eq!(
        e.invoke_static(
            "Ljava/util/Objects;",
            "equals",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
            &[Value::Obj(left), Value::Obj(right)],
        )
        .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_static(
            "Ljava/util/Objects;",
            "equals",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
            &[Value::Null, Value::Int(0)],
        )
        .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_static(
            "Ljava/util/Objects;",
            "equals",
            "(Ljava/lang/Object;Ljava/lang/Object;)Z",
            &[Value::Null, Value::Obj(right)],
        )
        .unwrap(),
        Value::Int(0)
    );
}

#[test]
fn objects_require_non_null_returns_identity_and_preserves_optional_message() {
    let mut e = engine_of(&DexBuilder::new());
    let object = e
        .heap
        .alloc_instance("Ljava/lang/Object;".into(), vec![])
        .unwrap();
    assert_eq!(
        e.invoke_static(
            "Ljava/util/Objects;",
            "requireNonNull",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Obj(object)],
        )
        .unwrap(),
        Value::Obj(object)
    );

    let message = e.heap.alloc_string("required object".into()).unwrap();
    match e.invoke_static(
        "Ljava/util/Objects;",
        "requireNonNull",
        "(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;",
        &[Value::Null, Value::Obj(message)],
    ) {
        Err(VmExit::Exception(error)) => {
            assert_eq!(error.class, "Ljava/lang/NullPointerException;");
            assert_eq!(error.message.as_deref(), Some("required object"));
        }
        other => panic!("expected NullPointerException, got {other:?}"),
    }

    match e.invoke_static(
        "Ljava/util/Objects;",
        "requireNonNull",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        &[Value::Null],
    ) {
        Err(VmExit::Exception(error)) => {
            assert_eq!(error.class, "Ljava/lang/NullPointerException;");
            assert_eq!(error.message, None);
        }
        other => panic!("expected NullPointerException, got {other:?}"),
    }
}

#[test]
fn view_on_touch_listener_is_registered_dispatched_and_cleared() {
    let mut b = DexBuilder::new();
    let listener = b.class("LTestTouchListener;", "Ljava/lang/Object;");
    let registrar = b.class("LTouchListenerRegistrar;", "Ljava/lang/Object;");
    b.r#virtual(
        listener,
        "onTouch",
        "Z",
        vec!["Landroid/view/View;", "Landroid/view/MotionEvent;"],
        ACC_PUBLIC,
        Some(b.code(3, 3, 0, {
            let mut code = op11n(0x12, 0, 1); // const/4 v0, true
            code.extend(op11x(0x0f, 0)); // return v0
            code
        })),
    );
    let set_listener_proto = b.proto_idx("V", vec!["Landroid/view/View$OnTouchListener;".into()]);
    let set_listener = b.method_idx(
        "Landroid/view/View;",
        set_listener_proto,
        "setOnTouchListener",
    );
    b.direct(
        registrar,
        "register",
        "V",
        vec!["Landroid/view/View;", "Landroid/view/View$OnTouchListener;"],
        ACC_PUBLIC | 0x0008,
        Some(b.code(2, 2, 2, {
            let mut code = op35c(0x6e, 2, set_listener, [0, 1, 0, 0, 0]);
            code.extend(op10x(0x0e)); // return-void
            code
        })),
    );

    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("Landroid/view/View;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/view/View;", view).unwrap();
    let listener = e
        .heap
        .alloc_instance("LTestTouchListener;".into(), vec![])
        .unwrap();
    let register = |e: &mut rd_vm::Engine, value| {
        e.invoke_static(
            "LTouchListenerRegistrar;",
            "register",
            "(Landroid/view/View;Landroid/view/View$OnTouchListener;)V",
            &[Value::Obj(view), value],
        )
        .unwrap();
    };
    register(&mut e, Value::Obj(listener));
    assert!(e.touch_sequence(view, &[(10, 10)]).unwrap());
    register(&mut e, Value::Null);
    assert!(!e.touch_sequence(view, &[(10, 10)]).unwrap());
}

#[test]
fn activity_window_callback_returns_default_null_panel_view() {
    let mut b = DexBuilder::new();
    let caller = b.class("LWindowCallbackInvoke;", "Ljava/lang/Object;");
    let panel_view = b.proto_idx("Landroid/view/View;", vec!["I".into()]);
    let callback_method = b.method_idx(
        "Landroid/view/Window$Callback;",
        panel_view,
        "onCreatePanelView",
    );
    b.direct(
        caller,
        "createPanelView",
        "Landroid/view/View;",
        vec!["Landroid/view/Window$Callback;", "I"],
        ACC_PUBLIC | 0x0008,
        Some(b.code(2, 2, 2, {
            let mut code = op35c(0x72, 2, callback_method, [0, 1, 0, 0, 0]);
            code.extend(op11x(0x0c, 0)); // move-result-object v0
            code.extend(op11x(0x11, 0)); // return-object v0
            code
        })),
    );

    let mut e = engine_of(&b);
    let activity = e
        .heap
        .alloc_instance("Landroid/app/Activity;".into(), vec![])
        .unwrap();
    assert_eq!(
        e.invoke_static(
            "LWindowCallbackInvoke;",
            "createPanelView",
            "(Landroid/view/Window$Callback;I)Landroid/view/View;",
            &[Value::Obj(activity), Value::Int(0)],
        )
        .unwrap(),
        Value::Null
    );
}

#[test]
fn reflection_invokes_platform_static_main_looper_method() {
    let mut b = DexBuilder::new();
    let looper_method = b.proto_idx("Landroid/os/Looper;", vec![]);
    b.method_idx("Landroid/os/Looper;", looper_method, "getMainLooper");
    let mut e = engine_of(&b);

    let Value::Obj(looper_class) = e
        .invoke_static(
            "Ljava/lang/Class;",
            "forName",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[Value::StrPlaceholder(Box::new("android.os.Looper".into()))],
        )
        .unwrap()
    else {
        panic!("Class.forName should return Looper's Class object");
    };
    let Value::Obj(method) = e
        .invoke_instance(
            looper_class,
            "getDeclaredMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[
                Value::StrPlaceholder(Box::new("getMainLooper".into())),
                Value::Null,
            ],
        )
        .unwrap()
    else {
        panic!("getDeclaredMethod should return a Method");
    };
    let Value::Obj(main_looper) = e
        .invoke_instance(
            method,
            "invoke",
            "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Null, Value::Null],
        )
        .unwrap()
    else {
        panic!("Method.invoke should return the main Looper");
    };
    assert_eq!(e.heap.class_of(main_looper).unwrap(), "Landroid/os/Looper;");
    assert_eq!(
        e.invoke_static(
            "Landroid/os/Looper;",
            "getMainLooper",
            "()Landroid/os/Looper;",
            &[],
        )
        .unwrap(),
        Value::Obj(main_looper),
        "direct and reflective calls should share the canonical Looper"
    );
}

#[test]
fn view_selected_state_round_trips_independently() {
    let mut b = DexBuilder::new();
    b.class("LSelectedView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LSelectedView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LSelectedView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "isSelected", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setSelected", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isSelected", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    assert!(matches!(
        e.fw.get(view),
        Some(HostObj::View { selected: true, .. })
    ));
    assert_eq!(
        e.invoke_instance(view, "isEnabled", "()Z", &[]).unwrap(),
        Value::Int(1),
        "selected state must not overwrite enabled state"
    );
}

#[test]
fn view_activated_state_round_trips_independently_of_selected_and_enabled() {
    let mut b = DexBuilder::new();
    b.class("LActivatedView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LActivatedView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LActivatedView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "isActivated", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setActivated", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isActivated", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(view, "isSelected", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(view, "isEnabled", "()Z", &[]).unwrap(),
        Value::Int(1)
    );

    e.invoke_instance(view, "setSelected", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isActivated", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(view, "setActivated", "(Z)V", &[Value::Int(0)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isSelected", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
}

#[test]
fn view_overscroll_mode_defaults_and_round_trips() {
    let mut b = DexBuilder::new();
    b.class("LOverscrollView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LOverscrollView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LOverscrollView;", view).unwrap();
    assert_eq!(
        e.invoke_instance(view, "getOverScrollMode", "()I", &[])
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(view, "setOverScrollMode", "(I)V", &[Value::Int(2)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getOverScrollMode", "()I", &[])
            .unwrap(),
        Value::Int(2)
    );
}

#[test]
fn view_minimum_dimensions_round_trip_without_changing_measured_bounds() {
    let mut b = DexBuilder::new();
    b.class("LMinimumSizeView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LMinimumSizeView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LMinimumSizeView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "getMinimumWidth", "()I", &[])
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(view, "getMinimumHeight", "()I", &[])
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(view, "getSuggestedMinimumWidth", "()I", &[])
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(view, "getSuggestedMinimumHeight", "()I", &[])
            .unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setMinimumWidth", "(I)V", &[Value::Int(42)])
        .unwrap();
    e.invoke_instance(view, "setMinimumHeight", "(I)V", &[Value::Int(17)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getMinimumWidth", "()I", &[])
            .unwrap(),
        Value::Int(42)
    );
    assert_eq!(
        e.invoke_instance(view, "getMinimumHeight", "()I", &[])
            .unwrap(),
        Value::Int(17)
    );
    assert_eq!(
        e.invoke_instance(view, "getSuggestedMinimumWidth", "()I", &[])
            .unwrap(),
        Value::Int(42)
    );
    assert_eq!(
        e.invoke_instance(view, "getSuggestedMinimumHeight", "()I", &[])
            .unwrap(),
        Value::Int(17)
    );
    assert!(matches!(
        e.fw.get(view),
        Some(HostObj::View { w: 0, h: 0, .. })
    ));
}

#[test]
fn view_layout_direction_defaults_to_ltr_and_round_trips() {
    let mut b = DexBuilder::new();
    b.class("LLayoutDirectionView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LLayoutDirectionView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LLayoutDirectionView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "getLayoutDirection", "()I", &[])
            .unwrap(),
        Value::Int(0),
        "headless display defaults to left-to-right"
    );
    e.invoke_instance(view, "setLayoutDirection", "(I)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getLayoutDirection", "()I", &[])
            .unwrap(),
        Value::Int(1)
    );
}

#[test]
fn view_scroll_offsets_round_trip_through_scroll_to_and_by() {
    let mut b = DexBuilder::new();
    b.class("LScrollStateView;", "Landroid/view/View;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LScrollStateView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("LScrollStateView;", view).unwrap();

    assert_eq!(
        e.invoke_instance(view, "getScrollX", "()I", &[]).unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "scrollTo", "(II)V", &[Value::Int(20), Value::Int(30)])
        .unwrap();
    e.invoke_instance(view, "scrollBy", "(II)V", &[Value::Int(-5), Value::Int(2)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getScrollX", "()I", &[]).unwrap(),
        Value::Int(15)
    );
    assert_eq!(
        e.invoke_instance(view, "getScrollY", "()I", &[]).unwrap(),
        Value::Int(32)
    );
}

#[test]
fn textview_charsequence_null_is_not_treated_as_resource_zero() {
    let mut e = engine_of(&DexBuilder::new());
    let text_view = e
        .heap
        .alloc_instance("Landroid/widget/TextView;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("Landroid/widget/TextView;", text_view)
        .unwrap();

    e.invoke_instance(
        text_view,
        "setText",
        "(Ljava/lang/CharSequence;)V",
        &[Value::Int(0)],
    )
    .unwrap();
    let Value::Obj(text) = e
        .invoke_instance(text_view, "getText", "()Ljava/lang/CharSequence;", &[])
        .unwrap()
    else {
        panic!("TextView.getText should return a String");
    };
    assert_eq!(e.heap.as_str(text).unwrap(), "");

    let error = e
        .invoke_instance(text_view, "setText", "(I)V", &[Value::Int(0)])
        .unwrap_err();
    assert!(matches!(error, VmExit::Error(ref error) if error.code == "RESOURCES_MISSING"));
}

#[test]
fn data_set_observable_calls_dex_observers_and_unregisters_them() {
    let mut b = DexBuilder::new();
    let observer_class = b.class("LCountingObserver;", "Landroid/database/DataSetObserver;");
    b.r#virtual(
        observer_class,
        "onChanged",
        "V",
        vec![],
        0x1,
        Some(b.code(1, 1, 0, op10x(0x0e))),
    );
    b.r#virtual(
        observer_class,
        "onInvalidated",
        "V",
        vec![],
        0x1,
        Some(b.code(1, 1, 0, op10x(0x0e))),
    );
    let mut e = engine_of(&b);
    let observable = e
        .heap
        .alloc_instance("Landroid/database/DataSetObservable;".into(), vec![])
        .unwrap();
    e.invoke_instance(observable, "<init>", "()V", &[]).unwrap();
    let observer = e
        .heap
        .alloc_instance("LCountingObserver;".into(), vec![])
        .unwrap();
    e.invoke_instance(
        observable,
        "registerObserver",
        "(Landroid/database/DataSetObserver;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(observable, "hasObservers", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(observable, "notifyChanged", "()V", &[])
        .unwrap();
    e.invoke_instance(observable, "notifyInvalidated", "()V", &[])
        .unwrap();
    let labels = e.executed_labels();
    assert!(labels
        .iter()
        .any(|label| label == "LCountingObserver;->onChanged()V"));
    assert!(labels
        .iter()
        .any(|label| label == "LCountingObserver;->onInvalidated()V"));
    e.invoke_instance(
        observable,
        "unregisterObserver",
        "(Landroid/database/DataSetObserver;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(observable, "hasObservers", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
}

#[test]
fn virtual_platform_base_callback_dispatches_to_dex_override() {
    let mut b = DexBuilder::new();
    let observer_class = b.class("LTestDataObserver;", "Landroid/database/DataSetObserver;");
    let caller_class = b.class("LTestDataObserverCaller;", "Ljava/lang/Object;");
    let on_changed_proto = b.proto_idx("V", vec![]);
    let on_changed = b.method_idx(
        "Landroid/database/DataSetObserver;",
        on_changed_proto,
        "onChanged",
    );
    let mut observer_code = op35c(0x6f, 1, on_changed, [1, 0, 0, 0, 0]); // super.onChanged()
    observer_code.extend(op10x(0x0e));
    b.r#virtual(
        observer_class,
        "onChanged",
        "V",
        vec![],
        0x1,
        Some(b.code(2, 1, 1, observer_code)),
    );
    let mut caller_code = op35c(0x6e, 1, on_changed, [0, 0, 0, 0, 0]);
    caller_code.extend(op10x(0x0e));
    b.direct(
        caller_class,
        "dispatch",
        "V",
        vec!["Landroid/database/DataSetObserver;"],
        0x1 | 0x8,
        Some(b.code(1, 1, 1, caller_code)),
    );

    let mut e = engine_of(&b);
    let observer = e
        .heap
        .alloc_instance("LTestDataObserver;".into(), vec![])
        .unwrap();
    e.invoke_static(
        "LTestDataObserverCaller;",
        "dispatch",
        "(Landroid/database/DataSetObserver;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    assert!(e
        .executed_labels()
        .iter()
        .any(|label| label == "LTestDataObserver;->onChanged()V"));
}

#[test]
fn linear_layout_gravity_is_stored_on_custom_subclasses() {
    let mut b = DexBuilder::new();
    b.class("LCompatLinear;", "Landroid/widget/LinearLayout;");
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LCompatLinear;".into(), vec![])
        .unwrap();
    e.attach_host_state("LCompatLinear;", view).unwrap();
    e.invoke_instance(view, "setGravity", "(I)V", &[Value::Int(0x11)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getGravity", "()I", &[]).unwrap(),
        Value::Int(0x11)
    );
}

#[test]
fn app_custom_views_can_extend_scroll_container_platform_views() {
    let mut b = DexBuilder::new();
    b.class(
        "LCompatTabContainer;",
        "Landroid/widget/HorizontalScrollView;",
    );
    let mut e = engine_of(&b);
    assert!(e
        .cp
        .is_subtype("LCompatTabContainer;", "Landroid/view/View;"));
    let view = e
        .heap
        .alloc_instance("LCompatTabContainer;".into(), vec![])
        .unwrap();
    e.attach_host_state("LCompatTabContainer;", view).unwrap();
    assert!(matches!(e.fw.get(view), Some(HostObj::View { .. })));
}

#[test]
fn platform_graphics_insets_factory_and_value_operations_work() {
    let mut e = engine_of(&DexBuilder::new());
    let descriptor = "Landroid/graphics/Insets;";
    let sig = "(IIII)Landroid/graphics/Insets;";
    let first = e
        .invoke_static(
            descriptor,
            "of",
            sig,
            &[Value::Int(1), Value::Int(2), Value::Int(3), Value::Int(4)],
        )
        .unwrap();
    let second = e
        .invoke_static(
            descriptor,
            "of",
            sig,
            &[Value::Int(4), Value::Int(3), Value::Int(2), Value::Int(1)],
        )
        .unwrap();
    let Value::Obj(first_obj) = first else {
        panic!("Insets.of must return a platform value object")
    };
    let Value::Obj(second_obj) = second else {
        panic!("Insets.of must return a platform value object")
    };
    for (field, expected) in [("left", 1), ("top", 2), ("right", 3), ("bottom", 4)] {
        assert_eq!(
            e.heap.get_field(first_obj, field).unwrap(),
            Value::Int(expected)
        );
    }
    let max = e
        .invoke_static(
            descriptor,
            "max",
            "(Landroid/graphics/Insets;Landroid/graphics/Insets;)Landroid/graphics/Insets;",
            &[Value::Obj(first_obj), Value::Obj(second_obj)],
        )
        .unwrap();
    let Value::Obj(max_obj) = max else {
        panic!("Insets.max must return a platform value object")
    };
    for (field, expected) in [("left", 4), ("top", 3), ("right", 3), ("bottom", 4)] {
        assert_eq!(
            e.heap.get_field(max_obj, field).unwrap(),
            Value::Int(expected)
        );
    }
    assert_eq!(
        e.invoke_instance(
            first_obj,
            "equals",
            "(Ljava/lang/Object;)Z",
            &[Value::Obj(first_obj)],
        )
        .unwrap(),
        Value::Int(1)
    );
}

#[test]
fn platform_scroller_constructor_and_start_scroll_are_modelled() {
    let mut e = engine_of(&DexBuilder::new());
    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    let scroller = e
        .heap
        .alloc_instance("Landroid/widget/Scroller;".into(), vec![])
        .unwrap();
    e.invoke_instance(
        scroller,
        "<init>",
        "(Landroid/content/Context;Landroid/view/animation/Interpolator;)V",
        &[Value::Obj(context), Value::Null],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(scroller, "isFinished", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(
        scroller,
        "startScroll",
        "(IIIII)V",
        &[
            Value::Int(10),
            Value::Int(20),
            Value::Int(30),
            Value::Int(40),
            Value::Int(250),
        ],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(scroller, "isFinished", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(scroller, "computeScrollOffset", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(scroller, "getCurrX", "()I", &[]).unwrap(),
        Value::Int(40)
    );
    assert_eq!(
        e.invoke_instance(scroller, "getCurrY", "()I", &[]).unwrap(),
        Value::Int(60)
    );
    assert_eq!(
        e.invoke_instance(scroller, "isFinished", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
}

#[test]
fn linear_interpolator_returns_input_fraction() {
    let mut e = engine_of(&DexBuilder::new());
    let interpolator = e
        .heap
        .alloc_instance("Landroid/view/animation/LinearInterpolator;".into(), vec![])
        .unwrap();
    e.invoke_instance(interpolator, "<init>", "()V", &[])
        .unwrap();
    assert_eq!(
        e.invoke_instance(
            interpolator,
            "getInterpolation",
            "(F)F",
            &[Value::Float(0.375)],
        )
        .unwrap(),
        Value::Float(0.375)
    );
}

#[test]
fn decelerate_interpolator_uses_default_and_explicit_factor() {
    let mut e = engine_of(&DexBuilder::new());
    let default = e
        .heap
        .alloc_instance(
            "Landroid/view/animation/DecelerateInterpolator;".into(),
            vec![],
        )
        .unwrap();
    e.invoke_instance(default, "<init>", "()V", &[]).unwrap();
    assert_eq!(
        e.invoke_instance(default, "getInterpolation", "(F)F", &[Value::Float(0.5)],)
            .unwrap(),
        Value::Float(0.75)
    );

    let factor_two = e
        .heap
        .alloc_instance(
            "Landroid/view/animation/DecelerateInterpolator;".into(),
            vec![],
        )
        .unwrap();
    e.invoke_instance(factor_two, "<init>", "(F)V", &[Value::Float(2.0)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(factor_two, "getInterpolation", "(F)F", &[Value::Float(0.5)],)
            .unwrap(),
        Value::Float(0.9375)
    );
}

#[test]
fn platform_edge_effect_tracks_pull_and_release() {
    let mut e = engine_of(&DexBuilder::new());
    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    let edge = e
        .heap
        .alloc_instance("Landroid/widget/EdgeEffect;".into(), vec![])
        .unwrap();
    e.invoke_instance(
        edge,
        "<init>",
        "(Landroid/content/Context;)V",
        &[Value::Obj(context)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(edge, "isFinished", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(edge, "onPull", "(F)V", &[Value::Float(0.25)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(edge, "isFinished", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(edge, "getDistance", "()F", &[]).unwrap(),
        Value::Float(0.25)
    );
    e.invoke_instance(edge, "onRelease", "()V", &[]).unwrap();
    assert_eq!(
        e.invoke_instance(edge, "isFinished", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
}

#[test]
fn imagebutton_subclass_uses_view_host_and_platform_super_constructor() {
    use rd_vm::heap::HeapObj;

    let mut b = DexBuilder::new();
    let subclass = b.class("LCompatButton;", "Landroid/widget/ImageButton;");
    let sig = "(Landroid/content/Context;Landroid/util/AttributeSet;I)V";
    let proto = b.proto_idx(
        "V",
        vec![
            "Landroid/content/Context;".into(),
            "Landroid/util/AttributeSet;".into(),
            "I".into(),
        ],
    );
    let super_ctor = b.method_idx("Landroid/widget/ImageButton;", proto, "<init>");
    let mut code = op35c(0x70, 4, super_ctor, [0, 1, 2, 3, 0]);
    code.extend(op10x(0x0e));
    b.direct(
        subclass,
        "<init>",
        "V",
        vec![
            "Landroid/content/Context;",
            "Landroid/util/AttributeSet;",
            "I",
        ],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(4, 4, 0, code)),
    );
    let mut e = engine_of(&b);
    let view = e
        .heap
        .alloc_instance("LCompatButton;".into(), vec![])
        .unwrap();
    e.attach_host_state("LCompatButton;", view).unwrap();
    assert!(matches!(e.fw.get(view), Some(HostObj::View { .. })));

    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    let attrs = e
        .heap
        .alloc_instance("Landroid/util/AttributeSet;".into(), vec![])
        .unwrap();
    e.invoke_instance(
        view,
        "<init>",
        sig,
        &[Value::Obj(context), Value::Obj(attrs), Value::Int(0)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getContext", "()Landroid/content/Context;", &[])
            .unwrap(),
        Value::Obj(context)
    );
    assert_eq!(
        e.invoke_instance(view, "isLaidOut", "()Z", &[]).unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(view, "setFocusable", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isFocusable", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(view, "setFocusableInTouchMode", "(Z)V", &[Value::Int(1)])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isFocusableInTouchMode", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(
        view,
        "setHorizontalScrollBarEnabled",
        "(Z)V",
        &[Value::Int(0)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isHorizontalScrollBarEnabled", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(
        view,
        "setVerticalScrollBarEnabled",
        "(Z)V",
        &[Value::Int(0)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isVerticalScrollBarEnabled", "()Z", &[])
            .unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(
        view,
        "setPaddingRelative",
        "(IIII)V",
        &[Value::Int(1), Value::Int(2), Value::Int(3), Value::Int(4)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getPaddingStart", "()I", &[])
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(view, "getPaddingEnd", "()I", &[])
            .unwrap(),
        Value::Int(3)
    );
    assert_eq!(
        e.invoke_instance(view, "isPaddingRelative", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(view, "getImportantForAccessibility", "()I", &[],)
            .unwrap(),
        Value::Int(0)
    );
    e.invoke_instance(
        view,
        "setImportantForAccessibility",
        "(I)V",
        &[Value::Int(1)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getImportantForAccessibility", "()I", &[],)
            .unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(
        view,
        "setDescendantFocusability",
        "(I)V",
        &[Value::Int(0x0004_0000)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "getDescendantFocusability", "()I", &[])
            .unwrap(),
        Value::Int(0x0004_0000)
    );
    e.invoke_instance(
        view,
        "layout",
        "(IIII)V",
        &[Value::Int(0), Value::Int(0), Value::Int(10), Value::Int(10)],
    )
    .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isLaidOut", "()Z", &[]).unwrap(),
        Value::Int(1)
    );
    e.invoke_instance(view, "requestLayout", "()V", &[])
        .unwrap();
    assert_eq!(
        e.invoke_instance(view, "isLayoutRequested", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(
            view,
            "getDrawable",
            "()Landroid/graphics/drawable/Drawable;",
            &[]
        )
        .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(view, "setWillNotDraw", "(Z)V", &[Value::Int(1)])
            .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(view, "postInvalidateOnAnimation", "()V", &[])
            .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(
            view,
            "setBackground",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[Value::Null],
        )
        .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(
            view,
            "getBackground",
            "()Landroid/graphics/drawable/Drawable;",
            &[],
        )
        .unwrap(),
        Value::Null
    );
    assert_eq!(
        e.invoke_instance(
            view,
            "saveAttributeDataForStyleable",
            "(Landroid/content/Context;[ILandroid/util/AttributeSet;Landroid/content/res/TypedArray;II)V",
            &[
                Value::Obj(context),
                Value::Null,
                Value::Obj(attrs),
                Value::Null,
                Value::Int(0),
                Value::Int(0),
            ],
        )
        .unwrap(),
        Value::Null
    );
    assert!(matches!(e.heap.get(view), Ok(HeapObj::Instance { .. })));
}

#[test]
fn cyclic_nonplatform_hierarchy_fails_closed() {
    let mut b = DexBuilder::new();
    b.class("LA;", "LB;");
    b.class("LB;", "LA;");
    let mut e = engine_of(&b);
    let r = e.heap.alloc_instance("LA;".into(), vec![]).unwrap();
    assert!(
        matches!(e.invoke_instance(r,"unrecognizedCall","()V",&[]),Err(VmExit::Error(e)) if e.code=="NOT_FOUND")
    );
}

/// API 34: `OnBackAnimationCallback extends OnBackInvokedCallback`. O AndroidX
/// (OnBackPressedDispatcher$Api34Impl) faz check-cast de uma classe anônima que
/// implementa só o subtipo; sem a aresta, o VolumeScroll 1.0.2 falhava com
/// ClassCastException no launch.
#[test]
fn on_back_animation_callback_is_an_on_back_invoked_callback() {
    let e = engine_of(&DexBuilder::new());
    assert!(e.cp.is_subtype(
        "Landroid/window/OnBackAnimationCallback;",
        "Landroid/window/OnBackInvokedCallback;"
    ));
    assert!(!e.cp.is_subtype(
        "Landroid/window/OnBackInvokedCallback;",
        "Landroid/window/OnBackAnimationCallback;"
    ));
}

#[test]
fn elided_observable_subclass_constructor_initializes_mobservers_and_isolates_instances() {
    use rd_dex::fields::ACC_FINAL;
    const OBS: &str = "Landroid/database/Observable;";
    const DATA_OBS: &str = "Landroid/database/DataSetObservable;";
    const LIST: &str = "Ljava/util/ArrayList;";
    const SUB: &str = "Lwidget/AdapterObs;";
    const DATA_SUB: &str = "Lwidget/DataObs;";
    const OBSERVER: &str = "Lwidget/TestObserver;";
    const HOLDER: &str = "Lwidget/Holder;";

    let mut b = DexBuilder::new();
    let sub = b.class(SUB, OBS);
    b.set_access(sub, ACC_FINAL);
    let data_sub = b.class(DATA_SUB, DATA_OBS);
    b.set_access(data_sub, ACC_FINAL);
    let observer_cls = b.class(OBSERVER, "Landroid/database/DataSetObserver;");
    let holder = b.class(HOLDER, "Ljava/lang/Object;");

    let m_observers = b.field_idx(OBS, LIST, "mObservers");
    let z_proto = b.proto_idx("Z", vec![]);
    let i_proto = b.proto_idx("I", vec![]);
    let get_proto = b.proto_idx("Ljava/lang/Object;", vec!["I".into()]);
    let is_empty_m = b.method_idx(LIST, z_proto, "isEmpty");
    let size_m = b.method_idx(LIST, i_proto, "size");
    let get_m = b.method_idx(LIST, get_proto, "get");

    let mut code = op22c(0x54, 0, 1, m_observers);
    code.extend(op35c(0x6e, 1, is_empty_m, [0, 0, 0, 0, 0]));
    code.extend(op11x(0x0a, 0));
    code.extend(op11x(0x0f, 0));
    let body = b.code(2, 1, 1, code);
    b.r#virtual(sub, "isEmpty", "Z", vec![], ACC_PUBLIC, Some(body));

    let mut code = op22c(0x54, 0, 1, m_observers);
    code.extend(op35c(0x6e, 1, size_m, [0, 0, 0, 0, 0]));
    code.extend(op11x(0x0a, 0));
    code.extend(op11x(0x0f, 0));
    let body = b.code(2, 1, 1, code);
    b.r#virtual(sub, "count", "I", vec![], ACC_PUBLIC, Some(body));

    let mut code = op22c(0x54, 0, 2, m_observers);
    code.extend(op11n(0x12, 1, 0));
    code.extend(op35c(0x6e, 2, get_m, [0, 1, 0, 0, 0]));
    code.extend(op11x(0x0c, 0));
    code.extend(op11x(0x11, 0));
    b.r#virtual(
        sub,
        "first",
        "Ljava/lang/Object;",
        vec![],
        ACC_PUBLIC,
        Some(b.code(3, 1, 2, code)),
    );

    b.r#virtual(
        observer_cls,
        "onChanged",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(1, 1, 0, op10x(0x0e))),
    );

    let sub_init = b.method_idx(SUB, 0, "<init>");
    let sub_ty = b.type_idx(SUB);
    let mut make = op21c(0x22, 0, sub_ty);
    make.extend(op35c(0x70, 1, sub_init, [0, 0, 0, 0, 0]));
    make.extend(op11x(0x11, 0));
    b.direct(
        holder,
        "make",
        SUB,
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, make)),
    );

    let data_init = b.method_idx(DATA_SUB, 0, "<init>");
    let data_ty = b.type_idx(DATA_SUB);
    let mut make_data = op21c(0x22, 0, data_ty);
    make_data.extend(op35c(0x70, 1, data_init, [0, 0, 0, 0, 0]));
    make_data.extend(op11x(0x11, 0));
    b.direct(
        holder,
        "makeData",
        DATA_SUB,
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, make_data)),
    );

    let mut vm = engine_of(&b);
    let first = vm
        .invoke_static(HOLDER, "make", &format!("(){SUB}"), &[])
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    let second = vm
        .invoke_static(HOLDER, "make", &format!("(){SUB}"), &[])
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    assert!(vm.cp.find_own_method(SUB, "<init>", "()V").is_none());
    let first_list = vm.heap.get_field(first, "mObservers").unwrap();
    let second_list = vm.heap.get_field(second, "mObservers").unwrap();
    assert!(matches!(first_list, Value::Obj(_)));
    assert!(matches!(second_list, Value::Obj(_)));
    assert_ne!(first_list, second_list);

    let call = |vm: &mut rd_vm::Engine, r, m, s| vm.invoke_instance(r, m, s, &[]).unwrap();
    assert_eq!(call(&mut vm, first, "isEmpty", "()Z"), Value::Int(1));
    assert_eq!(call(&mut vm, first, "count", "()I"), Value::Int(0));
    assert_eq!(call(&mut vm, second, "isEmpty", "()Z"), Value::Int(1));

    let observer = vm.heap.alloc_instance(OBSERVER.into(), vec![]).unwrap();
    vm.invoke_instance(
        first,
        "registerObserver",
        "(Ljava/lang/Object;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    assert_eq!(call(&mut vm, first, "isEmpty", "()Z"), Value::Int(0));
    assert_eq!(call(&mut vm, first, "count", "()I"), Value::Int(1));
    assert_eq!(
        call(&mut vm, first, "first", "()Ljava/lang/Object;"),
        Value::Obj(observer)
    );
    assert_eq!(call(&mut vm, second, "isEmpty", "()Z"), Value::Int(1));
    assert_eq!(call(&mut vm, second, "count", "()I"), Value::Int(0));

    vm.invoke_instance(
        first,
        "unregisterObserver",
        "(Ljava/lang/Object;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    assert_eq!(call(&mut vm, first, "isEmpty", "()Z"), Value::Int(1));
    assert_eq!(call(&mut vm, first, "count", "()I"), Value::Int(0));

    let data = vm
        .invoke_static(HOLDER, "makeData", &format!("(){DATA_SUB}"), &[])
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    assert!(vm.cp.is_subtype(DATA_SUB, OBS));
    vm.invoke_instance(
        data,
        "registerObserver",
        "(Landroid/database/DataSetObserver;)V",
        &[Value::Obj(observer)],
    )
    .unwrap();
    call(&mut vm, data, "notifyChanged", "()V");
    assert!(vm
        .executed_labels()
        .iter()
        .any(|label| label == "Lwidget/TestObserver;->onChanged()V"));
}

#[test]
fn elided_observable_super_constructor_runs_from_subclass_and_preserves_declared_ctor() {
    use rd_dex::fields::ACC_ABSTRACT;
    const OBS: &str = "Landroid/database/Observable;";
    const MID: &str = "Lwidget/AbstractObs;";
    const SUB: &str = "Lwidget/SubObs;";
    const DECLARED: &str = "Lwidget/DeclaredObs;";
    const HOLDER: &str = "Lwidget/ObsRunner;";

    let mut b = DexBuilder::new();
    let mid = b.class(MID, OBS);
    b.set_access(mid, ACC_PUBLIC | ACC_ABSTRACT);
    let sub = b.class(SUB, MID);
    let mid_init = b.method_idx(MID, 0, "<init>");
    let mut sub_ctor = op35c(0x70, 1, mid_init, [0, 0, 0, 0, 0]);
    sub_ctor.extend(op10x(0x0e));
    b.direct(
        sub,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 1, sub_ctor)),
    );

    let declared = b.class(DECLARED, OBS);
    b.instance_field(declared, "ready", "I");
    let ready = b.field_idx(DECLARED, "I", "ready");
    let obs_init = b.method_idx(OBS, 0, "<init>");
    let mut decl_ctor = op35c(0x70, 1, obs_init, [1, 0, 0, 0, 0]);
    decl_ctor.extend(op11n(0x12, 0, 7));
    decl_ctor.extend(op22c(0x59, 0, 1, ready));
    decl_ctor.extend(op10x(0x0e));
    b.direct(
        declared,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 1, 1, decl_ctor)),
    );

    let holder = b.class(HOLDER, "Ljava/lang/Object;");
    let sub_init = b.method_idx(SUB, 0, "<init>");
    let sub_ty = b.type_idx(SUB);
    let mut make_sub = op21c(0x22, 0, sub_ty);
    make_sub.extend(op35c(0x70, 1, sub_init, [0, 0, 0, 0, 0]));
    make_sub.extend(op11x(0x11, 0));
    b.direct(
        holder,
        "makeSub",
        SUB,
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, make_sub)),
    );

    let decl_init = b.method_idx(DECLARED, 0, "<init>");
    let decl_ty = b.type_idx(DECLARED);
    let mut make_decl = op21c(0x22, 0, decl_ty);
    make_decl.extend(op35c(0x70, 1, decl_init, [0, 0, 0, 0, 0]));
    make_decl.extend(op11x(0x11, 0));
    b.direct(
        holder,
        "makeDeclared",
        DECLARED,
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(1, 0, 1, make_decl)),
    );

    let mut vm = engine_of(&b);
    let sub_obj = vm
        .invoke_static(HOLDER, "makeSub", &format!("(){SUB}"), &[])
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    let Value::Obj(list) = vm.heap.get_field(sub_obj, "mObservers").unwrap() else {
        panic!("expected mObservers list on SubObs");
    };
    let host_list = vm.fw.objects.get(&list);
    assert!(matches!(
        host_list,
        Some(HostObj::List { elems }) if elems.is_empty()
    ));

    let decl_obj = vm
        .invoke_static(HOLDER, "makeDeclared", &format!("(){DECLARED}"), &[])
        .unwrap()
        .as_ref()
        .unwrap()
        .unwrap();
    let ready_val = vm.heap.get_field(decl_obj, "ready").unwrap();
    assert_eq!(ready_val, Value::Int(7));
    let decl_list = vm.heap.get_field(decl_obj, "mObservers");
    assert!(matches!(decl_list, Ok(Value::Obj(_))));
    assert!(vm
        .executed_labels()
        .iter()
        .any(|label| label == "Lwidget/DeclaredObs;-><init>()V"));
}

#[test]
fn elided_observable_constructor_rejects_unsupported_shapes() {
    use rd_dex::fields::{ACC_ABSTRACT, ACC_FINAL};
    const OBS: &str = "Landroid/database/Observable;";
    const TARGET: &str = "Lwidget/TargetObs;";
    const CHILD: &str = "Lwidget/ChildObs;";
    const HOLDER: &str = "Lwidget/NegativeObs;";

    for case in [
        "other_ctor",
        "final_field",
        "abstract_direct",
        "final_super",
        "non_ctor_super",
        "with_arg",
        "other_platform_base",
    ] {
        let mut b = DexBuilder::new();
        let super_cls = if case == "other_platform_base" {
            "Landroid/view/View;"
        } else {
            OBS
        };
        let target = b.class(TARGET, super_cls);
        match case {
            "other_ctor" => {
                b.direct(
                    target,
                    "<init>",
                    "V",
                    vec!["I"],
                    ACC_PUBLIC | ACC_CONSTRUCTOR,
                    Some(b.code(2, 2, 0, op10x(0x0e))),
                );
            }
            "final_field" => {
                b.instance_field(target, "tag", "I");
                b.field_idx(TARGET, "I", "tag");
            }
            "abstract_direct" => b.set_access(target, ACC_PUBLIC | ACC_ABSTRACT),
            "final_super" => b.set_access(target, ACC_PUBLIC | ACC_FINAL),
            _ => {}
        }

        let holder = b.class(HOLDER, "Ljava/lang/Object;");
        let mut code = Vec::new();
        let (regs, outs) = match case {
            "final_super" => {
                let child = b.class(CHILD, TARGET);
                let target_init = b.method_idx(TARGET, 0, "<init>");
                let mut child_ctor = op35c(0x70, 1, target_init, [0, 0, 0, 0, 0]);
                child_ctor.extend(op10x(0x0e));
                b.direct(
                    child,
                    "<init>",
                    "V",
                    vec![],
                    ACC_PUBLIC | ACC_CONSTRUCTOR,
                    Some(b.code(1, 1, 1, child_ctor)),
                );
                let child_init = b.method_idx(CHILD, 0, "<init>");
                let child_ty = b.type_idx(CHILD);
                code.extend(op21c(0x22, 0, child_ty));
                code.extend(op35c(0x70, 1, child_init, [0, 0, 0, 0, 0]));
                (1, 1)
            }
            "non_ctor_super" => {
                b.class(CHILD, TARGET);
                let target_init = b.method_idx(TARGET, 0, "<init>");
                let child_ty = b.type_idx(CHILD);
                code.extend(op21c(0x22, 0, child_ty));
                code.extend(op35c(0x70, 1, target_init, [0, 0, 0, 0, 0]));
                (1, 1)
            }
            "with_arg" => {
                let proto = b.proto_idx("V", vec!["I".into()]);
                let target_init = b.method_idx(TARGET, proto, "<init>");
                let target_ty = b.type_idx(TARGET);
                code.extend(op21c(0x22, 0, target_ty));
                code.extend(op11n(0x12, 1, 3));
                code.extend(op35c(0x70, 2, target_init, [0, 1, 0, 0, 0]));
                (2, 2)
            }
            _ => {
                let target_init = b.method_idx(TARGET, 0, "<init>");
                let target_ty = b.type_idx(TARGET);
                code.extend(op21c(0x22, 0, target_ty));
                code.extend(op35c(0x70, 1, target_init, [0, 0, 0, 0, 0]));
                (1, 1)
            }
        };
        code.extend(op10x(0x0e));
        b.direct(
            holder,
            "run",
            "V",
            vec![],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(regs, 0, outs, code)),
        );

        let mut dex = rd_dex::Dex::parse(b.finish()).unwrap();
        if case == "final_field" {
            // DexBuilder 生成的实例字段默认标志为 0；首字段索引与标志各占 1 字节。
            let data = dex.class_data(&dex.class_defs[target]).unwrap().unwrap();
            let offset = data.instance_fields[0].offset;
            assert_eq!(&dex.data[offset..offset + 2], &[0, 0]);
            dex.data[offset + 1] = ACC_FINAL as u8;
            let checksum = adler32(&dex.data[12..]);
            dex.data[8..12].copy_from_slice(&checksum.to_le_bytes());
            dex = rd_dex::Dex::parse(dex.data).unwrap();
        }

        let mut vm = rd_vm::Engine::new(vec![dex], Default::default());
        let err = vm.invoke_static(HOLDER, "run", "()V", &[]).unwrap_err();
        assert!(
            matches!(err, VmExit::Error(e) if e.code == "NOT_FOUND"),
            "{case}: expected NOT_FOUND"
        );
    }
}
