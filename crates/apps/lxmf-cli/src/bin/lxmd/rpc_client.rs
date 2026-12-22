use serde_json::json;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const RPC_IO_TIMEOUT: Duration = Duration::from_secs(2);
/// Headroom on top of a request's own `timeout_secs`, so the daemon answers before the
/// client stops reading.
const RPC_REMOTE_TIMEOUT_MARGIN: Duration = Duration::from_secs(10);

pub(crate) fn rpc_call(
    rpc_addr: &str,
    method: &str,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    rpc_call_with_read_timeout(rpc_addr, method, params, RPC_IO_TIMEOUT)
}

/// Calls an RPC method that waits on the network for up to `remote_timeout_secs`.
/// The daemon holds the request open for that long, so the client must keep reading
/// for at least as long; the short default timeout would end the read early with
/// EAGAIN while the daemon is still establishing the link.
pub(crate) fn rpc_call_with_remote_timeout(
    rpc_addr: &str,
    method: &str,
    params: Option<serde_json::Value>,
    remote_timeout_secs: f64,
) -> Result<serde_json::Value, String> {
    let remote = Duration::try_from_secs_f64(remote_timeout_secs.max(0.0)).unwrap_or(Duration::MAX);
    let read_timeout = remote.saturating_add(RPC_REMOTE_TIMEOUT_MARGIN).max(RPC_IO_TIMEOUT);
    rpc_call_with_read_timeout(rpc_addr, method, params, read_timeout)
}

fn rpc_call_with_read_timeout(
    rpc_addr: &str,
    method: &str,
    params: Option<serde_json::Value>,
    read_timeout: Duration,
) -> Result<serde_json::Value, String> {
    let payload = encode_rpc_frame(json!({
        "id": 1u64,
        "method": method,
        "params": params,
    }))?;
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: {rpc_addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let mut request_bytes = request.into_bytes();
    request_bytes.extend_from_slice(&payload);
    let response = http_request_bytes_with_read_timeout(rpc_addr, &request_bytes, read_timeout)?;
    let body = http_body(&response).ok_or_else(|| "rpc response missing body".to_string())?;
    if let Some(status) = http_status_code(&response) {
        if status >= 400 && !looks_like_rpc_frame(body) {
            let message = String::from_utf8_lossy(body).trim().to_string();
            return Err(if message.is_empty() {
                format!("rpc http error {status}")
            } else {
                message
            });
        }
    }
    decode_rpc_frame(body)
}

pub(crate) fn http_request_bytes(rpc_addr: &str, request: &[u8]) -> Result<Vec<u8>, String> {
    http_request_bytes_with_read_timeout(rpc_addr, request, RPC_IO_TIMEOUT)
}

fn http_request_bytes_with_read_timeout(
    rpc_addr: &str,
    request: &[u8],
    read_timeout: Duration,
) -> Result<Vec<u8>, String> {
    let addr = resolve_socket_addr(rpc_addr)?;
    let mut stream =
        TcpStream::connect_timeout(&addr, RPC_IO_TIMEOUT).map_err(|err| err.to_string())?;
    stream.set_read_timeout(Some(read_timeout)).map_err(|err| err.to_string())?;
    stream.set_write_timeout(Some(RPC_IO_TIMEOUT)).map_err(|err| err.to_string())?;
    stream.write_all(request).map_err(|err| err.to_string())?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).map_err(|err| err.to_string())?;
    Ok(bytes)
}

pub(crate) fn resolve_socket_addr(rpc_addr: &str) -> Result<SocketAddr, String> {
    rpc_addr
        .to_socket_addrs()
        .map_err(|err| err.to_string())?
        .next()
        .ok_or_else(|| format!("failed to resolve rpc address {rpc_addr}"))
}

fn http_body(response: &[u8]) -> Option<&[u8]> {
    response.windows(4).position(|window| window == b"\r\n\r\n").map(|index| &response[index + 4..])
}

fn http_status_code(response: &[u8]) -> Option<u16> {
    let header_end = response.windows(2).position(|window| window == b"\r\n")?;
    let status_line = match std::str::from_utf8(&response[..header_end]) {
        Ok(value) => value,
        Err(err) => {
            log::debug!("invalid UTF-8 in RPC HTTP status line: {err}");
            return None;
        }
    };
    let mut parts = status_line.split_whitespace();
    let _http = parts.next()?;
    parts.next()?.parse::<u16>().ok()
}

fn looks_like_rpc_frame(body: &[u8]) -> bool {
    if body.len() < 4 {
        return false;
    }
    let len = u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize;
    body.len() >= len + 4
}

pub(crate) fn encode_rpc_frame(value: serde_json::Value) -> Result<Vec<u8>, String> {
    let payload = rmp_serde::to_vec(&value).map_err(|err| err.to_string())?;
    let len = u32::try_from(payload.len()).map_err(|_| "rpc frame too large".to_string())?;
    let mut framed = Vec::with_capacity(payload.len() + 4);
    framed.extend_from_slice(&len.to_be_bytes());
    framed.extend_from_slice(&payload);
    Ok(framed)
}

pub(crate) fn decode_rpc_frame(bytes: &[u8]) -> Result<serde_json::Value, String> {
    if bytes.len() < 4 {
        return Err("rpc response too short".to_string());
    }
    let len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if bytes.len() < len + 4 {
        return Err("rpc response incomplete".to_string());
    }
    let value: serde_json::Value =
        rmp_serde::from_slice(&bytes[4..4 + len]).map_err(|err| err.to_string())?;
    Ok(normalize_rpc_response(value))
}

fn normalize_rpc_response(value: serde_json::Value) -> serde_json::Value {
    let Some(items) = value.as_array() else {
        return value;
    };
    if items.len() != 3 {
        return value;
    }

    let id = items.first().cloned().unwrap_or(serde_json::Value::Null);
    let result = items.get(1).cloned().unwrap_or(serde_json::Value::Null);
    let error = items.get(2).cloned().unwrap_or(serde_json::Value::Null);
    let mut map = serde_json::Map::new();
    map.insert("id".to_string(), id);
    if !result.is_null() {
        map.insert("result".to_string(), result);
    }
    let error = normalize_rpc_error(error);
    if !error.is_null() {
        map.insert("error".to_string(), error);
    }
    serde_json::Value::Object(map)
}

fn normalize_rpc_error(value: serde_json::Value) -> serde_json::Value {
    let Some(items) = value.as_array() else {
        return value;
    };
    if items.is_empty() {
        return serde_json::Value::Null;
    }

    json!({
        "code": items.first().and_then(|entry| entry.as_str()).unwrap_or_default(),
        "message": items.get(1).and_then(|entry| entry.as_str()).unwrap_or_default(),
        "machine_code": items.get(2).cloned().unwrap_or(serde_json::Value::Null),
        "category": items.get(3).cloned().unwrap_or(serde_json::Value::Null),
        "retryable": items.get(4).cloned().unwrap_or(serde_json::Value::Null),
        "is_user_actionable": items.get(5).cloned().unwrap_or(serde_json::Value::Null),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// Serves one RPC request and answers only after `delay`, the way the daemon
    /// holds a remote-status request open while it reaches the remote node.
    fn slow_rpc_server(delay: Duration) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr").to_string();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            thread::sleep(delay);
            let frame = encode_rpc_frame(json!([1u64, {"status": "ok"}, null])).expect("frame");
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                frame.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&frame);
        });
        (addr, handle)
    }

    #[test]
    fn remote_rpc_waits_past_the_default_read_timeout() {
        let (addr, server) = slow_rpc_server(RPC_IO_TIMEOUT + Duration::from_secs(1));
        let response = rpc_call_with_remote_timeout(&addr, "propagation_remote_status", None, 5.0)
            .expect("a remote call must outlast the short default read timeout");
        assert_eq!(response["result"]["status"], "ok");
        server.join().expect("server");
    }

    #[test]
    fn default_rpc_keeps_its_short_read_timeout() {
        let (addr, server) = slow_rpc_server(RPC_IO_TIMEOUT + Duration::from_secs(1));
        assert!(rpc_call(&addr, "daemon_status_ex", None).is_err());
        server.join().expect("server");
    }
}
