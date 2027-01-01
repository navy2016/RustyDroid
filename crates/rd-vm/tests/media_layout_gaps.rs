//! Gaps found by a real casual game on the headless runtime:
//! 1. M3 XML layouts: a DEX `GameView` weighted inside a host LinearLayout
//!    must receive the leftover height (touch/drag reach it).
//! 2. AlertDialog must appear in the post-tap dump.
//! 3. android.media SoundPool/AudioAttributes must resolve (silent, no crash),
//!    and `Class.newInstance()` must work for platform classes.

#[macro_use]
mod common;
use common::*;
use rd_vm::framework::HostObj;
use rd_vm::value::Value;

/// Activity → Window → `content` (the XML root), as `setContentView` leaves it.
fn install_window(e: &mut rd_vm::Engine, content: u32) -> u32 {
    let activity = e
        .heap
        .alloc_instance("Landroid/app/Activity;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/app/Activity;", activity)
        .unwrap();
    let window = e
        .heap
        .alloc_instance("Landroid/view/Window;".into(), vec![])
        .unwrap();
    e.fw.objects.insert(
        window,
        HostObj::Window {
            content: Some(content),
        },
    );
    e.fw.objects.insert(
        activity,
        HostObj::Activity {
            window: Some(window),
            finished: false,
            intent: None,
        },
    );
    e.fw.current_activity = Some(activity);
    activity
}

fn host_view(e: &mut rd_vm::Engine, class: &str) -> u32 {
    let v = e.heap.alloc_instance(class.into(), vec![]).unwrap();
    e.attach_host_state(class, v).unwrap();
    v
}

fn params(e: &mut rd_vm::Engine, width: i32, height: i32, weight: Option<f32>) -> u32 {
    let p = e
        .heap
        .alloc_instance("Landroid/widget/LinearLayout$LayoutParams;".into(), vec![])
        .unwrap();
    e.heap.put_field(p, "width", Value::Int(width)).unwrap();
    e.heap.put_field(p, "height", Value::Int(height)).unwrap();
    e.heap
        .put_field(p, "weight", Value::Float(weight.unwrap_or(0.0)))
        .unwrap();
    p
}

fn add(e: &mut rd_vm::Engine, parent: u32, child: u32, p: u32) {
    e.invoke_instance(
        parent,
        "addView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &[Value::Obj(child), Value::Obj(p)],
    )
    .unwrap();
}

fn bounds(e: &rd_vm::Engine, v: u32) -> (i32, i32, i32, i32) {
    match e.fw.get(v) {
        Some(HostObj::View { x, y, w, h, .. }) => (*x, *y, *w, *h),
        other => panic!("not a view: {other:?}"),
    }
}

#[test]
fn weighted_dex_view_under_host_linear_layout_fills_leftover_height() {
    let mut b = DexBuilder::new();
    b.class("LGameView;", "Landroid/view/View;");
    let mut e = engine_of(&b);

    let root = host_view(&mut e, "Landroid/widget/LinearLayout;");
    e.invoke_instance(root, "setOrientation", "(I)V", &[Value::Int(1)])
        .unwrap();

    // header: wrap-content host TextView (48px touch row)
    let header = host_view(&mut e, "Landroid/widget/TextView;");
    let p = params(&mut e, -1, -2, None);
    add(&mut e, root, header, p);

    // game: DEX view, match-parent width, height 0 + weight 1 → rest of window
    let game = e.heap.alloc_instance("LGameView;".into(), vec![]).unwrap();
    e.attach_host_state("LGameView;", game).unwrap();
    let p = params(&mut e, -1, 0, Some(1.0));
    add(&mut e, root, game, p);

    install_window(&mut e, root);
    e.ensure_laid_out().unwrap();

    let (vw, vh) = e.viewport_px();
    let (_, hy, _, hh) = bounds(&e, header);
    assert_eq!((hy, hh), (0, 48), "header keeps its wrap-content row");
    let (gx, gy, gw, gh) = bounds(&e, game);
    assert_eq!(
        (gx, gy),
        (0, 48),
        "weighted GameView must start below the header, not at the window top"
    );
    assert_eq!(gw, vw);
    assert_eq!(
        gh,
        vh - 48,
        "weighted GameView must take the leftover height"
    );
}

#[test]
fn dex_color_fill_respects_the_sibling_toolbar_and_parent_clip_children() {
    let mut b = DexBuilder::new();
    let canvas = "Landroid/graphics/Canvas;";
    let view = b.class("LColorView;", "Landroid/view/View;");
    let proto = b.proto_idx("V", vec!["I".into()]);
    let fill = b.method_idx(canvas, proto, "drawColor");
    let mut code = op11n(0x12, 0, -1);
    code.extend(op35c(0x6e, 2, fill, [2, 0, 0, 0, 0]));
    code.extend(op10x(0x0e));
    let body = Some(b.code(3, 2, 2, code));
    b.r#virtual(view, "onDraw", "V", vec![canvas], ACC_PUBLIC, body);
    let linear = "Landroid/widget/LinearLayout;";
    let group = b.class("LDrawGroup;", linear);
    let proto = b.proto_idx("V", vec![canvas.into()]);
    let dispatch = b.method_idx(linear, proto, "dispatchDraw");
    let mut code = op35c(0x6f, 2, dispatch, [0, 1, 0, 0, 0]);
    code.extend(op10x(0x0e));
    b.r#virtual(
        group,
        "dispatchDraw",
        "V",
        vec![canvas],
        ACC_PUBLIC,
        Some(b.code(2, 2, 2, code)),
    );
    for parent in [linear, "LDrawGroup;"] {
        let mut vm = engine_of(&b);
        let root = host_view(&mut vm, parent);
        vm.invoke_instance(root, "setOrientation", "(I)V", &[Value::Int(1)])
            .unwrap();
        for (class, height) in [
            ("Landroid/view/View;", 2),
            ("LColorView;", 4),
            ("Landroid/widget/GridLayout;", 2),
        ] {
            let child = host_view(&mut vm, class);
            let lp = params(&mut vm, -1, height, None);
            add(&mut vm, root, child, lp);
        }
        install_window(&mut vm, root);
        for clip in [true, false] {
            if !clip {
                let off = [Value::Int(0)];
                vm.invoke_instance(root, "setClipChildren", "(Z)V", &off)
                    .unwrap();
            }
            assert_eq!(vm.draw_frame().unwrap(), 1);
            let mut pixels = [0; 8 * 3];
            vm.rasterize_frame(&mut pixels, 1, 8);
            for (y, pixel) in pixels.chunks_exact(3).enumerate() {
                let filled = !clip || (2..6).contains(&y);
                let expected = if filled { [255; 3] } else { [0; 3] };
                assert_eq!(pixel, expected, "parent={parent}, clip={clip}, y={y}");
            }
        }
    }
}

#[test]
fn dialog_callbacks_change_the_current_frame_without_an_extra_tick() {
    const DIALOG: &str = "Landroid/app/Dialog;";
    const CONTENT: &str = "LFrameContent;";
    const SHOW: &str = "LShowDialog;";
    const HIDE: &str = "LDismissDialog;";
    let mut b = DexBuilder::new();
    b.class(CONTENT, "Landroid/view/View;");
    let void = b.proto_idx("V", vec![]);
    for (task, action) in [(SHOW, "show"), (HIDE, "dismiss")] {
        let cls = b.class(task, "Ljava/lang/Object;");
        b.instance_field(cls, "dialog", DIALOG);
        let field = b.field_idx(task, DIALOG, "dialog");
        let method = b.method_idx(DIALOG, void, action);
        let mut run = op22c(0x54, 0, 1, field);
        run.extend(op35c(0x6e, 1, method, [0, 0, 0, 0, 0]));
        run.extend(op10x(0x0e));
        let code = b.code(2, 1, 1, run);
        b.r#virtual(cls, "run", "V", vec![], ACC_PUBLIC, Some(code));
    }

    let mut e = engine_of(&b);
    let content = host_view(&mut e, CONTENT);
    let activity = install_window(&mut e, content);
    let handler = host_view(&mut e, "Landroid/os/Handler;");
    let dialog = host_view(&mut e, DIALOG);
    let ctx = [Value::Obj(activity)];
    let init = "(Landroid/content/Context;)V";
    e.invoke_instance(dialog, "<init>", init, &ctx).unwrap();
    let body = host_view(&mut e, "Landroid/widget/TextView;");
    let sig = "(Landroid/view/View;)V";
    let args = [Value::Obj(body)];
    e.invoke_instance(dialog, "setContentView", sig, &args)
        .unwrap();

    let frame = |e: &mut rd_vm::Engine| {
        let before = e.fw.clock();
        e.draw_frame().unwrap();
        assert_eq!(e.fw.clock(), before + 16);
        let mut rgb = [255; 3 * 8 * 8];
        e.rasterize_frame(&mut rgb, 8, 8);
        rgb
    };
    let clear = frame(&mut e);
    for (class, showing) in [(SHOW, true), (HIDE, false), (SHOW, true)] {
        let task = host_view(&mut e, class);
        let target = Value::Obj(dialog);
        e.heap.put_field(task, "dialog", target).unwrap();
        let args = [Value::Obj(task), Value::Long(16)];
        let sig = "(Ljava/lang/Runnable;J)Z";
        e.invoke_instance(handler, "postDelayed", sig, &args)
            .unwrap();
        let pixels = frame(&mut e);
        assert_eq!(e.m8_dialog(dialog).unwrap().showing, showing);
        assert_eq!(pixels != clear, showing);
    }
    assert!(e.key_event("BACK").unwrap().delivered);
    assert!(!e.m8_dialog(dialog).unwrap().showing);
    assert_eq!(frame(&mut e), clear);
    assert!(!e.activity_is_finished());
}

#[test]
fn alert_dialog_is_listed_in_post_tap_dump() {
    let mut e = rd_vm::Engine::new(Vec::new(), rd_vm::VmConfig::default());
    let b = e
        .heap
        .alloc_instance("Landroid/app/AlertDialog$Builder;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/app/AlertDialog$Builder;", b)
        .unwrap();
    let title = Value::Obj(e.heap.alloc_string("Apagar?".into()).unwrap());
    e.invoke_instance(
        b,
        "setTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[title],
    )
    .unwrap();
    let msg = Value::Obj(e.heap.alloc_string("Confirma exclusão?".into()).unwrap());
    e.invoke_instance(
        b,
        "setMessage",
        "(Ljava/lang/CharSequence;)Landroid/app/AlertDialog$Builder;",
        &[msg],
    )
    .unwrap();
    let ok = Value::Obj(e.heap.alloc_string("Sim".into()).unwrap());
    e.invoke_instance(
        b,
        "setPositiveButton",
        "(Ljava/lang/CharSequence;Landroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
        &[ok, Value::Null],
    )
    .unwrap();
    e.invoke_instance(b, "show", "()Landroid/app/AlertDialog;", &[])
        .unwrap();

    let dump = e.dump_ui();
    assert!(
        dump.contains("--- dialog window"),
        "dialog window missing from dump: {dump}"
    );
    assert!(dump.contains("text=\"Apagar?\""), "title missing: {dump}");
    assert!(
        dump.contains("text=\"Confirma exclusão?\""),
        "message missing: {dump}"
    );
    assert!(
        dump.contains("Button") && dump.contains("text=\"Sim\""),
        "dialog button missing: {dump}"
    );
}

#[test]
fn alert_neutral_button_is_the_live_view_and_accepts_a_dex_click_replacement() {
    const BUILDER: &str = "Landroid/app/AlertDialog$Builder;";
    const DIALOG: &str = "Landroid/app/AlertDialog;";
    const BUTTON: &str = "Landroid/widget/Button;";
    const VIEW: &str = "Landroid/view/View;";
    const LISTENER: &str = "Landroid/view/View$OnClickListener;";
    const PROBE: &str = "LButtonProbe;";
    let mut b = DexBuilder::new();
    let probe = b.class(PROBE, "Ljava/lang/Object;");
    b.instance_field(probe, "seen", VIEW);
    let seen = b.field_idx(PROBE, VIEW, "seen");
    let mut clicked = op22c(0x5b, 1, 0, seen);
    clicked.extend(op10x(0x0e));
    b.r#virtual(
        probe,
        "onClick",
        "V",
        vec![VIEW],
        ACC_PUBLIC,
        Some(b.code(2, 2, 0, clicked)),
    );
    let getter = b.proto_idx(BUTTON, vec!["I".into()]);
    let get = b.method_idx(DIALOG, getter, "getButton");
    let setter = b.proto_idx("V", vec![LISTENER.into()]);
    let set = b.method_idx(VIEW, setter, "setOnClickListener");
    let mut bind = op11n(0x12, 0, -3);
    bind.extend(op35c(0x6e, 2, get, [2, 0, 0, 0, 0]));
    bind.extend(op11x(0x0c, 0));
    bind.extend(op35c(0x6e, 2, set, [0, 1, 0, 0, 0]));
    bind.extend(op11x(0x11, 0));
    b.r#virtual(
        probe,
        "bind",
        BUTTON,
        vec![DIALOG],
        ACC_PUBLIC,
        Some(b.code(3, 2, 2, bind)),
    );
    let mut e = engine_of(&b);
    let content = host_view(&mut e, VIEW);
    let activity = install_window(&mut e, content);
    let builder = host_view(&mut e, BUILDER);
    let init = "(Landroid/content/Context;)V";
    let ctx = [Value::Obj(activity)];
    e.invoke_instance(builder, "<init>", init, &ctx).unwrap();
    let cancel = format!("(Z){BUILDER}");
    let off = [Value::Int(0)];
    e.invoke_instance(builder, "setCancelable", &cancel, &off)
        .unwrap();
    let click = "Landroid/content/DialogInterface$OnClickListener;";
    let sig = format!("(I{click}){BUILDER}");
    let neutral = [Value::Int(0x0104_0000), Value::Null];
    let positive = [Value::Int(0x0104_000a), Value::Null];
    e.invoke_instance(builder, "setNeutralButton", &sig, &neutral)
        .unwrap();
    e.invoke_instance(builder, "setPositiveButton", &sig, &positive)
        .unwrap();
    let show = format!("(){DIALOG}");
    let result = e.invoke_instance(builder, "show", &show, &[]).unwrap();
    let dialog = result.as_ref().unwrap().unwrap();
    let listener = host_view(&mut e, PROBE);
    let bind = format!("({DIALOG}){BUTTON}");
    let arg = [Value::Obj(dialog)];
    let bound = e.invoke_instance(listener, "bind", &bind, &arg).unwrap();
    let view = bound.as_ref().unwrap().unwrap();
    assert_eq!(e.heap.class_of(view).unwrap(), BUTTON);
    let id = [Value::Int(0x0102_001b)];
    let find = "(I)Landroid/view/View;";
    let found = e.invoke_instance(dialog, "findViewById", find, &id);
    assert_eq!(found.unwrap(), bound);
    e.ensure_laid_out().unwrap();
    let (x, y, w, h) = bounds(&e, view);
    assert!(w > 0 && h > 0);
    let (x, y) = (x + w / 2, y + h / 2);
    let node = e.view_at_point(x, y).unwrap();
    assert!(node.clickable);
    assert_eq!(node.text, "Cancel");
    assert!(e.key_event("BACK").unwrap().delivered);
    assert!(e.m8_dialog(dialog).unwrap().showing);
    e.heap.put_field(listener, "seen", Value::Null).unwrap();
    let on = [Value::Int(1)];
    let toggle = "setClickable";
    e.invoke_instance(view, toggle, "(Z)V", &off).unwrap();
    assert!(!e.view_at_point(x, y).unwrap().clickable);
    assert!(!e.touch_app(x, y).unwrap());
    assert!(!e.m8_click_dialog_button(dialog, -3).unwrap());
    assert_eq!(e.heap.get_field(listener, "seen").unwrap(), Value::Null);
    let direct = e.invoke_instance(view, "performClick", "()Z", &[]);
    assert_eq!(direct.unwrap(), Value::Int(1));
    assert_eq!(e.heap.get_field(listener, "seen").unwrap(), bound);
    e.heap.put_field(listener, "seen", Value::Null).unwrap();
    e.invoke_instance(view, toggle, "(Z)V", &on).unwrap();
    assert!(e.view_at_point(x, y).unwrap().clickable);
    assert!(e.touch_app(x, y).unwrap());
    assert_eq!(e.heap.get_field(listener, "seen").unwrap(), bound);
    assert!(e.m8_dialog(dialog).unwrap().showing);
    e.invoke_instance(dialog, "dismiss", "()V", &[]).unwrap();
    e.invoke_instance(dialog, "show", "()V", &[]).unwrap();
    let get = "(I)Landroid/widget/Button;";
    let which = [Value::Int(-3)];
    let again = e.invoke_instance(dialog, "getButton", get, &which);
    assert_eq!(again.unwrap(), bound);
    e.heap.put_field(listener, "seen", Value::Null).unwrap();
    let hit = e.invoke_instance(view, "performClick", "()Z", &[]);
    assert_eq!(hit.unwrap(), Value::Int(1));
    assert_eq!(e.heap.get_field(listener, "seen").unwrap(), bound);
    let clear = format!("({LISTENER})V");
    e.invoke_instance(view, "setOnClickListener", &clear, &off)
        .unwrap();
    assert!(!e.m8_click_dialog_button(dialog, -3).unwrap());
    assert!(e.m8_dialog(dialog).unwrap().showing);
    assert!(e.m8_click_dialog_button(dialog, -1).unwrap());
    assert!(!e.m8_dialog(dialog).unwrap().showing);
}

#[test]
fn class_new_instance_works_for_platform_classes() {
    let mut e = rd_vm::Engine::new(Vec::new(), rd_vm::VmConfig::default());
    let name = Value::Obj(
        e.heap
            .alloc_string("android.media.AudioAttributes$Builder".into())
            .unwrap(),
    );
    let class = e
        .invoke_static(
            "Ljava/lang/Class;",
            "forName",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[name],
        )
        .unwrap();
    let Value::Obj(class) = class else {
        panic!("forName returned {class:?}");
    };
    let builder = e
        .invoke_instance(class, "newInstance", "()Ljava/lang/Object;", &[])
        .unwrap();
    let Value::Obj(builder) = builder else {
        panic!("newInstance returned {builder:?}");
    };
    e.invoke_instance(
        builder,
        "setUsage",
        "(I)Landroid/media/AudioAttributes$Builder;",
        &[Value::Int(14)],
    )
    .unwrap();
    let attrs = e
        .invoke_instance(builder, "build", "()Landroid/media/AudioAttributes;", &[])
        .unwrap();
    let Value::Obj(attrs) = attrs else {
        panic!("build returned {attrs:?}");
    };
    assert_eq!(
        e.invoke_instance(attrs, "getUsage", "()I", &[]).unwrap(),
        Value::Int(14)
    );
}

#[test]
fn sound_pool_is_silent_but_consistent() {
    let mut e = rd_vm::Engine::new(Vec::new(), rd_vm::VmConfig::default());
    let pool = e
        .heap
        .alloc_instance("Landroid/media/SoundPool;".into(), vec![])
        .unwrap();
    e.attach_host_state("Landroid/media/SoundPool;", pool)
        .unwrap();
    e.invoke_instance(
        pool,
        "<init>",
        "(III)V",
        &[Value::Int(4), Value::Int(3), Value::Int(0)],
    )
    .unwrap();
    let a = e
        .invoke_instance(
            pool,
            "load",
            "(Landroid/content/Context;II)I",
            &[Value::Null, Value::Int(1), Value::Int(0)],
        )
        .unwrap();
    let b = e
        .invoke_instance(
            pool,
            "load",
            "(Landroid/content/Context;II)I",
            &[Value::Null, Value::Int(2), Value::Int(0)],
        )
        .unwrap();
    assert_ne!(a, Value::Int(0));
    assert_ne!(a, b, "each load gets its own sound id");
    let stream = e
        .invoke_instance(
            pool,
            "play",
            "(IFFIIF)I",
            &[
                a,
                Value::Float(1.0),
                Value::Float(1.0),
                Value::Int(0),
                Value::Int(0),
                Value::Float(1.0),
            ],
        )
        .unwrap();
    assert_ne!(stream, Value::Int(0), "play accepts the request");
    e.invoke_instance(pool, "release", "()V", &[]).unwrap();
}
