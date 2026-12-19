mod common;
use common::*;
use rd_vm::framework::ACTIVITY;
use rd_vm::heap::ElemKind;
use rd_vm::{Engine, ObjRef, Value, VmExit};

const BITMAP: &str = "Landroid/graphics/Bitmap;";
const IMAGE: &str = "Landroid/widget/ImageView;";
const CREATE: &str = "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;";
const SET: &str = "(Landroid/graphics/Bitmap;)V";
const GET: &str = "()Landroid/graphics/drawable/Drawable;";
const RED: i32 = 0xffff_0000u32 as i32;
const BLUE: i32 = 0xff00_00ffu32 as i32;

fn alloc(vm: &mut Engine, class: &str) -> ObjRef {
    let r = vm.heap.alloc_instance(class.into(), vec![]).unwrap();
    vm.attach_host_state(class, r).unwrap();
    r
}

fn bitmap(vm: &mut Engine, w: i32, h: i32) -> ObjRef {
    let class = "Landroid/graphics/Bitmap$Config;";
    let sig = "(Ljava/lang/String;)Landroid/graphics/Bitmap$Config;";
    let name = vm.heap.alloc_string("ARGB_8888".into()).unwrap();
    let args = [Value::Obj(name)];
    let config = vm.invoke_static(class, "valueOf", sig, &args).unwrap();
    let args = [Value::Int(w), Value::Int(h), config];
    let obj = vm.invoke_static(BITMAP, "createBitmap", CREATE, &args);
    obj.unwrap().as_ref().unwrap().unwrap()
}

fn write(vm: &mut Engine, bm: ObjRef, values: &[i32], area: [i32; 6]) -> Result<Value, VmExit> {
    let kind = ElemKind::Int;
    let data = vm.heap.alloc_array(kind, values.len(), "[I").unwrap();
    *vm.heap.array_elems_mut(data).unwrap() = values.iter().copied().map(Value::Int).collect();
    let mut args = vec![Value::Obj(data)];
    args.extend(area.map(Value::Int));
    vm.invoke_instance(bm, "setPixels", "([IIIIIII)V", &args)
}

fn pixel(vm: &mut Engine, bm: ObjRef, x: i32, y: i32) -> i32 {
    let args = [Value::Int(x), Value::Int(y)];
    let result = vm.invoke_instance(bm, "getPixel", "(II)I", &args);
    result.unwrap().as_int().unwrap()
}

#[test]
fn bitmap_negative_stride_and_partial_writes_are_atomic() {
    let mut vm = Engine::new(vec![], Default::default());
    let bm = bitmap(&mut vm, 3, 2);
    let input = [BLUE, RED, 0, RED, BLUE];
    write(&mut vm, bm, &input, [3, -3, 1, 0, 2, 2]).unwrap();
    assert_eq!(pixel(&mut vm, bm, 0, 0), 0);
    assert_eq!(pixel(&mut vm, bm, 1, 0), RED);
    assert_eq!(pixel(&mut vm, bm, 2, 0), BLUE);
    assert_eq!(pixel(&mut vm, bm, 1, 1), BLUE);
    for area in [[0, -3, 1, 0, 2, 2], [0, i32::MAX, 1, 0, 2, 2]] {
        let err = write(&mut vm, bm, &input, area);
        let class = "Ljava/lang/ArrayIndexOutOfBoundsException;";
        assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == class));
    }
    let err = write(&mut vm, bm, &input, [0, 1, 0, 0, 2, 2]);
    let class = "Ljava/lang/IllegalArgumentException;";
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == class));
    assert_eq!(pixel(&mut vm, bm, 1, 0), RED);
    assert_eq!(pixel(&mut vm, bm, 1, 1), BLUE);
    let large = bitmap(&mut vm, 4096, 4096);
    let err = write(&mut vm, large, &[BLUE], [0, 1, 0, 0, 1, 1]);
    let class = "Ljava/lang/OutOfMemoryError;";
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == class));
    assert_eq!(pixel(&mut vm, large, 0, 0), 0);
}

#[test]
fn bitmap_copy_isolated_from_later_writes() {
    let mut vm = Engine::new(vec![], Default::default());
    let bm = bitmap(&mut vm, 2, 1);
    write(&mut vm, bm, &[RED, BLUE], [0, 2, 0, 0, 2, 1]).unwrap();
    let config = "()Landroid/graphics/Bitmap$Config;";
    let config = vm.invoke_instance(bm, "getConfig", config, &[]).unwrap();
    let sig = "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;";
    let args = [config, Value::Int(0)];
    let copy = vm.invoke_instance(bm, "copy", sig, &args).unwrap();
    let copy = copy.as_ref().unwrap().unwrap();
    let args = [0, 0, BLUE].map(Value::Int);
    vm.invoke_instance(bm, "setPixel", "(III)V", &args).unwrap();
    assert_eq!(pixel(&mut vm, bm, 0, 0), BLUE);
    assert_eq!(pixel(&mut vm, copy, 0, 0), RED);
    let err = vm.invoke_instance(copy, "setPixel", "(III)V", &args);
    let class = "Ljava/lang/IllegalStateException;";
    assert!(matches!(err, Err(VmExit::Exception(t)) if t.class == class));
    vm.invoke_instance(bm, "eraseColor", "(I)V", &[Value::Int(0)])
        .unwrap();
    assert_eq!(pixel(&mut vm, bm, 1, 0), 0);
    assert_eq!(pixel(&mut vm, copy, 1, 0), BLUE);
}

fn window(vm: &mut Engine, class: &str, bm: ObjRef) -> ObjRef {
    let activity = alloc(vm, ACTIVITY);
    vm.fw.current_activity = Some(activity);
    let view = alloc(vm, class);
    let sig = "(Landroid/view/View;)V";
    vm.invoke_instance(activity, "setContentView", sig, &[Value::Obj(view)])
        .unwrap();
    vm.invoke_instance(view, "setImageBitmap", SET, &[Value::Obj(bm)])
        .unwrap();
    view
}

#[test]
fn image_view_repaints_same_size_pixels_and_clears_the_drawable() {
    let mut vm = Engine::new(vec![], Default::default());
    let bm = bitmap(&mut vm, 2, 1);
    write(&mut vm, bm, &[RED, BLUE], [0, 2, 0, 0, 2, 1]).unwrap();
    let view = window(&mut vm, IMAGE, bm);
    let drawable = vm.invoke_instance(view, "getDrawable", GET, &[]).unwrap();
    let drawable = drawable.as_ref().unwrap().unwrap();
    let sig = "()Landroid/graphics/Bitmap;";
    let back = vm.invoke_instance(drawable, "getBitmap", sig, &[]);
    assert_eq!(back.unwrap(), Value::Obj(bm));
    let width = vm.invoke_instance(drawable, "getIntrinsicWidth", "()I", &[]);
    assert_eq!(width.unwrap(), Value::Int(2));
    vm.gc();
    vm.draw_frame().unwrap();
    let model = vm.screen_model();
    assert_eq!(model.images.len(), 1);
    assert_eq!(model.images[0].bounds, [0, 540, 720, 900]);
    let mut rgb = vec![0; 720 * 1440 * 3];
    vm.rasterize_frame(&mut rgb, 720, 1440);
    let start = 720 * 720 * 3;
    assert_eq!(&rgb[start..start + 3], &[255, 0, 0]);
    assert_eq!(&rgb[start + 1080..start + 1083], &[0, 0, 255]);
    write(&mut vm, bm, &[BLUE, RED], [0, 2, 0, 0, 2, 1]).unwrap();
    vm.draw_frame().unwrap();
    assert_ne!(model.fingerprint, vm.screen_model().fingerprint);
    vm.rasterize_frame(&mut rgb, 720, 1440);
    assert_eq!(&rgb[start..start + 3], &[0, 0, 255]);
    vm.invoke_instance(view, "setImageBitmap", SET, &[Value::Null])
        .unwrap();
    // 清空最后一张图时要丢弃上一帧，纯宿主窗口连续取帧不应再分配 Canvas。
    let before = vm.heap_used();
    for _ in 0..3 {
        assert_eq!(vm.draw_frame().unwrap(), 0);
        assert_eq!(vm.heap_used(), before);
    }
    assert!(vm.screen_model().images.is_empty());
    let cleared = vm.invoke_instance(view, "getDrawable", GET, &[]);
    assert_eq!(cleared.unwrap(), Value::Null);
}

fn use_matrix(vm: &mut Engine, view: ObjRef) {
    let scale = "Landroid/widget/ImageView$ScaleType;";
    let sig = "(Ljava/lang/String;)Landroid/widget/ImageView$ScaleType;";
    let args = [Value::Obj(vm.heap.alloc_string("MATRIX".into()).unwrap())];
    let mode = vm.invoke_static(scale, "valueOf", sig, &args).unwrap();
    let sig = "(Landroid/widget/ImageView$ScaleType;)V";
    vm.invoke_instance(view, "setScaleType", sig, &[mode])
        .unwrap();
}

#[test]
fn image_view_dex_super_draw_uses_a_snapshot_of_the_guest_matrix_once() {
    let mut b = DexBuilder::new();
    let class = "LMatrixImage;";
    let cls = b.class(class, IMAGE);
    let canvas = "Landroid/graphics/Canvas;";
    let proto = b.proto_idx("V", vec![canvas.into()]);
    let base = b.method_idx(IMAGE, proto, "onDraw");
    let mut body = op35c(0x6f, 2, base, [0, 1, 0, 0, 0]);
    body.extend(op10x(0x0e));
    let code = b.code(2, 2, 2, body);
    b.r#virtual(cls, "onDraw", "V", vec![canvas], ACC_PUBLIC, Some(code));
    let mut vm = engine_of(&b);
    let bm = bitmap(&mut vm, 2, 1);
    write(&mut vm, bm, &[RED, BLUE], [0, 2, 0, 0, 2, 1]).unwrap();
    let view = window(&mut vm, class, bm);
    use_matrix(&mut vm, view);
    let matrix = vm.new_instance("Landroid/graphics/Matrix;").unwrap();
    let delta = [Value::Float(1.0), Value::Float(1.0)];
    vm.invoke_instance(matrix, "setTranslate", "(FF)V", &delta)
        .unwrap();
    let sig = "(Landroid/graphics/Matrix;)V";
    vm.invoke_instance(view, "setImageMatrix", sig, &[Value::Obj(matrix)])
        .unwrap();
    vm.invoke_instance(matrix, "reset", "()V", &[]).unwrap();
    assert_eq!(vm.draw_frame().unwrap(), 1);
    let mut rgb = [0; 4 * 3 * 3];
    vm.rasterize_frame(&mut rgb, 4, 3);
    assert_eq!(&rgb[15..21], &[255, 0, 0, 0, 0, 255]);
    assert_eq!(&rgb[..15], &[0; 15]);
}

#[test]
fn skewed_image_keeps_its_pixel_bounds_and_fingerprint() {
    let mut vm = Engine::new(vec![], Default::default());
    let bm = bitmap(&mut vm, 2, 2);
    let area = [0, 2, 0, 0, 2, 2];
    let view = window(&mut vm, IMAGE, bm);
    use_matrix(&mut vm, view);
    let m = vm.new_instance("Landroid/graphics/Matrix;").unwrap();
    // 变换后左上角和右下角的横坐标都为 2，但整张图覆盖 4 列的范围。
    for (name, dx) in [("setSkew", -1.0), ("postTranslate", 2.0)] {
        let args = [Value::Float(dx), Value::Float(0.0)];
        vm.invoke_instance(m, name, "(FF)V", &args).unwrap();
    }
    let sig = "(Landroid/graphics/Matrix;)V";
    vm.invoke_instance(view, "setImageMatrix", sig, &[Value::Obj(m)])
        .unwrap();
    let mut previous = None;
    for (color, expected) in [(RED, [255, 0, 0]), (BLUE, [0, 0, 255])] {
        write(&mut vm, bm, &[color; 4], area).unwrap();
        assert_eq!(vm.draw_frame().unwrap(), 1);
        let model = vm.screen_model();
        assert_eq!(model.images[0].bounds, [0, 0, 4, 2]);
        assert_ne!(previous, Some(model.fingerprint));
        previous = Some(model.fingerprint);
        let mut rgb = [0; 4 * 2 * 3];
        vm.rasterize_frame(&mut rgb, 4, 2);
        assert_eq!(&rgb[6..9], &expected);
    }
}

#[test]
fn rectf_contains_rectf_checks_all_four_sides() {
    let mut vm = Engine::new(vec![], Default::default());
    let rect = "Landroid/graphics/RectF;";
    let outer = alloc(&mut vm, rect);
    let inner = alloc(&mut vm, rect);
    let edges = [0.0, 0.0, 12.0, 6.0].map(Value::Float);
    vm.invoke_instance(outer, "set", "(FFFF)V", &edges).unwrap();
    let sig = "(Landroid/graphics/RectF;)Z";
    for (x, expected) in [(0.0, 1), (2.0, 1), (-0.5, 0)] {
        let edges = [x, 0.0, 12.0, 6.0].map(Value::Float);
        vm.invoke_instance(inner, "set", "(FFFF)V", &edges).unwrap();
        let args = [Value::Obj(inner)];
        let result = vm.invoke_instance(outer, "contains", sig, &args);
        assert_eq!(result.unwrap(), Value::Int(expected));
    }
}
