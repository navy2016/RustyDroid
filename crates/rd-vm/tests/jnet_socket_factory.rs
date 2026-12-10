//! Real Java TCP and TLS client sockets backed by bounded host sockets.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

mod common;

use common::{engine_of, op11x, op21c, op35c, DexBuilder, ACC_PUBLIC, ACC_STATIC};
use rd_vm::err::VmExit;
use rd_vm::heap::ElemKind;
use rd_vm::value::Value;
use rd_vm::{Engine, VmConfig};

const SOCKET_FACTORY: &str = "Ljavax/net/SocketFactory;";
const SSL_SOCKET_FACTORY: &str = "Ljavax/net/ssl/SSLSocketFactory;";
const INTERNET: &str = "android.permission.INTERNET";

fn engine(target_sdk: u32, permissions: &[&str]) -> Engine {
    let mut engine = Engine::new(vec![], VmConfig::default());
    engine.set_target_sdk(target_sdk);
    engine.set_runtime_sdk(37);
    engine.set_granted_permissions(
        permissions
            .iter()
            .map(|permission| (*permission).to_string()),
    );
    engine
}

fn default_factory(engine: &mut Engine, class: &str) -> u32 {
    let value = rd_vm::intrinsics::call_static_intrinsic(
        engine,
        class,
        "getDefault",
        "()Ljava/net/SocketFactory;",
        &[],
    )
    .expect("getDefault executes")
    .expect("getDefault returns a factory");
    let Value::Obj(factory) = value else {
        panic!("{class}: expected object, got {value:?}");
    };
    assert_eq!(engine.heap.class_of(factory).unwrap(), class);
    factory
}

#[test]
fn get_default_returns_the_requested_factory_and_ssl_is_a_socket_factory() {
    let mut engine = engine(36, &[INTERNET]);
    default_factory(&mut engine, SOCKET_FACTORY);
    let ssl_factory = default_factory(&mut engine, SSL_SOCKET_FACTORY);
    assert!(engine
        .cp
        .is_subtype(engine.heap.class_of(ssl_factory).unwrap(), SOCKET_FACTORY));
}

#[test]
fn socket_factory_create_and_connect_exchange_real_tcp_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(accepted) => break accepted,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "timed out waiting for client");
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accept client: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = [0; 4];
        stream.read_exact(&mut request).expect("read request");
        assert_eq!(&request, b"ping");
        stream.write_all(b"pong").expect("write response");
    });

    let mut engine = engine(37, &[INTERNET]);
    let factory = default_factory(&mut engine, SOCKET_FACTORY);
    let socket = rd_vm::intrinsics::call_instance_intrinsic(
        &mut engine,
        SOCKET_FACTORY,
        "createSocket",
        "()Ljava/net/Socket;",
        factory,
        &[],
    )
    .unwrap()
    .unwrap();
    let Value::Obj(socket) = socket else {
        panic!("createSocket returned non-object");
    };

    let host = engine.heap.alloc_string("127.0.0.1".to_string()).unwrap();
    let endpoint = engine
        .heap
        .alloc_instance("Ljava/net/InetSocketAddress;".to_string(), Vec::new())
        .unwrap();
    engine
        .invoke_instance(
            endpoint,
            "<init>",
            "(Ljava/lang/String;I)V",
            &[Value::Obj(host), Value::Int(address.port() as i32)],
        )
        .unwrap();
    engine
        .invoke_instance(
            socket,
            "connect",
            "(Ljava/net/SocketAddress;I)V",
            &[Value::Obj(endpoint), Value::Int(2000)],
        )
        .unwrap();
    engine
        .invoke_instance(socket, "setSoTimeout", "(I)V", &[Value::Int(2000)])
        .unwrap();

    let output = engine
        .invoke_instance(socket, "getOutputStream", "()Ljava/io/OutputStream;", &[])
        .unwrap();
    let Value::Obj(output) = output else {
        panic!("getOutputStream returned non-object");
    };
    let request = engine.heap.alloc_array(ElemKind::Int, 4, "[B").unwrap();
    engine.heap.array_elems_mut(request).unwrap().extend([
        Value::Int(i32::from(b'p')),
        Value::Int(i32::from(b'i')),
        Value::Int(i32::from(b'n')),
        Value::Int(i32::from(b'g')),
    ]);
    engine
        .invoke_instance(output, "write", "([B)V", &[Value::Obj(request)])
        .unwrap();
    engine.invoke_instance(output, "flush", "()V", &[]).unwrap();

    let input = engine
        .invoke_instance(socket, "getInputStream", "()Ljava/io/InputStream;", &[])
        .unwrap();
    let Value::Obj(input) = input else {
        panic!("getInputStream returned non-object");
    };
    let response = engine
        .heap
        .alloc_array_zeroed(ElemKind::Int, 4, "[B")
        .unwrap();
    let mut received = 0;
    while received < 4 {
        let count = engine
            .invoke_instance(
                input,
                "read",
                "([BII)I",
                &[
                    Value::Obj(response),
                    Value::Int(received),
                    Value::Int(4 - received),
                ],
            )
            .unwrap()
            .as_int()
            .unwrap();
        assert!(count > 0, "unexpected EOF after {received} bytes");
        received += count;
    }
    let (bytes, _) = engine.heap.as_array_elems(response).unwrap();
    let bytes: Vec<u8> = bytes
        .iter()
        .map(|value| value.as_int().unwrap() as u8)
        .collect();
    assert_eq!(&bytes, b"pong");
    engine.invoke_instance(socket, "close", "()V", &[]).unwrap();
    assert_eq!(
        engine
            .invoke_instance(socket, "isClosed", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
    server.join().unwrap();
}

#[test]
fn dex_socket_constructor_close_and_state_calls_use_host_intrinsics() {
    let mut builder = DexBuilder::new();
    let class = builder.class("LNetProbe;", "Ljava/lang/Object;");
    let socket = builder.type_idx("Ljava/net/Socket;");
    let init_proto = builder.proto_idx("V", vec![]);
    let init = builder.method_idx("Ljava/net/Socket;", init_proto, "<init>");
    let close_proto = builder.proto_idx("V", vec![]);
    let close = builder.method_idx("Ljava/net/Socket;", close_proto, "close");
    let closed_proto = builder.proto_idx("Z", vec![]);
    let is_closed = builder.method_idx("Ljava/net/Socket;", closed_proto, "isClosed");
    let mut code = op21c(0x22, 0, socket);
    code.extend(op35c(0x70, 1, init, [0, 0, 0, 0, 0]));
    code.extend(op35c(0x6e, 1, close, [0, 0, 0, 0, 0]));
    code.extend(op35c(0x6e, 1, is_closed, [0, 0, 0, 0, 0]));
    code.extend(op11x(0x0a, 1));
    code.extend(op11x(0x0f, 1));
    builder.direct(
        class,
        "closeSocket",
        "Z",
        vec![],
        ACC_PUBLIC | ACC_STATIC,
        Some(builder.code(2, 0, 1, code)),
    );

    let mut engine = engine_of(&builder);
    assert_eq!(
        engine
            .invoke_static("LNetProbe;", "closeSocket", "()Z", &[])
            .unwrap(),
        Value::Int(1)
    );
}

#[test]
fn inet_address_get_all_by_name_returns_resolved_host_addresses() {
    let mut engine = engine(36, &[INTERNET]);
    let host = engine.heap.alloc_string("localhost".to_string()).unwrap();
    let value = rd_vm::intrinsics::call_static_intrinsic(
        &mut engine,
        "Ljava/net/InetAddress;",
        "getAllByName",
        "(Ljava/lang/String;)[Ljava/net/InetAddress;",
        &[Value::Obj(host)],
    )
    .unwrap()
    .unwrap();
    let Value::Obj(addresses) = value else {
        panic!("getAllByName returned non-array");
    };
    let address_refs: Vec<_> = engine
        .heap
        .as_array_elems(addresses)
        .unwrap()
        .0
        .iter()
        .map(|address| match address {
            Value::Obj(address) => *address,
            other => panic!("address array contains non-object: {other:?}"),
        })
        .collect();
    assert!(!address_refs.is_empty());
    for address in address_refs {
        assert_eq!(
            engine.heap.class_of(address).unwrap(),
            "Ljava/net/InetAddress;"
        );
        assert!(matches!(
            engine
                .invoke_instance(address, "getHostAddress", "()Ljava/lang/String;", &[])
                .unwrap(),
            Value::Obj(_)
        ));
    }
}

#[test]
fn api_37_local_network_permission_gates_lan_attempts() {
    let mut engine = engine(37, &[INTERNET]);
    let factory = default_factory(&mut engine, SOCKET_FACTORY);

    let socket = rd_vm::intrinsics::call_instance_intrinsic(
        &mut engine,
        SOCKET_FACTORY,
        "createSocket",
        "()Ljava/net/Socket;",
        factory,
        &[],
    )
    .unwrap()
    .unwrap();
    let Value::Obj(socket) = socket else {
        panic!("createSocket returned non-object");
    };
    let host = engine.heap.alloc_string("192.168.1.4".to_string()).unwrap();
    let endpoint = engine
        .heap
        .alloc_instance("Ljava/net/InetSocketAddress;".to_string(), Vec::new())
        .unwrap();
    engine
        .invoke_instance(
            endpoint,
            "<init>",
            "(Ljava/lang/String;I)V",
            &[Value::Obj(host), Value::Int(9)],
        )
        .unwrap();
    let args = [Value::Obj(endpoint), Value::Int(100)];
    match engine.invoke_instance(socket, "connect", "(Ljava/net/SocketAddress;I)V", &args) {
        Err(VmExit::Exception(error)) => {
            assert!(error.name_without_l().contains("SocketTimeoutException"))
        }
        other => panic!("expected local-network packet drop, got {other:?}"),
    }
}

#[test]
fn api_37_requires_local_network_permission_for_local_name_resolution() {
    let mut engine = engine(37, &[INTERNET]);
    let host = engine
        .heap
        .alloc_string("device.local".to_string())
        .unwrap();
    match rd_vm::intrinsics::call_static_intrinsic(
        &mut engine,
        "Ljava/net/InetAddress;",
        "getAllByName",
        "(Ljava/lang/String;)[Ljava/net/InetAddress;",
        &[Value::Obj(host)],
    ) {
        Err(VmExit::Exception(error)) => {
            assert!(error.name_without_l().contains("SocketTimeoutException"))
        }
        other => panic!("expected local-name permission gate, got {other:?}"),
    }
}

#[test]
fn internet_permission_is_required_at_connect_time() {
    let mut engine = engine(36, &[]);
    let factory = default_factory(&mut engine, SOCKET_FACTORY);
    let host = engine.heap.alloc_string("127.0.0.1".to_string()).unwrap();
    match rd_vm::intrinsics::call_instance_intrinsic(
        &mut engine,
        SOCKET_FACTORY,
        "createSocket",
        "(Ljava/lang/String;I)Ljava/net/Socket;",
        factory,
        &[Value::Obj(host), Value::Int(80)],
    ) {
        Err(VmExit::Exception(error)) => {
            assert!(error.name_without_l().contains("SocketException"))
        }
        other => panic!("expected INTERNET socket denial, got {other:?}"),
    }
}

#[test]
fn tls_socket_factory_rejects_an_untrusted_or_invalid_peer() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind invalid TLS listener");
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept TLS client");
        stream
            .write_all(b"not TLS")
            .expect("write invalid TLS bytes");
    });

    let mut engine = engine(36, &[INTERNET]);
    let factory = default_factory(&mut engine, SSL_SOCKET_FACTORY);
    let host = engine.heap.alloc_string("127.0.0.1".to_string()).unwrap();
    match rd_vm::intrinsics::call_instance_intrinsic(
        &mut engine,
        SSL_SOCKET_FACTORY,
        "createSocket",
        "(Ljava/lang/String;I)Ljava/net/Socket;",
        factory,
        &[Value::Obj(host), Value::Int(port as i32)],
    ) {
        Err(VmExit::Exception(error)) => {
            assert!(error.name_without_l().contains("SSLHandshakeException"));
        }
        other => panic!("expected certificate or handshake failure, got {other:?}"),
    }
    server.join().unwrap();
}
