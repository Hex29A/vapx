//! `--dry-run` on commands that change a camera: reads go out, the first change is reported and
//! not sent, and the report never shows a secret. A local stub stands in for the camera.

#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

type Log = Arc<Mutex<Vec<String>>>;

fn camera() -> (u16, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let l = l.clone();
            thread::spawn(move || {
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return;
                }
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let line = head.lines().next().unwrap_or("").to_string();
                l.lock().unwrap().push(line.clone());
                let body = if line.contains("pwdgrp.cgi") && head.contains("action=get") {
                    "users=\"root\"\nviewer=\"root\"\noperator=\"root\"\nadmin=\"root\"\nptz=\"\"\n".to_string()
                } else if line.contains("firmwaremanagement") {
                    r#"{"apiVersion":"1.0","data":{"activeFirmwareVersion":"11.0.0","isCommitted":true,"inactiveFirmwareVersion":"10.0.0"}}"#.to_string()
                } else if line.contains("param.cgi") && line.contains("action=list") {
                    "root.Image.I0.Appearance.Rotation=0\n".to_string()
                } else {
                    "OK".to_string()
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    (port, log)
}

fn run(port: u16, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let dir = std::env::temp_dir().join(format!("vapx-dry-{}-{}", std::process::id(), port));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("cameras.yaml");
    std::fs::write(&cfg, "cameras: {}\n").unwrap();
    Command::new(env!("CARGO_BIN_EXE_vapx"))
        .arg("--config")
        .arg(&cfg)
        .args(args)
        .args(["-u", "root", "--port", &port.to_string()])
        .env("VAPX_PASS", "pass")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn report(out: &Output) -> Value {
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    assert_eq!(v["data"]["dry_run"], true, "{v}");
    assert_eq!(v["data"]["changed"], false);
    v["data"].clone()
}

fn writes(log: &Log) -> Vec<String> {
    log.lock().unwrap().iter().filter(|l| l.contains("action=update") || l.contains("action=add") || l.contains("action=remove") || l.contains("restart") || l.contains("ptz.cgi") || l.contains("method\":\"reboot")).cloned().collect()
}

#[test]
fn param_set_dry_run_reports_the_change_and_sends_nothing() {
    let (port, log) = camera();
    let out = run(port, &["param", "set", "127.0.0.1", "root.Time.NTP.Server=pool.example.org", "--dry-run"], &[]);
    let r = report(&out);
    assert_eq!(r["would_send"]["method"], "GET");
    assert_eq!(r["would_send"]["path"], "/axis-cgi/param.cgi");
    assert_eq!(r["would_send"]["with"]["action"], "update");
    assert!(writes(&log).is_empty(), "{:?}", log.lock().unwrap());
}

#[test]
fn the_same_command_without_the_flag_does_send_it() {
    let (port, log) = camera();
    let out = run(port, &["param", "set", "127.0.0.1", "root.Time.NTP.Server=pool.example.org"], &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!writes(&log).is_empty(), "{:?}", log.lock().unwrap());
}

#[test]
fn user_add_dry_run_hides_the_new_password() {
    let (port, log) = camera();
    let out = run(port, &["user", "add", "127.0.0.1", "--dry-run", "--name", "bob", "--pwd-env", "BOB_PW", "--role", "viewer"], &[("BOB_PW", "bobs-secret-pw-1")]);
    let r = report(&out);
    assert_eq!(r["would_send"]["path"], "/axis-cgi/pwdgrp.cgi");
    assert_eq!(r["would_send"]["with"]["user"], "bob");
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(!text.contains("bobs-secret-pw-1"), "the password must not be in the report: {text}");
    assert!(writes(&log).iter().all(|l| !l.contains("action=add")), "{:?}", log.lock().unwrap());
}

#[test]
fn reboot_and_ptz_dry_runs_send_nothing() {
    let (port, log) = camera();
    let out = run(port, &["reboot", "127.0.0.1", "--dry-run"], &[]);
    let r = report(&out);
    let path = r["would_send"]["path"].as_str().unwrap();
    assert!(path.contains("firmwaremanagement") || path.contains("restart"), "{r}");
    let out = run(port, &["ptz", "move", "127.0.0.1", "left", "--dry-run"], &[]);
    let r = report(&out);
    assert_eq!(r["would_send"]["path"], "/axis-cgi/com/ptz.cgi");
    assert!(log.lock().unwrap().iter().all(|l| !l.contains("move=left") && !l.contains("method\":\"reboot") && !l.contains("restart.cgi")), "{:?}", log.lock().unwrap());
}

#[test]
fn a_read_command_is_not_affected_by_the_flag() {
    let (port, log) = camera();
    let out = run(port, &["user", "list", "127.0.0.1", "--dry-run"], &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(v["data"].get("dry_run").is_none(), "a read runs normally: {v}");
    assert!(!log.lock().unwrap().is_empty());
}

#[test]
fn batch_passes_the_flag_on_to_every_camera() {
    // Two configured cameras on the same stub; neither may be changed.
    let (port, log) = camera();
    let dir = std::env::temp_dir().join(format!("vapx-dry-batch-{}", port));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("cameras.yaml");
    std::fs::write(&cfg, format!("cameras:\n  a:\n    host: 127.0.0.1\n    port: {port}\n    user: root\n  b:\n    host: 127.0.0.1\n    port: {port}\n    user: root\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vapx"))
        .args(["--config", cfg.to_str().unwrap(), "batch", "a,b", "--dry-run", "param", "set", "root.Time.NTP.Server=x"])
        .env("VAPX_PASS", "pass")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(writes(&log).is_empty(), "{:?}", log.lock().unwrap());
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.matches("would_send").count(), 2, "{text}");
}

/// `backup restore` and `template apply` overwrite settings, so they need `--yes` when nobody
/// can be asked.
fn overwriting_needs_yes(command: [&str; 2], file_name: &str, content: &str) {
    let (port, log) = camera();
    let file = std::env::temp_dir().join(format!("vapx-{}-{}-{file_name}", std::process::id(), port));
    std::fs::write(&file, content).unwrap();
    let args = [command[0], command[1], "127.0.0.1", "--file", file.to_str().unwrap()];

    let out = run(port, &args, &[]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(2), "stderr: {err}");
    assert!(err.contains("--yes"), "{err}");
    assert!(writes(&log).is_empty(), "{:?}", log.lock().unwrap());

    let out = run(port, &[&args[..], &["--yes"]].concat(), &[]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(writes(&log).len(), 1, "{:?}", log.lock().unwrap());
    let _ = std::fs::remove_file(file);
}

#[test]
fn backup_restore_needs_yes_before_it_writes() {
    overwriting_needs_yes(["backup", "restore"], "backup.json", r#"{"root.Image.I0.Appearance.Rotation":"180"}"#);
}

#[test]
fn template_apply_needs_yes_before_it_writes() {
    overwriting_needs_yes(["template", "apply"], "template.yaml", "root.Image.I0.Appearance.Rotation: '180'\n");
}
