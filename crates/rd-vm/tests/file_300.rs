//! Regression tests for issue #300 (`crates/rd-vm/src/jfile.rs` + `android.system.Os`).

use std::sync::Mutex;

use rd_vm::err::VmExit;
use rd_vm::heap::{ElemKind, ObjRef};
use rd_vm::value::Value;
use rd_vm::{Engine, VmConfig};

const ANDROID_OS: &str = "Landroid/system/Os;";
const FILE: &str = "Ljava/io/File;";
const FIS: &str = "Ljava/io/FileInputStream;";
const FOS: &str = "Ljava/io/FileOutputStream;";

static VFS_LOCK: Mutex<()> = Mutex::new(());

fn engine() -> Engine {
    Engine::new(Vec::new(), VmConfig::default())
}

fn jstr(e: &mut Engine, txt: &str) -> Value {
    Value::Obj(e.heap.alloc_string(txt.to_string()).expect("alloc string"))
}

fn byte_buf(e: &mut Engine, data: &[u8]) -> (ObjRef, Value) {
    let arr = e
        .heap
        .alloc_array_zeroed(ElemKind::Int, data.len(), "[B")
        .expect("alloc byte[]");
    let elems = e.heap.array_elems_mut(arr).expect("elems mut");
    for (dst, &b) in elems.iter_mut().zip(data.iter()) {
        *dst = Value::Int(b as i8 as i32);
    }
    (arr, Value::Obj(arr))
}

fn as_obj(v: Value) -> ObjRef {
    match v {
        Value::Obj(r) => r,
        other => panic!("expected Obj, got {other:?}"),
    }
}

fn as_str(e: &Engine, v: Value) -> String {
    e.heap.as_str(as_obj(v)).expect("string").to_string()
}

fn assert_exc(res: Result<Value, VmExit>, expected_class: &str) -> ObjRef {
    match res {
        Err(VmExit::Exception(t)) => {
            assert_eq!(
                t.class, expected_class,
                "unexpected exception {} ({:?})",
                t.class, t.message
            );
            t.obj.unwrap_or(0)
        }
        other => panic!("expected exception {expected_class}, got {other:?}"),
    }
}

fn assert_errno(e: &Engine, res: Result<Value, VmExit>, expected_errno: i32) {
    let exc_obj = assert_exc(res, "Landroid/system/ErrnoException;");
    let errno = e.heap.get_field(exc_obj, "errno").expect("errno field");
    assert_eq!(errno, Value::Int(expected_errno));
}

fn new_java_file(e: &mut Engine, path: &str) -> ObjRef {
    let f = e
        .heap
        .alloc_instance(FILE.to_string(), Vec::new())
        .expect("alloc File");
    let arg = jstr(e, path);
    e.invoke_instance(f, "<init>", "(Ljava/lang/String;)V", &[arg])
        .expect("File.<init>");
    f
}

const CHANNEL: &str = "Ljava/nio/channels/FileChannel;";
const LOCK: &str = "Ljava/nio/channels/FileLock;";
const CHANNEL_BASE: &str = "Ljava/nio/channels/spi/AbstractInterruptibleChannel;";
const WRAPPER: &str = "LChannelWrapper;";

fn output_channel(e: &mut Engine) -> (ObjRef, ObjRef) {
    let dir = new_java_file(e, "/t300_lock");
    e.invoke_instance(dir, "mkdirs", "()Z", &[]).unwrap();
    let file = new_java_file(e, "/t300_lock/db.lock");
    let stream = e.heap.alloc_instance(FOS.into(), vec![]).unwrap();
    e.invoke_instance(stream, "<init>", "(Ljava/io/File;)V", &[Value::Obj(file)])
        .unwrap();
    let sig = "()Ljava/nio/channels/FileChannel;";
    let channel = e.invoke_instance(stream, "getChannel", sig, &[]).unwrap();
    (stream, as_obj(channel))
}

#[test]
fn file_lock_tracks_range_release_and_channel_close() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let (stream, channel) = output_channel(&mut e);
    let sig = "()Ljava/nio/channels/FileChannel;";
    let again = e.invoke_instance(stream, "getChannel", sig, &[]).unwrap();
    assert_eq!(again, Value::Obj(channel));
    let sig = "(JJZ)Ljava/nio/channels/FileLock;";
    let args = [Value::Long(4), Value::Long(8), Value::Int(0)];
    let lock = as_obj(e.invoke_instance(channel, "tryLock", sig, &args).unwrap());
    for (name, value) in [("position", 4), ("size", 8)] {
        let got = e.invoke_instance(lock, name, "()J", &[]).unwrap();
        assert_eq!(got, Value::Long(value));
    }
    let owner = e
        .invoke_instance(lock, "channel", "()Ljava/nio/channels/FileChannel;", &[])
        .unwrap();
    assert_eq!(owner, Value::Obj(channel));
    let valid = |e: &mut Engine, r| e.invoke_instance(r, "isValid", "()Z", &[]).unwrap();
    assert_eq!(valid(&mut e, lock), Value::Int(1));
    e.invoke_instance(lock, "release", "()V", &[]).unwrap();
    assert_eq!(valid(&mut e, lock), Value::Int(0));
    let bad = [Value::Long(i64::MAX), Value::Long(1), Value::Int(0)];
    assert_exc(
        e.invoke_instance(channel, "lock", sig, &bad),
        "Ljava/lang/IllegalArgumentException;",
    );
    let lock = as_obj(e.invoke_instance(channel, "lock", sig, &args).unwrap());
    e.invoke_instance(stream, "close", "()V", &[]).unwrap();
    assert_eq!(valid(&mut e, lock), Value::Int(0));
    e.invoke_instance(channel, "close", "()V", &[]).unwrap();
    assert_exc(
        e.invoke_instance(channel, "lock", sig, &args),
        "Ljava/nio/channels/ClosedChannelException;",
    );
    for class in [FIS, FOS] {
        let stream = e.heap.alloc_instance(class.into(), vec![]).unwrap();
        assert_exc(
            e.invoke_instance(stream, "<init>", "(Ljava/io/File;)V", &[Value::Null]),
            "Ljava/lang/NullPointerException;",
        );
    }
}

#[test]
fn inherited_channel_lock_and_close_dispatch_to_dex_callbacks() {
    use rd_testsupport::vm::*;

    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut b = DexBuilder::new();
    let wrapper = b.class(WRAPPER, CHANNEL);
    let probe = b.class("LChannelProbe;", "Ljava/lang/Object;");
    b.instance_field(wrapper, "delegate", CHANNEL);
    let delegate = b.field_idx(WRAPPER, CHANNEL, "delegate");
    let void = b.proto_idx("V", vec![]);
    let init = b.method_idx(CHANNEL, void, "<init>");
    let ctor = [op35c(0x70, 1, init, [0, 0, 0, 0, 0]), op10x(0x0e)].concat();
    b.direct(
        wrapper,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(1, 1, 1, ctor)),
    );
    let proto = b.proto_idx(LOCK, vec!["J".into(), "J".into(), "Z".into()]);
    let range = b.method_idx(CHANNEL, proto, "lock");
    // Replace the receiver in v0; the two wide parameters occupy v1 through v4.
    let forward = [
        op22c(0x54, 0, 0, delegate),
        vec![0x0674, range, 0],
        op11x(0x0c, 0),
        op11x(0x11, 0),
    ]
    .concat();
    b.r#virtual(
        wrapper,
        "lock",
        LOCK,
        vec!["J", "J", "Z"],
        ACC_PUBLIC,
        Some(b.code(6, 6, 6, forward)),
    );
    let close = b.method_idx(CHANNEL_BASE, void, "close");
    let cleanup = [
        op22c(0x54, 0, 0, delegate),
        op35c(0x6e, 1, close, [0, 0, 0, 0, 0]),
        op10x(0x0e),
    ]
    .concat();
    b.r#virtual(
        wrapper,
        "implCloseChannel",
        "V",
        vec![],
        ACC_PUBLIC,
        Some(b.code(1, 1, 1, cleanup)),
    );
    let no_args = b.proto_idx(LOCK, vec![]);
    let lock = b.method_idx(CHANNEL, no_args, "lock");
    let run = [
        op35c(0x6e, 1, lock, [1, 0, 0, 0, 0]),
        op11x(0x0c, 0),
        op35c(0x6e, 1, close, [1, 0, 0, 0, 0]),
        op11x(0x11, 0),
    ]
    .concat();
    b.direct(
        probe,
        "run",
        LOCK,
        vec![CHANNEL],
        ACC_PUBLIC | ACC_STATIC,
        Some(b.code(2, 1, 1, run)),
    );
    let mut e = engine_of(&b);
    let (_, inner) = output_channel(&mut e);
    let outer = e.new_dex_instance_pub(WRAPPER).unwrap();
    assert!(e.cp.is_subtype(WRAPPER, CHANNEL_BASE));
    assert!(e.heap.get_field(outer, "rd_path").is_err());
    e.heap
        .put_field(outer, "delegate", Value::Obj(inner))
        .unwrap();
    let sig = format!("({CHANNEL}){LOCK}");
    let args = [Value::Obj(outer)];
    let result = e.invoke_static("LChannelProbe;", "run", &sig, &args);
    let lock = as_obj(result.unwrap());
    let owner = e
        .invoke_instance(lock, "channel", "()Ljava/nio/channels/FileChannel;", &[])
        .unwrap();
    assert_eq!(owner, Value::Obj(inner));
    let size = e.invoke_instance(lock, "size", "()J", &[]).unwrap();
    assert_eq!(size, Value::Long(i64::MAX));
    for r in [inner, outer] {
        let open = e.invoke_instance(r, "isOpen", "()Z", &[]).unwrap();
        assert_eq!(open, Value::Int(0));
    }
}

#[test]
fn dex_file_lock_super_constructor_preserves_wide_range_and_shared_flag() {
    use rd_testsupport::vm::*;

    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut b = DexBuilder::new();
    let subclass = "LWrappedLock;";
    let cls = b.class(subclass, LOCK);
    let params = vec![CHANNEL, "J", "J", "Z"];
    let proto = b.proto_idx("V", params.iter().map(|s| s.to_string()).collect());
    let init = b.method_idx(LOCK, proto, "<init>");
    // invoke-direct/range: this, channel, position (2), size (2), shared.
    let code = b.code(7, 7, 7, vec![0x0776, init, 0, 0x000e]);
    b.direct(cls, "<init>", "V", params, ACC_PUBLIC, Some(code));
    let mut e = engine_of(&b);
    let (_, channel) = output_channel(&mut e);
    let lock = e.heap.alloc_instance(subclass.into(), vec![]).unwrap();
    let start = 1i64 << 35;
    let size = 1i64 << 33;
    let args = [
        Value::Obj(channel),
        Value::Long(start),
        Value::Long(size),
        Value::Int(1),
    ];
    let sig = format!("({CHANNEL}JJZ)V");
    e.invoke_instance(lock, "<init>", &sig, &args).unwrap();
    for (name, sig, expected) in [
        ("position", "()J", Value::Long(start)),
        ("size", "()J", Value::Long(size)),
        ("isShared", "()Z", Value::Int(1)),
    ] {
        let value = e.invoke_instance(lock, name, sig, &[]).unwrap();
        assert_eq!(value, expected);
    }
}

#[test]
fn issue_300_os_ftruncate_pwrite_and_lseek_write_enforce_efbig_and_enospc() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let dir = new_java_file(&mut e, "/t300_quota");
    let _ = e.invoke_instance(dir, "mkdirs", "()Z", &[]);

    let p = jstr(&mut e, "/t300_quota/a.bin");
    // O_RDWR (2) | O_CREAT (0o100 = 64) | O_TRUNC (0o1000 = 512)
    let open_flags = 2 | 0o100 | 0o1000;
    let fd = as_obj(
        e.invoke_static(
            ANDROID_OS,
            "open",
            "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
            &[p, Value::Int(open_flags), Value::Int(0o600)],
        )
        .expect("Os.open"),
    );

    // 1. Os.ftruncate(fd, 64 MiB + 1 / 4 GiB / Long.MAX_VALUE) -> ErrnoException(EFBIG = 27)
    // Note: put 64 MiB + 1 first so before-fix fails cleanly on assertion instead of 8 EiB host SIGABRT!
    for huge_len in [64 * 1024 * 1024 + 1, 1i64 << 32, i64::MAX] {
        let res = e.invoke_static(
            ANDROID_OS,
            "ftruncate",
            "(Ljava/io/FileDescriptor;J)V",
            &[Value::Obj(fd), Value::Long(huge_len)],
        );
        assert_errno(&e, res, 27);
    }

    // 2. Os.pwrite at Long.MAX_VALUE - 1 -> ErrnoException(EFBIG = 27)
    let (_, one_byte) = byte_buf(&mut e, &[0x42]);
    let res_pwrite = e.invoke_static(
        ANDROID_OS,
        "pwrite",
        "(Ljava/io/FileDescriptor;[BIIJ)I",
        &[
            Value::Obj(fd),
            one_byte.clone(),
            Value::Int(0),
            Value::Int(1),
            Value::Long(i64::MAX - 1),
        ],
    );
    assert_errno(&e, res_pwrite, 27);

    // 3. Os.lseek(fd, 2_000_000_000L, SEEK_SET) + Os.write -> ErrnoException(EFBIG = 27)
    e.invoke_static(
        ANDROID_OS,
        "lseek",
        "(Ljava/io/FileDescriptor;JI)J",
        &[Value::Obj(fd), Value::Long(2_000_000_000), Value::Int(0)],
    )
    .expect("lseek");
    let res_write = e.invoke_static(
        ANDROID_OS,
        "write",
        "(Ljava/io/FileDescriptor;[BII)I",
        &[Value::Obj(fd), one_byte, Value::Int(0), Value::Int(1)],
    );
    assert_errno(&e, res_write, 27);

    // 4. Total VFS quota: 2 x 64 MiB fills 128 MiB budget; 3rd file ftruncate -> ENOSPC (28)
    let max_file: i64 = 64 * 1024 * 1024;
    e.invoke_static(
        ANDROID_OS,
        "ftruncate",
        "(Ljava/io/FileDescriptor;J)V",
        &[Value::Obj(fd), Value::Long(max_file)],
    )
    .expect("first 64 MiB ftruncate");

    let p2 = jstr(&mut e, "/t300_quota/b.bin");
    let fd2 = as_obj(
        e.invoke_static(
            ANDROID_OS,
            "open",
            "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
            &[p2, Value::Int(open_flags), Value::Int(0o600)],
        )
        .expect("Os.open 2"),
    );
    e.invoke_static(
        ANDROID_OS,
        "ftruncate",
        "(Ljava/io/FileDescriptor;J)V",
        &[Value::Obj(fd2), Value::Long(max_file)],
    )
    .expect("second 64 MiB ftruncate");

    let p3 = jstr(&mut e, "/t300_quota/c.bin");
    let fd3 = as_obj(
        e.invoke_static(
            ANDROID_OS,
            "open",
            "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
            &[p3, Value::Int(open_flags), Value::Int(0o600)],
        )
        .expect("Os.open 3"),
    );
    let res_nospc = e.invoke_static(
        ANDROID_OS,
        "ftruncate",
        "(Ljava/io/FileDescriptor;J)V",
        &[Value::Obj(fd3), Value::Long(4096)],
    );
    assert_errno(&e, res_nospc, 28);

    for f in [fd, fd2, fd3] {
        let _ = e.invoke_static(
            ANDROID_OS,
            "close",
            "(Ljava/io/FileDescriptor;)V",
            &[Value::Obj(f)],
        );
    }
    for name in [
        "/t300_quota/a.bin",
        "/t300_quota/b.bin",
        "/t300_quota/c.bin",
    ] {
        let arg = jstr(&mut e, name);
        let _ = e.invoke_static(ANDROID_OS, "unlink", "(Ljava/lang/String;)V", &[arg]);
    }
}

#[test]
fn issue_300_fis_read_and_fos_write_reject_null_and_bad_bounds_without_panic_or_corruption() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let dir = new_java_file(&mut e, "/t300_io");
    let _ = e.invoke_instance(dir, "mkdirs", "()Z", &[]);

    let fos = e
        .heap
        .alloc_instance(FOS.to_string(), Vec::new())
        .expect("alloc FOS");
    let p_arg = jstr(&mut e, "/t300_io/sample.bin");
    e.invoke_instance(fos, "<init>", "(Ljava/lang/String;)V", &[p_arg])
        .expect("FOS.<init>");

    assert_exc(
        e.invoke_instance(fos, "write", "([B)V", &[Value::Null]),
        "Ljava/lang/NullPointerException;",
    );
    assert_exc(
        e.invoke_instance(
            fos,
            "write",
            "([BII)V",
            &[Value::Null, Value::Int(0), Value::Int(1)],
        ),
        "Ljava/lang/NullPointerException;",
    );
    let (_, payload) = byte_buf(&mut e, b"ABCDEFGH");
    for (off, len) in [(-1, 1), (0, -1), (0, 9), (9, 0), (i32::MAX, 1)] {
        assert_exc(
            e.invoke_instance(
                fos,
                "write",
                "([BII)V",
                &[payload.clone(), Value::Int(off), Value::Int(len)],
            ),
            "Ljava/lang/IndexOutOfBoundsException;",
        );
    }
    e.invoke_instance(fos, "write", "([B)V", &[payload])
        .expect("FOS.write valid");

    let fis = e
        .heap
        .alloc_instance(FIS.to_string(), Vec::new())
        .expect("alloc FIS");
    let p_arg2 = jstr(&mut e, "/t300_io/sample.bin");
    e.invoke_instance(fis, "<init>", "(Ljava/lang/String;)V", &[p_arg2])
        .expect("FIS.<init>");

    // Advance pos to 1 so pos + (-1 as usize) previously wrapped to 0 and panicked f[1..0]!
    assert_eq!(
        e.invoke_instance(fis, "read", "()I", &[]).expect("read 1"),
        Value::Int(b'A' as i32)
    );

    let (buf_ref, buf_val) = byte_buf(&mut e, &[0x7a, 0x7a, 0x7a, 0x7a]);
    assert_exc(
        e.invoke_instance(fis, "read", "([B)I", &[Value::Null]),
        "Ljava/lang/NullPointerException;",
    );
    assert_exc(
        e.invoke_instance(
            fis,
            "read",
            "([BII)I",
            &[Value::Null, Value::Int(0), Value::Int(1)],
        ),
        "Ljava/lang/NullPointerException;",
    );

    for (off, len) in [(0, -1), (-1, 2), (0, 100), (5, 0), (i32::MAX, 1)] {
        assert_exc(
            e.invoke_instance(
                fis,
                "read",
                "([BII)I",
                &[buf_val.clone(), Value::Int(off), Value::Int(len)],
            ),
            "Ljava/lang/IndexOutOfBoundsException;",
        );
    }
    let elems = e.heap.as_array_elems(buf_ref).expect("elems").0;
    assert_eq!(elems[0], Value::Int(0x7a));

    assert_eq!(
        e.invoke_instance(
            fis,
            "read",
            "([BII)I",
            &[buf_val, Value::Int(0), Value::Int(3)],
        )
        .expect("valid read"),
        Value::Int(3)
    );
    let elems_after = e.heap.as_array_elems(buf_ref).expect("elems").0;
    assert_eq!(elems_after[0], Value::Int(b'B' as i32));
    assert_eq!(elems_after[1], Value::Int(b'C' as i32));
    assert_eq!(elems_after[2], Value::Int(b'D' as i32));
    assert_eq!(elems_after[3], Value::Int(0x7a));
}

#[test]
fn issue_300_absolute_normalization_realpath_empty_file_npe_and_rename_subtree() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();

    // 1. Canonicalization of `/./` and `/../` across File and Os + Os.realpath
    let files_dir = new_java_file(&mut e, "/t300_paths/pkg/files");
    e.invoke_instance(files_dir, "mkdirs", "()Z", &[])
        .expect("mkdirs");
    let cache_dir = new_java_file(&mut e, "/t300_paths/pkg/cache");
    e.invoke_instance(cache_dir, "mkdirs", "()Z", &[])
        .expect("mkdirs cache");

    let f_hello = new_java_file(&mut e, "/t300_paths/pkg/files/a.txt");
    assert_eq!(
        e.invoke_instance(f_hello, "createNewFile", "()Z", &[])
            .expect("createNewFile"),
        Value::Int(1)
    );

    let unnorm = jstr(&mut e, "/t300_paths/pkg/cache/../files/./a.txt");
    let fd = as_obj(
        e.invoke_static(
            ANDROID_OS,
            "open",
            "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
            &[unnorm, Value::Int(0), Value::Int(0)],
        )
        .expect("Os.open unnormalized path"),
    );
    e.invoke_static(
        ANDROID_OS,
        "close",
        "(Ljava/io/FileDescriptor;)V",
        &[Value::Obj(fd)],
    )
    .expect("Os.close");

    let rp_arg = jstr(&mut e, "/t300_paths/../t300_paths/pkg/cache/../files");
    let rp = e
        .invoke_static(
            ANDROID_OS,
            "realpath",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[rp_arg],
        )
        .expect("Os.realpath");
    assert_eq!(as_str(&e, rp), "/t300_paths/pkg/files");

    // 2. Relative leading `..` preserved in File.getPath()
    let rel = new_java_file(&mut e, "../a");
    let rel_path = e
        .invoke_instance(rel, "getPath", "()Ljava/lang/String;", &[])
        .expect("getPath");
    assert_eq!(as_str(&e, rel_path), "../a");

    // 3. `new File("")` does NOT alias root `/`
    let empty_f = new_java_file(&mut e, "");
    assert_eq!(
        e.invoke_instance(empty_f, "exists", "()Z", &[])
            .expect("exists"),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(empty_f, "isDirectory", "()Z", &[])
            .expect("isDirectory"),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(empty_f, "mkdirs", "()Z", &[])
            .expect("mkdirs"),
        Value::Int(0)
    );
    assert_exc(
        e.invoke_instance(empty_f, "createNewFile", "()Z", &[]),
        "Ljava/io/IOException;",
    );
    let empty_os_arg = jstr(&mut e, "");
    let empty_stat = e.invoke_static(
        ANDROID_OS,
        "stat",
        "(Ljava/lang/String;)Landroid/system/StructStat;",
        &[empty_os_arg],
    );
    assert_errno(&e, empty_stat, 2);

    // 4. NullPointerException on null constructor / compareTo / renameTo / createTempFile args
    let raw_f = e
        .heap
        .alloc_instance(FILE.to_string(), Vec::new())
        .expect("alloc File");
    assert_exc(
        e.invoke_instance(raw_f, "<init>", "(Ljava/lang/String;)V", &[Value::Null]),
        "Ljava/lang/NullPointerException;",
    );
    assert_exc(
        e.invoke_instance(
            raw_f,
            "<init>",
            "(Ljava/io/File;Ljava/lang/String;)V",
            &[Value::Obj(files_dir), Value::Null],
        ),
        "Ljava/lang/NullPointerException;",
    );
    assert_exc(
        e.invoke_instance(f_hello, "compareTo", "(Ljava/io/File;)I", &[Value::Null]),
        "Ljava/lang/NullPointerException;",
    );
    assert_exc(
        e.invoke_instance(f_hello, "renameTo", "(Ljava/io/File;)Z", &[Value::Null]),
        "Ljava/lang/NullPointerException;",
    );
    let tmp_suf = jstr(&mut e, ".tmp");
    assert_exc(
        e.invoke_static(
            FILE,
            "createTempFile",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/io/File;",
            &[Value::Null, tmp_suf],
        ),
        "Ljava/lang/NullPointerException;",
    );

    // 5. File.renameTo moves entire directory subtrees atomically
    let tree_sub = new_java_file(&mut e, "/t300_paths/pkg/src_dir/nested");
    assert_eq!(
        e.invoke_instance(tree_sub, "mkdirs", "()Z", &[])
            .expect("mkdirs subtree"),
        Value::Int(1)
    );
    let leaf = new_java_file(&mut e, "/t300_paths/pkg/src_dir/nested/leaf.txt");
    assert_eq!(
        e.invoke_instance(leaf, "createNewFile", "()Z", &[])
            .expect("create leaf"),
        Value::Int(1)
    );
    let src_dir = new_java_file(&mut e, "/t300_paths/pkg/src_dir");
    let dst_dir = new_java_file(&mut e, "/t300_paths/pkg/dst_dir");
    assert_eq!(
        e.invoke_instance(
            src_dir,
            "renameTo",
            "(Ljava/io/File;)Z",
            &[Value::Obj(dst_dir)],
        )
        .expect("renameTo dir"),
        Value::Int(1)
    );
    let moved_leaf = new_java_file(&mut e, "/t300_paths/pkg/dst_dir/nested/leaf.txt");
    assert_eq!(
        e.invoke_instance(moved_leaf, "isFile", "()Z", &[])
            .expect("moved leaf isFile"),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(leaf, "exists", "()Z", &[])
            .expect("old leaf gone"),
        Value::Int(0)
    );
}

#[test]
fn os_rename_rejects_root_source_or_destination() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let dir = new_java_file(&mut e, "/t300_root_guard");
    assert_eq!(
        e.invoke_instance(dir, "mkdirs", "()Z", &[])
            .expect("mkdirs"),
        Value::Int(1)
    );

    let root = jstr(&mut e, "/");
    let dst = jstr(&mut e, "/t300_root_moved");
    let res = e.invoke_static(
        ANDROID_OS,
        "rename",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[root.clone(), dst],
    );
    assert_errno(&e, res, 22);

    let src = jstr(&mut e, "/t300_root_guard");
    let res_dst = e.invoke_static(
        ANDROID_OS,
        "rename",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[src, root],
    );
    assert_errno(&e, res_dst, 22);

    let root_file = new_java_file(&mut e, "/");
    let dst_file = new_java_file(&mut e, "/t300_root_moved");
    assert_eq!(
        e.invoke_instance(
            root_file,
            "renameTo",
            "(Ljava/io/File;)Z",
            &[Value::Obj(dst_file)],
        )
        .expect("File(/).renameTo"),
        Value::Int(0)
    );
    assert_eq!(
        e.invoke_instance(root_file, "isDirectory", "()Z", &[])
            .expect("root still directory"),
        Value::Int(1)
    );
    assert_eq!(
        e.invoke_instance(dir, "isDirectory", "()Z", &[])
            .expect("child dir preserved"),
        Value::Int(1)
    );
}

#[test]
fn create_temp_file_validates_prefix_and_never_collides_after_delete() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let dir = new_java_file(&mut e, "/t300_temp_dir");
    assert_eq!(
        e.invoke_instance(dir, "mkdirs", "()Z", &[])
            .expect("mkdirs"),
        Value::Int(1)
    );

    let short_pre = jstr(&mut e, "ab");
    let res_short = e.invoke_static(
        FILE,
        "createTempFile",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;",
        &[short_pre, Value::Null, Value::Obj(dir)],
    );
    assert_exc(res_short, "Ljava/lang/IllegalArgumentException;");

    let slash_pre = jstr(&mut e, "a/bc");
    let res_slash = e.invoke_static(
        FILE,
        "createTempFile",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;",
        &[slash_pre, Value::Null, Value::Obj(dir)],
    );
    assert_exc(res_slash, "Ljava/io/IOException;");

    let pre = jstr(&mut e, "tmp");
    let suf = jstr(&mut e, ".dat");
    let f1 = as_obj(
        e.invoke_static(
            FILE,
            "createTempFile",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;",
            &[pre.clone(), suf.clone(), Value::Obj(dir)],
        )
        .expect("createTempFile 1"),
    );
    let f2 = as_obj(
        e.invoke_static(
            FILE,
            "createTempFile",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;",
            &[pre.clone(), suf.clone(), Value::Obj(dir)],
        )
        .expect("createTempFile 2"),
    );
    let p2_val = e
        .invoke_instance(f2, "getPath", "()Ljava/lang/String;", &[])
        .expect("f2.getPath");
    let p2 = as_str(&e, p2_val);
    // Write a payload to f2, delete f1, then allocate f3 and ensure f2 is not overwritten.
    let fos = e
        .heap
        .alloc_instance(FOS.to_string(), Vec::new())
        .expect("alloc FOS");
    e.invoke_instance(fos, "<init>", "(Ljava/io/File;)V", &[Value::Obj(f2)])
        .expect("FOS.<init>");
    let (_, payload) = byte_buf(&mut e, b"keep-me");
    e.invoke_instance(fos, "write", "([B)V", &[payload])
        .expect("FOS.write");
    e.invoke_instance(fos, "close", "()V", &[])
        .expect("FOS.close");

    assert_eq!(
        e.invoke_instance(f1, "delete", "()Z", &[])
            .expect("delete f1"),
        Value::Int(1)
    );
    let f3 = as_obj(
        e.invoke_static(
            FILE,
            "createTempFile",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/io/File;)Ljava/io/File;",
            &[pre, suf, Value::Obj(dir)],
        )
        .expect("createTempFile 3"),
    );
    let p3_val = e
        .invoke_instance(f3, "getPath", "()Ljava/lang/String;", &[])
        .expect("f3.getPath");
    let p3 = as_str(&e, p3_val);
    assert_ne!(p2, p3, "temp file path must not collide after deletion");
    assert_eq!(
        e.invoke_instance(f2, "length", "()J", &[])
            .expect("f2.length"),
        Value::Long(7)
    );
}

#[test]
fn os_open_dup_and_dup2_enforce_fd_limit() {
    let _guard = VFS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut e = engine();
    let dir = new_java_file(&mut e, "/t300_fdcap");
    assert_eq!(
        e.invoke_instance(dir, "mkdirs", "()Z", &[])
            .expect("mkdirs"),
        Value::Int(1)
    );

    let path = jstr(&mut e, "/t300_fdcap/f.bin");
    let open_flags = 2 | 0o100 | 0o1000;
    let first_fd = as_obj(
        e.invoke_static(
            ANDROID_OS,
            "open",
            "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
            &[path.clone(), Value::Int(open_flags), Value::Int(0o600)],
        )
        .expect("Os.open first"),
    );

    // Out-of-range dup2 target fails with EBADF (9).
    let bad_dup2 = e.invoke_static(
        ANDROID_OS,
        "dup2",
        "(Ljava/io/FileDescriptor;I)Ljava/io/FileDescriptor;",
        &[Value::Obj(first_fd), Value::Int(1024)],
    );
    assert_errno(&e, bad_dup2, 9);

    let mut fds = vec![first_fd];
    for _ in 1..1024 {
        let fd = as_obj(
            e.invoke_static(
                ANDROID_OS,
                "dup",
                "(Ljava/io/FileDescriptor;)Ljava/io/FileDescriptor;",
                &[Value::Obj(first_fd)],
            )
            .expect("Os.dup within limit"),
        );
        fds.push(fd);
    }

    // 1025th descriptor via dup or open fails with EMFILE (24).
    let dup_over = e.invoke_static(
        ANDROID_OS,
        "dup",
        "(Ljava/io/FileDescriptor;)Ljava/io/FileDescriptor;",
        &[Value::Obj(first_fd)],
    );
    assert_errno(&e, dup_over, 24);

    let open_over = e.invoke_static(
        ANDROID_OS,
        "open",
        "(Ljava/lang/String;II)Ljava/io/FileDescriptor;",
        &[path, Value::Int(0), Value::Int(0)],
    );
    assert_errno(&e, open_over, 24);

    for fd in fds {
        e.invoke_static(
            ANDROID_OS,
            "close",
            "(Ljava/io/FileDescriptor;)V",
            &[Value::Obj(fd)],
        )
        .expect("Os.close");
    }
}
