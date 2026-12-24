use anyhow::{bail, Context};
use serde_json::Value;
use std::time::Duration;
use tracing::{debug, warn};

use crate::config::credentials::Credentials;
use crate::vapix::auth::{probe_auth_header, request_with_auth, request_with_preemptive_auth, without_query};

const MAX_RETRIES: u32 = 3;

/// Largest response `get_bytes` accepts (snapshots are a few MB at most).
const MAX_BODY_BYTES: u64 = 64 * 1024 * 1024;
const INITIAL_BACKOFF_MS: u64 = 500;

/// Strip HTML from error response bodies, returning a clean message.
fn sanitize_error_body(text: &str) -> String {
    let trimmed = text.trim();
    // If it looks like HTML, extract a meaningful message
    if trimmed.starts_with("<!DOCTYPE") || trimmed.starts_with("<html") || trimmed.starts_with("<HTML") {
        // Try to extract <title>...</title>
        if let Some(start) = trimmed.find("<title>").or_else(|| trimmed.find("<Title>")) {
            let after = &trimmed[start + 7..];
            if let Some(end) = after.find("</title>").or_else(|| after.find("</Title>")) {
                let title = after[..end].trim();
                if !title.is_empty() {
                    return title.to_string();
                }
            }
        }
        return "HTML error page (no details)".to_string();
    }
    // Return as-is for non-HTML (truncate very long messages)
    // Count characters, not bytes: slicing at byte 200 panics inside a
    // multi-byte character.
    if trimmed.chars().count() > 200 {
        format!("{}...", trimmed.chars().take(200).collect::<String>())
    } else {
        trimmed.to_string()
    }
}

/// A non-success HTTP answer from the camera. Displays as `HTTP <status>: <message>`;
/// callers that need the status (for instance to tell "not supported" from
/// "failed") downcast to it.
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.message)
    }
}

impl std::error::Error for HttpError {}

fn http_error(status: reqwest::StatusCode, body: &str) -> anyhow::Error {
    HttpError { status: status.as_u16(), message: sanitize_error_body(body) }.into()
}

/// Whether `err` says the camera does not have the endpoint or method:
/// HTTP 404, 405 or 501, or a VAPIX error that says "not supported". Anything
/// else (a timeout, 401, 500, a refused request) is a real failure.
pub fn is_not_supported(err: &anyhow::Error) -> bool {
    if let Some(e) = err.downcast_ref::<HttpError>() {
        return matches!(e.status, 404 | 405 | 501);
    }
    let text = err.to_string().to_lowercase();
    text.contains("not supported") || text.contains("unsupported")
}

/// Whether `err` is an HTTP answer that says the endpoint does not exist on
/// the device (404, 405 or 501). Narrower than [`is_not_supported`]: a VAPIX
/// error whose text says "not supported" (a bad parameter value, an API
/// version) is left alone, since the endpoint is there.
pub fn is_missing_endpoint(err: &anyhow::Error) -> bool {
    err.downcast_ref::<HttpError>().is_some_and(|e| matches!(e.status, 404 | 405 | 501))
}

/// Turn a missing endpoint (see [`is_missing_endpoint`]) into a message that
/// names the API; any other error passes through unchanged. For `map_err`:
/// `client.post_json(..).map_err(unavailable("Dynamic overlay API"))`.
pub fn unavailable(api: &str) -> impl FnOnce(anyhow::Error) -> anyhow::Error + '_ {
    move |e| {
        if is_missing_endpoint(&e) {
            anyhow::anyhow!(
                "{api} is not available on this camera. Use 'vapx discover' to check supported APIs."
            )
        } else {
            e
        }
    }
}

/// How a request may be retried after a failure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Retry {
    /// Safe to repeat: retry timeouts, connection errors and 5xx answers.
    Idempotent,
    /// Writes: retry only a failure to connect, when nothing has been sent. A
    /// timeout or 5xx after the camera got the request could repeat the
    /// action (a duplicate user, rule or overlay).
    ConnectOnly,
}

/// Result of a request sent exactly once (see `VapixClient::post_json_once`).
pub enum Sent {
    /// The camera replied with a valid, non-error response.
    Answered,
    /// The request was sent but the connection ended before a reply arrived.
    Dropped,
}

/// Validate a VAPIX JSON response: HTTP status first, then an `error` field
/// that the camera can return with HTTP 200.
fn parse_vapix_json(resp: reqwest::blocking::Response) -> anyhow::Result<Value> {
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().unwrap_or_default();
        return Err(http_error(status, &text));
    }

    let json: Value = resp.json().map_err(without_query).context("Failed to parse JSON response")?;

    if let Some(error) = json.get("error") {
        let code = error.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");
        return Err(crate::error::Quoting::new(format!("VAPIX error {code}: ")).camera(message).into());
    }

    Ok(json)
}

pub struct VapixClient {
    inner: reqwest::blocking::Client,
    base_url: String,
    creds: Credentials,
}

/// Check if an error is retryable under `retry`: connection and timeout
/// errors for idempotent calls, only a failed connect for writes (a timeout
/// may mean the camera already acted on the request).
fn is_retryable_error(err: &anyhow::Error, retry: Retry) -> bool {
    match (err.downcast_ref::<reqwest::Error>(), retry) {
        (Some(e), Retry::Idempotent) => e.is_timeout() || e.is_connect(),
        (Some(e), Retry::ConnectOnly) => e.is_connect(),
        (None, _) => false,
    }
}

/// Check if a request failed *after* it was sent: the connection was reset,
/// closed or timed out while waiting for the reply. A failure to connect does
/// not count, since the request never left.
fn is_dropped_after_send(err: &anyhow::Error) -> bool {
    match err.downcast_ref::<reqwest::Error>() {
        Some(e) => !e.is_connect() && (e.is_timeout() || e.is_request() || e.is_body()),
        None => false,
    }
}

/// Check if an HTTP status code is retryable (5xx).
fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status.is_server_error()
}

/// Percent-encode a query parameter value (RFC 3986 unreserved characters pass through).
fn encode_value(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                String::from(b as char)
            }
            _ => format!("%{:02X}", b),
        })
        .collect()
}

/// Generate a unique multipart boundary string.
fn gen_boundary() -> String {
    format!(
        "vapx-{:016x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}

/// Build a firmware multipart body: a JSON metadata part followed by an
/// octet-stream file part.
fn build_firmware_multipart(boundary: &str, json_str: &str, firmware_data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(b"Content-Disposition: form-data; name=\"json\"\r\n");
    body.extend_from_slice(b"Content-Type: application/json\r\n\r\n");
    body.extend_from_slice(json_str.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
    body.extend_from_slice(
        b"Content-Disposition: form-data; name=\"file\"; filename=\"firmware.bin\"\r\n",
    );
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(firmware_data);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());
    body
}

impl VapixClient {
    pub fn new(host: &str, port: u16, creds: Credentials, timeout_secs: u64) -> Self {
        let scheme = if creds.https { "https" } else { "http" };
        if creds.https && !creds.verify_ssl {
            warn!(
                "TLS certificate verification is DISABLED for {} \u{2014} connection is vulnerable to man-in-the-middle attacks",
                host
            );
        }
        let inner = reqwest::blocking::ClientBuilder::new()
            .danger_accept_invalid_certs(!creds.verify_ssl)
            .timeout(Duration::from_secs(timeout_secs))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("failed to build HTTP client");
        Self {
            inner,
            base_url: format!("{}://{}:{}", scheme, host, port),
            creds,
        }
    }

    /// Whether this client uses HTTPS.
    pub fn is_https(&self) -> bool {
        self.creds.https
    }

    /// The port this client connects to.
    pub fn port(&self) -> u16 {
        self.creds.port
    }

    /// POST JSON to a VAPIX API endpoint. Validates the response body for errors.
    /// A write: retried only when the connection could not be made (nothing
    /// was sent). A timeout or a 5xx answer is reported, not repeated, since
    /// the camera may already have acted on the request.
    pub fn post_json(&self, path: &str, body: &Value) -> anyhow::Result<Value> {
        crate::vapix::dryrun::guard_json(path, body)?;
        let url = format!("{}{}", self.base_url, path);
        let body_bytes = serde_json::to_vec(body)?;

        // The body is never logged: it can carry a password (MQTT, users).
        debug!("POST {}", path);

        let resp = self.request_with_retry("POST", &url, Some(&body_bytes), Some("application/json"), Retry::ConnectOnly)?;
        parse_vapix_json(resp)
    }

    /// POST JSON exactly once, for calls that are not idempotent (reboot,
    /// factory default). A retry could trigger the action a second time.
    ///
    /// If the request went out but the connection broke or timed out before
    /// the camera answered, that is `Sent::Dropped`, not an error: a camera
    /// that is rebooting closes the connection before it replies. A failure to
    /// connect at all is still an error, since nothing was sent.
    pub fn post_json_once(&self, path: &str, body: &Value) -> anyhow::Result<Sent> {
        crate::vapix::dryrun::guard_json(path, body)?;
        let url = format!("{}{}", self.base_url, path);
        let body_bytes = serde_json::to_vec(body)?;

        debug!("POST (no retry) {}", path);

        let result = request_with_auth(
            &self.inner,
            "POST",
            &url,
            Some(&body_bytes),
            Some("application/json"),
            &self.creds.user,
            &self.creds.pass,
            self.creds.https,
        )
        .and_then(parse_vapix_json);

        match result {
            Ok(_) => Ok(Sent::Answered),
            Err(err) if is_dropped_after_send(&err) => {
                debug!("Connection closed before the camera replied: {}", err);
                Ok(Sent::Dropped)
            }
            Err(err) => Err(err),
        }
    }

    /// Call a Device Configuration REST endpoint (`/config/rest/...`) with any
    /// HTTP method and an optional JSON body.
    ///
    /// Those APIs answer `{"status":"success","data":...}` or
    /// `{"status":"error","error":{"code":...,"message":...}}`, sometimes with
    /// an empty body. The body is never logged: it can carry a password.
    pub fn rest_json(&self, method: &str, path: &str, body: Option<&Value>) -> anyhow::Result<Value> {
        crate::vapix::dryrun::guard_rest(method, path, body)?;
        let url = format!("{}{}", self.base_url, path);
        let body_bytes = body.map(serde_json::to_vec).transpose()?;

        debug!("{} {} (JSON body: {})", method, path, body_bytes.is_some());

        let resp = self.request_with_retry(
            method,
            &url,
            body_bytes.as_deref(),
            body_bytes.as_ref().map(|_| "application/json"),
            if matches!(method, "GET" | "HEAD") { Retry::Idempotent } else { Retry::ConnectOnly },
        )?;

        let status = resp.status();
        let text = resp.text().unwrap_or_default();
        let json: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };

        let reported_error = json.get("status").and_then(|s| s.as_str()) == Some("error");
        if !status.is_success() || reported_error {
            let message = json
                .pointer("/error/message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| sanitize_error_body(&text));
            return Err(HttpError { status: status.as_u16(), message }.into());
        }

        Ok(json)
    }

    /// GET with query params. Returns raw response.
    /// Retries on 5xx and connection/timeout errors with exponential backoff.
    pub fn get(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> anyhow::Result<reqwest::blocking::Response> {
        crate::vapix::dryrun::guard_get(path, params)?;
        let mut url = format!("{}{}", self.base_url, path);
        if !params.is_empty() {
            let query: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", k, encode_value(v))).collect();
            url = format!("{}?{}", url, query.join("&"));
        }

        // Path and parameter names only: the values can be secrets.
        debug!(
            "GET {} (params: {})",
            path,
            params.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(",")
        );

        let resp = self.request_with_retry("GET", &url, None, None, Retry::Idempotent)?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }

        Ok(resp)
    }

    /// Core retry logic: attempt the request up to MAX_RETRIES times with
    /// exponential backoff, as far as `retry` allows.
    fn request_with_retry(
        &self,
        method: &str,
        url: &str,
        body: Option<&[u8]>,
        content_type: Option<&str>,
        retry: Retry,
    ) -> anyhow::Result<reqwest::blocking::Response> {
        let mut last_err: Option<anyhow::Error> = None;

        for attempt in 0..MAX_RETRIES {
            if attempt > 0 {
                let backoff = Duration::from_millis(INITIAL_BACKOFF_MS * 2u64.pow(attempt - 1));
                warn!(
                    "Retry {}/{} after {}ms",
                    attempt,
                    MAX_RETRIES - 1,
                    backoff.as_millis()
                );
                std::thread::sleep(backoff);
            }

            match request_with_auth(
                &self.inner,
                method,
                url,
                body,
                content_type,
                &self.creds.user,
                &self.creds.pass,
                self.creds.https,
            ) {
                Ok(resp) if retry == Retry::Idempotent && is_retryable_status(resp.status()) => {
                    let status = resp.status();
                    let text = resp.text().unwrap_or_default();
                    warn!("Server error HTTP {}: {}", status.as_u16(), sanitize_error_body(&text));
                    last_err = Some(http_error(status, &text));
                }
                Ok(resp) => return Ok(resp),
                Err(err) if is_retryable_error(&err, retry) => {
                    warn!("Retryable error: {}", err);
                    last_err = Some(err);
                }
                Err(err) => return Err(err),
            }
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Request failed after {} retries", MAX_RETRIES)))
    }

    /// GET exactly once and return the response as text: for a legacy action
    /// that must not be repeated (`restart.cgi`). Like `post_json_once`, a
    /// connection that ends before the camera replies is `Sent::Dropped`.
    pub fn get_text_once(&self, path: &str) -> anyhow::Result<Sent> {
        crate::vapix::dryrun::guard_get(path, &[])?;
        let url = format!("{}{}", self.base_url, path);
        debug!("GET (no retry) {}", path);
        let result = request_with_auth(
            &self.inner,
            "GET",
            &url,
            None,
            None,
            &self.creds.user,
            &self.creds.pass,
            self.creds.https,
        )
        .and_then(|resp| {
            let status = resp.status();
            if status.is_success() {
                Ok(())
            } else {
                Err(http_error(status, &resp.text().unwrap_or_default()))
            }
        });
        match result {
            Ok(()) => Ok(Sent::Answered),
            Err(err) if is_dropped_after_send(&err) => {
                debug!("Connection closed before the camera replied: {}", err);
                Ok(Sent::Dropped)
            }
            Err(err) => Err(err),
        }
    }

    /// GET and return response as text.
    pub fn get_text(&self, path: &str, params: &[(&str, &str)]) -> anyhow::Result<String> {
        Ok(self.get(path, params)?.text().map_err(without_query)?)
    }

    /// POST form-encoded parameters, returning the response as text.
    ///
    /// Used where the parameters carry secrets: a query string ends up in the
    /// camera's access log and in any error message that echoes the URL, which
    /// Axis explicitly warns against for pwdgrp.cgi.
    pub fn post_form_text(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> anyhow::Result<String> {
        crate::vapix::dryrun::guard_form(path, params)?;
        let url = format!("{}{}", self.base_url, path);
        let body: String = params
            .iter()
            .map(|(k, v)| format!("{}={}", k, encode_value(v)))
            .collect::<Vec<_>>()
            .join("&");

        // Log the keys only — never the values.
        debug!(
            "POST {} (form fields: {})",
            path,
            params.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(",")
        );

        let resp = self.request_with_retry(
            "POST",
            &url,
            Some(body.as_bytes()),
            Some("application/x-www-form-urlencoded"),
            Retry::ConnectOnly,
        )?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }

        Ok(resp.text().map_err(without_query)?)
    }

    /// POST a SOAP envelope (`application/soap+xml`) and return the reply as
    /// text. For the few services that have no JSON API (`/vapix/services`).
    /// Only for requests that change nothing: it is retried like a read.
    pub fn post_soap(&self, path: &str, envelope: &str) -> anyhow::Result<String> {
        let url = format!("{}{}", self.base_url, path);
        debug!("POST {} (SOAP)", path);
        let resp = self.request_with_retry(
            "POST",
            &url,
            Some(envelope.as_bytes()),
            Some("application/soap+xml; charset=utf-8"),
            Retry::Idempotent,
        )?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }
        Ok(resp.text().map_err(without_query)?)
    }

    /// GET and return response as raw bytes, at most [`MAX_BODY_BYTES`]: a
    /// camera (or something posing as one) must not be able to fill our memory.
    pub fn get_bytes(&self, path: &str, params: &[(&str, &str)]) -> anyhow::Result<Vec<u8>> {
        self.get_bytes_limited(path, params, MAX_BODY_BYTES)
    }

    fn get_bytes_limited(&self, path: &str, params: &[(&str, &str)], limit: u64) -> anyhow::Result<Vec<u8>> {
        use std::io::Read;
        let resp = self.get(path, params)?;
        if resp.content_length().is_some_and(|n| n > limit) {
            bail!("Response from {} is larger than the {} byte limit", path, limit);
        }
        let mut bytes = Vec::new();
        // An I/O error from the body wraps the reqwest error, URL and all: keep only its kind.
        resp.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| std::io::Error::from(e.kind()))
            .context("Failed to read response body")?;
        if bytes.len() as u64 > limit {
            bail!("Response from {} is larger than the {} byte limit", path, limit);
        }
        Ok(bytes)
    }

    /// POST a multipart/form-data request for firmware upload.
    /// Part 1: JSON metadata (application/json)
    /// Part 2: firmware file (application/octet-stream)
    pub fn post_multipart_firmware(
        &self,
        path: &str,
        json_body: &Value,
        firmware_data: &[u8],
    ) -> anyhow::Result<Value> {
        crate::vapix::dryrun::guard_upload(path, &[])?;
        let url = format!("{}{}", self.base_url, path);
        let boundary = gen_boundary();

        let json_str = serde_json::to_string(json_body)?;

        let body = build_firmware_multipart(&boundary, &json_str, firmware_data);

        let content_type = format!("multipart/form-data; boundary={}", boundary);

        debug!("POST multipart {} ({} bytes firmware)", url, firmware_data.len());

        let resp = request_with_preemptive_auth(
            &self.inner,
            "POST",
            &url,
            Some(&body),
            Some(&content_type),
            &self.creds.user,
            &self.creds.pass,
            self.creds.https,
        )?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }

        let json: Value = resp.json().map_err(without_query).context("Failed to parse JSON response")?;

        if let Some(error) = json.get("error") {
            let code = error.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
            let message = error
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Unknown error");
            return Err(crate::error::Quoting::new(format!("VAPIX error {code}: ")).camera(message).into());
        }

        Ok(json)
    }

    /// POST firmware with progress tracking.
    /// Uses preemptive auth probe, then streams the body through a progress reader.
    pub fn post_multipart_firmware_with_progress(
        &self,
        path: &str,
        json_body: &Value,
        firmware_data: &[u8],
        progress: &indicatif::ProgressBar,
    ) -> anyhow::Result<Value> {
        crate::vapix::dryrun::guard_upload(path, &[])?;
        let url = format!("{}{}", self.base_url, path);
        let boundary = gen_boundary();

        let json_str = serde_json::to_string(json_body)?;

        let body = build_firmware_multipart(&boundary, &json_str, firmware_data);

        let content_type = format!("multipart/form-data; boundary={}", boundary);
        let body_len = body.len() as u64;

        debug!("POST multipart {} ({} bytes firmware, with progress)", url, firmware_data.len());

        // Probe for auth header
        let auth_value = probe_auth_header(
            &self.inner,
            "POST",
            &url,
            Some(&body),
            &self.creds.user,
            &self.creds.pass,
            self.creds.https,
        )?;

        progress.set_length(body_len);
        progress.set_position(0);

        // Wrap body in progress reader
        let reader = ProgressReader {
            inner: std::io::Cursor::new(body),
            progress: progress.clone(),
        };

        let mut req = self.inner.post(&url)
            .header("Content-Type", content_type)
            .body(reqwest::blocking::Body::sized(reader, body_len));

        if let Some(ref auth) = auth_value {
            req = req.header(reqwest::header::AUTHORIZATION, auth);
        } else if self.creds.https {
            req = req.basic_auth(&self.creds.user, Some(&self.creds.pass));
        }

        let resp = req.send().map_err(without_query)?;
        progress.finish_and_clear();

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }

        let json: Value = resp.json().map_err(without_query).context("Failed to parse JSON response")?;

        if let Some(error) = json.get("error") {
            let code = error.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
            let message = error
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Unknown error");
            return Err(crate::error::Quoting::new(format!("VAPIX error {code}: ")).camera(message).into());
        }

        Ok(json)
    }

    /// POST a multipart/form-data request with a single file part and optional query params.
    /// `field_name` becomes the `name` attribute in the Content-Disposition header.
    /// The Media Clip API requires the field name to be the clip display name.
    pub fn post_multipart_file_with_params(
        &self,
        path: &str,
        params: &[(&str, &str)],
        data: &[u8],
        filename: &str,
        field_name: &str,
    ) -> anyhow::Result<String> {
        crate::vapix::dryrun::guard_upload(path, params)?;
        let mut url = format!("{}{}", self.base_url, path);
        if !params.is_empty() {
            let query: Vec<String> = params
                .iter()
                .map(|(k, v)| format!("{}={}", k, encode_value(v)))
                .collect();
            url = format!("{}?{}", url, query.join("&"));
        }

        let boundary = gen_boundary();

        let mut body = Vec::new();
        body.extend_from_slice(format!("--{}\r\n", boundary).as_bytes());
        body.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n",
                field_name, filename
            )
            .as_bytes(),
        );
        body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(format!("--{}--\r\n", boundary).as_bytes());

        let content_type = format!("multipart/form-data; boundary={}", boundary);

        debug!("POST multipart {} ({} bytes, field={})", path, data.len(), field_name);

        let resp = request_with_preemptive_auth(
            &self.inner,
            "POST",
            &url,
            Some(&body),
            Some(&content_type),
            &self.creds.user,
            &self.creds.pass,
            self.creds.https,
        )?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(http_error(status, &text));
        }

        Ok(resp.text().unwrap_or_default())
    }

    #[allow(dead_code)]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

/// A reader wrapper that updates an indicatif progress bar as bytes are read.
struct ProgressReader {
    inner: std::io::Cursor<Vec<u8>>,
    progress: indicatif::ProgressBar,
}

impl std::io::Read for ProgressReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.progress.inc(n as u64);
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failed request must not repeat the query string: it can carry a password
    /// (`param.cgi?action=update&root.X.Password=...`).
    #[test]
    fn a_failed_request_does_not_show_the_query_string() {
        use crate::vapix::testserver::{Reply, TestServer};
        let srv = TestServer::start(|_| Reply::Drop);
        let err = srv
            .client()
            .get_text("/axis-cgi/param.cgi", &[("root.X.Password", "hunter2")])
            .unwrap_err();
        let shown = format!("{err:#} {err:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("/axis-cgi/param.cgi"), "the path stays: {shown}");
        assert!(err.downcast_ref::<reqwest::Error>().is_some(), "still classifiable");
    }

    #[test]
    fn test_sanitize_html_extracts_title() {
        let body = "<!DOCTYPE html><html><head><title>401 Unauthorized</title></head><body>x</body></html>";
        assert_eq!(sanitize_error_body(body), "401 Unauthorized");
    }

    #[test]
    fn test_sanitize_html_without_title() {
        let body = "<html><body>no title here</body></html>";
        assert_eq!(sanitize_error_body(body), "HTML error page (no details)");
    }

    #[test]
    fn test_sanitize_plain_passthrough() {
        let body = "  Bad Request: invalid parameter  ";
        assert_eq!(sanitize_error_body(body), "Bad Request: invalid parameter");
    }

    #[test]
    fn test_sanitize_truncates_long_body() {
        let body = "x".repeat(300);
        let result = sanitize_error_body(&body);
        assert!(result.ends_with("..."));
        assert_eq!(result.len(), 203); // 200 chars + "..."
    }

    #[test]
    fn test_encode_value_passes_unreserved() {
        assert_eq!(encode_value("abcXYZ-._~09"), "abcXYZ-._~09");
    }

    #[test]
    fn test_encode_value_escapes_reserved() {
        assert_eq!(encode_value("a b&c=d"), "a%20b%26c%3Dd");
    }

    // --- logging must not leak secrets (verbosity -vv / -vvv) ---

    use crate::vapix::testserver::{capture_logs, Reply, TestServer};

    #[test]
    fn post_json_does_not_log_the_request_body() {
        let server = TestServer::start(|_| Reply::Json(200, r#"{"data":{"field":"from-camera"}}"#));
        let client = server.client();
        let mut result = None;
        let logs = capture_logs(|| {
            result = Some(client.post_json(
                "/mqtt/client.cgi",
                &serde_json::json!({"field": "needle-mqtt-value"}),
            ));
        });
        assert!(result.unwrap().is_ok());
        // The body did reach the camera ...
        assert!(server.requests().iter().any(|r| r.contains("needle-mqtt-value")));
        // ... but is nowhere in the logs, nor is the response.
        assert!(!logs.contains("needle-mqtt-value"), "request body leaked: {logs}");
        assert!(!logs.contains("from-camera"), "response leaked: {logs}");
        assert!(logs.contains("/mqtt/client.cgi"), "path should still be logged: {logs}");
    }

    #[test]
    fn post_json_once_and_rest_json_do_not_log_the_body() {
        let server = TestServer::start(|_| Reply::Json(200, r#"{"status":"success","data":{"token":"tok-123"}}"#));
        let client = server.client();
        let body = serde_json::json!({"field": "needle-rest-value"});
        let logs = capture_logs(|| {
            let _ = client.post_json_once("/axis-cgi/x.cgi", &body);
            let _ = client.rest_json("PUT", "/config/rest/y", Some(&body));
        });
        assert!(!logs.contains("needle-rest-value"), "request body leaked: {logs}");
        assert!(!logs.contains("tok-123"), "response leaked: {logs}");
    }

    #[test]
    fn get_logs_parameter_names_but_not_values() {
        let server = TestServer::start(|_| Reply::Text(200, "ok"));
        let client = server.client();
        let logs = capture_logs(|| {
            let _ = client.get("/axis-cgi/param.cgi", &[("action", "update"), ("root.Pass", "needle-get-value")]);
        });
        assert!(!logs.contains("needle-get-value"), "query value leaked: {logs}");
        assert!(logs.contains("root.Pass"), "parameter names should still be logged: {logs}");
    }

    // --- retry policy ---

    /// Requests the fake camera got whose request line starts with `prefix`.
    fn count(server: &TestServer, prefix: &str) -> usize {
        server.requests().iter().filter(|r| r.starts_with(prefix)).count()
    }

    #[test]
    fn a_write_is_not_repeated_after_a_5xx_answer() {
        let server = TestServer::start(|_| Reply::Json(500, r#"{"error":"busy"}"#));
        let err = server.client().post_json("/axis-cgi/pwdgrp.cgi", &serde_json::json!({"a": 1})).unwrap_err();
        assert!(err.to_string().starts_with("HTTP 500"), "{err}");
        assert_eq!(count(&server, "POST"), 1, "{:?}", server.requests());
    }

    #[test]
    fn a_write_is_not_repeated_after_a_timeout() {
        // The camera got the request and then went quiet: it may have acted.
        let server = TestServer::start(|_| Reply::Stall(Duration::from_secs(3)));
        let creds = crate::vapix::testserver::test_creds(server.port);
        let client = VapixClient::new("127.0.0.1", server.port, creds, 1);
        let err = client.post_json("/axis-cgi/pwdgrp.cgi", &serde_json::json!({"a": 1})).unwrap_err();
        assert!(is_dropped_after_send(&err), "{err:#}");
        assert_eq!(count(&server, "POST"), 1, "{:?}", server.requests());
    }

    #[test]
    fn a_form_write_is_not_repeated_after_a_5xx_answer() {
        let server = TestServer::start(|_| Reply::Text(503, "try later"));
        let err = server.client().post_form_text("/axis-cgi/pwdgrp.cgi", &[("action", "add")]).unwrap_err();
        assert!(err.to_string().starts_with("HTTP 503"), "{err}");
        assert_eq!(count(&server, "POST"), 1, "{:?}", server.requests());
    }

    #[test]
    fn a_read_is_still_retried_after_a_5xx_answer() {
        let server = TestServer::start(|_| Reply::Text(500, "oops"));
        let err = server.client().get("/axis-cgi/param.cgi", &[]).unwrap_err();
        assert!(err.to_string().starts_with("HTTP 500"), "{err}");
        assert_eq!(count(&server, "GET"), MAX_RETRIES as usize, "{:?}", server.requests());
    }

    #[test]
    fn a_write_is_retried_when_the_connection_cannot_be_made() {
        // Nothing listens on this port, so nothing was sent and a retry is safe:
        // three attempts with the back-off in between.
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let creds = crate::vapix::testserver::test_creds(port);
        let client = VapixClient::new("127.0.0.1", port, creds, 5);
        let started = std::time::Instant::now();
        assert!(client.post_json("/axis-cgi/x.cgi", &serde_json::json!({})).is_err());
        assert!(started.elapsed() >= Duration::from_millis(INITIAL_BACKOFF_MS * 3), "{:?}", started.elapsed());
    }

    #[test]
    fn rest_writes_are_not_retried_but_reads_are() {
        let server = TestServer::start(|_| Reply::Json(500, r#"{"status":"error"}"#));
        let client = server.client();
        assert!(client.rest_json("PUT", "/config/rest/x", Some(&serde_json::json!({}))).is_err());
        assert_eq!(count(&server, "PUT"), 1);
        assert!(client.rest_json("GET", "/config/rest/x", None).is_err());
        assert_eq!(count(&server, "GET"), MAX_RETRIES as usize);
    }

    // --- error text and size limits ---

    #[test]
    fn sanitize_does_not_panic_inside_a_multibyte_character() {
        // 'é' is two bytes: byte 200 is in the middle of a character.
        let body = "é".repeat(300);
        let out = sanitize_error_body(&body);
        assert_eq!(out.chars().count(), 203);
        assert!(out.ends_with("..."));
        // Three-byte characters, and a body of exactly 200 characters, pass untouched.
        assert_eq!(sanitize_error_body(&"€".repeat(200)), "€".repeat(200));
        assert!(sanitize_error_body(&"€".repeat(201)).ends_with("..."));
    }

    #[test]
    fn get_bytes_refuses_a_response_over_the_limit() {
        let server = TestServer::start(|_| Reply::Text(200, "0123456789abcdefghij"));
        let client = server.client();
        assert_eq!(client.get_bytes_limited("/x", &[], 20).unwrap().len(), 20);
        let err = client.get_bytes_limited("/x", &[], 19).unwrap_err();
        assert!(err.to_string().contains("larger than"), "{err}");
    }

    #[test]
    fn not_supported_is_told_apart_from_failure() {
        let http = |status| anyhow::Error::from(HttpError { status, message: "x".into() });
        assert!(is_not_supported(&http(404)));
        assert!(is_not_supported(&http(405)));
        assert!(is_not_supported(&http(501)));
        assert!(!is_not_supported(&http(401)));
        assert!(!is_not_supported(&http(500)));
        assert!(is_not_supported(&anyhow::anyhow!("VAPIX error 1000: method not supported")));
        assert!(!is_not_supported(&anyhow::anyhow!("operation timed out")));
    }

    #[test]
    fn unavailable_names_the_api_only_for_a_missing_endpoint() {
        let http = |status| anyhow::Error::from(HttpError { status, message: "404 Not Found".into() });
        let msg = unavailable("Example API")(http(404)).to_string();
        assert!(msg.starts_with("Example API is not available on this camera"), "{msg}");
        assert!(!msg.contains("HTTP 404"), "{msg}");
        assert_eq!(unavailable("Example API")(http(500)).to_string(), "HTTP 500: 404 Not Found");
        let vapix = anyhow::anyhow!("VAPIX error 2100: 'apiVersion' value (1.2) not supported");
        assert!(unavailable("Example API")(vapix).to_string().starts_with("VAPIX error 2100"));
    }
}
