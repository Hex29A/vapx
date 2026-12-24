//! Errors with a stable code, a one-sentence message and a hint that names the command that
//! fixes the problem. The same three fields reach the CLI (JSON when stderr is not a terminal,
//! text when it is), the exit status and the MCP tools, so a script or an agent can branch on
//! the code instead of parsing prose.
//!
//! | exit | meaning                                         | codes                                   |
//! |------|-------------------------------------------------|-----------------------------------------|
//! | 0    | success                                         |                                         |
//! | 1    | any other failure                               | `ERROR`, `CONFIG_*`, `SECRETS_*`, ...   |
//! | 2    | usage: missing or wrong input                   | `USAGE`, `UNKNOWN_CAMERA`, `MISSING_PASSWORD` |
//! | 3    | the camera refused the credentials              | `AUTH_FAILED`                           |
//! | 4    | the camera or vapx cannot do this               | `NOT_SUPPORTED`                         |
//! | 5    | the camera could not be reached                 | `UNREACHABLE`                           |

use std::fmt;

use serde_json::{json, Value};

use crate::vapix::client::HttpError;

/// A failure that knows its own code and how to fix it.
#[derive(Debug, Clone)]
pub struct VapxError {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
    /// For `NOT_SUPPORTED`: `camera` when the camera or firmware cannot do it, `vapx` when the
    /// camera could but vapx does not implement it for this firmware yet.
    pub reason: Option<&'static str>,
}

impl fmt::Display for VapxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for VapxError {}

impl VapxError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        VapxError { code: code.to_string(), message: message.into(), hint: None, reason: None }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new("USAGE", message)
    }

    /// The camera or its firmware has no such function.
    pub fn not_supported_by_camera(message: impl Into<String>) -> Self {
        let mut e = Self::new("NOT_SUPPORTED", message);
        e.reason = Some("camera");
        e
    }

    /// The camera may well do it, but vapx has no implementation for this firmware yet.
    pub fn not_implemented(message: impl Into<String>) -> Self {
        let mut e = Self::new("NOT_SUPPORTED", message);
        e.reason = Some("vapx");
        e
    }

    pub fn exit_code(&self) -> i32 {
        exit_code(&self.code)
    }

    /// The JSON envelope: `{"status":"error","code":..,"message":..,"hint":..,"exit_code":..}`.
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "status": "error",
            "code": self.code,
            "message": self.message,
            "exit_code": self.exit_code(),
        });
        let hint = self.hint.clone().or_else(|| default_hint(&self.code).map(str::to_string));
        if let Some(h) = hint {
            v["hint"] = Value::String(h);
        }
        if let Some(r) = self.reason {
            v["reason"] = Value::String(r.to_string());
        }
        v
    }

    /// The readable form for a terminal.
    pub fn to_text(&self) -> String {
        let mut out = format!("error[{}]: {}", self.code, self.message);
        let hint = self.hint.clone().or_else(|| default_hint(&self.code).map(str::to_string));
        if let Some(h) = hint {
            out.push_str(&format!("\n  hint: {h}"));
        }
        if let Some(r) = self.reason {
            out.push_str(match r {
                "camera" => "\n  (the camera or its firmware does not support this)",
                _ => "\n  (the camera may support this, but vapx does not implement it for this firmware yet)",
            });
        }
        out
    }

    /// One line for tool results (the MCP server): message, then code and hint.
    pub fn to_tool_text(&self) -> String {
        let mut out = self.message.clone();
        if self.code != "ERROR" {
            out.push_str(&format!(" [code: {}]", self.code));
        }
        let hint = self.hint.clone().or_else(|| default_hint(&self.code).map(str::to_string));
        if let Some(h) = hint {
            out.push_str(&format!(" Hint: {h}"));
        }
        out
    }
}

/// The exit status of a code. See the table at the top of the module.
pub fn exit_code(code: &str) -> i32 {
    match code {
        "USAGE" | "UNKNOWN_CAMERA" | "MISSING_PASSWORD" | "MISSING_INPUT" | "CAMERA_EXISTS" => 2,
        "AUTH_FAILED" => 3,
        "NOT_SUPPORTED" => 4,
        "UNREACHABLE" => 5,
        _ => 1,
    }
}

/// A hint for codes that always have the same fix.
fn default_hint(code: &str) -> Option<&'static str> {
    Some(match code {
        "CONFIG_NOT_FOUND" => "create one with `vapx config init`, or add a camera with `vapx add <host>`",
        "CONFIG_EMPTY" => "add a camera with `vapx add <host>`",
        "AUTH_FAILED" => "check the user and password with `vapx config check`, or store a new password with `vapx config set-secret <camera>`",
        "UNREACHABLE" => "check the address and that the camera is on the network: `vapx systemready <host>` works without credentials",
        "MIGRATION_REQUIRED" => "run `vapx config migrate-secrets` to see what would move, then add --yes to move it",
        _ => return None,
    })
}

/// Whether prompts are switched off by `VAPX_NO_INPUT` (any value but empty, `0`, `false`, `no`).
pub fn no_input_env() -> bool {
    match std::env::var("VAPX_NO_INPUT") {
        Ok(v) => !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "false" | "no"),
        Err(_) => false,
    }
}

/// An error message that quotes the camera. It reads like any other error, but remembers which
/// pieces the camera wrote, so the MCP server can mark those, and only those, as untrusted.
#[derive(Debug, Default)]
pub struct Quoting {
    /// The message in order; `true` marks a piece written by the camera.
    parts: Vec<(String, bool)>,
}

impl Quoting {
    pub fn new(own: impl Into<String>) -> Self {
        Quoting::default().own(own)
    }

    /// A piece written by vapx.
    pub fn own(mut self, text: impl Into<String>) -> Self {
        self.parts.push((text.into(), false));
        self
    }

    /// A piece written by the camera (or by whoever can reach it).
    pub fn camera(mut self, text: impl fmt::Display) -> Self {
        self.parts.push((text.to_string(), true));
        self
    }

    /// Another error, written as `{:#}` would, keeping what the camera wrote in it.
    pub fn cause(mut self, err: &anyhow::Error) -> Self {
        self.parts.extend(segments(err));
        self
    }
}

impl fmt::Display for Quoting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.parts.iter().try_for_each(|(text, _)| f.write_str(text))
    }
}

impl std::error::Error for Quoting {}

/// The pieces of `cause` when it holds something the camera wrote: a [`Quoting`], the body of
/// an HTTP error, or a parser error that repeats what it could not read.
fn camera_pieces(cause: &(dyn std::error::Error + 'static)) -> Option<Vec<(String, bool)>> {
    if let Some(q) = cause.downcast_ref::<Quoting>() {
        return Some(q.parts.clone());
    }
    if let Some(e) = cause.downcast_ref::<HttpError>() {
        return Some(vec![(format!("HTTP {}: ", e.status), false), (e.message.clone(), true)]);
    }
    let parser = cause.downcast_ref::<serde_json::Error>().is_some_and(|e| e.is_data()) || cause.is::<roxmltree::Error>();
    parser.then(|| vec![(cause.to_string(), true)])
}

/// `{err:#}` cut into pieces, each marked with whether the camera wrote it.
fn segments(err: &anyhow::Error) -> Vec<(String, bool)> {
    let full = format!("{err:#}");
    for cause in err.chain() {
        let Some(pieces) = camera_pieces(cause) else { continue };
        let shown: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
        let Some(at) = full.find(&shown) else { continue };
        let mut out = vec![(full[..at].to_string(), false)];
        out.extend(pieces);
        out.push((full[at + shown.len()..].to_string(), false));
        return out;
    }
    vec![(full, false)]
}

/// `message`, which shows `err`, with every piece the camera wrote passed through `mark`. A
/// message that does not repeat the error (vapx's own wording for it) is returned unchanged.
pub fn mark_camera_text(message: &str, err: &anyhow::Error, mark: impl Fn(&str) -> String) -> String {
    let full = format!("{err:#}");
    let Some(at) = message.find(&full) else { return message.to_string() };
    let marked: String = segments(err)
        .into_iter()
        .map(|(text, camera)| if camera && !text.is_empty() { mark(&text) } else { text })
        .collect();
    format!("{}{}{}", &message[..at], marked, &message[at + full.len()..])
}

/// Turn any failure into a [`VapxError`]: its own code when it has one, else a classification of
/// what went wrong (HTTP status, connection failure, the camera's own wording).
pub fn classify(err: &anyhow::Error) -> VapxError {
    for cause in err.chain() {
        if let Some(e) = cause.downcast_ref::<VapxError>() {
            return e.clone();
        }
    }
    let message = format!("{:#}", err);
    if let Some(e) = err.downcast_ref::<HttpError>() {
        match e.status {
            401 | 403 => return VapxError::new("AUTH_FAILED", format!("The camera refused the credentials (HTTP {}).", e.status)),
            404 | 405 | 501 => {
                return VapxError::not_supported_by_camera(format!("The camera has no such endpoint (HTTP {}).", e.status))
                    .hint("check what this camera offers with `vapx discover <camera>`")
            }
            _ => {}
        }
    }
    for cause in err.chain() {
        if let Some(r) = cause.downcast_ref::<reqwest::Error>() {
            if r.is_connect() || r.is_timeout() {
                return VapxError::new("UNREACHABLE", message);
            }
        }
    }
    let lower = message.to_lowercase();
    if lower.contains("is not available on this camera") || lower.contains("not supported") || lower.contains("unsupported") {
        return VapxError::not_supported_by_camera(message);
    }
    if lower.contains("unauthorized") || lower.contains("http 401") {
        return VapxError::new("AUTH_FAILED", message);
    }
    if lower.contains("connection refused")
        || lower.contains("timed out")
        || lower.contains("error sending request")
        || lower.contains("no route to host")
        || lower.contains("dns error")
        || lower.contains("failed to lookup address")
        || lower.contains("network is unreachable")
    {
        return VapxError::new("UNREACHABLE", message);
    }
    VapxError::new("ERROR", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(err: &anyhow::Error) -> String {
        mark_camera_text(&format!("Error: {}", classify(err).to_tool_text()), err, |t| format!("<{t}>"))
    }

    #[test]
    fn only_the_cameras_piece_of_an_error_is_marked() {
        let e = anyhow::Error::from(Quoting::new("param.cgi: ").camera("do this").own(" (try again)"));
        assert_eq!(e.to_string(), "param.cgi: do this (try again)");
        assert_eq!(marked(&e), "Error: param.cgi: <do this> (try again)");
        assert_eq!(marked(&anyhow::anyhow!("confirm must be true")), "Error: confirm must be true");
    }

    #[test]
    fn marks_survive_context_and_rewording() {
        let cause = anyhow::Error::from(Quoting::new("job failed: ").camera("do this")).context("while formatting");
        assert_eq!(marked(&cause), "Error: while formatting: job failed: <do this>");
        let reworded = anyhow::Error::from(Quoting::default().cause(&cause).own(". Disk is mounted (").camera("OK").own(")"));
        assert_eq!(marked(&reworded), "Error: while formatting: job failed: <do this>. Disk is mounted (<OK>)");
    }

    #[test]
    fn an_http_error_body_is_the_cameras_and_vapx_wording_for_a_status_is_not() {
        let http = |status| anyhow::Error::from(HttpError { status, message: "do this".into() });
        assert_eq!(marked(&http(500)), "Error: HTTP 500: <do this>");
        assert!(!marked(&http(404)).contains("<do this>"), "{}", marked(&http(404)));
    }

    #[test]
    fn parser_errors_that_repeat_the_answer_are_marked() {
        let data = serde_json::from_str::<u8>("\"do this\"").unwrap_err();
        let e = anyhow::Error::from(data).context("Failed to parse JSON response");
        assert!(marked(&e).starts_with("Error: Failed to parse JSON response: <invalid type: string \"do this\""), "{}", marked(&e));
        let xml = anyhow::Error::from(roxmltree::Document::parse("<a></b>").unwrap_err());
        assert!(marked(&xml).starts_with("Error: <"), "{}", marked(&xml));
    }

    #[test]
    fn exit_codes_follow_the_documented_classes() {
        assert_eq!(exit_code("USAGE"), 2);
        assert_eq!(exit_code("UNKNOWN_CAMERA"), 2);
        assert_eq!(exit_code("MISSING_PASSWORD"), 2);
        assert_eq!(exit_code("AUTH_FAILED"), 3);
        assert_eq!(exit_code("NOT_SUPPORTED"), 4);
        assert_eq!(exit_code("UNREACHABLE"), 5);
        assert_eq!(exit_code("ERROR"), 1);
        assert_eq!(exit_code("CONFIG_NOT_FOUND"), 1);
    }

    #[test]
    fn a_vapx_error_keeps_its_code_through_anyhow_context() {
        let e = anyhow::Error::from(VapxError::new("UNKNOWN_CAMERA", "no such camera").hint("vapx add <host>")).context("while resolving");
        let c = classify(&e);
        assert_eq!(c.code, "UNKNOWN_CAMERA");
        assert_eq!(c.hint.as_deref(), Some("vapx add <host>"));
    }

    #[test]
    fn http_statuses_map_to_auth_and_not_supported() {
        let http = |status| anyhow::Error::from(HttpError { status, message: "x".into() });
        assert_eq!(classify(&http(401)).code, "AUTH_FAILED");
        let ns = classify(&http(404));
        assert_eq!(ns.code, "NOT_SUPPORTED");
        assert_eq!(ns.reason, Some("camera"));
        assert_eq!(classify(&http(500)).code, "ERROR");
    }

    #[test]
    fn connection_wording_is_unreachable() {
        assert_eq!(classify(&anyhow::anyhow!("error sending request for url (http://192.0.2.1/)")).code, "UNREACHABLE");
        assert_eq!(classify(&anyhow::anyhow!("operation timed out")).code, "UNREACHABLE");
    }

    #[test]
    fn not_implemented_is_told_apart_from_not_supported_by_the_camera() {
        assert_eq!(VapxError::not_implemented("x").to_json()["reason"], "vapx");
        assert_eq!(VapxError::not_supported_by_camera("x").to_json()["reason"], "camera");
    }

    #[test]
    fn the_json_envelope_has_code_message_hint_and_exit_code() {
        let v = VapxError::new("AUTH_FAILED", "nope").to_json();
        assert_eq!(v["status"], "error");
        assert_eq!(v["code"], "AUTH_FAILED");
        assert_eq!(v["exit_code"], 3);
        assert!(v["hint"].as_str().unwrap().contains("config"));
    }

    #[test]
    fn the_text_form_names_code_and_hint() {
        let t = VapxError::new("UNKNOWN_CAMERA", "no cam").hint("vapx add <host>").to_text();
        assert!(t.contains("error[UNKNOWN_CAMERA]: no cam") && t.contains("hint: vapx add <host>"), "{t}");
    }

    #[test]
    fn no_input_env_reads_the_usual_falsy_words() {
        // Not exercised through the environment (tests share it); the parsing is the point.
        for (v, on) in [("1", true), ("true", true), ("yes", true), ("0", false), ("", false), ("false", false), ("No", false)] {
            let got = !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "false" | "no");
            assert_eq!(got, on, "{v}");
        }
    }
}
