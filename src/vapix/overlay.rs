use serde_json::{json, Value};

use crate::vapix::client::VapixClient;

const OVERLAY_CGI: &str = "/axis-cgi/dynamicoverlay/dynamicoverlay.cgi";

/// One call to the dynamic overlay CGI. AXIS OS 9.80 on some devices has no
/// such CGI and answers HTTP 404, which becomes a plain message.
fn call(client: &VapixClient, body: &Value) -> anyhow::Result<Value> {
    client.post_json(OVERLAY_CGI, body).map_err(crate::vapix::client::unavailable("Dynamic overlay API"))
}

/// List all overlays.
pub fn list(client: &VapixClient) -> anyhow::Result<Value> {
    let body = json!({
        "apiVersion": "1.0",
        "method": "list",
        "params": {}
    });
    call(client, &body)
}

/// Add a text overlay.
pub fn add_text(
    client: &VapixClient,
    camera: u32,
    text: &str,
    position: Option<&str>,
    font_size: Option<u32>,
    text_color: Option<&str>,
    bg_color: Option<&str>,
) -> anyhow::Result<Value> {
    let mut params = json!({
        "camera": camera,
        "text": text,
    });
    if let Some(pos) = position {
        params["position"] = json!(pos);
    }
    if let Some(fs) = font_size {
        params["fontSize"] = json!(fs);
    }
    if let Some(tc) = text_color {
        params["textColor"] = json!(tc);
    }
    if let Some(bg) = bg_color {
        params["textBGColor"] = json!(bg);
    }

    let body = json!({
        "apiVersion": "1.0",
        "method": "addText",
        "params": params,
    });
    call(client, &body)
}

/// Update a text overlay.
pub fn set_text(
    client: &VapixClient,
    identity: u32,
    text: Option<&str>,
    position: Option<&str>,
    font_size: Option<u32>,
    text_color: Option<&str>,
    bg_color: Option<&str>,
) -> anyhow::Result<Value> {
    let mut params = json!({
        "identity": identity,
    });
    if let Some(t) = text {
        params["text"] = json!(t);
    }
    if let Some(pos) = position {
        params["position"] = json!(pos);
    }
    if let Some(fs) = font_size {
        params["fontSize"] = json!(fs);
    }
    if let Some(tc) = text_color {
        params["textColor"] = json!(tc);
    }
    if let Some(bg) = bg_color {
        params["textBGColor"] = json!(bg);
    }

    let body = json!({
        "apiVersion": "1.0",
        "method": "setText",
        "params": params,
    });
    call(client, &body)
}

/// Remove an overlay by identity.
pub fn remove(client: &VapixClient, identity: u32) -> anyhow::Result<Value> {
    let body = json!({
        "apiVersion": "1.0",
        "method": "remove",
        "params": {
            "identity": identity,
        }
    });
    call(client, &body)
}

/// Get overlay capabilities.
pub fn get_capabilities(client: &VapixClient) -> anyhow::Result<Value> {
    let body = json!({
        "apiVersion": "1.0",
        "method": "getOverlayCapabilities",
    });
    call(client, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vapix::testserver::{Reply, TestServer};

    /// AXIS OS 9.80 on a device without dynamic overlays: the CGI is a 404.
    #[test]
    fn a_camera_without_the_overlay_cgi_says_so() {
        let srv = TestServer::start(|_| Reply::Text(404, "404 Not Found"));
        for err in [list(&srv.client()).unwrap_err(), get_capabilities(&srv.client()).unwrap_err()] {
            let msg = err.to_string();
            assert!(msg.starts_with("Dynamic overlay API is not available on this camera"), "{msg}");
        }
    }

    #[test]
    fn other_failures_are_not_reported_as_missing() {
        let srv = TestServer::start(|_| Reply::Text(403, "Forbidden"));
        let msg = list(&srv.client()).unwrap_err().to_string();
        assert!(!msg.contains("not available"), "{msg}");
    }
}
