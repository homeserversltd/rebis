use serde_json::json;
use socket2::{Domain, SockAddr, Socket, Type};
use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

const STAFF_SOCKET: &str = "/run/caduceus/staff.sock";
const REFLECT_PATH: &str = "/api/v1/appliance/hyalos-appliance-log/add-one-reflection-deed-to-the-appliance-log-by-offering-it";
const MAX_BODY_BYTES: usize = 1000;
const WRITE_TIMEOUT: Duration = Duration::from_millis(100);

fn bounded_label(value: &str, max_bytes: usize) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= max_bytes
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || b"_-. :/".contains(&byte)
        }))
    .then_some(value)
}

/// Offer a small, local-only Hyalos reflection. Failure is intentionally silent:
/// this deed is advisory and is never retried after a possibly partial write.
pub fn reflect(
    id: &str,
    action: &str,
    desired: &str,
    ok: bool,
    signal: Option<&str>,
    duration_ms: u64,
) {
    let Some(action) = bounded_label(action, 32) else { return };
    let Some(desired) = bounded_label(desired, 48) else { return };
    let mut deed = json!({
        "organ": "rebis",
        "kind": "posture-transition",
        "message": "Rebis posture action",
        "level": if ok { "info" } else { "error" },
        "ok": ok,
        "attributes_redacted": {
            "verb": action,
            "target": desired,
            "duration_ms": duration_ms
        }
    });
    if let Some(id) = bounded_label(id, 64) {
        deed["correlation_id"] = json!(id);
    }
    if let Some(signal) = signal.and_then(|signal| bounded_label(signal, 40)) {
        deed["attributes_redacted"]["signal"] = json!(signal);
    }

    let Ok(body) = serde_json::to_vec(&deed) else { return };
    if body.len() >= MAX_BODY_BYTES {
        return;
    }

    let socket = env::var_os("CADUCEUS_STAFF_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(STAFF_SOCKET));
    let Ok(address) = SockAddr::unix(socket) else { return };
    let Ok(mut socket) = Socket::new(Domain::UNIX, Type::STREAM, None) else { return };
    if socket.connect_timeout(&address, WRITE_TIMEOUT).is_err() {
        return;
    }
    if socket.set_write_timeout(Some(WRITE_TIMEOUT)).is_err() {
        return;
    }

    let mut request = Vec::with_capacity(body.len() + 256);
    if write!(
        request,
        "POST {REFLECT_PATH} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .is_err()
    {
        return;
    }
    request.extend_from_slice(&body);
    let _ = socket.write_all(&request);
}
