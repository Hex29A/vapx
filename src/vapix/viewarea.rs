use crate::vapix::client::VapixClient;
use serde_json::{json, Value};

/// One call to a view area CGI. Devices without view areas (some on AXIS OS
/// 9.80) answer HTTP 404, which becomes a plain message.
fn call(client: &VapixClient, path: &str, body: &Value) -> anyhow::Result<Value> {
    client.post_json(path, body).map_err(crate::vapix::client::unavailable("View area API"))
}

/// List all view areas.
pub fn list(client: &VapixClient) -> anyhow::Result<Value> {
    call(client, "/axis-cgi/viewarea/info.cgi", &json!({
        "apiVersion": "1.0",
        "method": "list",
    }))
}

/// Get info for a specific view area by ID.
pub fn get_info(client: &VapixClient, view_area_id: i64) -> anyhow::Result<Value> {
    call(client, "/axis-cgi/viewarea/info.cgi", &json!({
        "apiVersion": "1.0",
        "method": "getImageSize",
        "params": {
            "viewArea": [{"id": view_area_id}],
        },
    }))
}

/// Set view area geometry.
pub fn set_geometry(
    client: &VapixClient,
    view_area_id: i64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> anyhow::Result<Value> {
    call(client, "/axis-cgi/viewarea/info.cgi", &json!({
        "apiVersion": "1.0",
        "method": "setGeometry",
        "params": {
            "viewArea": [{
                "id": view_area_id,
                "rectangularGeometry": {
                    "horizontalOffset": x,
                    "verticalOffset": y,
                    "horizontalSize": width,
                    "verticalSize": height,
                },
            }],
        },
    }))
}

/// View areas in the shape the MCP tools use: `[{id, camera, source,
/// configurable, canvas_size?, geometry?, min_size?, max_size?, grid?}]`.
pub fn list_normalized(client: &VapixClient) -> anyhow::Result<Value> {
    let resp = list(client)?;
    Ok(normalize(&resp))
}

fn normalize(resp: &Value) -> Value {
    let areas = resp.pointer("/data/viewAreas").and_then(Value::as_array).cloned().unwrap_or_default();
    Value::Array(
        areas
            .iter()
            .map(|a| {
                let mut e = serde_json::Map::new();
                e.insert("id".into(), a.get("id").cloned().unwrap_or(Value::Null));
                e.insert("camera".into(), a.get("camera").cloned().unwrap_or(Value::Null));
                e.insert("source".into(), a.get("source").cloned().unwrap_or(Value::Null));
                e.insert("configurable".into(), a.get("configurable").cloned().unwrap_or(Value::Bool(false)));
                if let Some(v) = a.get("canvasSize") {
                    e.insert("canvas_size".into(), v.clone());
                }
                if let Some(g) = a.get("rectangularGeometry") {
                    e.insert(
                        "geometry".into(),
                        json!({
                            "horizontal_offset": g.get("horizontalOffset"),
                            "vertical_offset": g.get("verticalOffset"),
                            "horizontal_size": g.get("horizontalSize"),
                            "vertical_size": g.get("verticalSize"),
                        }),
                    );
                }
                for (from, to) in [("minSize", "min_size"), ("maxSize", "max_size"), ("grid", "grid")] {
                    if let Some(v) = a.get(from) {
                        e.insert(to.into(), v.clone());
                    }
                }
                Value::Object(e)
            })
            .collect(),
    )
}

/// Set a view area's rectangular geometry through `configure.cgi`.
pub fn configure_geometry(
    client: &VapixClient,
    view_area_id: i64,
    horizontal_offset: i64,
    vertical_offset: i64,
    horizontal_size: i64,
    vertical_size: i64,
) -> anyhow::Result<Value> {
    let resp = call(client, "/axis-cgi/viewarea/configure.cgi", &json!({
        "apiVersion": "1.0",
        "method": "setGeometry",
        "params": {
            "viewAreaId": view_area_id,
            "rectangularGeometry": {
                "horizontalOffset": horizontal_offset,
                "verticalOffset": vertical_offset,
                "horizontalSize": horizontal_size,
                "verticalSize": vertical_size,
            },
        },
    }))?;
    Ok(super::data_of(resp))
}

/// Reset a view area to its factory geometry (the full canvas).
pub fn reset_geometry(client: &VapixClient, view_area_id: i64) -> anyhow::Result<Value> {
    let resp = call(client, "/axis-cgi/viewarea/configure.cgi", &json!({
        "apiVersion": "1.0",
        "method": "resetGeometry",
        "params": {"viewAreaId": view_area_id},
    }))?;
    Ok(super::data_of(resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vapix::testserver::{Reply, TestServer};

    /// AXIS OS 9.80 on a device without view areas: the CGI is a 404.
    #[test]
    fn a_camera_without_view_areas_says_so() {
        let srv = TestServer::start(|_| Reply::Text(404, "404 Not Found"));
        let msg = list(&srv.client()).unwrap_err().to_string();
        assert!(msg.starts_with("View area API is not available on this camera"), "{msg}");
    }
}
