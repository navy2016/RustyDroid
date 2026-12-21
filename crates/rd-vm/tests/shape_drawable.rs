//! `<shape>` dentro de um APK real → `GradientDrawable`.
//!
//! Fundos de botões e cards são quase sempre `res/drawable/*.xml` com raiz
//! `<shape>`. O caminho ARSC → AXML → objeto de heap tem de devolver a classe
//! certa, com geometria, cor e tamanho intrínseco legíveis pela API pública.

mod common;

use common::apkfix::{self, AxNode, AxVal};
use rd_vm::{Engine, Value, VmConfig};

const SHAPE_XML: &str = "res/drawable/bg_button.xml";
/// Primeiro tipo inserido = drawable, entrada 0.
const SHAPE_ID: u32 = 0x7f00_0000 | (1 << 16);

/// Dimensão AXML em px (unidade 0), independente da densidade do device.
fn px(v: u32) -> AxVal {
    AxVal::Dim { raw: v << 8 }
}

fn shape_axml() -> Vec<u8> {
    let root = AxNode::new(
        "shape",
        vec![apkfix::a(true, "shape", AxVal::Int(0))],
        vec![
            AxNode::new(
                "solid",
                vec![apkfix::a(true, "color", AxVal::Int(0xFF33_66CCu32 as i32))],
                vec![],
            ),
            AxNode::new(
                "stroke",
                vec![
                    apkfix::a(true, "width", px(2)),
                    apkfix::a(true, "color", AxVal::Int(0xFF00_0000u32 as i32)),
                ],
                vec![],
            ),
            AxNode::new("corners", vec![apkfix::a(true, "radius", px(12))], vec![]),
            AxNode::new(
                "size",
                vec![
                    apkfix::a(true, "width", px(120)),
                    apkfix::a(true, "height", px(40)),
                ],
                vec![],
            ),
        ],
    );
    apkfix::build_axml(&root)
}

fn engine_with_shape() -> Engine {
    let mut arsc = apkfix::ArscFix::new();
    arsc.add_drawable_file("bg_button");
    let mut zip = apkfix::ZipFix::new();
    zip.add(
        "AndroidManifest.xml",
        apkfix::build_manifest_axml("com.test.shape", "Main"),
    );
    zip.add("resources.arsc", arsc.build());
    zip.add(SHAPE_XML, shape_axml());
    let mut vm = Engine::new(vec![], VmConfig::default());
    let apk = rd_apk::Apk::from_bytes(zip.build()).expect("APK sintético parseia");
    vm.set_resources(apk);
    vm
}

fn shape_drawable(vm: &mut Engine) -> rd_vm::ObjRef {
    let ctx = vm
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .expect("context");
    let d = vm
        .invoke_instance(
            ctx,
            "getDrawable",
            "(I)Landroid/graphics/drawable/Drawable;",
            &[Value::Int(SHAPE_ID as i32)],
        )
        .expect("getDrawable de um <shape> não pode falhar");
    let Value::Obj(obj) = d else {
        panic!("esperava um objeto Drawable, veio {d:?}");
    };
    obj
}

#[test]
fn get_drawable_of_shape_returns_gradient_drawable() {
    let mut vm = engine_with_shape();
    let d = shape_drawable(&mut vm);
    let class = vm.heap.class_of(d).unwrap().to_string();
    assert_eq!(class, "Landroid/graphics/drawable/GradientDrawable;");
    assert!(
        vm.cp
            .is_subtype(&class, "Landroid/graphics/drawable/Drawable;"),
        "GradientDrawable precisa ser subtype de Drawable"
    );
}

#[test]
fn shape_attributes_are_readable_through_the_public_api() {
    let mut vm = engine_with_shape();
    let d = shape_drawable(&mut vm);
    let call = |vm: &mut Engine, name: &str, sig: &str| vm.invoke_instance(d, name, sig, &[]);
    assert_eq!(call(&mut vm, "getShape", "()I").unwrap(), Value::Int(0));
    assert_eq!(
        call(&mut vm, "getIntrinsicWidth", "()I").unwrap(),
        Value::Int(120)
    );
    assert_eq!(
        call(&mut vm, "getIntrinsicHeight", "()I").unwrap(),
        Value::Int(40)
    );
    assert_eq!(
        call(&mut vm, "getCornerRadius", "()F").unwrap(),
        Value::Float(12.0)
    );
    // Cantos arredondados + traço: não é opaco (PixelFormat.TRANSLUCENT).
    assert_eq!(call(&mut vm, "getOpacity", "()I").unwrap(), Value::Int(-3));
}

#[test]
fn programmatic_gradient_drawable_tracks_shape_and_size() {
    let mut vm = Engine::new(vec![], VmConfig::default());
    let d = vm
        .heap
        .alloc_instance(
            "Landroid/graphics/drawable/GradientDrawable;".into(),
            vec![],
        )
        .expect("alloc");
    vm.invoke_instance(d, "<init>", "()V", &[]).expect("<init>");
    vm.invoke_instance(d, "setShape", "(I)V", &[Value::Int(1)])
        .expect("setShape");
    vm.invoke_instance(d, "setSize", "(II)V", &[Value::Int(30), Value::Int(20)])
        .expect("setSize");
    vm.invoke_instance(d, "setCornerRadius", "(F)V", &[Value::Float(4.0)])
        .expect("setCornerRadius");
    assert_eq!(
        vm.invoke_instance(d, "getShape", "()I", &[]).unwrap(),
        Value::Int(1)
    );
    assert_eq!(
        vm.invoke_instance(d, "getIntrinsicWidth", "()I", &[])
            .unwrap(),
        Value::Int(30)
    );
    assert_eq!(
        vm.invoke_instance(d, "getCornerRadius", "()F", &[])
            .unwrap(),
        Value::Float(4.0)
    );
}

#[test]
fn get_drawable_of_inset_shape_returns_inset_drawable_with_delegated_bounds_and_padding() {
    let inset_xml = apkfix::build_axml(&AxNode::new(
        "inset",
        vec![
            apkfix::a(true, "insetLeft", px(10)),
            apkfix::a(true, "insetTop", px(6)),
            apkfix::a(true, "insetRight", px(10)),
            apkfix::a(true, "insetBottom", px(6)),
        ],
        vec![AxNode::new(
            "shape",
            vec![apkfix::a(true, "shape", AxVal::Int(0))],
            vec![
                AxNode::new(
                    "solid",
                    vec![apkfix::a(true, "color", AxVal::Ref(0x0106_000b))],
                    vec![],
                ),
                AxNode::new("corners", vec![apkfix::a(true, "radius", px(4))], vec![]),
                AxNode::new(
                    "size",
                    vec![
                        apkfix::a(true, "width", px(80)),
                        apkfix::a(true, "height", px(30)),
                    ],
                    vec![],
                ),
            ],
        )],
    ));
    let mut arsc = apkfix::ArscFix::new();
    let inset_id = arsc.add_drawable_file("bg_dialog");
    let shape_id = arsc.add_drawable_file("bg_shape");
    let ref_inset_id = arsc.add_drawable_file("bg_ref_inset");
    let bad_inset_id = arsc.add_drawable_file("bg_bad_inset");
    let ref_inset_xml = apkfix::build_axml(&AxNode::new(
        "inset",
        vec![
            apkfix::a(true, "inset", px(4)),
            apkfix::a(true, "drawable", AxVal::Ref(shape_id)),
        ],
        vec![],
    ));
    let bad_inset_xml = apkfix::build_axml(&AxNode::new(
        "inset",
        vec![apkfix::a(true, "inset", px(4))],
        vec![AxNode::new("selector", vec![], vec![])],
    ));
    let mut zip = apkfix::ZipFix::new();
    zip.add(
        "AndroidManifest.xml",
        apkfix::build_manifest_axml("com.test.inset", "Main"),
    );
    zip.add("resources.arsc", arsc.build());
    zip.add("res/drawable/bg_dialog.xml", inset_xml);
    zip.add("res/drawable/bg_shape.xml", shape_axml());
    zip.add("res/drawable/bg_ref_inset.xml", ref_inset_xml);
    zip.add("res/drawable/bg_bad_inset.xml", bad_inset_xml);

    let mut vm = Engine::new(vec![], VmConfig::default());
    let apk = rd_apk::Apk::from_bytes(zip.build()).expect("APK sintético parseia");
    vm.set_resources(apk);
    let ctx = vm
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    let get = |vm: &mut Engine, id: u32| {
        vm.invoke_instance(
            ctx,
            "getDrawable",
            "(I)Landroid/graphics/drawable/Drawable;",
            &[Value::Int(id as i32)],
        )
    };

    let Value::Obj(inset) = get(&mut vm, inset_id).unwrap() else {
        panic!("expected InsetDrawable");
    };
    let class = vm.heap.class_of(inset).unwrap().to_string();
    assert_eq!(class, "Landroid/graphics/drawable/InsetDrawable;");
    let wrapper = "Landroid/graphics/drawable/DrawableWrapper;";
    let base = "Landroid/graphics/drawable/Drawable;";
    assert!(vm.cp.is_subtype(&class, wrapper));
    assert!(vm.cp.is_subtype(&class, base));

    let call =
        |vm: &mut Engine, obj, m, s, args: &[Value]| vm.invoke_instance(obj, m, s, args).unwrap();
    let draw_sig = "()Landroid/graphics/drawable/Drawable;";
    let wrapped = call(&mut vm, inset, "getDrawable", draw_sig, &[]);
    let Value::Obj(inner) = wrapped else {
        panic!("expected wrapped GradientDrawable");
    };
    assert_eq!(
        vm.heap.class_of(inner).unwrap(),
        "Landroid/graphics/drawable/GradientDrawable;"
    );
    assert_eq!(
        vm.heap.get_field(inner, "rd_color").unwrap(),
        Value::Int(0xffff_ffffu32 as i32)
    );
    let w = call(&mut vm, inset, "getIntrinsicWidth", "()I", &[]);
    let h = call(&mut vm, inset, "getIntrinsicHeight", "()I", &[]);
    let opacity = call(&mut vm, inset, "getOpacity", "()I", &[]);
    assert_eq!(w, Value::Int(100));
    assert_eq!(h, Value::Int(42));
    assert_eq!(opacity, Value::Int(-3));

    let rect = vm
        .heap
        .alloc_instance("Landroid/graphics/Rect;".into(), vec![])
        .unwrap();
    let pad_sig = "(Landroid/graphics/Rect;)Z";
    let pad_args = [Value::Obj(rect)];
    let padded = call(&mut vm, inset, "getPadding", pad_sig, &pad_args);
    assert_eq!(padded, Value::Int(1));
    for (field, expected) in [("left", 10), ("top", 6), ("right", 10), ("bottom", 6)] {
        let got = vm.heap.get_field(rect, field).unwrap();
        assert_eq!(got, Value::Int(expected));
    }

    let bounds = [0, 0, 100, 60].map(Value::Int);
    call(&mut vm, inset, "setBounds", "(IIII)V", &bounds);
    let got_bounds = call(
        &mut vm,
        inner,
        "getBounds",
        "()Landroid/graphics/Rect;",
        &[],
    );
    let Value::Obj(inner_bounds) = got_bounds else {
        panic!("expected Rect");
    };
    for (field, expected) in [("left", 10), ("top", 6), ("right", 90), ("bottom", 54)] {
        let got = vm.heap.get_field(inner_bounds, field).unwrap();
        assert_eq!(got, Value::Int(expected));
    }

    let Value::Obj(ref_inset) = get(&mut vm, ref_inset_id).unwrap() else {
        panic!("expected InsetDrawable referencing shape");
    };
    let ref_w = call(&mut vm, ref_inset, "getIntrinsicWidth", "()I", &[]);
    assert_eq!(ref_w, Value::Int(128));

    let err = get(&mut vm, bad_inset_id).unwrap_err();
    assert!(matches!(err, rd_vm::VmExit::Error(e) if e.code == "NOT_IMPLEMENTED"));
}

#[test]
fn theme_overlay_and_def_style_attr_resolve_styled_attributes_and_dialog_context() {
    use common::apkfix::ArscVal;
    use rd_vm::heap::ElemKind;

    let mut arsc = apkfix::ArscFix::new();
    let layout_attr = 0x0101_00f2_u32;
    let alert_style_attr = arsc.add_attr("alertDialogStyle");
    let overlay_flag_attr = arsc.add_attr("overlayFlag");
    let fallback_only_attr = arsc.add_attr("fallbackOnly");
    let dialog_layout = arsc.add_layout_file("alert_dialog_material");
    let fallback_layout = arsc.add_layout_file("fallback_dialog");
    let alert_style = arsc.add_style(
        "AlertDialogStyle",
        0,
        vec![(layout_attr, ArscVal::Ref(dialog_layout))],
    );
    let fallback_style = arsc.add_style(
        "FallbackDialogStyle",
        0,
        vec![
            (layout_attr, ArscVal::Ref(fallback_layout)),
            (fallback_only_attr, ArscVal::Int(9)),
        ],
    );
    let base_theme = arsc.add_style(
        "AppBaseTheme",
        0,
        vec![
            (alert_style_attr, ArscVal::Ref(alert_style)),
            (overlay_flag_attr, ArscVal::Int(1)),
        ],
    );
    let overlay_theme = arsc.add_style(
        "DialogOverlayTheme",
        0,
        vec![(overlay_flag_attr, ArscVal::Int(2))],
    );

    let mut zip = apkfix::ZipFix::new();
    zip.add(
        "AndroidManifest.xml",
        apkfix::build_manifest_axml_themed("com.test.theme", "Main", base_theme),
    );
    zip.add("resources.arsc", arsc.build());
    let mut vm = Engine::new(vec![], VmConfig::default());
    let apk = rd_apk::Apk::from_bytes(zip.build()).expect("APK sintético parseia");
    vm.set_resources(apk);

    let activity = vm
        .heap
        .alloc_instance("Landroid/app/Activity;".into(), vec![])
        .unwrap();
    let dialog = vm
        .heap
        .alloc_instance("Landroid/app/Dialog;".into(), vec![])
        .unwrap();
    let init_sig = "(Landroid/content/Context;I)V";
    let init_args = [Value::Obj(activity), Value::Int(overlay_theme as i32)];
    vm.invoke_instance(dialog, "<init>", init_sig, &init_args)
        .unwrap();
    let ctx_sig = "()Landroid/content/Context;";
    let got_ctx = vm
        .invoke_instance(dialog, "getContext", ctx_sig, &[])
        .unwrap();
    let Value::Obj(dlg_ctx) = got_ctx else {
        panic!("expected dialog context");
    };

    let attrs = vm.heap.alloc_array(ElemKind::Int, 3, "[I").unwrap();
    *vm.heap.array_elems_mut(attrs).unwrap() = vec![
        Value::Int(layout_attr as i32),
        Value::Int(overlay_flag_attr as i32),
        Value::Int(fallback_only_attr as i32),
    ];
    let obtain_sig = "(Landroid/util/AttributeSet;[III)Landroid/content/res/TypedArray;";
    let obtain_args = [
        Value::Null,
        Value::Obj(attrs),
        Value::Int(alert_style_attr as i32),
        Value::Int(fallback_style as i32),
    ];
    let got_ta = vm
        .invoke_instance(dlg_ctx, "obtainStyledAttributes", obtain_sig, &obtain_args)
        .unwrap();
    let Value::Obj(ta) = got_ta else {
        panic!("expected TypedArray");
    };
    let get_res = "(II)I";
    let res_args = [Value::Int(0), Value::Int(0)];
    let resolved_layout = vm
        .invoke_instance(ta, "getResourceId", get_res, &res_args)
        .unwrap();
    assert_eq!(resolved_layout, Value::Int(dialog_layout as i32));
    let flag_args = [Value::Int(1), Value::Int(0)];
    let resolved_flag = vm
        .invoke_instance(ta, "getInt", get_res, &flag_args)
        .unwrap();
    assert_eq!(resolved_flag, Value::Int(2));
    // defStyleAttr 命中时不得泄漏 defStyleRes 中的属性。
    let fb_only_args = [Value::Int(2), Value::Int(-1)];
    let no_leak = vm
        .invoke_instance(ta, "getInt", get_res, &fb_only_args)
        .unwrap();
    assert_eq!(no_leak, Value::Int(-1));

    let fb_args = [
        Value::Null,
        Value::Obj(attrs),
        Value::Int(0),
        Value::Int(fallback_style as i32),
    ];
    let got_fb = vm
        .invoke_instance(dlg_ctx, "obtainStyledAttributes", obtain_sig, &fb_args)
        .unwrap();
    let Value::Obj(fb_ta) = got_fb else {
        panic!("expected fallback TypedArray");
    };
    let fb_layout = vm
        .invoke_instance(fb_ta, "getResourceId", get_res, &res_args)
        .unwrap();
    assert_eq!(fb_layout, Value::Int(fallback_layout as i32));

    let theme_sig = "()Landroid/content/res/Resources$Theme;";
    let got_theme = vm
        .invoke_instance(activity, "getTheme", theme_sig, &[])
        .unwrap();
    let Value::Obj(theme) = got_theme else {
        panic!("expected Theme");
    };
    let apply_sig = "(IZ)V";
    let no_force = [Value::Int(overlay_theme as i32), Value::Int(0)];
    vm.invoke_instance(theme, "applyStyle", apply_sig, &no_force)
        .unwrap();
    let t_ta = vm
        .invoke_instance(theme, "obtainStyledAttributes", obtain_sig, &fb_args)
        .unwrap();
    let Value::Obj(t_ta_obj) = t_ta else {
        panic!("expected Theme TypedArray");
    };
    let flag_no_force = vm
        .invoke_instance(t_ta_obj, "getInt", get_res, &flag_args)
        .unwrap();
    assert_eq!(flag_no_force, Value::Int(1));

    let force = [Value::Int(overlay_theme as i32), Value::Int(1)];
    vm.invoke_instance(theme, "applyStyle", apply_sig, &force)
        .unwrap();
    let t_ta2 = vm
        .invoke_instance(theme, "obtainStyledAttributes", obtain_sig, &fb_args)
        .unwrap();
    let Value::Obj(t_ta2_obj) = t_ta2 else {
        panic!("expected forced Theme TypedArray");
    };
    let flag_force = vm
        .invoke_instance(t_ta2_obj, "getInt", get_res, &flag_args)
        .unwrap();
    assert_eq!(flag_force, Value::Int(2));
    let ctx_ta = vm
        .invoke_instance(activity, "obtainStyledAttributes", obtain_sig, &fb_args)
        .unwrap();
    let Value::Obj(ctx_ta_obj) = ctx_ta else {
        panic!("expected Context TypedArray after applyStyle");
    };
    let ctx_flag = vm
        .invoke_instance(ctx_ta_obj, "getInt", get_res, &flag_args)
        .unwrap();
    assert_eq!(ctx_flag, Value::Int(2));
}
