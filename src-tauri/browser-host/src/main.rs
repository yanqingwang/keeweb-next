//! Native messaging host for KeePassXC-Browser.
//!
//! The browser starts this helper when the extension opens its native port.
//! Messages arrive on stdin as a 4-byte little-endian length followed by JSON;
//! each one is forwarded, newline-delimited, to the running KeeWeb Next app
//! over its loopback endpoint, and the answer goes back the same way.

#[path = "browser_socket.rs"]
mod browser_socket;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn read_message<R: Read>(reader: &mut R) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    reader.read_exact(&mut len).ok()?;
    let size = u32::from_le_bytes(len) as usize;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; size];
    reader.read_exact(&mut body).ok()?;
    Some(body)
}

fn write_message<W: Write>(writer: &mut W, body: &[u8]) {
    let len = (body.len() as u32).to_le_bytes();
    let _ = writer.write_all(&len);
    let _ = writer.write_all(body);
    let _ = writer.flush();
}

fn connect() -> Option<TcpStream> {
    let path = browser_socket::endpoint_path();
    for _ in 0..20 {
        if let Some((port, token)) = browser_socket::read_endpoint(&path) {
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(130)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                if stream.write_all(token.as_bytes()).is_ok() && stream.write_all(b"\n").is_ok() {
                    return Some(stream);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

fn main() {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut output = std::io::stdout();
    let mut persistent_socket = connect();

    while let Some(body) = read_message(&mut input) {
        let action = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("action")
                    .and_then(|a| a.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();

        let Some(socket) = persistent_socket.as_mut() else {
            let error = serde_json::json!({
                "action": action,
                "error": "KeeWeb Next is not running",
                "errorCode": 1
            });
            write_message(&mut output, error.to_string().as_bytes());
            persistent_socket = connect();
            continue;
        };

        if socket.write_all(&body).is_err() || socket.write_all(b"\n").is_err() {
            let error = serde_json::json!({
                "action": action,
                "error": "the app closed the connection",
                "errorCode": 1
            });
            write_message(&mut output, error.to_string().as_bytes());
            persistent_socket = connect();
            continue;
        }
        let _ = socket.flush();

        let mut reader = std::io::BufReader::new(socket);
        let mut line = String::new();
        use std::io::BufRead;
        if reader.read_line(&mut line).is_err() || line.is_empty() {
            let error = serde_json::json!({
                "action": action,
                "error": "the app closed the connection",
                "errorCode": 1
            });
            write_message(&mut output, error.to_string().as_bytes());
            persistent_socket = connect();
            continue;
        }
        write_message(&mut output, line.trim_end().as_bytes());
    }
}
