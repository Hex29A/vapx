//! `net set` writes the parameters the camera lets you write. Needs no camera: a local server
//! records the request.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;

#[test]
fn dns_servers_are_written_to_the_writable_parameters() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).into_owned();
            let _ = tx.send(head.lines().next().unwrap_or("").to_string());
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
        }
    });
    let dir = std::env::temp_dir().join(format!("vapx-net-set-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_vapx"))
        .args(["net", "set", "127.0.0.1", "--port", &port.to_string(), "-u", "root"])
        .args(["--dns1", "192.0.2.53", "--dns2", "192.0.2.54"])
        .env("VAPX_PASS", "pass")
        .env("XDG_CONFIG_HOME", &dir)
        .env("HOME", &dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let line = rx.recv().unwrap();
    assert!(line.contains("root.Network.DNSServer1=192.0.2.53"), "{line}");
    assert!(line.contains("root.Network.DNSServer2=192.0.2.54"), "{line}");
}
