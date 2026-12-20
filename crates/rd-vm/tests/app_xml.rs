//! Testes de integração M3.2 — LayoutInflater de layout XML real (AXML via
//! rd-apk + Resources/ARSC). APK sintético byte a byte (apkfix) + DEX
//! sintético (DexBuilder) — mesma política dos demais testes.
//!
//! Pipeline exercido (ponta a ponta, pelo dispatch real da VM):
//!   onCreate → Activity.setContentView(I) → resid → @layout/key (ARSC) →
//!   res/layout/key.xml (ZIP) → axml::parse → árvore de views host →
//!   findViewById/touch (android:onClick) → setText (String e resid).

#[macro_use]
mod common;

use common::apkfix::{a, build_apk, build_axml, AxNode, AxVal};
use common::*;
use rd_vm::err::VmExit;
use rd_vm::framework::HostObj;
use rd_vm::value::Value;

pub const ACC_CONSTRUCTOR: u32 = 0x1_0000;

// resids do fixture (pkg 0x7f; types na ordem de inserção do ArscFix:
// 1=layout, 2=string, 3=id)
const LAYOUT_MAIN: i32 = 0x7F01_0000;
const LAYOUT_BAD: i32 = 0x7F01_0001;
const S_HELLO: i32 = 0x7F02_0000;
const S_CLICKED: i32 = 0x7F02_0001;
const S_DIN: i32 = 0x7F02_0002;
const ID_TV: i32 = 0x7F03_0000;
const ID_BTN: i32 = 0x7F03_0001;

/// const vAA, +BBBBBBBB (formato 31i) — resid é 32 bits.
fn op31i(op: u8, reg: u8, lit: i32) -> Vec<u16> {
    vec![
        (op as u16) | ((reg as u16) << 8),
        (lit & 0xFFFF) as u16,
        ((lit >> 16) & 0xFFFF) as u16,
    ]
}

fn register_platform_classes(b: &mut DexBuilder) {
    b.class("Landroid/view/View;", "Ljava/lang/Object;");
    b.class("Landroid/view/ViewGroup;", "Landroid/view/View;");
    b.class("Landroid/widget/TextView;", "Landroid/view/View;");
    b.class("Landroid/widget/Button;", "Landroid/widget/TextView;");
    b.class("Landroid/widget/LinearLayout;", "Landroid/view/ViewGroup;");
    b.class("Landroid/widget/FrameLayout;", "Landroid/view/ViewGroup;");
    b.class("Landroid/os/Bundle;", "Ljava/lang/Object;");
    b.class("Landroid/content/Intent;", "Ljava/lang/Object;");
}

struct XmlRefs {
    activity_init: u16,
    set_content_i: u16,
    find_view: u16,
    tv_set_text_cs: u16,
    tv_set_text_i: u16,
    get_string: u16,
}

fn xml_refs(b: &mut DexBuilder) -> XmlRefs {
    let p_void = b.proto_idx("V", vec![]);
    let p_iv = b.proto_idx("V", vec!["I".to_string()]);
    let p_charseq = b.proto_idx("V", vec!["Ljava/lang/CharSequence;".to_string()]);
    let p_ret_view = b.proto_idx("Landroid/view/View;", vec!["I".to_string()]);
    let p_ret_str = b.proto_idx("Ljava/lang/String;", vec!["I".to_string()]);
    XmlRefs {
        activity_init: b.method_idx("Landroid/app/Activity;", p_void, "<init>"),
        set_content_i: b.method_idx("Landroid/app/Activity;", p_iv, "setContentView"),
        find_view: b.method_idx("Landroid/app/Activity;", p_ret_view, "findViewById"),
        tv_set_text_cs: b.method_idx("Landroid/widget/TextView;", p_charseq, "setText"),
        tv_set_text_i: b.method_idx("Landroid/widget/TextView;", p_iv, "setText"),
        get_string: b.method_idx("Landroid/app/Activity;", p_ret_str, "getString"),
    }
}

/// Layout canônico do fixture: LinearLayout(vertical) { TextView, Button }.
/// TextView com 18sp (attr ignorado no modelo headless — não pode falhar) e
/// 80dp de altura (→ 160px no viewport DENSITY 2.0).
fn main_layout() -> AxNode {
    AxNode::new(
        "LinearLayout",
        vec![
            a(true, "orientation", AxVal::Int(1)),
            a(true, "layout_width", AxVal::Int(-1)), // match_parent
            a(true, "layout_height", AxVal::Int(-1)),
        ],
        vec![
            AxNode::new(
                "TextView",
                vec![
                    a(true, "id", AxVal::Ref(ID_TV as u32)),
                    a(true, "text", AxVal::Ref(S_HELLO as u32)), // @string/hello
                    a(true, "textSize", AxVal::Dim { raw: (18 << 8) | 2 }), // 18sp
                    a(true, "layout_width", AxVal::Int(-1)),
                    a(true, "layout_height", AxVal::Dim { raw: (80 << 8) | 1 }), // 80dp
                ],
                vec![],
            ),
            AxNode::new(
                "Button",
                vec![
                    a(true, "id", AxVal::Ref(ID_BTN as u32)),
                    a(true, "text", AxVal::Str("Clique aqui".into())),
                    a(true, "onClick", AxVal::Str("onBtn".into())),
                    a(true, "layout_width", AxVal::Int(-1)),
                    a(true, "layout_height", AxVal::Int(-2)), // wrap_content → ROW_H
                ],
                vec![],
            ),
        ],
    )
}

/// APK sintético com layout/arsc/manifest (package com.test.xml, Main).
fn build_fixture(layouts: Vec<(&str, AxNode)>) -> Vec<u8> {
    let mut arsc = common::apkfix::ArscFix::new();
    for (name, _) in &layouts {
        arsc.add_layout(name);
    }
    arsc.add_string("hello", "Olá do XML");
    arsc.add_string("clicked", "clicado via XML");
    arsc.add_string("din", "texto dinâmico");
    arsc.add_id("tv");
    arsc.add_id("btn");
    let extras: Vec<(&str, Vec<u8>)> = layouts
        .iter()
        .map(|(name, node)| {
            (
                format!("res/layout/{name}.xml").leak() as &'static str,
                common::apkfix::build_axml(node),
            )
        })
        .collect();
    build_apk("com.test.xml", "LMain;", arsc.build(), extras)
}

// ═════════════════ M3.2 DoD: XML infla e responde a toque ═════════════════

/// App trivial com layout XML: infla via setContentView(R.layout.main),
/// textos resolvem pelo arsc, ids viram @id/nome no dump e o botão com
/// android:onClick dispara o método da activity no toque.
#[test]
fn layout_xml_inflates_and_touch_fires_onclick() {
    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);

    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(1, 1, 1, {
            let mut u = op35c(0x70, 1, refs.activity_init, [0, 0, 0, 0, 0]);
            u.extend(op10x(0x0E));
            u
        })),
    );
    // onCreate(Bundle): setContentView(R.layout.activity_main)
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            // regs=4, ins=2 → this=v2, bundle=v3
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    // onBtn(View): findViewById(R.id.tv).setText("clicado via XML")
    let s_clicked = b.intern("clicado via XML") as u16;
    b.direct(
        main,
        "onBtn",
        "V",
        vec!["Landroid/view/View;"],
        ACC_PUBLIC,
        Some(b.code(5, 2, 2, {
            // this=v3, view=v4; locais v0..v2
            let mut u = op31i(0x14, 1, ID_TV);
            u.extend(op35c(0x6E, 2, refs.find_view, [3, 1, 0, 0, 0]));
            u.extend(op11x(0x0C, 0)); // move-result-object v0
            u.extend(op21c(0x1A, 1, s_clicked));
            u.extend(op35c(0x6E, 2, refs.tv_set_text_cs, [0, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );

    let mut e = engine_of(&b);
    let apk = rd_apk::Apk::from_bytes(apk_bytes).expect("APK sintético parseia");
    e.set_resources(apk);
    e.launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    // árvore inflada: LinearLayout vertical com os dois filhos, bounds do
    // layout mínimo (TextView 160px de altura = 80dp × DENSITY 2.0; Button 48)
    let dump = e.dump_ui();
    assert!(
        dump.contains("android/widget/LinearLayout @id/0 [0,0 720x208] vertical"),
        "dump: {dump}"
    );
    assert!(
        dump.contains("android/widget/TextView @id/tv [0,0 720x160] text=\"Olá do XML\""),
        "dump: {dump}"
    );
    assert!(
        dump.contains("android/widget/Button @id/btn [0,160 720x48] text=\"Clique aqui\""),
        "dump: {dump}"
    );

    // toque no TextView (sem listener/onClick) → nada
    let hit = e.touch_app(10, 10).expect("touch tv");
    assert!(!hit, "TextView sem onClick não aciona nada");

    // toque no botão ([0,160 720x48]) → android:onClick="onBtn" dispara
    let hit = e.touch_app(10, 170).expect("touch btn");
    assert!(hit, "botão deve acionar android:onClick");

    let dump = e.dump_ui();
    assert!(
        dump.contains("text=\"clicado via XML\""),
        "texto mudou: {dump}"
    );
}

#[test]
fn inflation_supports_custom_layout_params_with_noarg_constructor() {
    let layout = AxNode::new(
        "TextView",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-2)),
        ],
        vec![],
    );
    let apk_bytes = build_fixture(vec![("custom_params", layout)]);
    let mut b = DexBuilder::new();
    b.class(
        "Landroidx/viewpager/widget/ViewPager;",
        "Landroid/view/ViewGroup;",
    );
    let params = b.class(
        "Landroidx/viewpager/widget/ViewPager$LayoutParams;",
        "Landroid/view/ViewGroup$LayoutParams;",
    );
    let p_size = b.proto_idx("V", vec!["I".into(), "I".into()]);
    let size_ctor = b.method_idx("Landroid/view/ViewGroup$LayoutParams;", p_size, "<init>");
    let mut code = op11n(0x12, 0, -1);
    code.extend(op11n(0x12, 1, -1));
    code.extend(op35c(0x70, 3, size_ctor, [2, 0, 1, 0, 0]));
    code.extend(op10x(0x0E));
    b.direct(
        params,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 1, 3, code)),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK sintético parseia"));
    let parent = e
        .heap
        .alloc_instance("Landroidx/viewpager/widget/ViewPager;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroidx/viewpager/widget/ViewPager;", parent)
        .unwrap();

    let child =
        rd_vm::inflate::inflate_resource_into(&mut e, LAYOUT_MAIN as u32, Some(parent), false)
            .expect("layout params custom deve inflar");
    let Value::Obj(params) = e.heap.get_field(child, "mLayoutParams").unwrap() else {
        panic!("child must have custom LayoutParams")
    };
    assert_eq!(
        e.heap.class_of(params).unwrap(),
        "Landroidx/viewpager/widget/ViewPager$LayoutParams;"
    );
    assert_eq!(e.heap.get_field(params, "width").unwrap(), Value::Int(-1));
    assert_eq!(e.heap.get_field(params, "height").unwrap(), Value::Int(-2));
}

#[test]
fn navigation_view_inflates_app_namespace_header_layout() {
    const NAVIGATION: u32 = 0x7F01_0000;
    const HEADER: u32 = 0x7F01_0001;
    const TITLE: u32 = 0x7F02_0000;
    const RES_AUTO: &str = "http://schemas.android.com/apk/res-auto";

    let navigation = AxNode::new(
        "com.google.android.material.navigation.NavigationView",
        vec![common::apkfix::a_ns(
            "app",
            RES_AUTO,
            "headerLayout",
            AxVal::Ref(HEADER),
        )],
        vec![],
    );
    let header = AxNode::new(
        "FrameLayout",
        vec![],
        vec![AxNode::new(
            "TextView",
            vec![a(true, "id", AxVal::Ref(TITLE))],
            vec![],
        )],
    );
    let mut arsc = common::apkfix::ArscFix::new();
    let navigation_id = arsc.add_layout_file("navigation");
    let header_id = arsc.add_layout_file("header");
    let title_id = arsc.add_id("header_title");
    let mut zip = common::apkfix::ZipFix::new();
    zip.add(
        "AndroidManifest.xml",
        common::apkfix::build_manifest_axml("com.test.xml", "LMain;"),
    );
    zip.add("resources.arsc", arsc.build());
    zip.add("res/layout/navigation.xml", build_axml(&navigation));
    zip.add("res/layout/header.xml", build_axml(&header));
    let apk = zip.build();
    let layout_bytes = build_axml(&navigation);
    let document = rd_apk::axml::parse(&layout_bytes).expect("AXML parseia");
    assert_eq!(document.root.attrs[0].ns.as_deref(), Some(RES_AUTO));
    assert_eq!(document.root.attrs[0].raw, None);
    assert_eq!(
        document.root.attrs[0].value,
        rd_apk::axml::AttrValue::Reference(header_id)
    );
    assert_eq!(navigation_id, NAVIGATION);
    assert_eq!(title_id, TITLE);
    for (initialize_presenter, initialize_header, attach_header, dex_accessor) in [
        (false, false, false, false),
        (true, false, false, false),
        (true, true, false, false),
        (true, true, true, false),
        (true, true, true, true),
    ] {
        let mut dex = DexBuilder::new();
        let navigation_desc = "Lcom/google/android/material/navigation/NavigationView;";
        let presenter_desc = "Lcom/google/android/material/internal/NavigationMenuPresenter;";
        let linear_layout_desc = "Landroid/widget/LinearLayout;";
        let view_desc = "Landroid/view/View;";
        let navigation_class = dex.class(navigation_desc, "Landroid/widget/FrameLayout;");
        let presenter_class = dex.class(presenter_desc, "Ljava/lang/Object;");
        dex.instance_field(navigation_class, "presenter", presenter_desc);
        dex.instance_field(navigation_class, "initialHeaderLayout", linear_layout_desc);
        dex.instance_field(presenter_class, "headerLayout", linear_layout_desc);
        dex.direct(
            presenter_class,
            "<init>",
            "V",
            vec![],
            ACC_PUBLIC | ACC_CONSTRUCTOR,
            Some(dex.code(1, 1, 0, op10x(0x0E))),
        );
        let presenter_init_proto = dex.proto_idx("V", vec![]);
        let presenter_init = dex.method_idx(presenter_desc, presenter_init_proto, "<init>");
        let context_init_proto = dex.proto_idx("V", vec!["Landroid/content/Context;".into()]);
        let linear_layout_init = dex.method_idx(linear_layout_desc, context_init_proto, "<init>");
        let frame_layout_desc = "Landroid/widget/FrameLayout;";
        let frame_layout_init = dex.method_idx(frame_layout_desc, context_init_proto, "<init>");
        let add_view_proto = dex.proto_idx("V", vec![view_desc.into()]);
        let add_view = dex.method_idx("Landroid/view/ViewGroup;", add_view_proto, "addView");
        let navigation_presenter_field =
            dex.field_idx(navigation_desc, presenter_desc, "presenter");
        let initial_header_field =
            dex.field_idx(navigation_desc, linear_layout_desc, "initialHeaderLayout");
        let presenter_header_field =
            dex.field_idx(presenter_desc, linear_layout_desc, "headerLayout");
        let mut constructor = Vec::new();
        if initialize_presenter {
            constructor.extend(op21c(0x22, 0, dex.type_idx(presenter_desc)));
            constructor.extend(op35c(0x70, 1, presenter_init, [0, 0, 0, 0, 0]));
            constructor.extend(op22c(0x5B, 0, 2, navigation_presenter_field));
        }
        if initialize_header {
            constructor.extend(op21c(0x22, 1, dex.type_idx(linear_layout_desc)));
            constructor.extend(op35c(0x70, 2, linear_layout_init, [1, 3, 0, 0, 0]));
            constructor.extend(op22c(0x5B, 1, 0, presenter_header_field));
            constructor.extend(op22c(0x5B, 1, 2, initial_header_field));
        }
        if attach_header {
            constructor.extend(op21c(0x22, 0, dex.type_idx(frame_layout_desc)));
            constructor.extend(op35c(0x70, 2, frame_layout_init, [0, 3, 0, 0, 0]));
            constructor.extend(op35c(0x6E, 2, add_view, [0, 1, 0, 0, 0]));
            constructor.extend(op35c(0x6E, 2, add_view, [2, 0, 0, 0, 0]));
        }
        constructor.extend(op10x(0x0E));
        dex.direct(
            navigation_class,
            "<init>",
            "V",
            vec!["Landroid/content/Context;"],
            ACC_PUBLIC | ACC_CONSTRUCTOR,
            Some(dex.code(4, 2, 2, constructor)),
        );
        let header_view_proto = dex.proto_idx(view_desc, vec!["I".into()]);
        let header_view = dex.method_idx(navigation_desc, header_view_proto, "getHeaderView");
        let child_count_proto = dex.proto_idx("I", vec![]);
        let child_count = dex.method_idx(
            "Landroid/view/ViewGroup;",
            child_count_proto,
            "getChildCount",
        );
        let mut header_count_code = op22c(0x54, 0, 2, navigation_presenter_field);
        header_count_code.extend(op22c(0x54, 0, 0, presenter_header_field));
        header_count_code.extend(op35c(0x6E, 1, child_count, [0, 0, 0, 0, 0]));
        header_count_code.extend(op11x(0x0A, 0));
        header_count_code.extend(op11x(0x0F, 0));
        if dex_accessor {
            let mut getter = op11n(0x12, 0, 0);
            getter.extend(op11x(0x11, 0));
            dex.r#virtual(
                navigation_class,
                "getHeaderView",
                view_desc,
                vec!["I"],
                ACC_PUBLIC,
                Some(dex.code(2, 2, 0, getter)),
            );
        }
        dex.r#virtual(
            navigation_class,
            "getHeaderCount",
            "I",
            vec![],
            ACC_PUBLIC,
            Some(dex.code(3, 1, 1, header_count_code)),
        );
        let child_at_proto = dex.proto_idx(view_desc, vec!["I".into()]);
        let child_at = dex.method_idx("Landroid/view/ViewGroup;", child_at_proto, "getChildAt");
        let mut probe_code = op22c(0x54, 0, 2, navigation_presenter_field);
        probe_code.extend(op22c(0x54, 0, 0, presenter_header_field));
        probe_code.extend(op35c(0x6E, 2, child_at, [0, 3, 0, 0, 0]));
        probe_code.extend(op11x(0x0C, 0));
        probe_code.extend(op11x(0x11, 0));
        dex.r#virtual(
            navigation_class,
            "probeHeader",
            view_desc,
            vec!["I"],
            ACC_PUBLIC,
            Some(dex.code(4, 2, 2, probe_code)),
        );
        let mut accessor_probe = op35c(0x6E, 2, header_view, [0, 1, 0, 0, 0]);
        accessor_probe.extend(op11x(0x0C, 0));
        accessor_probe.extend(op11x(0x11, 0));
        dex.r#virtual(
            navigation_class,
            "probeAccessor",
            view_desc,
            vec!["I"],
            ACC_PUBLIC,
            Some(dex.code(2, 2, 2, accessor_probe)),
        );
        let mut vm = engine_of(&dex);
        vm.fw.current_activity = Some(
            vm.heap
                .alloc_instance("Landroid/app/Activity;".into(), vec![])
                .expect("alloca Activity para a inflação"),
        );
        vm.set_resources(rd_apk::Apk::from_bytes(apk.clone()).expect("APK sintético parseia"));
        let view = rd_vm::inflate::inflate_resource(&mut vm, NAVIGATION)
            .expect("NavigationView infla app:headerLayout");
        assert_eq!(
            vm.invoke_instance(view, "getHeaderCount", "()I", &[])
                .unwrap(),
            Value::Int(1)
        );
        let Value::Obj(header) = vm
            .invoke_instance(
                view,
                "probeHeader",
                "(I)Landroid/view/View;",
                &[Value::Int(0)],
            )
            .unwrap()
        else {
            panic!("DEX field access must return the inflated header")
        };
        assert_eq!(
            vm.heap.class_of(header).unwrap(),
            "Landroid/widget/FrameLayout;"
        );
        for method in ["getHeaderView", "probeAccessor"] {
            assert_eq!(
                vm.invoke_instance(view, method, "(I)Landroid/view/View;", &[Value::Int(0)])
                    .unwrap()
                    .as_ref()
                    .unwrap(),
                if dex_accessor { None } else { Some(header) }
            );
        }
        for index in [-1, 1] {
            for method in ["getHeaderView", "probeHeader", "probeAccessor"] {
                assert_eq!(
                    vm.invoke_instance(
                        view,
                        method,
                        "(I)Landroid/view/View;",
                        &[Value::Int(index)]
                    )
                    .unwrap()
                    .as_ref()
                    .unwrap(),
                    None
                );
            }
        }
        let Some(HostObj::View { children, .. }) = vm.fw.get(header) else {
            panic!("NavigationView header must have host view state")
        };
        assert_eq!(children.len(), 1);
        let title = children[0];
        assert!(matches!(
            vm.fw.get(title),
            Some(HostObj::View { id, .. }) if *id == TITLE as i32
        ));
        assert_eq!(
            vm.invoke_instance(
                header,
                "findViewById",
                "(I)Landroid/view/View;",
                &[Value::Int(TITLE as i32)],
            )
            .unwrap(),
            Value::Obj(title)
        );
        assert!(matches!(
            vm.invoke_instance(
                header,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[]
            ),
            Ok(Value::Obj(_))
        ));
        let Value::Obj(presenter) = vm.heap.get_field(view, "presenter").unwrap() else {
            panic!("NavigationView must retain its presenter")
        };
        let Value::Obj(header_layout) = vm.heap.get_field(presenter, "headerLayout").unwrap()
        else {
            panic!("NavigationView presenter must retain its header layout")
        };
        assert!(matches!(
            vm.fw.get(header_layout),
            Some(HostObj::View { children, .. })
                if children.len() == 1 && children[0] == header
        ));
        assert!(matches!(
            vm.fw.get(header),
            Some(HostObj::View { parent: Some(parent), .. }) if *parent == header_layout
        ));
        if initialize_header {
            assert_eq!(
                vm.heap.get_field(view, "initialHeaderLayout").unwrap(),
                Value::Obj(header_layout)
            );
        }
        let Some(HostObj::View { children, .. }) = vm.fw.get(view) else {
            panic!("NavigationView must have host view state")
        };
        assert_eq!(children.len(), 1);
        let container_parent = children[0];
        if attach_header {
            assert_ne!(container_parent, header_layout);
            assert!(matches!(
                vm.fw.get(container_parent),
                Some(HostObj::View { children, .. })
                    if children.as_slice() == [header_layout]
            ));
        } else {
            assert_eq!(container_parent, header_layout);
        }
        let Value::Obj(title) = vm
            .invoke_instance(
                view,
                "findViewById",
                "(I)Landroid/view/View;",
                &[Value::Int(TITLE as i32)],
            )
            .unwrap()
        else {
            panic!("NavigationView must expose its header subtree to findViewById")
        };
        assert!(matches!(
            vm.fw.get(title),
            Some(HostObj::View { id, .. }) if *id == TITLE as i32
        ));
    }
}

#[test]
fn checked_textview_shorthand_inflates_as_a_host_textview() {
    let layout = AxNode::new("CheckedTextView", vec![], vec![]);
    let apk_bytes = build_fixture(vec![("checked", layout)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK sintético parseia"));

    let view = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_MAIN as u32)
        .expect("<CheckedTextView> deve inflar");
    assert_eq!(
        vm.heap.class_of(view).unwrap(),
        "Landroid/widget/CheckedTextView;"
    );
    assert!(matches!(vm.fw.get(view), Some(HostObj::View { .. })));
    assert!(vm.cp.is_subtype(
        "Landroid/widget/CheckedTextView;",
        "Landroid/widget/TextView;"
    ));
}

#[test]
fn layout_text_resolves_public_android_strings_and_rejects_unknown_ids() {
    let button = |resid| AxNode::new("Button", vec![a(true, "text", AxVal::Ref(resid))], vec![]);
    let bytes = build_fixture(vec![
        ("main", button(0x0104_000a)),
        ("unknown_text", button(0x0104_ffff)),
    ]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let view = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_MAIN as u32).unwrap();
    assert!(matches!(vm.fw.get(view), Some(HostObj::View { text, .. }) if text == "OK"));

    let cancel = [Value::Int(0x0104_0000)];
    vm.invoke_instance(view, "setText", "(I)V", &cancel)
        .unwrap();
    assert!(matches!(vm.fw.get(view), Some(HostObj::View { text, .. }) if text == "Cancel"));

    let error = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_BAD as u32).unwrap_err();
    let VmExit::Error(error) = error else {
        panic!("expected an unresolved resource error, got {error:?}");
    };
    assert_eq!(error.code, "RESOURCE_NOT_FOUND");
    assert!(error.cause.contains("0x0104ffff"));
    assert_eq!(vm.resolve_string(S_HELLO as u32).unwrap(), "Olá do XML");
}

#[test]
fn alert_create_resolves_resource_labels_and_reuses_buttons_after_dismiss() {
    const BUILDER: &str = "Landroid/app/AlertDialog$Builder;";
    const GET: &str = "(I)Landroid/widget/Button;";
    let bytes = build_fixture(vec![("main", main_layout())]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let b = vm.heap.alloc_instance(BUILDER.into(), vec![]).unwrap();
    let msg = format!("(I){BUILDER}");
    let text = [Value::Int(S_HELLO)];
    vm.invoke_instance(b, "setMessage", &msg, &text).unwrap();
    let click = "Landroid/content/DialogInterface$OnClickListener;";
    let sig = format!("(I{click}){BUILDER}");
    let args = [Value::Int(S_CLICKED), Value::Int(0)];
    let set = "setNeutralButton";
    vm.invoke_instance(b, set, &sig, &args).unwrap();
    let create = "()Landroid/app/AlertDialog;";
    let result = vm.invoke_instance(b, "create", create, &[]).unwrap();
    let d = result.as_ref().unwrap().unwrap();
    let neutral = [Value::Int(-3)];
    let before = vm.invoke_instance(d, "getButton", GET, &neutral).unwrap();
    assert_eq!(before, Value::Null);
    vm.invoke_instance(d, "show", "()V", &[]).unwrap();
    let first = vm.invoke_instance(d, "getButton", GET, &neutral).unwrap();
    let button = first.as_ref().unwrap().unwrap();
    let state = vm.m8_dialog(d).unwrap();
    assert_eq!(state.message.as_deref(), Some("Olá do XML"));
    assert!(state.showing && state.cancelable);
    let label = "()Ljava/lang/CharSequence;";
    let value = vm.invoke_instance(button, "getText", label, &[]).unwrap();
    let id = value.as_ref().unwrap().unwrap();
    assert_eq!(vm.heap.as_str(id).unwrap(), "clicado via XML");
    let invalid = [Value::Int(42)];
    let missing = vm.invoke_instance(d, "getButton", GET, &invalid);
    assert_eq!(missing.unwrap(), Value::Null);
    vm.invoke_instance(d, "onBackPressed", "()V", &[]).unwrap();
    assert!(!vm.m8_dialog(d).unwrap().showing);
    vm.invoke_instance(d, "show", "()V", &[]).unwrap();
    let second = vm.invoke_instance(d, "getButton", GET, &neutral);
    assert_eq!(second.unwrap(), first);
    let hit = vm.invoke_instance(button, "performClick", "()Z", &[]);
    assert_eq!(hit.unwrap(), Value::Int(1));
    assert!(!vm.m8_dialog(d).unwrap().showing);
}

#[test]
fn image_button_inflates_with_a_bounded_target_and_respects_clickable() {
    let normal = AxNode::new("ImageButton", vec![], vec![]);
    let attrs = vec![a(true, "clickable", AxVal::Bool(false))];
    let inert = AxNode::new("ImageButton", attrs, vec![]);
    let bytes = build_fixture(vec![("normal", normal), ("inert", inert)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    for (id, expected) in [(LAYOUT_MAIN, 1), (LAYOUT_BAD, 0)] {
        let v = rd_vm::inflate::inflate_resource(&mut vm, id as u32).unwrap();
        let class = vm.heap.class_of(v).unwrap();
        assert_eq!(class, "Landroid/widget/ImageButton;");
        assert!(vm.cp.is_subtype(class, "Landroid/widget/ImageView;"));
        let state = vm.invoke_instance(v, "isClickable", "()Z", &[]).unwrap();
        assert_eq!(state, Value::Int(expected));
        let specs = [Value::Int(i32::MIN | 720), Value::Int(0x4000_0020)];
        vm.invoke_instance(v, "measure", "(II)V", &specs).unwrap();
        let width = vm.invoke_instance(v, "getMeasuredWidth", "()I", &[]);
        let height = vm.invoke_instance(v, "getMeasuredHeight", "()I", &[]);
        assert_eq!(width.unwrap(), Value::Int(rd_vm::framework::ROW_H));
        assert_eq!(height.unwrap(), Value::Int(32));
    }
}

#[test]
fn checkbox_shorthand_inflates_with_checked_and_clickable_state() {
    let layout = AxNode::new(
        "CheckBox",
        vec![a(true, "checked", AxVal::Bool(true))],
        vec![],
    );
    let bytes = build_fixture(vec![("checkbox", layout)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let view = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_MAIN as u32).unwrap();
    let class = vm.heap.class_of(view).unwrap();
    assert_eq!(class, "Landroid/widget/CheckBox;");
    assert!(vm.cp.is_subtype(class, "Landroid/widget/Button;"));
    assert!(vm.cp.is_subtype(class, "Landroid/widget/Checkable;"));
    for getter in ["isChecked", "isClickable"] {
        let state = vm.invoke_instance(view, getter, "()Z", &[]).unwrap();
        assert_eq!(state, Value::Int(1));
    }
    let hit = vm.invoke_instance(view, "performClick", "()Z", &[]);
    assert_eq!(hit.unwrap(), Value::Int(0)); // No OnClickListener, but still a toggle.
    let state = vm.invoke_instance(view, "isChecked", "()Z", &[]).unwrap();
    assert_eq!(state, Value::Int(0));
}

#[test]
fn seek_bar_inflates_with_progress_hierarchy_padding_and_bounded_measurement() {
    let bar = AxNode::new(
        "SeekBar",
        vec![
            a(true, "id", AxVal::Ref(ID_TV as u32)),
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-2)),
            a(true, "padding", AxVal::Dim { raw: 0x1801 }),
        ],
        vec![],
    );
    let root = AxNode::new("FrameLayout", vec![], vec![bar]);
    let bytes = build_fixture(vec![("camera", root)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let activity = vm.new_instance("Landroid/app/Activity;").unwrap();
    vm.fw.current_activity = Some(activity);
    let layout = [Value::Int(LAYOUT_MAIN)];
    vm.invoke_instance(activity, "setContentView", "(I)V", &layout)
        .unwrap();
    let find = "(I)Landroid/view/View;";
    let id = [Value::Int(ID_TV)];
    let view = vm.invoke_instance(activity, "findViewById", find, &id);
    let bar = view.unwrap().as_ref().unwrap().unwrap();
    let class = vm.heap.class_of(bar).unwrap();
    assert_eq!(class, "Landroid/widget/SeekBar;");
    assert!(vm.cp.is_subtype(class, "Landroid/widget/AbsSeekBar;"));
    assert!(vm.cp.is_subtype(class, "Landroid/widget/ProgressBar;"));
    assert!(vm.cp.is_subtype(class, "Landroid/view/View;"));
    assert!(!vm.cp.is_subtype(class, "Landroid/view/ViewGroup;"));
    let specs = [Value::Int(0x4000_0000 | 720), Value::Int(i32::MIN | 1440)];
    let measure = vm.invoke_instance(bar, "measure", "(II)V", &specs);
    measure.unwrap();
    for (name, expected) in [
        ("getMin", 0),
        ("getMax", 100),
        ("getProgress", 0),
        ("getPaddingLeft", 48),
        ("getPaddingRight", 48),
        ("getMeasuredWidth", 720),
        ("getMeasuredHeight", rd_vm::framework::ROW_H + 96),
        ("getHeight", rd_vm::framework::ROW_H + 96),
    ] {
        let result = vm.invoke_instance(bar, name, "()I", &[]).unwrap();
        assert_eq!(result, Value::Int(expected), "{name}");
    }
    let (w, _) = vm.viewport_px();
    assert!(vm.touch_app(w / 2, 12).unwrap());
    let progress = vm.invoke_instance(bar, "getProgress", "()I", &[]);
    assert_eq!(progress.unwrap(), Value::Int(50));
    vm.swipe_app(w / 2, 12, w - 1, 12, 160).unwrap();
    let progress = vm.invoke_instance(bar, "getProgress", "()I", &[]);
    assert_eq!(progress.unwrap(), Value::Int(100));
}

#[test]
fn seek_bar_resolves_integer_ranges_before_clamping_and_rejects_wrong_types() {
    let small = AxNode::new(
        "SeekBar",
        vec![
            a(true, "max", AxVal::Int(4)),
            a(true, "progress", AxVal::Int(2)),
        ],
        vec![],
    );
    let wide = AxNode::new(
        "android.widget.SeekBar",
        vec![
            a(true, "progress", AxVal::Int(170)),
            a(true, "min", AxVal::Int(120)),
            a(true, "max", AxVal::Ref(0x010e_0000)),
        ],
        vec![],
    );
    let bytes = build_fixture(vec![("small", small), ("wide", wide)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    for (id, min, max, initial) in [(LAYOUT_MAIN, 0, 4, 2), (LAYOUT_BAD, 120, 200, 170)] {
        let bar = rd_vm::inflate::inflate_resource(&mut vm, id as u32).unwrap();
        let get = |vm: &mut rd_vm::Engine, name: &str| {
            let result = vm.invoke_instance(bar, name, "()I", &[]);
            result.unwrap()
        };
        assert_eq!(get(&mut vm, "getMin"), Value::Int(min));
        assert_eq!(get(&mut vm, "getMax"), Value::Int(max));
        assert_eq!(get(&mut vm, "getProgress"), Value::Int(initial));
        for (name, input, expected) in [
            ("setProgress", i32::MIN, min),
            ("setProgress", i32::MAX, max),
            ("setMax", initial, initial),
            ("setMin", i32::MAX, initial),
            ("setMax", i32::MIN, initial),
        ] {
            let args = [Value::Int(input)];
            vm.invoke_instance(bar, name, "(I)V", &args).unwrap();
            assert_eq!(get(&mut vm, "getProgress"), Value::Int(expected));
        }
        assert_eq!(get(&mut vm, "getMin"), Value::Int(initial));
        assert_eq!(get(&mut vm, "getMax"), Value::Int(initial));
    }
    let attrs = vec![a(true, "max", AxVal::Ref(S_HELLO as u32))];
    let invalid = AxNode::new("SeekBar", attrs, vec![]);
    let bytes = build_fixture(vec![("invalid", invalid)]);
    let mut vm = engine_of(&DexBuilder::new());
    vm.set_resources(rd_apk::Apk::from_bytes(bytes).unwrap());
    let err = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_MAIN as u32).unwrap_err();
    assert!(matches!(err, VmExit::Error(e) if e.code == "INFLATE" && e.cause.contains("max")));
}

#[test]
fn scroll_progress_and_radio_shorthands_inflate_as_host_views() {
    let radio_group = AxNode::new(
        "RadioGroup",
        vec![],
        vec![AxNode::new("RadioButton", vec![], vec![])],
    );
    let layout = AxNode::new(
        "ScrollView",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-1)),
        ],
        vec![
            AxNode::new("TextView", vec![], vec![]),
            AxNode::new("ProgressBar", vec![], vec![]),
            radio_group,
        ],
    );
    let apk_bytes = build_fixture(vec![("scroll", layout)]);
    let mut e = engine_of(&DexBuilder::new());
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK sintético parseia"));

    let root = rd_vm::inflate::inflate_resource(&mut e, LAYOUT_MAIN as u32)
        .expect("<ScrollView> deve inflar");
    assert_eq!(
        e.heap.class_of(root).unwrap(),
        "Landroid/widget/ScrollView;"
    );
    let children = match e.fw.get(root) {
        Some(HostObj::View { children, .. }) => children,
        other => panic!("ScrollView deve usar o modelo host ViewGroup: {other:?}"),
    };
    assert_eq!(children.len(), 3);
    assert_eq!(
        e.heap.class_of(children[0]).unwrap(),
        "Landroid/widget/TextView;"
    );
    assert_eq!(
        e.heap.class_of(children[1]).unwrap(),
        "Landroid/widget/ProgressBar;"
    );
    let radio_group = children[2];
    assert_eq!(
        e.heap.class_of(radio_group).unwrap(),
        "Landroid/widget/RadioGroup;"
    );
    let radio_buttons = match e.fw.get(radio_group) {
        Some(HostObj::View { children, .. }) => children,
        other => panic!("RadioGroup deve usar o modelo host LinearLayout: {other:?}"),
    };
    assert_eq!(radio_buttons.len(), 1);
    assert_eq!(
        e.heap.class_of(radio_buttons[0]).unwrap(),
        "Landroid/widget/RadioButton;"
    );
}

#[test]
fn relative_layout_remeasures_after_dex_moves_the_anchor_to_the_other_edge() {
    const LP: &str = "Landroid/widget/RelativeLayout$LayoutParams;";
    const VIEW: &str = "Landroid/view/View;";
    const BASE: &str = "Landroid/view/ViewGroup$LayoutParams;";
    const PROBE: &str = "LRelativeProbe;";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    let p = b.proto_idx(BASE, vec![]);
    let get = b.method_idx(VIEW, p, "getLayoutParams");
    let p = b.proto_idx("V", vec![BASE.into()]);
    let set = b.method_idx(VIEW, p, "setLayoutParams");
    let p = b.proto_idx("V", vec!["I".into()]);
    let remove = b.method_idx(LP, p, "removeRule");
    let align = b.method_idx(LP, p, "addRule");
    let p = b.proto_idx("V", vec!["I".into(), "I".into()]);
    let anchor = b.method_idx(LP, p, "addRule");
    let lp_type = b.type_idx(LP);
    let moves = [("down", 10, 12, 3, 2), ("up", 12, 10, 2, 3)];
    for (name, old, new, old_side, new_side) in moves {
        let mut code = op35c(0x6e, 1, get, [3, 0, 0, 0, 0]);
        code.extend(op11x(0x0c, 0));
        code.extend(op21c(0x1f, 0, lp_type));
        code.extend(op21s(0x13, 1, old));
        code.extend(op35c(0x6e, 2, remove, [0, 1, 0, 0, 0]));
        code.extend(op21s(0x13, 1, new));
        code.extend(op35c(0x6e, 2, align, [0, 1, 0, 0, 0]));
        code.extend(op35c(0x6e, 2, set, [3, 0, 0, 0, 0]));
        code.extend(op35c(0x6e, 1, get, [4, 0, 0, 0, 0]));
        code.extend(op11x(0x0c, 0));
        code.extend(op21c(0x1f, 0, lp_type));
        code.extend(op11n(0x12, 1, old_side));
        code.extend(op35c(0x6e, 2, remove, [0, 1, 0, 0, 0]));
        code.extend(op11n(0x12, 1, new_side));
        code.extend(op31i(0x14, 2, ID_TV));
        code.extend(op35c(0x6e, 3, anchor, [0, 1, 2, 0, 0]));
        code.extend(op35c(0x6e, 2, set, [4, 0, 0, 0, 0]));
        code.extend(op10x(0x0e));
        b.direct(
            probe,
            name,
            "V",
            vec![VIEW, VIEW],
            ACC_PUBLIC | ACC_STATIC,
            Some(b.code(5, 2, 3, code)),
        );
    }
    for reverse in [false, true] {
        let tabs = AxNode::new(
            "TextView",
            vec![
                a(true, "id", AxVal::Ref(ID_TV as u32)),
                a(true, "text", AxVal::Str("Tabs".into())),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-2)),
                a(true, "layout_alignParentTop", AxVal::Bool(true)),
            ],
            vec![],
        );
        let page = AxNode::new(
            "View",
            vec![
                a(true, "id", AxVal::Ref(ID_BTN as u32)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-1)),
                a(true, "layout_below", AxVal::Ref(ID_TV as u32)),
            ],
            vec![],
        );
        let mut rows = vec![tabs, page];
        if reverse {
            rows.reverse();
        }
        let root = AxNode::new("RelativeLayout", vec![], rows);
        let apk = build_fixture(vec![("tabs", root)]);
        let mut vm = engine_of(&b);
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let class = "Landroid/app/Activity;";
        let activity = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
        vm.attach_host_state(class, activity).unwrap();
        vm.fw.current_activity = Some(activity);
        let layout = [Value::Int(LAYOUT_MAIN)];
        let install = "setContentView";
        let call = vm.invoke_instance(activity, install, "(I)V", &layout);
        call.unwrap();
        let find = "(I)Landroid/view/View;";
        let [tabs, page] = [ID_TV, ID_BTN].map(|id| {
            let args = [Value::Int(id)];
            let value = vm.invoke_instance(activity, "findViewById", find, &args);
            value.unwrap().as_ref().unwrap().unwrap()
        });
        let params = |vm: &rd_vm::Engine, v| {
            let p = vm.heap.get_field(v, "mLayoutParams").unwrap();
            p.as_ref().unwrap().unwrap()
        };
        let lp = params(&vm, tabs);
        assert_eq!(vm.heap.class_of(lp).unwrap(), LP);
        let args = [Value::Obj(tabs), Value::Obj(page)];
        let sig = format!("({VIEW}{VIEW})V");
        let (w, h) = vm.viewport_px();
        let row = rd_vm::framework::ROW_H;
        let positions = [("", 0, row), ("down", h - row, 0), ("up", 0, row)];
        for (method, ty, py) in positions {
            if !method.is_empty() {
                vm.invoke_static(PROBE, method, &sig, &args).unwrap();
            }
            vm.ensure_laid_out().unwrap();
            let tree = vm.view_tree().unwrap();
            let tab = &tree.children[usize::from(reverse)];
            let pager = &tree.children[usize::from(!reverse)];
            assert_eq!(tab.bounds, (0, ty, w, row));
            assert_eq!(pager.bounds, (0, py, w, h - row));
            assert_eq!(vm.view_at_point(5, ty + 1).unwrap().text, "Tabs");
            assert_eq!(params(&vm, tabs), lp);
        }
        let cycle = [Value::Int(3), Value::Int(ID_BTN)];
        vm.invoke_instance(lp, "addRule", "(II)V", &cycle).unwrap();
        let update = format!("({BASE})V");
        let param = [Value::Obj(lp)];
        let apply = "setLayoutParams";
        vm.invoke_instance(tabs, apply, &update, &param).unwrap();
        let err = vm.ensure_laid_out();
        let illegal = "Ljava/lang/IllegalStateException;";
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == illegal));
    }
}

#[test]
fn inflater_preserves_linear_layout_child_weights() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    let layout = AxNode::new(
        "LinearLayout",
        vec![
            a(true, "orientation", AxVal::Int(0)),
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-2)),
        ],
        [1, 2]
            .into_iter()
            .map(|weight| {
                AxNode::new(
                    "TextView",
                    vec![
                        a(true, "layout_width", AxVal::Int(0)),
                        a(true, "layout_height", AxVal::Int(-1)),
                        a(true, "layout_weight", AxVal::Int(weight)),
                    ],
                    vec![],
                )
            })
            .collect(),
    );
    let apk_bytes = build_fixture(vec![("activity_main", layout)]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));
    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();
    let root = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        "(ILandroid/view/ViewGroup;)Landroid/view/View;",
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Null],
    )
    .unwrap()
    .unwrap()
    .as_ref()
    .unwrap()
    .unwrap();
    let children = match e.fw.get(root).unwrap() {
        HostObj::View { children, .. } => children,
        other => panic!("expected LinearLayout host view, got {other:?}"),
    };
    let weights: Vec<_> = children
        .iter()
        .map(|child| {
            let Value::Obj(params) = e.heap.get_field(*child, "mLayoutParams").unwrap() else {
                panic!("inflated child must retain layout params")
            };
            match e.heap.get_field(params, "weight").unwrap() {
                Value::Float(weight) => weight,
                other => panic!("weight must be stored as float, got {other:?}"),
            }
        })
        .collect();
    assert_eq!(weights, vec![1.0, 2.0]);
}

/// LayoutInflater.inflate(resource, root) infla o layout do APK, mantém a
/// árvore host e respeita a semântica do overload explícito attachToRoot.
#[test]
fn layout_inflater_inflate_resource_attaches_only_when_requested() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    const INFLATE_ROOT: &str = "(ILandroid/view/ViewGroup;)Landroid/view/View;";
    const INFLATE_ATTACH: &str = "(ILandroid/view/ViewGroup;Z)Landroid/view/View;";

    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));

    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();
    let detached = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE_ROOT,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Null],
    )
    .unwrap()
    .unwrap()
    .as_ref()
    .unwrap()
    .unwrap();
    assert_eq!(
        e.heap.class_of(detached).unwrap(),
        "Landroid/widget/LinearLayout;"
    );
    assert!(
        matches!(e.fw.get(detached), Some(HostObj::View { children, .. }) if children.len() == 2)
    );

    let parent = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout;".to_string(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/FrameLayout;", parent)
        .unwrap();
    assert_eq!(
        call_instance_intrinsic(
            &mut e,
            LI,
            "inflate",
            INFLATE_ROOT,
            inflater,
            &[Value::Int(LAYOUT_MAIN), Value::Obj(parent)],
        )
        .unwrap(),
        Some(Value::Obj(parent)),
        "two-argument overload attaches and returns the supplied root"
    );
    let first_inflated = match e.fw.get(parent).unwrap() {
        HostObj::View { children, .. } => children[0],
        _ => panic!("expected host ViewGroup"),
    };
    assert!(
        matches!(e.fw.get(first_inflated), Some(HostObj::View { children, .. }) if children.len() == 2)
    );

    let returned = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE_ATTACH,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Obj(parent), Value::Int(0)],
    )
    .unwrap()
    .unwrap()
    .as_ref()
    .unwrap()
    .unwrap();
    assert_ne!(returned, parent, "attachToRoot=false returns the new tree");
    assert!(
        matches!(e.fw.get(parent), Some(HostObj::View { children, .. }) if children.len() == 1)
    );

    assert_eq!(
        call_instance_intrinsic(
            &mut e,
            LI,
            "inflate",
            INFLATE_ATTACH,
            inflater,
            &[Value::Int(LAYOUT_MAIN), Value::Obj(parent), Value::Int(1)],
        )
        .unwrap(),
        Some(Value::Obj(parent)),
        "attachToRoot=true attaches and returns the supplied root"
    );
    assert!(
        matches!(e.fw.get(parent), Some(HostObj::View { children, .. }) if children.len() == 2)
    );
}

/// `<include>` é expandido; roots `<merge>` são anexados diretamente ao
/// ViewGroup, sem criar uma view artificial para a tag de inclusão.
#[test]
fn layout_inflater_expands_include_and_merge_roots() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    const INFLATE_ROOT: &str = "(ILandroid/view/ViewGroup;)Landroid/view/View;";
    const INFLATE_ATTACH: &str = "(ILandroid/view/ViewGroup;Z)Landroid/view/View;";
    const LAYOUT_INCLUDED: i32 = 0x7F01_0001;
    const LAYOUT_ROOT_MERGE: i32 = 0x7F01_0002;

    let include = AxNode::new(
        "include",
        vec![a(false, "layout", AxVal::Ref(LAYOUT_INCLUDED as u32))],
        vec![],
    );
    let host_layout = AxNode::new("FrameLayout", vec![], vec![include]);
    let included_merge = AxNode::new(
        "merge",
        vec![],
        vec![
            AxNode::new("TextView", vec![], vec![]),
            AxNode::new("Button", vec![], vec![]),
        ],
    );
    let root_merge = AxNode::new(
        "merge",
        vec![],
        vec![
            AxNode::new("TextView", vec![], vec![]),
            AxNode::new("Button", vec![], vec![]),
        ],
    );
    let apk_bytes = build_fixture(vec![
        ("activity_main", host_layout),
        ("included", included_merge),
        ("root_merge", root_merge),
    ]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));
    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();

    let inflated = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE_ROOT,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Null],
    )
    .unwrap()
    .unwrap()
    .as_ref()
    .unwrap()
    .unwrap();
    let included_children = match e.fw.get(inflated).unwrap() {
        HostObj::View { children, .. } => children.clone(),
        _ => panic!("expected included host ViewGroup"),
    };
    assert_eq!(included_children.len(), 2);
    assert_eq!(
        e.heap.class_of(included_children[0]).unwrap(),
        "Landroid/widget/TextView;"
    );
    assert_eq!(
        e.heap.class_of(included_children[1]).unwrap(),
        "Landroid/widget/Button;"
    );

    let parent = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout;".to_string(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/widget/FrameLayout;", parent)
        .unwrap();
    assert_eq!(
        call_instance_intrinsic(
            &mut e,
            LI,
            "inflate",
            INFLATE_ATTACH,
            inflater,
            &[
                Value::Int(LAYOUT_ROOT_MERGE),
                Value::Obj(parent),
                Value::Int(1),
            ],
        )
        .unwrap(),
        Some(Value::Obj(parent))
    );
    assert!(
        matches!(e.fw.get(parent), Some(HostObj::View { children, .. }) if children.len() == 2)
    );
}

/// Sem Resources injetadas (Engine::new direto), setContentView(I) responde
/// RESOURCES_MISSING tipado — nunca silencioso, nunca pânico.
#[test]
fn set_content_view_resid_without_resources_is_typed_error() {
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b); // SEM set_resources
    let err = e
        .launch_app("LMain;", "com.test.xml", Vec::new())
        .expect_err("deve falhar tipado");
    match err {
        VmExit::Error(rde) => assert_eq!(rde.code, "RESOURCES_MISSING", "{rde}"),
        other => panic!("esperava VmExit::Error, veio {other:?}"),
    }
}

/// findViewById + TextView.setText(I) (resid) + Activity.getString(I)
/// resolvem pelo resources.arsc.
#[test]
fn find_by_id_set_text_resid_and_get_string() {
    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);

    let res_cls = b.class("LRes;", "Ljava/lang/Object;");
    let _f = b.field_idx("LRes;", "Ljava/lang/String;", "s");
    b.static_field(res_cls, "s", "Ljava/lang/String;", SVal::Int(0));
    let f_s = b.find_field("LRes;", "Ljava/lang/String;", "s") as u16;

    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(6, 2, 2, {
            // this=v4, bundle=v5; locais v0..v3
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [4, 1, 0, 0, 0]));
            // tv = findViewById(R.id.tv)
            u.extend(op31i(0x14, 1, ID_TV));
            u.extend(op35c(0x6E, 2, refs.find_view, [4, 1, 0, 0, 0]));
            u.extend(op11x(0x0C, 0)); // v0 = tv
                                      // tv.setText(R.string.clicked) — setText(int resId)
            u.extend(op31i(0x14, 1, S_CLICKED));
            u.extend(op35c(0x6E, 2, refs.tv_set_text_i, [0, 1, 0, 0, 0]));
            // LRes.s = getString(R.string.din)
            u.extend(op31i(0x14, 1, S_DIN));
            u.extend(op35c(0x6E, 2, refs.get_string, [4, 1, 0, 0, 0]));
            u.extend(op11x(0x0C, 2)); // v2 = string
            u.extend(op21c(0x69, 2, f_s)); // sput-object v2, LRes->s
            u.extend(op10x(0x0E));
            u
        })),
    );

    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e.launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    // setText(I) substituiu o texto do TextView (que era @string/hello)
    let dump = e.dump_ui();
    assert!(
        dump.contains("android/widget/TextView @id/tv [0,0 720x160] text=\"clicado via XML\""),
        "setText(resid) deve resolver no arsc: {dump}"
    );
    // getString(I) devolveu a string do arsc
    let s = e
        .statics
        .get(&("LRes;".to_string(), "s".to_string()))
        .cloned();
    match s {
        Some(Value::Obj(r)) => {
            assert_eq!(e.heap.as_str(r).unwrap(), "texto dinâmico");
        }
        other => panic!("static s deveria ser string, veio {other:?}"),
    }
}

#[test]
fn inherited_dex_factory_receives_included_attrs_and_preserves_its_params() {
    const BASE: &str = "Lsample/Group;";
    const LP: &str = "Landroid/view/ViewGroup$LayoutParams;";
    const MARGIN: &str = "Landroid/view/ViewGroup$MarginLayoutParams;";
    const CTX: &str = "Landroid/content/Context;";
    const ATTRS: &str = "Landroid/util/AttributeSet;";
    const TYPED: &str = "Landroid/content/res/TypedArray;";
    const START: i32 = 0x0080_0003;
    const END: i32 = 0x0080_0005;
    for desc in ["Lx/y;", "Landroidx/sample/Group$LayoutParams;"] {
        let included = AxNode::new(
            "TextView",
            vec![
                a(true, "layout_gravity", AxVal::Int(START)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(48)),
                a(true, "layout_marginStart", AxVal::Int(7)),
            ],
            vec![],
        );
        // The fixture generates attribute IDs by ordinal within each document.
        let doc = rd_apk::axml::parse(&build_axml(&included)).unwrap();
        let gravity_id = doc.root.attrs[0].res_id.unwrap();
        let layout = || a(false, "layout", AxVal::Ref(LAYOUT_BAD as u32));
        let override_attrs = vec![layout(), a(true, "layout_gravity", AxVal::Int(END))];
        let children = vec![
            AxNode::new("include", vec![layout()], vec![]),
            AxNode::new("include", override_attrs, vec![]),
        ];
        let root = AxNode::new("sample.Derived", vec![], children);
        let apk = build_fixture(vec![("main", root), ("included", included)]);
        let mut b = DexBuilder::new();
        let base = b.class(BASE, "Landroid/view/ViewGroup;");
        let derived = b.class("Lsample/Derived;", BASE);
        let params = b.class(desc, MARGIN);
        let ctor_flags = ACC_PUBLIC | ACC_CONSTRUCTOR;
        let body = b.code(2, 2, 0, op10x(0x0e));
        b.direct(derived, "<init>", "V", vec![CTX], ctor_flags, Some(body));
        b.instance_field(base, "last", LP);
        let last = b.field_idx(BASE, LP, "last");
        b.instance_field(params, "gravity", "I");
        let gravity = b.field_idx(desc, "I", "gravity");
        let height = b.field_idx(LP, "I", "height");
        let init = b.proto_idx("V", vec![CTX.into(), ATTRS.into()]);
        let super_init = b.method_idx(MARGIN, init, "<init>");
        let proto = b.proto_idx(TYPED, vec![ATTRS.into(), "[I".into()]);
        let obtain = b.method_idx(CTX, proto, "obtainStyledAttributes");
        let proto = b.proto_idx("I", vec!["I".into(), "I".into()]);
        let get = b.method_idx(TYPED, proto, "getInt");
        let void = b.proto_idx("V", vec![]);
        let recycle = b.method_idx(TYPED, void, "recycle");
        let mut code = op35c(0x70, 3, super_init, [3, 4, 5, 0, 0]);
        code.extend(op31i(0x14, 0, gravity_id as i32));
        code.extend(op35c(0x24, 1, b.type_idx("[I"), [0, 0, 0, 0, 0]));
        code.extend(op11x(0x0c, 0));
        code.extend(op35c(0x6e, 3, obtain, [4, 5, 0, 0, 0]));
        code.extend(op11x(0x0c, 0));
        code.extend(op11n(0x12, 1, 0));
        code.extend(op35c(0x6e, 3, get, [0, 1, 1, 0, 0]));
        code.extend(op11x(0x0a, 2));
        code.extend(op22c(0x59, 2, 3, gravity));
        code.extend(op35c(0x6e, 1, recycle, [0, 0, 0, 0, 0]));
        code.extend(op22c(0x52, 2, 3, height));
        code.extend(op22b(0xd8, 2, 2, 1));
        code.extend(op22c(0x59, 2, 3, height));
        code.extend(op10x(0x0e));
        let body = b.code(6, 3, 3, code);
        let args = vec![CTX, ATTRS];
        b.direct(params, "<init>", "V", args, ctor_flags, Some(body));

        let context = b.proto_idx(CTX, vec![]);
        let context = b.method_idx("Landroid/view/View;", context, "getContext");
        let ctor = b.method_idx(desc, init, "<init>");
        let mut code = op21c(0x22, 0, b.type_idx(desc));
        code.extend(op35c(0x6e, 1, context, [2, 0, 0, 0, 0]));
        code.extend(op11x(0x0c, 1));
        code.extend(op35c(0x70, 3, ctor, [0, 1, 3, 0, 0]));
        code.extend(op22c(0x5b, 0, 2, last));
        code.extend(op11x(0x11, 0));
        let body = b.code(4, 2, 3, code);
        b.r#virtual(
            base,
            "generateLayoutParams",
            LP,
            vec![ATTRS],
            ACC_PUBLIC,
            Some(body),
        );
        let mut vm = engine_of(&b);
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        vm.fw.current_activity = Some(vm.heap.alloc_instance(CTX.into(), vec![]).unwrap());
        let root = rd_vm::inflate::inflate_resource(&mut vm, LAYOUT_MAIN as u32).unwrap();
        let Some(HostObj::View { children, .. }) = vm.fw.get(root) else {
            panic!("expected parent");
        };
        let children = children.clone();
        assert_eq!(children.len(), 2);
        let mut previous = None;
        for (child, expected) in children.into_iter().zip([START, END]) {
            let sig = format!("(){LP}");
            let result = vm.invoke_instance(child, "getLayoutParams", &sig, &[]);
            let obj = result.unwrap().as_ref().unwrap().unwrap();
            assert_ne!(previous, Some(obj));
            previous = Some(obj);
            assert_eq!(vm.heap.class_of(obj).unwrap(), desc);
            let gravity = vm.heap.get_field(obj, "gravity").unwrap();
            assert_eq!(gravity, Value::Int(expected));
            assert_eq!(vm.heap.get_field(obj, "width").unwrap(), Value::Int(-1));
            assert_eq!(vm.heap.get_field(obj, "height").unwrap(), Value::Int(49));
            assert_eq!(vm.heap.get_field(obj, "leftMargin").unwrap(), Value::Int(7));
        }
        let last = vm.heap.get_field(root, "last").unwrap();
        assert_eq!(last.as_ref().unwrap(), previous);

        let id = LAYOUT_BAD as u32;
        let detached = rd_vm::inflate::inflate_resource_into(&mut vm, id, Some(root), false);
        let child = detached.unwrap();
        let params = vm.heap.get_field(child, "mLayoutParams").unwrap();
        assert_ne!(params, last);
        assert_eq!(params, vm.heap.get_field(root, "last").unwrap());
        let obj = params.as_ref().unwrap().unwrap();
        assert_eq!(
            vm.heap.get_field(obj, "gravity").unwrap(),
            Value::Int(START)
        );
        let Some(HostObj::View { children, .. }) = vm.fw.get(root) else {
            panic!("expected parent");
        };
        assert_eq!(children.len(), 2);
    }
}

#[test]
fn layout_factory_failures_propagate_before_attachment() {
    const GROUP: &str = "Lsample/InvalidGroup;";
    for throws in [true, false] {
        let mut b = DexBuilder::new();
        let group = b.class(GROUP, "Landroid/view/ViewGroup;");
        let mut code = op11n(0x12, 0, 0);
        code.extend(op11x(if throws { 0x27 } else { 0x11 }, 0));
        b.r#virtual(
            group,
            "generateLayoutParams",
            "Landroid/view/ViewGroup$LayoutParams;",
            vec!["Landroid/util/AttributeSet;"],
            ACC_PUBLIC,
            Some(b.code(3, 2, 0, code)),
        );
        let mut vm = engine_of(&b);
        let view = AxNode::new("View", vec![], vec![]);
        let apk = build_fixture(vec![("main", view)]);
        vm.set_resources(rd_apk::Apk::from_bytes(apk).unwrap());
        let root = vm.heap.alloc_instance(GROUP.into(), vec![]).unwrap();
        vm.attach_host_state(GROUP, root).unwrap();
        let id = LAYOUT_MAIN as u32;
        let result = rd_vm::inflate::inflate_resource_into(&mut vm, id, Some(root), true);
        match result.unwrap_err() {
            VmExit::Exception(t) if throws => {
                assert_eq!(t.class, "Ljava/lang/NullPointerException;");
            }
            VmExit::Error(e) if !throws => assert_eq!(e.code, "INFLATE"),
            other => panic!("unexpected factory result: {other:?}"),
        }
        let Some(HostObj::View { children, .. }) = vm.fw.get(root) else {
            panic!("expected parent");
        };
        assert!(children.is_empty());
    }
}

#[test]
fn coordinator_layout_children_receive_coordinator_layout_params() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    const INFLATE_ROOT: &str = "(ILandroid/view/ViewGroup;)Landroid/view/View;";
    const COORDINATOR: &str = "Landroidx/coordinatorlayout/widget/CoordinatorLayout;";
    const COORDINATOR_PARAMS: &str =
        "Landroidx/coordinatorlayout/widget/CoordinatorLayout$LayoutParams;";

    let layout = AxNode::new(
        "androidx.coordinatorlayout.widget.CoordinatorLayout",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-1)),
        ],
        vec![AxNode::new(
            "TextView",
            vec![
                a(true, "id", AxVal::Ref(ID_TV as u32)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-2)),
            ],
            vec![],
        )],
    );
    let apk_bytes = build_fixture(vec![("activity_main", layout)]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let coordinator = b.class(COORDINATOR, "Landroid/view/ViewGroup;");
    let params = b.class(
        COORDINATOR_PARAMS,
        "Landroid/view/ViewGroup$MarginLayoutParams;",
    );
    b.direct(
        coordinator,
        "<init>",
        "V",
        vec!["Landroid/content/Context;"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 2, 0, op10x(0x0e))),
    );
    b.direct(
        params,
        "<init>",
        "V",
        vec!["I", "I"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 3, 0, op10x(0x0e))),
    );

    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));
    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    e.fw.current_activity = Some(context);
    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();
    let Value::Obj(root) = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE_ROOT,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Null],
    )
    .unwrap()
    .expect("inflate returns the CoordinatorLayout") else {
        panic!("inflate should return a View");
    };
    assert_eq!(e.heap.class_of(root).unwrap(), COORDINATOR);

    let child = match e.fw.get(root) {
        Some(HostObj::View { children, .. }) if children.len() == 1 => children[0],
        _ => panic!("CoordinatorLayout should have one inflated child"),
    };
    let Value::Obj(params) = e
        .invoke_instance(
            child,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap()
    else {
        panic!("CoordinatorLayout child should have LayoutParams");
    };
    assert_eq!(e.heap.class_of(params).unwrap(), COORDINATOR_PARAMS);
    assert!(e.cp.is_subtype(
        COORDINATOR_PARAMS,
        "Landroid/view/ViewGroup$MarginLayoutParams;"
    ));
}

#[test]
fn appcompat_viewgroup_children_receive_their_dex_layout_params_subclass() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    const INFLATE_ROOT: &str = "(ILandroid/view/ViewGroup;)Landroid/view/View;";
    const ACTION_BAR: &str = "Landroidx/appcompat/widget/ActionBarOverlayLayout;";
    const ACTION_BAR_PARAMS: &str =
        "Landroidx/appcompat/widget/ActionBarOverlayLayout$LayoutParams;";

    let layout = AxNode::new(
        "androidx.appcompat.widget.ActionBarOverlayLayout",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Int(-1)),
        ],
        vec![AxNode::new(
            "TextView",
            vec![
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-2)),
            ],
            vec![],
        )],
    );
    let apk_bytes = build_fixture(vec![("activity_main", layout)]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let action_bar = b.class(ACTION_BAR, "Landroid/view/ViewGroup;");
    let params = b.class(
        ACTION_BAR_PARAMS,
        "Landroid/view/ViewGroup$MarginLayoutParams;",
    );
    b.direct(
        action_bar,
        "<init>",
        "V",
        vec!["Landroid/content/Context;"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(2, 2, 0, op10x(0x0e))),
    );
    b.direct(
        params,
        "<init>",
        "V",
        vec!["I", "I"],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(b.code(3, 3, 0, op10x(0x0e))),
    );

    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));
    let context = e
        .heap
        .alloc_instance("Landroid/content/Context;".into(), vec![])
        .unwrap();
    e.fw.current_activity = Some(context);
    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();
    let Value::Obj(root) = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE_ROOT,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Null],
    )
    .unwrap()
    .expect("inflate returns the ActionBarOverlayLayout") else {
        panic!("inflate should return a View");
    };
    let child = match e.fw.get(root) {
        Some(HostObj::View { children, .. }) if children.len() == 1 => children[0],
        _ => panic!("ActionBarOverlayLayout should have one inflated child"),
    };
    let Value::Obj(params) = e
        .invoke_instance(
            child,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap()
    else {
        panic!("ActionBarOverlayLayout child should have LayoutParams");
    };
    assert_eq!(e.heap.class_of(params).unwrap(), ACTION_BAR_PARAMS);
    assert!(e.cp.is_subtype(
        ACTION_BAR_PARAMS,
        "Landroid/view/ViewGroup$MarginLayoutParams;"
    ));
}

/// The short Android ImageView tag resolves to the built-in platform class and
/// receives the same common View host state as fully-qualified ImageView.
#[test]
fn image_view_short_tag_inflates_as_platform_view() {
    use rd_vm::intrinsics::call_instance_intrinsic;

    const LI: &str = "Landroid/view/LayoutInflater;";
    const INFLATE: &str = "(ILandroid/view/ViewGroup;Z)Landroid/view/View;";
    let layout = AxNode::new(
        "ImageView",
        vec![a(true, "layout_width", AxVal::Int(-1))],
        vec![],
    );
    let apk_bytes = build_fixture(vec![("activity_main", layout)]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("APK"));
    let inflater = e.heap.alloc_instance(LI.to_string(), vec![]).unwrap();
    let parent = e
        .heap
        .alloc_instance("Landroid/widget/FrameLayout;".into(), Vec::new())
        .unwrap();
    e.attach_host_state("Landroid/widget/FrameLayout;", parent)
        .unwrap();
    let image = call_instance_intrinsic(
        &mut e,
        LI,
        "inflate",
        INFLATE,
        inflater,
        &[Value::Int(LAYOUT_MAIN), Value::Obj(parent), Value::Int(0)],
    )
    .unwrap()
    .unwrap()
    .as_ref()
    .unwrap()
    .unwrap();
    assert_eq!(
        e.heap.class_of(image).unwrap(),
        "Landroid/widget/ImageView;"
    );
    assert!(matches!(e.fw.get(image), Some(HostObj::View { .. })));
    let Value::Obj(params) = e
        .invoke_instance(
            image,
            "getLayoutParams",
            "()Landroid/view/ViewGroup$LayoutParams;",
            &[],
        )
        .unwrap()
    else {
        panic!("inflate(resource, parent, false) must assign LayoutParams");
    };
    assert_eq!(
        e.heap.class_of(params).unwrap(),
        "Landroid/widget/FrameLayout$LayoutParams;"
    );
    assert!(e.cp.is_subtype(
        "Landroid/widget/FrameLayout$LayoutParams;",
        "Landroid/view/ViewGroup$MarginLayoutParams;"
    ));
    assert_eq!(
        e.heap.get_field(params, "bottomMargin").unwrap(),
        Value::Int(0)
    );
    assert!(matches!(
        e.fw.get(parent),
        Some(HostObj::View { children, .. }) if children.is_empty()
    ));
}

/// A shorthand widget outside the modeled set still fails with a typed error.
#[test]
fn unsupported_view_class_is_typed_error() {
    let bad = AxNode::new(
        "LinearLayout",
        vec![a(true, "orientation", AxVal::Int(1))],
        vec![AxNode::new(
            "SurfaceView",
            vec![a(true, "layout_width", AxVal::Int(-1))],
            vec![],
        )],
    );
    let apk_bytes = build_fixture(vec![("activity_main", main_layout()), ("bad", bad)]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_BAD);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    let err = e
        .launch_app("LMain;", "com.test.xml", Vec::new())
        .expect_err("SurfaceView fora do escopo M3 deve falhar tipado");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("SurfaceView"), "{rde}");
        }
        other => panic!("esperava VmExit::Error, veio {other:?}"),
    }
}

/// Visibilidade/enabled do XML chegam no estado host (hit-test respeita).
#[test]
fn xml_visibility_and_enabled_reach_host_state() {
    // LinearLayout com TextView INVISIBLE e Button DISABLED
    let layout = AxNode::new(
        "LinearLayout",
        vec![a(true, "orientation", AxVal::Int(1))],
        vec![
            AxNode::new(
                "TextView",
                vec![
                    a(true, "id", AxVal::Ref(ID_TV as u32)),
                    a(true, "text", AxVal::Ref(S_HELLO as u32)),
                    a(true, "visibility", AxVal::Int(2)), // GONE
                ],
                vec![],
            ),
            AxNode::new(
                "Button",
                vec![
                    a(true, "id", AxVal::Ref(ID_BTN as u32)),
                    a(true, "onClick", AxVal::Str("onBtn".into())),
                    a(true, "enabled", AxVal::Bool(false)),
                ],
                vec![],
            ),
        ],
    );
    let apk_bytes = build_fixture(vec![("activity_main", layout)]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    b.direct(
        main,
        "onBtn",
        "V",
        vec!["Landroid/view/View;"],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, op10x(0x0E))),
    );

    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e.launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    let dump = e.dump_ui();
    // issue #46: GONE é estado PRÓPRIO (não INVISIBLE) e sai do layout —
    // o Button (irmão seguinte) sobe para y=0
    assert!(dump.contains("GONE"), "GONE é anotado no dump: {dump}");
    assert!(
        !dump.contains("INVISIBLE"),
        "GONE não deve ser confundido com INVISIBLE: {dump}"
    );
    assert!(dump.contains("DISABLED"), "enabled=false marca: {dump}");
    let btn_line = dump
        .lines()
        .find(|l| l.contains("Button"))
        .expect("button no dump");
    assert!(
        btn_line.contains("[0,0"),
        "GONE não ocupa espaço — Button em y=0: {btn_line}"
    );
    assert!(btn_line.contains("DISABLED"), "enabled no dump: {btn_line}");

    // toque no botão desabilitado (agora em y=0, GONE não empurrou):
    // hit_test não devolve view disabled
    let hit = e.touch_app(10, 10).expect("touch");
    assert!(!hit, "botão disabled não deve acionar onClick");
}

/// Acessa o estado host direto (sanidade do fixture): a raiz é um
/// LinearLayout com 2 filhos após a inflação (sem tocar no dispatch).
#[test]
fn inflate_builds_host_tree_shape() {
    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    let act = e
        .launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    let Some(HostObj::Activity { window, .. }) = e.fw.get(act) else {
        panic!("activity host");
    };
    let w = window.expect("window");
    let Some(HostObj::Window { content }) = e.fw.get(w) else {
        panic!("window host");
    };
    let root = content.expect("content");
    let Some(HostObj::View {
        children,
        orientation,
        id,
        ..
    }) = e.fw.get(root)
    else {
        panic!("raiz é view host");
    };
    assert_eq!(children.len(), 2, "LinearLayout com 2 filhos");
    assert_eq!(*orientation, 1, "vertical do XML");
    assert_eq!(*id, 0, "raiz sem id");
    let _ = act;
}

// ── issue #40: cap de profundidade do LayoutInflater (AXML hostil)

/// AXML aninhado além do cap (600 níveis no fixture; cap host = 128) falha
/// TIPADO (INFLATE) — antes, a recursão da stack Rust podia abortar o processo.
#[test]
fn hostile_deep_axml_is_typed_error_not_abort() {
    // cadeia de 600 LinearLayouts com Button na ponta
    let mut cur = AxNode::new("Button", vec![], vec![]);
    for _ in 0..600 {
        cur = AxNode::new(
            "LinearLayout",
            vec![a(true, "orientation", AxVal::Int(1))],
            vec![cur],
        );
    }
    let apk_bytes = build_fixture(vec![("activity_main", main_layout()), ("deep", cur)]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LDeep;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_BAD); // reusa o slot do layout extra
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    let err = e
        .launch_app("LDeep;", "com.test.deep", Vec::new())
        .expect_err("AXML profundo deve falhar tipado (cap 512), nunca abortar");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("níveis"), "{rde}");
        }
        other => panic!("esperava VmExit::Error (INFLATE), veio {other:?}"),
    }
}

// ── issue #45: caps de layout hostil (contagem de views + dimensão)

/// Layout com 10.100 views → INFLATE tipado (cap de contagem) — nunca hang
/// nem abort; o layout pós-inflação é O(N) único.
#[test]
fn hostile_wide_layout_is_typed_error() {
    let mut kids = Vec::new();
    for _ in 0..10_100 {
        kids.push(AxNode::new("Button", vec![], vec![]));
    }
    let wide = AxNode::new(
        "LinearLayout",
        vec![a(true, "orientation", AxVal::Int(1))],
        kids,
    );
    let apk_bytes = build_fixture(vec![("activity_main", main_layout()), ("wide", wide)]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LWide;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_BAD);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    let err = e
        .launch_app("LWide;", "com.test.wide", Vec::new())
        .expect_err("10.100 views deve falhar tipada (cap de contagem)");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("views"), "{rde}");
        }
        other => panic!("esperava VmExit::Error (INFLATE), veio {other:?}"),
    }
}

/// layout_height = 0x7FFFFFFF (i32::MAX) → INFLATE tipado — antes: saturava
/// para i32::MAX e o layout/hit-test estouravam (panic debug, wrap release).
#[test]
fn layout_dimension_overflow_is_typed_error() {
    let bad = AxNode::new(
        "LinearLayout",
        vec![a(true, "orientation", AxVal::Int(1))],
        vec![AxNode::new(
            "Button",
            vec![a(true, "layout_height", AxVal::Int(0x7FFF_FFFF))],
            vec![],
        )],
    );
    let apk_bytes = build_fixture(vec![("activity_main", main_layout()), ("dim", bad)]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LDim;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_BAD);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    let err = e
        .launch_app("LDim;", "com.test.dim", Vec::new())
        .expect_err("dimensão 0x7FFFFFFF deve falhar tipada");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("viewport"), "{rde}");
        }
        other => panic!("esperava VmExit::Error (INFLATE), veio {other:?}"),
    }
}

// ── issue #47: fixture fiel ao aapt (typeSpec, 2 configs, layout-land)

#[test]
fn shared_apk_selects_versioned_strings_per_engine_after_sdk_switches() {
    use common::apkfix::{build_apk_sdk, ArscFix};

    let mut table = ArscFix::new();
    let label = table.add_string("label", "base");
    assert_eq!(table.add_string_sdk("label", "v37", 37), label);
    assert_eq!(table.add_string_sdk("label", "v36", 36), label);
    let other = table.add_string("other", "unchanged");
    let bytes = build_apk_sdk("com.test", "LMain;", table.build(), vec![], 26, 37);
    let apk = std::sync::Arc::new(rd_apk::Apk::from_bytes(bytes).unwrap());
    let mut first = rd_vm::Engine::new(vec![], Default::default());
    let mut second = rd_vm::Engine::new(vec![], Default::default());
    first.set_resources_arc(apk.clone());
    second.set_resources_arc(apk);
    second.set_runtime_sdk(36);
    for (sdk, expected) in [(26, "base"), (37, "v37"), (36, "v36"), (35, "base")] {
        first.set_runtime_sdk(sdk);
        assert_eq!(first.resolve_string(label).unwrap(), expected);
        assert_eq!(first.resolve_string(other).unwrap(), "unchanged");
        assert_eq!(second.resolve_string(label).unwrap(), "v36");
    }
}

/// resources.arsc com 2 configs (default + locale "pt") e typeSpec: o parser
/// entrega as DUAS variantes no modelo e o resolve sem config-alvo escolhe a
/// default (menos específica — comportamento documentado; a escolha por
/// device-config é M4).
#[test]
fn arsc_two_configs_parse_and_resolve() {
    let mut arsc = common::apkfix::ArscFix::new();
    let _layout = arsc.add_layout("activity_main");
    let greet = arsc.add_string("greet", "Ola default");
    arsc.add_string_lang("greet", "Ola pt", "pt");
    let tv = arsc.add_id("tv");
    let node = AxNode::new(
        "LinearLayout",
        vec![],
        vec![AxNode::new(
            "TextView",
            vec![
                a(true, "id", AxVal::Ref(tv)),
                a(true, "text", AxVal::Ref(greet)),
            ],
            vec![],
        )],
    );
    let extras = vec![(
        "res/layout/activity_main.xml",
        common::apkfix::build_axml(&node),
    )];
    let apk_bytes = build_apk("com.test.cfg", "LMain;", arsc.build(), extras);

    // parse direto do arsc: o res_id de "greet" tem 2 entradas por config
    let apk = rd_apk::Apk::from_bytes(apk_bytes).expect("apk parseia (typeSpec não quebra)");
    let a = apk.arsc.as_ref().expect("arsc presente");
    let pkg = a.packages.first().expect("package");
    // ADR 014: snapshot materializado do resid (era o campo entries do eager)
    let entries = pkg.entries_for(greet).expect("entry greet");
    assert_eq!(
        entries.len(),
        2,
        "2 configs para o mesmo res_id: {entries:?}"
    );
    let default = entries
        .iter()
        .find(|e| e.config.is_default())
        .expect("default");
    let specific = entries.iter().find(|e| !e.config.is_default()).expect("pt");
    assert_eq!(default.string.as_deref(), Some("Ola default"));
    assert_eq!(specific.string.as_deref(), Some("Ola pt"));
    assert_eq!(specific.config.language.as_deref(), Some("pt"));
    // resolve sem config-alvo → default (menos específica)
    assert_eq!(a.resolve_string(greet).as_deref(), Some("Ola default"));
}

/// Fallback de config: SEM res/layout/activity_main.xml, COM
/// res/layout-land/activity_main.xml — o layout_entry varre res/layout-<config>/
/// (e NÃO casa res/layoutfoo/ — issue #46). O layout da land infla e o dump
/// mostra o texto do TextView (prova que a ENTRADA certa foi inflada).
#[test]
fn layout_land_fallback_resolves() {
    let mut arsc = common::apkfix::ArscFix::new();
    let _layout = arsc.add_layout("activity_main");
    let tv = arsc.add_id("tv_land");
    let s_land = arsc.add_string("land_txt", "texto da land");
    let node = AxNode::new(
        "LinearLayout",
        vec![],
        vec![AxNode::new(
            "TextView",
            vec![
                a(true, "id", AxVal::Ref(tv)),
                a(true, "text", AxVal::Ref(s_land)),
            ],
            vec![],
        )],
    );
    // só a variante land existe (canonical res/layout/ AUSENTE)
    let extras = vec![(
        "res/layout-land/activity_main.xml",
        common::apkfix::build_axml(&node),
    )];
    let apk_bytes = build_apk("com.test.land", "LLand;", arsc.build(), extras);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LLand;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e.launch_app("LLand;", "com.test.land", Vec::new())
        .expect("launch via fallback land");
    let dump = e.dump_ui();
    assert!(
        dump.contains("texto da land"),
        "fallback res/layout-land/ deve resolver: {dump}"
    );
}

// ── M4: view_tree estruturada (fonte do uiautomator dump + screenshot)

/// DoD M4 "get_ui_tree com ids certos": a árvore estruturada da activity tem
/// resource-id no formato uiautomator (package:id/nome), bounds do layout
/// (TextView 80dp → 160px no topo), text resolvido do arsc e classes certas.
#[test]
fn m4_view_tree_has_ids_and_bounds() {
    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);

    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e.launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    let tree = e.view_tree().expect("árvore de UI da activity");
    // raiz: LinearLayout full-window
    assert_eq!(tree.class, "android.widget.LinearLayout");
    assert_eq!(
        tree.bounds,
        (0, 0, 720, 208),
        "raiz vertical: soma dos filhos (160+48)"
    );
    // filho 1: TextView com id resolvido + bounds do layout_height=80dp→160px
    let tv = &tree.children[0];
    assert_eq!(tv.class, "android.widget.TextView");
    assert_eq!(
        tv.resource_id.as_deref(),
        Some("com.test:id/tv"),
        "issue #54: namespace = package do ARSC (fonte da nomeação; o fixture\n         declara com.test no arsc e com.test.xml no manifest)"
    );
    assert_eq!(tv.bounds, (0, 0, 720, 160), "80dp × DENSITY 2.0");
    assert_eq!(tv.text, "Olá do XML", "text resolvido do arsc");
    // filho 2: Button clickable (android:onClick)
    let btn = &tree.children[1];
    assert_eq!(btn.resource_id.as_deref(), Some("com.test:id/btn"));
    assert!(btn.clickable, "onClick no XML → clickable=true");
    assert_eq!(btn.text, "Clique aqui");
}

/// DoD M4 "screenshot correto": o renderer pinta a árvore REAL da activity —
/// TextView branco no bloco superior, Button cinza com borda de clickable no
/// bloco seguinte, fundo fora da raiz; e o XML uiautomator carrega os ids.
/// rd-render aqui via dev-dependency (ciclo dev-dependency é permitido).
#[test]
fn m4_screenshot_renders_real_tree() {
    let apk_bytes = build_fixture(vec![("activity_main", main_layout())]);
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class("LMain;", "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, LAYOUT_MAIN);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e.launch_app("LMain;", "com.test.xml", Vec::new())
        .expect("launch");

    let tree = e.view_tree().expect("árvore");
    let xml = rd_render::uiautomator_xml(&tree, "com.test.xml").expect("dump ok");
    assert!(xml.contains("resource-id=\"com.test:id/tv\""), "{xml}");
    assert!(xml.contains("resource-id=\"com.test:id/btn\""), "{xml}");

    let mut fb = rd_render::render_snapshot(&tree);
    // The VM draw-list is transparent over the host-rendered tree; it must not
    // replace the host snapshot with a white full-screen canvas.
    let ops = e.draw_frame().expect("DEX overlay draw pass");
    if ops > 0 && e.has_frame() {
        let (w, h) = (fb.w, fb.h);
        e.rasterize_frame(&mut fb.px, w, h);
    }
    let px = |x: i32, y: i32| {
        let i = ((y as usize) * fb.w + x as usize) * 3;
        (fb.px[i], fb.px[i + 1], fb.px[i + 2])
    };
    let png = fb.to_png();
    assert_eq!(
        &png[..8],
        &[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A],
        "PNG válido"
    );
    // TextView (0..720 × 0..160): branco no centro (texto fica à esquerda)
    assert_eq!(px(600, 80), (255, 255, 255), "TextView branco");
    // Button (0..720 × 160..208): cinza de botão + borda de clickable
    assert_eq!(px(600, 180), (0xD6, 0xD7, 0xD8), "Button cinza");
    assert_eq!(px(360, 160), (0x60, 0x60, 0x60), "borda clickable");
    // fora da raiz (208px): fundo da window
    assert_eq!(px(360, 700), (0xF6, 0xF6, 0xF6), "fundo fora da raiz");
}

// ── issue #59: teto de dimensão POR EIXO (largura ≤720, altura ≤1440) ───────

/// Engine com activity que infla `layout` no onCreate (helper local).
fn engine_with_layout(
    apk_bytes: Vec<u8>,
    activity: &str,
    _pkg: &str,
    layout: u32,
) -> rd_vm::Engine {
    let mut b = DexBuilder::new();
    register_platform_classes(&mut b);
    let refs = xml_refs(&mut b);
    let main = b.class(activity, "Landroid/app/Activity;");
    b.direct(
        main,
        "onCreate",
        "V",
        vec!["Landroid/os/Bundle;"],
        ACC_PUBLIC,
        Some(b.code(4, 2, 2, {
            let mut u = op31i(0x14, 1, layout as i32);
            u.extend(op35c(0x6E, 2, refs.set_content_i, [2, 1, 0, 0, 0]));
            u.extend(op10x(0x0E));
            u
        })),
    );
    let mut e = engine_of(&b);
    e.set_resources(rd_apk::Apk::from_bytes(apk_bytes).expect("apk"));
    e
}

/// issue #59: altura legal (400dp = 800px ≤ WINDOW_H 1440) é ACEITA — o teto
/// antigo usava WINDOW_W (720) nos dois eixos e rejeitava com INFLATE
/// falso-positivo; 721dp = 1442px excede POR ALTURA; largura 400dp = 800px
/// excede POR LARGURA (720).
#[test]
fn dimension_cap_is_per_axis() {
    let mut arsc = common::apkfix::ArscFix::new();
    let l_ok = arsc.add_layout("h_ok");
    let l_tall = arsc.add_layout("h_tall");
    let l_wide = arsc.add_layout("w_wide");
    let s_hi = arsc.add_string("hi", "alto");

    let container = |tv: AxNode| {
        AxNode::new(
            "LinearLayout",
            vec![
                a(true, "orientation", AxVal::Int(1)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-1)),
            ],
            vec![tv],
        )
    };
    let tv_h = |raw: u32| {
        container(AxNode::new(
            "TextView",
            vec![
                a(true, "text", AxVal::Ref(s_hi)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Dim { raw }),
            ],
            vec![],
        ))
    };
    let tv_w = container(AxNode::new(
        "TextView",
        vec![
            a(true, "text", AxVal::Ref(s_hi)),
            a(
                true,
                "layout_width",
                AxVal::Dim {
                    raw: (400 << 8) | 1,
                },
            ), // 400dp
            a(true, "layout_height", AxVal::Int(-1)),
        ],
        vec![],
    ));

    let apk_bytes = build_apk(
        "com.test.axis",
        "LH;",
        arsc.build(),
        vec![
            ("res/layout/h_ok.xml", build_axml(&tv_h((400 << 8) | 1))),
            ("res/layout/h_tall.xml", build_axml(&tv_h((721 << 8) | 1))),
            ("res/layout/w_wide.xml", build_axml(&tv_w)),
        ],
    );

    // 400dp = 800px ≤ 1440 (altura): ACEITO (antes: INFLATE falso)
    let mut e = engine_with_layout(apk_bytes.clone(), "LH;", "com.test.axis", l_ok);
    e.launch_app("LH;", "com.test.axis", Vec::new())
        .expect("400dp=800px é altura legal (teto por eixo)");
    let tree = e.view_tree().expect("árvore");
    assert_eq!(tree.children[0].bounds.3, 800, "altura 800px aplicada");

    // 721dp = 1442px > 1440: INFLATE citando a ALTURA
    let mut e = engine_with_layout(apk_bytes.clone(), "LH;", "com.test.axis", l_tall);
    let err = e
        .launch_app("LH;", "com.test.axis", Vec::new())
        .expect_err("1442px excede WINDOW_H");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("1442"), "{rde}");
            assert!(rde.cause.contains("altura"), "{rde}");
        }
        other => panic!("esperava INFLATE, veio {other:?}"),
    }

    // largura 400dp = 800px > 720: INFLATE citando a LARGURA (eixo certo)
    let mut e = engine_with_layout(apk_bytes, "LH;", "com.test.axis", l_wide);
    let err = e
        .launch_app("LH;", "com.test.axis", Vec::new())
        .expect_err("800px de largura excede WINDOW_W");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("largura"), "{rde}");
        }
        other => panic!("esperava INFLATE, veio {other:?}"),
    }
}

// ── issue #61: @dimen/@bool por referência resolvem do ARSC ─────────────────

/// Resíduo da deferral "M4" da #46: layout_height=@dimen/x e enabled=@bool/x
/// RESOLVEM do arsc (typed values). Não resolve → INFLATE tipado — nunca
/// default silencioso.
#[test]
fn dimen_and_bool_references_resolve_from_arsc() {
    let mut arsc = common::apkfix::ArscFix::new();
    let l_main = arsc.add_layout("main");
    let s_hi = arsc.add_string("hi", "texto");
    let d_tall = arsc.add_dimen_dp("tall", 300); // 600px
    let _d_bad = arsc.add_dimen_dp("bad", 800); // 1600px > WINDOW_H
    let _s_str = arsc.add_string("nao_dimen", "ops"); // string não-dimen (não usada aqui)
    let b_off = arsc.add_bool("off", false);
    let d_px = arsc.add_dimen_dp("px", 100); // para width? (200px ≤ 720)

    let container = |kids: Vec<AxNode>| {
        AxNode::new(
            "LinearLayout",
            vec![
                a(true, "orientation", AxVal::Int(1)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-1)),
            ],
            kids,
        )
    };
    // TextView com layout_height=@dimen/tall (REFERENCE) + Button enabled=@bool/off
    let main = container(vec![
        AxNode::new(
            "TextView",
            vec![
                a(true, "text", AxVal::Ref(s_hi)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Ref(d_tall)),
            ],
            vec![],
        ),
        AxNode::new(
            "Button",
            vec![
                a(true, "text", AxVal::Str("b".into())),
                a(true, "enabled", AxVal::Ref(b_off)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-2)),
            ],
            vec![],
        ),
    ]);
    let apk_bytes = build_apk(
        "com.test.refs",
        "LR;",
        arsc.build(),
        vec![("res/layout/main.xml", build_axml(&main))],
    );

    let mut e = engine_with_layout(apk_bytes, "LR;", "com.test.refs", l_main);
    e.launch_app("LR;", "com.test.refs", Vec::new())
        .expect("@dimen/@bool resolvem");
    let tree = e.view_tree().expect("árvore");
    assert_eq!(
        tree.children[0].bounds.3, 600,
        "layout_height=@dimen/tall → 300dp × 2.0 = 600px"
    );
    // enabled do Button: inspeciona o estado host
    let btn_ref = {
        let w =
            e.fw.objects
                .iter()
                .find_map(|(k, v)| matches!(v, HostObj::Window { .. }).then_some(*k))
                .expect("window");
        let content = match e.fw.get(w) {
            Some(HostObj::Window { content }) => content.expect("content"),
            _ => panic!("window"),
        };
        match e.fw.get(content) {
            Some(HostObj::View { children, .. }) => children[1],
            _ => panic!("raiz"),
        }
    };
    match e.fw.get(btn_ref) {
        Some(HostObj::View { enabled, .. }) => {
            assert!(!enabled, "enabled=@bool/off → false (não default true)");
        }
        _ => panic!("btn host"),
    }

    // NÃO resolve → INFLATE tipado:
    // (a) @dimen inexistente
    let mut arsc2 = common::apkfix::ArscFix::new();
    let l2 = arsc2.add_layout("main");
    let d_fantasma = 0x7F99_0001u32; // resid que não existe no arsc
    let bad = container(vec![AxNode::new(
        "TextView",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Ref(d_fantasma)),
        ],
        vec![],
    )]);
    let apk2 = build_apk(
        "com.test.refs2",
        "LR2;",
        arsc2.build(),
        vec![("res/layout/main.xml", build_axml(&bad))],
    );
    let mut e = engine_with_layout(apk2, "LR2;", "com.test.refs2", l2);
    let err = e
        .launch_app("LR2;", "com.test.refs2", Vec::new())
        .expect_err("@dimen fantasma não pode virar default silencioso");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("referência não resolvida"), "{rde}");
        }
        other => panic!("esperava INFLATE, veio {other:?}"),
    }

    // (b) tipo errado (@string onde se esperava dimensão)
    let mut arsc3 = common::apkfix::ArscFix::new();
    let l3 = arsc3.add_layout("main");
    let s3 = arsc3.add_string("nao_dimen", "ops");
    let wrong = container(vec![AxNode::new(
        "TextView",
        vec![
            a(true, "layout_width", AxVal::Int(-1)),
            a(true, "layout_height", AxVal::Ref(s3)),
        ],
        vec![],
    )]);
    let apk3 = build_apk(
        "com.test.refs3",
        "LR3;",
        arsc3.build(),
        vec![("res/layout/main.xml", build_axml(&wrong))],
    );
    let mut e = engine_with_layout(apk3, "LR3;", "com.test.refs3", l3);
    let err = e
        .launch_app("LR3;", "com.test.refs3", Vec::new())
        .expect_err("@string em layout_height é erro tipado");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("esperado dimensão"), "{rde}");
        }
        other => panic!("esperava INFLATE, veio {other:?}"),
    }
    let _ = d_px;
}

// ── issue #61: seleção de config do layout NÃO é mais cega à ordem do ZIP ───

/// Device virtual é retrato/tema dia: com default + -land disponíveis, o
/// DEFAULT vence (antes: ordem do ZIP arbitrava); só -land → -land usado;
/// res/layoutfoo/ NUNCA é fallback (não é config).
#[test]
fn layout_config_selection_prefers_matching_device() {
    let node = |txt: &str| {
        AxNode::new(
            "LinearLayout",
            vec![a(true, "orientation", AxVal::Int(1))],
            vec![AxNode::new(
                "TextView",
                vec![a(true, "text", AxVal::Str(txt.into()))],
                vec![],
            )],
        )
    };

    // (a) default + land: retrato vence
    let mut arsc = common::apkfix::ArscFix::new();
    let l = arsc.add_layout("main");
    let apk = build_apk(
        "com.test.cfg2",
        "LC;",
        arsc.build(),
        vec![
            ("res/layout/main.xml", build_axml(&node("retrato"))),
            ("res/layout-land/main.xml", build_axml(&node("land"))),
        ],
    );
    let mut e = engine_with_layout(apk, "LC;", "com.test.cfg2", l);
    e.launch_app("LC;", "com.test.cfg2", Vec::new())
        .expect("default existe");
    let tree = e.view_tree().expect("árvore");
    assert_eq!(tree.children[0].text, "retrato", "device retrato → default");

    // (b) só land: land é usado
    let mut arsc = common::apkfix::ArscFix::new();
    let l = arsc.add_layout("main");
    let apk = build_apk(
        "com.test.cfg3",
        "LC;",
        arsc.build(),
        vec![("res/layout-land/main.xml", build_axml(&node("land")))],
    );
    let mut e = engine_with_layout(apk, "LC;", "com.test.cfg3", l);
    e.launch_app("LC;", "com.test.cfg3", Vec::new())
        .expect("land existe");
    let tree = e.view_tree().expect("árvore");
    assert_eq!(tree.children[0].text, "land", "só -land → -land");

    // (c) res/layoutfoo/ NÃO é config — INFLATE tipado (issue #66: probe
    // negativo do fallback promovido a teste)
    let mut arsc = common::apkfix::ArscFix::new();
    let l = arsc.add_layout("main");
    let apk = build_apk(
        "com.test.cfg4",
        "LC;",
        arsc.build(),
        vec![("res/layoutfoo/main.xml", build_axml(&node("foo")))],
    );
    let mut e = engine_with_layout(apk, "LC;", "com.test.cfg4", l);
    let err = e
        .launch_app("LC;", "com.test.cfg4", Vec::new())
        .expect_err("res/layoutfoo não é fallback de config");
    match err {
        VmExit::Error(rde) => assert_eq!(rde.code, "INFLATE", "{rde}"),
        other => panic!("esperava INFLATE, veio {other:?}"),
    }
}

// ── issue #66: attr.res_id populado do resource map (probe promovido) ───────

/// O build_axml do fixture emite resource map (0x0180) — o parser do rd-apk
/// popula XmlAttribute.res_id para attrs android:* (base da resolução de
/// referências tipadas do inflate).
#[test]
fn android_attrs_carry_res_id_from_resource_map() {
    let node = AxNode::new(
        "TextView",
        vec![
            a(true, "text", AxVal::Str("x".into())),
            a(true, "layout_width", AxVal::Int(-1)),
        ],
        vec![],
    );
    let axml = build_axml(&node);
    let doc = rd_apk::axml::parse(&axml).expect("axml parseia");
    let attrs = &doc.root.attrs;
    assert!(attrs.len() >= 2, "2 attrs android:*");
    for at in attrs {
        assert!(at.is_android(), "attr android namespace");
        assert!(
            at.res_id.is_some(),
            "res_id do resource map presente para {:?}",
            at.name
        );
        // ids do fixture são plausíveis (0x0101_0000+n)
        assert!(at.res_id.unwrap() & 0xFFFF_0000 == 0x0101_0000);
    }
}

/// issue #252: the inflate caps follow the active viewport. In `landscape`
/// the width axis is 1440px and the height axis is 720px. So an 800px width
/// (400dp) is accepted, and an 800px height is rejected on the height axis.
#[test]
fn landscape_viewport_swaps_the_axis_caps() {
    let mut arsc = common::apkfix::ArscFix::new();
    let l_wide = arsc.add_layout("w_wide");
    let l_tall = arsc.add_layout("h_tall");
    let s_hi = arsc.add_string("hi", "alto");

    let dp400 = || AxVal::Dim {
        raw: (400 << 8) | 1,
    };
    let container = |tv: AxNode| {
        AxNode::new(
            "LinearLayout",
            vec![
                a(true, "orientation", AxVal::Int(1)),
                a(true, "layout_width", AxVal::Int(-1)),
                a(true, "layout_height", AxVal::Int(-1)),
            ],
            vec![tv],
        )
    };
    let tv = |width: AxVal, height: AxVal| {
        container(AxNode::new(
            "TextView",
            vec![
                a(true, "text", AxVal::Ref(s_hi)),
                a(true, "layout_width", width),
                a(true, "layout_height", height),
            ],
            vec![],
        ))
    };

    let apk_bytes = build_apk(
        "com.test.axis",
        "LH;",
        arsc.build(),
        vec![
            (
                "res/layout/w_wide.xml",
                build_axml(&tv(dp400(), AxVal::Int(-1))),
            ),
            (
                "res/layout/h_tall.xml",
                build_axml(&tv(AxVal::Int(-1), dp400())),
            ),
        ],
    );

    // Landscape: 800px width ≤ 1440 → ACCEPTED (portrait rejects it, see above).
    let mut e = engine_with_layout(apk_bytes.clone(), "LH;", "com.test.axis", l_wide);
    e.m10_set_orientation("landscape").expect("landscape");
    e.launch_app("LH;", "com.test.axis", Vec::new())
        .expect("800px width is legal in landscape");

    // Landscape: 800px height > 720 → INFLATE citing the height axis.
    let mut e = engine_with_layout(apk_bytes, "LH;", "com.test.axis", l_tall);
    e.m10_set_orientation("landscape").expect("landscape");
    let err = e
        .launch_app("LH;", "com.test.axis", Vec::new())
        .expect_err("800px height exceeds the 720px landscape height");
    match err {
        VmExit::Error(rde) => {
            assert_eq!(rde.code, "INFLATE", "{rde}");
            assert!(rde.cause.contains("altura"), "{rde}");
        }
        other => panic!("esperava INFLATE, veio {other:?}"),
    }
}
