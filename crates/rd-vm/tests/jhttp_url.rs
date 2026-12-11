use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use rd_vm::{Engine, Value, VmConfig, VmExit};

const URL: &str = "Ljava/net/URL;";
const INTERNET: &str = "android.permission.INTERNET";

fn engine() -> Engine {
    let mut vm = Engine::new(vec![], VmConfig::default());
    vm.set_runtime_sdk(37);
    vm.set_target_sdk(37);
    vm.set_granted_permissions([INTERNET.to_string()]);
    vm
}

fn object(value: Value) -> u32 {
    value.as_ref().unwrap().unwrap()
}

fn url(vm: &mut Engine, spec: &str) -> u32 {
    let text = vm.heap.alloc_string(spec.to_string()).unwrap();
    let url = vm.heap.alloc_instance(URL.to_string(), vec![]).unwrap();
    vm.invoke_instance(url, "<init>", "(Ljava/lang/String;)V", &[Value::Obj(text)])
        .unwrap();
    url
}

fn connection(vm: &mut Engine, spec: &str) -> u32 {
    let url = url(vm, spec);
    object(
        vm.invoke_instance(url, "openConnection", "()Ljava/net/URLConnection;", &[])
            .unwrap(),
    )
}

fn code(vm: &mut Engine, conn: u32) -> Result<Value, VmExit> {
    vm.invoke_instance(conn, "getResponseCode", "()I", &[])
}

fn exception(error: VmExit, expected: &str) {
    let VmExit::Exception(error) = error else {
        panic!("{error:?}");
    };
    assert_eq!(error.class, expected, "{:?}", error.message);
}

fn accept(listener: &TcpListener) -> TcpStream {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
}

fn request(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        assert!(bytes.len() < 65536);
    }
    let text = std::str::from_utf8(&bytes).unwrap();
    let length = text
        .lines()
        .find_map(|line| line.strip_prefix("Content-Length: "))
        .map(|n| n.parse::<usize>().unwrap())
        .unwrap_or(0);
    let offset = bytes.len();
    bytes.resize(offset + length, 0);
    stream.read_exact(&mut bytes[offset..]).unwrap();
    bytes
}

fn read_body(vm: &mut Engine, stream: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = vm
            .invoke_instance(stream, "read", "()I", &[])
            .unwrap()
            .as_int()
            .unwrap();
        if byte == -1 {
            return bytes;
        }
        bytes.push(byte as u8);
    }
}

#[test]
fn http_url_real_get_headers_cached_response_and_revocation() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        let bytes = request(&mut stream);
        assert!(bytes.starts_with(b"GET /hello?q=1 HTTP/1.1\r\n"));
        assert!(!bytes.windows(8).any(|part| part == b"fragment"));
        stream.write_all(b"HTTP/1.1 200 Fine\r\nContent-Length: 4\r\nContent-Type: text/plain\r\nX-Test: yes\r\n\r\npong").unwrap();
    });
    let mut vm = engine();
    let conn = connection(&mut vm, &format!("http://{address}/hello?q=1#fragment"));
    assert_eq!(
        vm.heap.class_of(conn).unwrap(),
        "Ljava/net/HttpURLConnection;"
    );
    assert!(vm
        .cp
        .is_subtype("Ljava/net/HttpURLConnection;", "Ljava/net/URLConnection;"));
    assert_eq!(code(&mut vm, conn).unwrap(), Value::Int(200));
    server.join().unwrap();
    assert_eq!(code(&mut vm, conn).unwrap(), Value::Int(200));
    assert_eq!(
        vm.invoke_instance(conn, "getContentLengthLong", "()J", &[])
            .unwrap(),
        Value::Long(4)
    );
    let content = object(
        vm.invoke_instance(conn, "getContentType", "()Ljava/lang/String;", &[])
            .unwrap(),
    );
    assert_eq!(vm.heap.as_str(content).unwrap(), "text/plain");
    let stream = object(
        vm.invoke_instance(conn, "getInputStream", "()Ljava/io/InputStream;", &[])
            .unwrap(),
    );
    vm.set_granted_permissions(std::iter::empty());
    exception(
        vm.invoke_instance(stream, "read", "()I", &[]).unwrap_err(),
        "Ljava/net/SocketException;",
    );
    vm.set_granted_permissions([INTERNET.to_string()]);
    let bytes = vm
        .heap
        .alloc_array_zeroed(rd_vm::heap::ElemKind::Int, 4, "[B")
        .unwrap();
    exception(
        vm.invoke_instance(
            stream,
            "read",
            "([BII)I",
            &[Value::Obj(bytes), Value::Int(-1), Value::Int(1)],
        )
        .unwrap_err(),
        "Ljava/lang/IndexOutOfBoundsException;",
    );
    assert_eq!(
        vm.invoke_instance(
            stream,
            "read",
            "([BII)I",
            &[Value::Obj(bytes), Value::Int(4), Value::Int(0)]
        )
        .unwrap(),
        Value::Int(0)
    );
    assert_eq!(read_body(&mut vm, stream), b"pong");
    assert_eq!(
        vm.invoke_instance(stream, "available", "()I", &[]).unwrap(),
        Value::Int(0)
    );
    vm.invoke_instance(conn, "disconnect", "()V", &[]).unwrap();
    exception(
        vm.invoke_instance(stream, "read", "()I", &[]).unwrap_err(),
        "Ljava/io/IOException;",
    );
}

#[test]
fn http_post_and_error_body_are_real_and_bounded() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        let bytes = request(&mut stream);
        assert!(bytes.starts_with(b"POST /submit HTTP/1.1\r\n"));
        assert!(bytes.ends_with(b"\r\n\r\nabc"));
        assert!(String::from_utf8(bytes)
            .unwrap()
            .contains("Content-Length: 3\r\n"));
        stream
            .write_all(
                b"HTTP/1.1 404 Missing\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nno!\r\n0\r\n\r\n",
            )
            .unwrap();
    });
    let mut vm = engine();
    let conn = connection(&mut vm, &format!("http://{address}/submit"));
    assert_eq!(
        vm.invoke_instance(conn, "getErrorStream", "()Ljava/io/InputStream;", &[])
            .unwrap(),
        Value::Null
    );
    vm.invoke_instance(conn, "setDoOutput", "(Z)V", &[Value::Int(1)])
        .unwrap();
    let output = object(
        vm.invoke_instance(conn, "getOutputStream", "()Ljava/io/OutputStream;", &[])
            .unwrap(),
    );
    for byte in b"abc" {
        vm.invoke_instance(output, "write", "(I)V", &[Value::Int(i32::from(*byte))])
            .unwrap();
    }
    vm.invoke_instance(output, "close", "()V", &[]).unwrap();
    exception(
        vm.invoke_instance(conn, "getInputStream", "()Ljava/io/InputStream;", &[])
            .unwrap_err(),
        "Ljava/io/FileNotFoundException;",
    );
    assert_eq!(code(&mut vm, conn).unwrap(), Value::Int(404));
    let input = object(
        vm.invoke_instance(conn, "getErrorStream", "()Ljava/io/InputStream;", &[])
            .unwrap(),
    );
    assert_eq!(read_body(&mut vm, input), b"no!");
    server.join().unwrap();
}

#[test]
fn http_same_origin_redirect_and_cross_origin_rejection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut first = accept(&listener);
        assert!(request(&mut first).starts_with(b"GET /a/start HTTP/1.1"));
        first
            .write_all(b"HTTP/1.1 302 Found\r\nLocation: ../next\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let mut second = accept(&listener);
        assert!(request(&mut second).starts_with(b"GET /next HTTP/1.1"));
        second
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
    });
    let mut vm = engine();
    let conn = connection(&mut vm, &format!("http://{address}/a/start"));
    assert_eq!(code(&mut vm, conn).unwrap(), Value::Int(200));
    let current = object(
        vm.invoke_instance(conn, "getURL", "()Ljava/net/URL;", &[])
            .unwrap(),
    );
    let path = object(
        vm.invoke_instance(current, "getPath", "()Ljava/lang/String;", &[])
            .unwrap(),
    );
    assert_eq!(vm.heap.as_str(path).unwrap(), "/next");
    server.join().unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let location = format!("http://{}/sink", other.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        request(&mut stream);
        write!(
            stream,
            "HTTP/1.1 307 Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n"
        )
        .unwrap();
    });
    let conn = connection(&mut vm, &format!("http://{address}/"));
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/ProtocolException;",
    );
    assert_eq!(
        other.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/ProtocolException;",
    );
    server.join().unwrap();
}

#[test]
fn http_permission_denied_before_connect_and_header_injection_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut vm = engine();
    let conn = connection(
        &mut vm,
        &format!("http://{}/", listener.local_addr().unwrap()),
    );
    let key = vm.heap.alloc_string("X-Test".into()).unwrap();
    let value = vm
        .heap
        .alloc_string("safe\r\nInjected: bad".into())
        .unwrap();
    exception(
        vm.invoke_instance(
            conn,
            "setRequestProperty",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[Value::Obj(key), Value::Obj(value)],
        )
        .unwrap_err(),
        "Ljava/lang/IllegalArgumentException;",
    );
    vm.set_granted_permissions(std::iter::empty());
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/SocketException;",
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    vm.set_granted_permissions([INTERNET.to_string()]);
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/SocketException;",
    );
    let private = connection(&mut vm, "http://192.168.1.1:80/");
    exception(
        code(&mut vm, private).unwrap_err(),
        "Ljava/net/SocketTimeoutException;",
    );
}

#[test]
fn http_timeout_does_not_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (release, wait) = std::sync::mpsc::sync_channel(1);
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        request(&mut stream);
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    });
    let mut vm = engine();
    let conn = connection(&mut vm, &format!("http://{address}/"));
    vm.invoke_instance(conn, "setReadTimeout", "(I)V", &[Value::Int(100)])
        .unwrap();
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/SocketTimeoutException;",
    );
    exception(
        code(&mut vm, conn).unwrap_err(),
        "Ljava/net/SocketTimeoutException;",
    );
    release.send(()).unwrap();
    server.join().unwrap();
}
