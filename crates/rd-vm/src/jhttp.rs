use std::io::{BufReader, Write};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::engine::Engine;
use crate::err::{not_implemented, Throwable, VmExit};
use crate::heap::ObjRef;
use crate::value::Value;

mod wire;
use wire::{Response, Url, MAX_BODY, MAX_HEADERS};

const URL: &str = "Ljava/net/URL;";
const HTTP: &str = "Ljava/net/HttpURLConnection;";
const HTTPS: &str = "Ljavax/net/ssl/HttpsURLConnection;";
const INPUT: &str = "Ljava/io/InputStream;";
const OUTPUT: &str = "Ljava/io/OutputStream;";
const MAX_CONNECTIONS: usize = 32;
const MAX_TIME: Duration = Duration::from_secs(30);

pub(crate) struct Connection {
    url: Url,
    method: String,
    headers: Vec<(String, String)>,
    request_body: Vec<u8>,
    response: Option<Response>,
    error: Option<VmExit>,
    peer: Option<SocketAddr>,
    connect_ms: i32,
    read_ms: i32,
    do_input: bool,
    do_output: bool,
    follow: bool,
    use_caches: bool,
    started: bool,
    closed: bool,
    output_closed: bool,
    input_closed: bool,
    position: usize,
}

fn exception(class: &str, message: impl Into<String>) -> VmExit {
    Throwable::new(class, message).into()
}

fn io_error(error: std::io::Error) -> VmExit {
    let class = match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            "Ljava/net/SocketTimeoutException;"
        }
        std::io::ErrorKind::InvalidData => "Ljava/net/ProtocolException;",
        _ => "Ljava/io/IOException;",
    };
    exception(class, error.to_string())
}

fn protocol(message: &str) -> VmExit {
    exception("Ljava/net/ProtocolException;", message)
}

fn illegal(message: &str) -> VmExit {
    exception("Ljava/lang/IllegalArgumentException;", message)
}

fn int_arg(args: &[Value], index: usize) -> Result<i32, VmExit> {
    args.get(index)
        .ok_or_else(|| illegal("missing integer argument"))?
        .as_int()
        .map_err(|_| illegal("expected int"))
}

fn string_arg(vm: &Engine, args: &[Value], index: usize) -> Result<String, VmExit> {
    let Some(Value::Obj(value)) = args.get(index) else {
        return Err(exception(
            "Ljava/lang/NullPointerException;",
            "HTTP string is null",
        ));
    };
    Ok(vm.heap.as_str(*value)?.to_string())
}

fn string_value(vm: &mut Engine, value: Option<String>) -> Result<Value, VmExit> {
    value.map_or(Ok(Value::Null), |value| {
        crate::intrinsics::alloc_string(vm, value).map(Value::Obj)
    })
}

fn timeout(ms: i32) -> Duration {
    if ms == 0 {
        MAX_TIME
    } else {
        Duration::from_millis(ms as u64).min(MAX_TIME)
    }
}

fn state(vm: &Engine, conn: ObjRef) -> Result<&Connection, VmExit> {
    vm.http_connections
        .get(&conn)
        .ok_or_else(|| protocol("HTTP connection is unavailable"))
}

fn state_mut(vm: &mut Engine, conn: ObjRef) -> Result<&mut Connection, VmExit> {
    vm.http_connections
        .get_mut(&conn)
        .ok_or_else(|| protocol("HTTP connection is unavailable"))
}

fn configurable(vm: &mut Engine, conn: ObjRef) -> Result<&mut Connection, VmExit> {
    let state = state_mut(vm, conn)?;
    if state.started || state.closed {
        return Err(exception(
            "Ljava/lang/IllegalStateException;",
            "HTTP connection has already been used",
        ));
    }
    Ok(state)
}

fn new_url(vm: &mut Engine, spec: String) -> Result<ObjRef, VmExit> {
    let text = crate::intrinsics::alloc_string(vm, spec)?;
    Ok(vm.heap.alloc_instance(
        URL.to_string(),
        vec![("rd_url_spec".into(), Value::Obj(text))],
    )?)
}

pub(crate) fn open(vm: &mut Engine, url: ObjRef, spec: &str) -> Result<ObjRef, VmExit> {
    let parsed = Url::parse(spec)
        .map_err(|error| exception("Ljava/net/MalformedURLException;", error.to_string()))?;
    if vm
        .http_connections
        .values()
        .filter(|state| !state.closed)
        .count()
        >= MAX_CONNECTIONS
    {
        return Err(exception(
            "Ljava/io/IOException;",
            "HTTP connection limit exceeded",
        ));
    }
    let class = if parsed.scheme == "https" {
        HTTPS
    } else {
        HTTP
    };
    let connection = vm.heap.alloc_instance(
        class.to_string(),
        vec![("rd_http_url".into(), Value::Obj(url))],
    )?;
    let follow = !matches!(
        vm.statics
            .get(&(HTTP.to_string(), "rd_follow_redirects".to_string())),
        Some(Value::Int(0))
    );
    vm.http_connections.insert(
        connection,
        Connection {
            url: parsed,
            method: "GET".to_string(),
            headers: Vec::new(),
            request_body: Vec::new(),
            response: None,
            error: None,
            peer: None,
            connect_ms: 0,
            read_ms: 0,
            do_input: true,
            do_output: false,
            follow,
            use_caches: true,
            started: false,
            closed: false,
            output_closed: false,
            input_closed: false,
            position: 0,
        },
    );
    Ok(connection)
}

pub(crate) fn validate_url(spec: &str) -> Result<(), VmExit> {
    Url::parse(spec)
        .map(|_| ())
        .map_err(|error| exception("Ljava/net/MalformedURLException;", error.to_string()))
}

pub(crate) fn url_property(vm: &mut Engine, spec: &str, name: &str) -> Result<Value, VmExit> {
    let url = Url::parse(spec)
        .map_err(|error| exception("Ljava/net/MalformedURLException;", error.to_string()))?;
    match name {
        "getPort" => Ok(Value::Int(url.port.map_or(-1, i32::from))),
        "getDefaultPort" => Ok(Value::Int(if url.scheme == "https" { 443 } else { 80 })),
        "getHost" => string_value(
            vm,
            Some(if url.host.contains(':') {
                format!("[{}]", url.host)
            } else {
                url.host
            }),
        ),
        "getAuthority" => string_value(vm, Some(url.authority)),
        "getPath" => string_value(vm, Some(url.path)),
        "getQuery" => string_value(vm, url.query),
        "getRef" => string_value(vm, url.fragment),
        "getFile" => {
            let file = match url.query {
                Some(query) => format!("{}?{query}", url.path),
                None => url.path,
            };
            string_value(vm, Some(file))
        }
        _ => Err(not_implemented(format!("URL.{name}")).into()),
    }
}

fn request(vm: &Engine, state: &mut Connection) -> Result<(), VmExit> {
    if let Some(apk) = &vm.fw.resources {
        if apk
            .manifest
            .application
            .network_security_config_res
            .is_some()
        {
            return Err(not_implemented(
                "HTTP networkSecurityConfig trust and per-domain policies",
            )
            .into());
        }
        if state.url.scheme == "http"
            && !apk
                .manifest
                .application
                .uses_cleartext_traffic
                .unwrap_or(vm.target_sdk < 28)
        {
            return Err(exception(
                "Ljava/io/IOException;",
                "cleartext HTTP denied by application policy",
            ));
        }
    }
    if state.url.scheme == "http"
        && matches!(
            vm.statics.get(&(
                "Landroid/security/NetworkSecurityPolicy;".into(),
                "rd_libcore_cleartext".into()
            )),
            Some(Value::Int(0))
        )
    {
        return Err(exception(
            "Ljava/io/IOException;",
            "cleartext HTTP denied by NetworkSecurityPolicy",
        ));
    }
    let deadline = Instant::now() + MAX_TIME;
    for hop in 0..=5 {
        let bytes = wire::request(
            &state.url,
            &state.method,
            &state.headers,
            &state.request_body,
            state.do_output,
        )
        .map_err(io_error)?;
        let (mut transport, peer) = crate::jnet::open_http_transport(
            vm,
            &state.url.host,
            state.url.effective_port(),
            state.url.scheme == "https",
            timeout(state.connect_ms),
            timeout(state.read_ms),
            deadline,
        )?;
        transport
            .write_all(&bytes)
            .and_then(|()| transport.flush())
            .map_err(io_error)?;
        let response = wire::response(&mut BufReader::new(transport), state.method == "HEAD")
            .map_err(io_error)?;
        if state.follow && matches!(response.status, 301 | 302 | 303 | 307 | 308) {
            if let Some(location) = response.header("location") {
                if hop == 5 {
                    return Err(protocol("HTTP redirect limit exceeded"));
                }
                let url = state.url.redirect(location).map_err(io_error)?;
                if !state.url.same_origin(&url) {
                    return Err(protocol("automatic cross-origin HTTP redirects are unsupported; disable redirect following"));
                }
                if state.method != "HEAD"
                    && (response.status == 303
                        || matches!(response.status, 301 | 302) && state.method == "POST")
                {
                    state.method = "GET".into();
                    state.request_body.clear();
                    state.do_output = false;
                }
                state.url = url;
                continue;
            }
        }
        state.peer = Some(peer);
        state.response = Some(response);
        state.request_body.clear();
        return Ok(());
    }
    Err(protocol("HTTP redirect limit exceeded"))
}

fn copy_error(error: &VmExit) -> VmExit {
    match error {
        VmExit::Exception(error) => VmExit::Exception(error.clone()),
        VmExit::Error(error) => VmExit::Error(error.clone()),
    }
}

fn ensure_response(vm: &mut Engine, conn: ObjRef) -> Result<(), VmExit> {
    let current = state(vm, conn)?;
    if current.closed {
        return Err(exception(
            "Ljava/io/IOException;",
            "HTTP connection is disconnected",
        ));
    }
    if let Some(error) = &current.error {
        return Err(copy_error(error));
    }
    if let Some(peer) = current.peer {
        return crate::jnet::check_socket_access(vm, &current.url.host, peer);
    }
    let mut current = vm
        .http_connections
        .remove(&conn)
        .ok_or_else(|| protocol("HTTP connection is unavailable"))?;
    current.started = true;
    if let Err(error) = request(vm, &mut current) {
        current.error = Some(error);
    }
    let result = current
        .error
        .as_ref()
        .map_or(Ok(()), |error| Err(copy_error(error)));
    vm.http_connections.insert(conn, current);
    result
}

fn stream(vm: &mut Engine, conn: ObjRef, output: bool) -> Result<Value, VmExit> {
    let field = if output {
        "rd_http_output"
    } else {
        "rd_http_input"
    };
    if let Ok(value @ Value::Obj(_)) = vm.heap.get_field(conn, field) {
        return Ok(value);
    }
    let value = vm.heap.alloc_instance(
        if output { OUTPUT } else { INPUT }.to_string(),
        vec![("rd_http_connection".into(), Value::Obj(conn))],
    )?;
    crate::err::put_field_result(vm.heap.put_field(conn, field, Value::Obj(value)))?;
    Ok(Value::Obj(value))
}

pub(crate) fn input(vm: &mut Engine, conn: ObjRef) -> Result<Value, VmExit> {
    if !state(vm, conn)?.do_input {
        return Err(protocol("HTTP input is disabled"));
    }
    ensure_response(vm, conn)?;
    let status = state(vm, conn)?
        .response
        .as_ref()
        .ok_or_else(|| protocol("no HTTP response"))?
        .status;
    if status >= 400 {
        return Err(exception(
            if matches!(status, 404 | 410) {
                "Ljava/io/FileNotFoundException;"
            } else {
                "Ljava/io/IOException;"
            },
            format!("HTTP status {status}"),
        ));
    }
    stream(vm, conn, false)
}

pub(crate) fn static_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if !matches!(class, HTTP | HTTPS) {
        return Ok(None);
    }
    match (name, sig) {
        ("setFollowRedirects", "(Z)V") => {
            let value = int_arg(args, 0)?;
            vm.statics.insert(
                (HTTP.into(), "rd_follow_redirects".into()),
                Value::Int(i32::from(value != 0)),
            );
            Ok(Some(Value::Null))
        }
        ("getFollowRedirects", "()Z") => Ok(Some(
            vm.statics
                .get(&(HTTP.into(), "rd_follow_redirects".into()))
                .cloned()
                .unwrap_or(Value::Int(1)),
        )),
        _ => Err(not_implemented(format!("{class}->{name}{sig}")).into()),
    }
}

pub(crate) fn instance_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    recv: ObjRef,
    args: &[Value],
) -> Result<Option<Value>, VmExit> {
    if matches!(class, INPUT | OUTPUT) {
        if let Ok(Value::Obj(conn)) = vm.heap.get_field(recv, "rd_http_connection") {
            return stream_intrinsic(vm, class, name, sig, conn, args).map(Some);
        }
        return Ok(None);
    }
    if !matches!(class, HTTP | HTTPS) {
        return Ok(None);
    }
    let value = match (name, sig) {
        ("disconnect", "()V") => {
            let state = state_mut(vm, recv)?;
            state.closed = true;
            state.request_body.clear();
            state.headers.clear();
            state.response = None;
            Value::Null
        }
        ("connect", "()V") => {
            ensure_response(vm, recv)?;
            Value::Null
        }
        ("usingProxy", "()Z") => Value::Int(0),
        ("getURL", "()Ljava/net/URL;") => {
            let spec = state(vm, recv)?.url.spec();
            Value::Obj(new_url(vm, spec)?)
        }
        ("setConnectTimeout", "(I)V") | ("setReadTimeout", "(I)V") => {
            let millis = int_arg(args, 0)?;
            if millis < 0 {
                return Err(illegal("negative HTTP timeout"));
            }
            let current = configurable(vm, recv)?;
            if name == "setConnectTimeout" {
                current.connect_ms = millis;
            } else {
                current.read_ms = millis;
            }
            Value::Null
        }
        ("getConnectTimeout", "()I") => Value::Int(state(vm, recv)?.connect_ms),
        ("getReadTimeout", "()I") => Value::Int(state(vm, recv)?.read_ms),
        ("setDoInput", "(Z)V")
        | ("setDoOutput", "(Z)V")
        | ("setInstanceFollowRedirects", "(Z)V")
        | ("setUseCaches", "(Z)V") => {
            let enabled = int_arg(args, 0)? != 0;
            let current = configurable(vm, recv)?;
            match name {
                "setDoInput" => current.do_input = enabled,
                "setDoOutput" => current.do_output = enabled,
                "setInstanceFollowRedirects" => current.follow = enabled,
                _ => current.use_caches = enabled,
            }
            Value::Null
        }
        ("getDoInput", "()Z") => Value::Int(i32::from(state(vm, recv)?.do_input)),
        ("getDoOutput", "()Z") => Value::Int(i32::from(state(vm, recv)?.do_output)),
        ("getInstanceFollowRedirects", "()Z") => Value::Int(i32::from(state(vm, recv)?.follow)),
        ("getUseCaches", "()Z") => Value::Int(i32::from(state(vm, recv)?.use_caches)),
        ("setRequestMethod", "(Ljava/lang/String;)V") => {
            let method = string_arg(vm, args, 0)?;
            if !matches!(
                method.as_str(),
                "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "OPTIONS" | "PATCH"
            ) {
                return Err(protocol("unsupported HTTP method"));
            }
            configurable(vm, recv)?.method = method;
            Value::Null
        }
        ("getRequestMethod", "()Ljava/lang/String;") => {
            let method = state(vm, recv)?.method.clone();
            string_value(vm, Some(method))?
        }
        (
            "setRequestProperty" | "addRequestProperty",
            "(Ljava/lang/String;Ljava/lang/String;)V",
        ) => {
            let key = string_arg(vm, args, 0)?;
            let value = string_arg(vm, args, 1)?;
            if !wire::valid_header(&key, &value) {
                return Err(illegal("invalid HTTP header"));
            }
            let current = configurable(vm, recv)?;
            let mut headers = current.headers.clone();
            if name == "setRequestProperty" {
                headers.retain(|(name, _)| !name.eq_ignore_ascii_case(&key));
            }
            headers.push((key, value));
            if headers.len() > 128
                || headers
                    .iter()
                    .map(|(k, v)| k.len() + v.len() + 4)
                    .sum::<usize>()
                    > MAX_HEADERS
            {
                return Err(illegal("HTTP header limit exceeded"));
            }
            wire::request(&current.url, &current.method, &headers, &[], false).map_err(io_error)?;
            current.headers = headers;
            Value::Null
        }
        ("getRequestProperty", "(Ljava/lang/String;)Ljava/lang/String;") => {
            let key = string_arg(vm, args, 0)?;
            let current = configurable(vm, recv)?;
            let value = current
                .headers
                .iter()
                .rev()
                .find(|(name, _)| name.eq_ignore_ascii_case(&key))
                .map(|(_, value)| value.clone());
            string_value(vm, value)?
        }
        ("getOutputStream", "()Ljava/io/OutputStream;") => {
            let current = configurable(vm, recv)?;
            if !current.do_output {
                return Err(protocol("HTTP output is disabled"));
            }
            if current.method == "GET" {
                current.method = "POST".into();
            }
            if current.method == "HEAD" {
                return Err(protocol("HEAD does not accept a request body"));
            }
            stream(vm, recv, true)?
        }
        ("getInputStream", "()Ljava/io/InputStream;") => input(vm, recv)?,
        ("getErrorStream", "()Ljava/io/InputStream;") => {
            if state(vm, recv)?
                .response
                .as_ref()
                .is_some_and(|response| response.status >= 400 && !response.body.is_empty())
            {
                ensure_response(vm, recv)?;
                stream(vm, recv, false)?
            } else {
                Value::Null
            }
        }
        ("getResponseCode", "()I") => {
            ensure_response(vm, recv)?;
            Value::Int(i32::from(
                state(vm, recv)?
                    .response
                    .as_ref()
                    .ok_or_else(|| protocol("no HTTP response"))?
                    .status,
            ))
        }
        ("getResponseMessage", "()Ljava/lang/String;") => {
            ensure_response(vm, recv)?;
            let reason = state(vm, recv)?.response.as_ref().map(|r| r.reason.clone());
            string_value(vm, reason)?
        }
        ("getHeaderField", "(Ljava/lang/String;)Ljava/lang/String;")
        | ("getContentType" | "getContentEncoding", "()Ljava/lang/String;") => {
            ensure_response(vm, recv)?;
            let key = match name {
                "getContentType" => Some("content-type".to_string()),
                "getContentEncoding" => Some("content-encoding".to_string()),
                _ if matches!(args.first(), Some(Value::Null)) => None,
                _ => Some(string_arg(vm, args, 0)?),
            };
            let response = state(vm, recv)?
                .response
                .as_ref()
                .ok_or_else(|| protocol("no HTTP response"))?;
            let value = key.map_or_else(
                || Some(response.status_line.clone()),
                |key| response.header(&key).map(str::to_string),
            );
            string_value(vm, value)?
        }
        ("getHeaderField" | "getHeaderFieldKey", "(I)Ljava/lang/String;") => {
            ensure_response(vm, recv)?;
            let index = int_arg(args, 0)?;
            let response = state(vm, recv)?
                .response
                .as_ref()
                .ok_or_else(|| protocol("no HTTP response"))?;
            let value = if index == 0 && name == "getHeaderField" {
                Some(response.status_line.clone())
            } else if index > 0 {
                response
                    .headers
                    .get(index as usize - 1)
                    .map(|(key, value)| {
                        if name == "getHeaderFieldKey" {
                            key
                        } else {
                            value
                        }
                        .clone()
                    })
            } else {
                None
            };
            string_value(vm, value)?
        }
        ("getContentLength", "()I") | ("getContentLengthLong", "()J") => {
            ensure_response(vm, recv)?;
            let length = state(vm, recv)?
                .response
                .as_ref()
                .and_then(|r| r.header("content-length"))
                .and_then(|value| value.parse::<i64>().ok())
                .unwrap_or(-1);
            if name == "getContentLength" {
                Value::Int(i32::try_from(length).unwrap_or(-1))
            } else {
                Value::Long(length)
            }
        }
        _ => return Err(not_implemented(format!("{class}->{name}{sig}")).into()),
    };
    Ok(Some(value))
}

fn array_range(vm: &Engine, args: &[Value], full: bool) -> Result<(ObjRef, usize, usize), VmExit> {
    let Some(Value::Obj(array)) = args.first() else {
        return Err(exception(
            "Ljava/lang/NullPointerException;",
            "HTTP buffer is null",
        ));
    };
    if vm.heap.class_of(*array)? != "[B" {
        return Err(illegal("HTTP buffer must be byte[]"));
    }
    let length = vm.heap.as_array_elems(*array)?.0.len();
    let (offset, count) = if full {
        (0, length as i64)
    } else {
        (i64::from(int_arg(args, 1)?), i64::from(int_arg(args, 2)?))
    };
    if offset < 0 || count < 0 || offset > length as i64 || count > length as i64 - offset {
        return Err(exception(
            "Ljava/lang/IndexOutOfBoundsException;",
            "HTTP buffer range",
        ));
    }
    Ok((*array, offset as usize, count as usize))
}

fn stream_intrinsic(
    vm: &mut Engine,
    class: &str,
    name: &str,
    sig: &str,
    conn: ObjRef,
    args: &[Value],
) -> Result<Value, VmExit> {
    if name == "close" && sig == "()V" {
        let state = state_mut(vm, conn)?;
        if class == INPUT {
            state.input_closed = true;
        } else {
            state.output_closed = true;
        }
        return Ok(Value::Null);
    }
    if class == OUTPUT {
        let current = state(vm, conn)?;
        if current.started || current.closed || current.output_closed {
            return Err(exception(
                "Ljava/io/IOException;",
                "HTTP output stream is closed",
            ));
        }
        if name == "flush" && sig == "()V" {
            return Ok(Value::Null);
        }
        let bytes = match (name, sig) {
            ("write", "(I)V") => vec![int_arg(args, 0)? as u8],
            ("write", "([B)V" | "([BII)V") => {
                let (array, offset, count) = array_range(vm, args, sig == "([B)V")?;
                if count > MAX_BODY {
                    return Err(protocol("HTTP request body exceeds 1 MiB"));
                }
                vm.heap.as_array_elems(array)?.0[offset..offset + count]
                    .iter()
                    .map(|v| v.as_int().map(|v| v as u8).map_err(|e| illegal(&e)))
                    .collect::<Result<Vec<_>, _>>()?
            }
            _ => return Err(not_implemented(format!("HTTP output->{name}{sig}")).into()),
        };
        let current = state_mut(vm, conn)?;
        if bytes.len() > MAX_BODY - current.request_body.len() {
            return Err(protocol("HTTP request body exceeds 1 MiB"));
        }
        current.request_body.extend_from_slice(&bytes);
        return Ok(Value::Null);
    }
    ensure_response(vm, conn)?;
    if state(vm, conn)?.input_closed {
        return Err(exception(
            "Ljava/io/IOException;",
            "HTTP input stream is closed",
        ));
    }
    match (name, sig) {
        ("read", "()I") => {
            let current = state_mut(vm, conn)?;
            let response = current
                .response
                .as_ref()
                .ok_or_else(|| protocol("no HTTP response"))?;
            if let Some(byte) = response.body.get(current.position) {
                let byte = *byte;
                current.position += 1;
                Ok(Value::Int(i32::from(byte)))
            } else {
                Ok(Value::Int(-1))
            }
        }
        ("read", "([B)I" | "([BII)I") => {
            let (array, offset, count) = array_range(vm, args, sig == "([B)I")?;
            if count == 0 {
                return Ok(Value::Int(0));
            }
            let current = state_mut(vm, conn)?;
            let response = current
                .response
                .as_ref()
                .ok_or_else(|| protocol("no HTTP response"))?;
            let count = count.min(response.body.len() - current.position);
            if count == 0 {
                return Ok(Value::Int(-1));
            }
            let bytes = response.body[current.position..current.position + count].to_vec();
            current.position += count;
            let values = vm.heap.array_elems_mut(array)?;
            for (value, byte) in values[offset..offset + count].iter_mut().zip(bytes) {
                *value = Value::Int(i32::from(byte as i8));
            }
            Ok(Value::Int(count as i32))
        }
        ("available", "()I") => {
            let current = state(vm, conn)?;
            Ok(Value::Int(
                (current
                    .response
                    .as_ref()
                    .ok_or_else(|| protocol("no HTTP response"))?
                    .body
                    .len()
                    - current.position) as i32,
            ))
        }
        ("skip", "(J)J") => {
            let Some(Value::Long(count)) = args.first() else {
                return Err(illegal("skip requires long"));
            };
            let current = state_mut(vm, conn)?;
            let remaining = current
                .response
                .as_ref()
                .ok_or_else(|| protocol("no HTTP response"))?
                .body
                .len()
                - current.position;
            let count = (*count).max(0).min(remaining as i64) as usize;
            current.position += count;
            Ok(Value::Long(count as i64))
        }
        ("markSupported", "()Z") => Ok(Value::Int(0)),
        _ => Err(not_implemented(format!("HTTP input->{name}{sig}")).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VmConfig;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn https_validates_certificates_and_hostnames_before_sending_http() {
        for (trusted, name, succeeds) in [
            (true, "127.0.0.1", true),
            (true, "localhost", false),
            (false, "127.0.0.1", false),
        ] {
            let certified = rcgen::generate_simple_self_signed(vec![name.to_string()]).unwrap();
            let certificate = CertificateDer::from(certified.cert.der().to_vec());
            let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                certified.signing_key.serialize_der(),
            ));
            let mut roots = RootCertStore::empty();
            if trusted {
                roots.add(certificate.clone()).unwrap();
            }
            crate::jnet::set_test_tls_roots(roots);
            let config = ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(vec![certificate], key)
                .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut tls =
                    StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), stream);
                let mut request = Vec::new();
                loop {
                    let mut byte = [0];
                    match tls.read(&mut byte) {
                        Ok(0) | Err(_) => return false,
                        Ok(_) => request.push(byte[0]),
                    }
                    assert!(request.len() < MAX_HEADERS);
                    if request.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
                assert!(request.starts_with(b"GET /secure HTTP/1.1\r\n"));
                tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\npong")
                    .unwrap();
                tls.flush().unwrap();
                true
            });
            let mut vm = Engine::new(vec![], VmConfig::default());
            vm.set_granted_permissions(["android.permission.INTERNET".to_string()]);
            let spec = format!("https://{address}/secure");
            let url = new_url(&mut vm, spec.clone()).unwrap();
            let conn = open(&mut vm, url, &spec).unwrap();
            let result = ensure_response(&mut vm, conn);
            if succeeds {
                result.unwrap();
                assert_eq!(
                    state(&vm, conn).unwrap().response.as_ref().unwrap().body,
                    b"pong"
                );
                assert_eq!(vm.heap.class_of(conn).unwrap(), HTTPS);
            } else {
                assert!(
                    matches!(result, Err(VmExit::Exception(Throwable { class, .. })) if class == "Ljavax/net/ssl/SSLHandshakeException;")
                );
            }
            assert_eq!(server.join().unwrap(), succeeds);
        }
    }

    #[test]
    fn http_connection_limit_and_disconnect_release_buffers() {
        let mut vm = Engine::new(vec![], VmConfig::default());
        let spec = "http://127.0.0.1/";
        let url = new_url(&mut vm, spec.to_string()).unwrap();
        let mut connections = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            connections.push(open(&mut vm, url, spec).unwrap());
        }
        assert!(open(&mut vm, url, spec).is_err());
        for conn in connections {
            instance_intrinsic(&mut vm, HTTP, "disconnect", "()V", conn, &[]).unwrap();
            assert!(state(&vm, conn).unwrap().headers.is_empty());
        }
        assert!(open(&mut vm, url, spec).is_ok());
    }
}
