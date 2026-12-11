//! `--dry-run` for every command that changes a camera.
//!
//! With `--dry-run` the VAPIX client sends reads as usual (a command often has to look before it
//! changes anything) and stops at the first request that could change the camera. That request is
//! recorded, not sent, and the command ends with a report of what it would have sent. Anything
//! not known to be a read counts as a change: the list of reads below is the only thing that can
//! go out during a dry run, so a mistake in it makes a dry run stop early, never act.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

static DRY_RUN: AtomicBool = AtomicBool::new(false);
static INTERCEPTED: Mutex<Option<Value>> = Mutex::new(None);

pub fn set(on: bool) {
    DRY_RUN.store(on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    DRY_RUN.load(Ordering::Relaxed)
}

/// The request that was stopped, if any (the first one).
pub fn take() -> Option<Value> {
    INTERCEPTED.lock().unwrap().take()
}

/// The error a stopped request returns. The command unwinds with it, and `main` prints the report.
#[derive(Debug)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "dry run: this request would change the camera, so it was not sent")
    }
}

impl std::error::Error for Stopped {}

fn param<'a>(params: &'a [(&str, &str)], key: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// Whether a GET (or form POST) to `path` with `params` only reads.
pub fn is_read_request(path: &str, params: &[(&str, &str)]) -> bool {
    let action = param(params, "action");
    match path {
        "/axis-cgi/param.cgi" => matches!(action, None | Some("list")),
        "/axis-cgi/pwdgrp.cgi" => action == Some("get"),
        "/axis-cgi/admin/connection_list.cgi" => action == Some("get"),
        "/axis-cgi/privacymask.cgi" => param(params, "query").is_some(),
        "/axis-cgi/com/ptz.cgi" => param(params, "query").is_some(),
        "/axis-cgi/io/port.cgi" => param(params, "checkactive").is_some() || param(params, "query").is_some(),
        "/axis-cgi/temperaturecontrol.cgi" => matches!(param(params, "method"), Some(m) if m.starts_with("get")),
        _ => {
            const READS: &[&str] = &[
                "/axis-cgi/jpg/image.cgi",
                "/axis-cgi/mjpg/video.cgi",
                "/axis-cgi/bitmap/image.bmp",
                "/axis-cgi/systemlog.cgi",
                "/axis-cgi/admin/systemlog.cgi",
                "/axis-cgi/accesslog.cgi",
                "/axis-cgi/auditlog.cgi",
                "/axis-cgi/serverreport.cgi",
                "/axis-cgi/geolocation/get.cgi",
                "/axis-cgi/wssession.cgi",
                "/axis-cgi/record/export/exportrecording.cgi",
                "/axis-cgi/record/export/properties.cgi",
                "/axis-cgi/record/list.cgi",
                "/axis-cgi/disks/list.cgi",
                "/axis-cgi/applications/list.cgi",
                "/axis-cgi/zipstream/listprofiles.cgi",
                "/axis-cgi/basicdeviceinfo.cgi",
            ];
            READS.contains(&path) || path.ends_with("/list.cgi") || path.contains("/listprofiles")
        }
    }
}

/// Whether a JSON API call only reads: its `method` is a getter or a list.
pub fn is_read_json(body: &Value) -> bool {
    match body.get("method").and_then(Value::as_str) {
        Some(m) => m.starts_with("get") || m.starts_with("list") || matches!(m, "status" | "systemready" | "list" | "query"),
        None => false,
    }
}

fn sensitive(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["pass", "pwd", "secret", "key", "token", "oak", "phrase", "credential"].iter().any(|s| k.contains(s))
}

/// The body of a request for the report, with every secret-looking value hidden.
fn redact(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), if sensitive(k) && !v.is_null() { Value::String("***".into()) } else { redact(v) }))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(redact).collect()),
        Value::String(s) if s.chars().count() > 200 => Value::String(format!("{}…", s.chars().take(200).collect::<String>())),
        other => other.clone(),
    }
}

fn redact_params(params: &[(&str, &str)]) -> Value {
    Value::Object(params.iter().map(|(k, v)| (k.to_string(), if sensitive(k) { Value::String("***".into()) } else { Value::String(v.chars().take(200).collect()) })).collect())
}

fn stop(method: &str, path: &str, detail: Value) -> anyhow::Result<()> {
    let mut slot = INTERCEPTED.lock().unwrap();
    if slot.is_none() {
        *slot = Some(json!({"method": method, "path": path, "with": detail}));
    }
    Err(Stopped.into())
}

/// A GET with query parameters.
pub fn guard_get(path: &str, params: &[(&str, &str)]) -> anyhow::Result<()> {
    if !is_on() || is_read_request(path, params) {
        return Ok(());
    }
    stop("GET", path, redact_params(params))
}

/// A form POST (secrets travel in the body, so the report hides them).
pub fn guard_form(path: &str, params: &[(&str, &str)]) -> anyhow::Result<()> {
    if !is_on() || is_read_request(path, params) {
        return Ok(());
    }
    stop("POST", path, redact_params(params))
}

/// A JSON POST whose `method` field says what it does.
pub fn guard_json(path: &str, body: &Value) -> anyhow::Result<()> {
    if !is_on() || is_read_json(body) {
        return Ok(());
    }
    stop("POST", path, redact(body))
}

/// A REST call: GET reads; others read only when the body names a getter.
pub fn guard_rest(method: &str, path: &str, body: Option<&Value>) -> anyhow::Result<()> {
    if !is_on() || method == "GET" || method == "HEAD" || body.is_some_and(is_read_json) {
        return Ok(());
    }
    stop(method, path, body.map(redact).unwrap_or(Value::Null))
}

/// An upload (firmware, packages, clips, certificates): always a change.
pub fn guard_upload(path: &str, params: &[(&str, &str)]) -> anyhow::Result<()> {
    if !is_on() {
        return Ok(());
    }
    stop("POST (file upload)", path, redact_params(params))
}

/// The report `main` prints for a stopped dry run.
pub fn report(request: Value) -> Value {
    json!({
        "dry_run": true,
        "changed": false,
        "would_send": request,
        "note": "Nothing was changed. The command stopped at the first request that would change the camera; a command that makes several changes shows only the first.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_told_from_changes() {
        assert!(is_read_request("/axis-cgi/param.cgi", &[("action", "list"), ("group", "Network")]));
        assert!(is_read_request("/axis-cgi/param.cgi", &[]));
        assert!(!is_read_request("/axis-cgi/param.cgi", &[("action", "update"), ("root.X", "1")]));
        assert!(is_read_request("/axis-cgi/pwdgrp.cgi", &[("action", "get")]));
        assert!(!is_read_request("/axis-cgi/pwdgrp.cgi", &[("action", "add"), ("user", "bob")]));
        assert!(is_read_request("/axis-cgi/com/ptz.cgi", &[("query", "position")]));
        assert!(!is_read_request("/axis-cgi/com/ptz.cgi", &[("move", "left")]));
        assert!(!is_read_request("/axis-cgi/restart.cgi", &[]));
        assert!(!is_read_request("/axis-cgi/io/port.cgi", &[("action", "1:/")]));
        assert!(is_read_request("/axis-cgi/io/port.cgi", &[("checkactive", "1,2")]));
        assert!(is_read_request("/axis-cgi/jpg/image.cgi", &[("resolution", "640x480")]));
        assert!(!is_read_request("/axis-cgi/somethingnew.cgi", &[]), "unknown means a change");
    }

    #[test]
    fn json_methods_are_read_only_when_they_get_or_list() {
        assert!(is_read_json(&json!({"method": "getAllProperties"})));
        assert!(is_read_json(&json!({"method": "listRules"})));
        assert!(is_read_json(&json!({"method": "status"})));
        assert!(!is_read_json(&json!({"method": "setTimeZone"})));
        assert!(!is_read_json(&json!({"method": "reboot"})));
        assert!(!is_read_json(&json!({"method": "upgrade"})));
        assert!(!is_read_json(&json!({"params": {}})), "no method means a change");
    }

    #[test]
    fn the_report_never_shows_a_secret() {
        let r = redact(&json!({"method": "setConfiguration", "params": {"password": "hunter2", "user": "bob", "oakKey": "abc"}}));
        assert_eq!(r["params"]["password"], "***");
        assert_eq!(r["params"]["oakKey"], "***");
        assert_eq!(r["params"]["user"], "bob");
        let p = redact_params(&[("action", "add"), ("pwd", "hunter2"), ("user", "bob")]);
        assert_eq!(p["pwd"], "***");
        assert_eq!(p["user"], "bob");
    }
}
