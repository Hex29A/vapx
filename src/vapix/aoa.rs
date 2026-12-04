//! AXIS Object Analytics (AOA, `/local/objectanalytics/control.cgi`).
//!
//! Phase 1 is read-only: the full configuration and a flat list of scenarios.
//! The control API is JSON-RPC: `getConfiguration` answers with devices,
//! perspectives and scenarios; a scenario has a type, object classes, filters
//! and triggers (the areas or lines, as vertices).

use serde_json::{json, Map, Value};

use crate::vapix::client::{unavailable, VapixClient};

const PATH: &str = "/local/objectanalytics/control.cgi";

/// What to tell the user when the camera has no Object Analytics.
pub const NOT_AVAILABLE: &str = "AXIS Object Analytics is not available on this camera. \
    Check that the application is installed and running ('vapx acap list').";

/// The whole AOA configuration, as the camera returns it (the `data` member).
pub fn get_configuration(client: &VapixClient) -> anyhow::Result<Value> {
    let resp = client
        .post_json(PATH, &json!({"apiVersion": "1.0", "context": "vapx", "method": "getConfiguration"}))
        .map_err(unavailable("AXIS Object Analytics"))
        .map_err(|e| {
            if e.to_string().starts_with("AXIS Object Analytics is not available") {
                anyhow::anyhow!(NOT_AVAILABLE)
            } else {
                e
            }
        })?;
    Ok(super::data_of(resp))
}

/// The scenarios in a flat, readable shape:
/// `[{id, name, type, devices, object_classes, filters, triggers, ...}]`.
/// Fields the camera sends that are not listed here are kept under `other`
/// so nothing is hidden; `vapx aoa show` has the raw configuration.
pub fn list_scenarios(config: &Value) -> Value {
    let scenarios = config.get("scenarios").and_then(Value::as_array).cloned().unwrap_or_default();
    Value::Array(scenarios.iter().map(summarize).collect())
}

/// Keys of a scenario that [`summarize`] reads itself.
const KNOWN: &[&str] = &["id", "name", "type", "devices", "objectClassifications", "filters", "triggers"];

fn summarize(s: &Value) -> Value {
    let mut e = Map::new();
    e.insert("id".into(), s.get("id").cloned().unwrap_or(Value::Null));
    e.insert("name".into(), s.get("name").cloned().unwrap_or(Value::Null));
    e.insert("type".into(), s.get("type").cloned().unwrap_or(Value::Null));
    e.insert("devices".into(), ids(s.get("devices")));
    e.insert(
        "object_classes".into(),
        Value::Array(
            s.get("objectClassifications")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(class_name).collect())
                .unwrap_or_default(),
        ),
    );
    e.insert("filters".into(), s.get("filters").cloned().unwrap_or_else(|| json!([])));
    e.insert("triggers".into(), s.get("triggers").cloned().unwrap_or_else(|| json!([])));
    let other: Map<String, Value> = s
        .as_object()
        .map(|m| m.iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    if !other.is_empty() {
        e.insert("other".into(), Value::Object(other));
    }
    Value::Object(e)
}

/// `[{"id": 1}]` becomes `[1]`.
fn ids(v: Option<&Value>) -> Value {
    Value::Array(
        v.and_then(Value::as_array)
            .map(|a| a.iter().map(|d| d.get("id").cloned().unwrap_or_else(|| d.clone())).collect())
            .unwrap_or_default(),
    )
}

/// `{"type": "human"}` becomes `"human"`; a bare string stays.
fn class_name(c: &Value) -> Option<Value> {
    c.get("type").cloned().or_else(|| c.as_str().map(|s| json!(s)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vapix::testserver::{Reply, TestServer};

    const CONFIG: &str = r#"{"apiVersion":"1.0","context":"vapx","method":"getConfiguration","data":{
        "devices":[{"id":1,"type":"camera","rotation":0}],
        "perspectives":[],
        "scenarios":[
          {"id":1,"name":"Entrance","type":"motion","devices":[{"id":1}],
           "objectClassifications":[{"type":"human"},{"type":"vehicle"}],
           "filters":[{"type":"timeShortLivedLimit","active":true,"data":5},
                      {"type":"sizePercentage","active":true,"data":[10,10]}],
           "triggers":[{"type":"includeArea","vertices":[[-0.9,-0.9],[0.9,-0.9],[0.9,0.9],[-0.9,0.9]]}],
           "metadataOverlay":[{"id":1,"drawBackground":true}]},
          {"id":2,"name":"Line","type":"crosslines","devices":[{"id":1}],
           "objectClassifications":[],"filters":[],"triggers":[{"type":"fence","vertices":[[0,-1],[0,1]]}]}
        ]}}"#;

    #[test]
    fn scenarios_are_listed_with_classes_filters_and_areas() {
        let srv = TestServer::start(|_| Reply::Json(200, CONFIG));
        let cfg = get_configuration(&srv.client()).unwrap();
        let list = list_scenarios(&cfg);
        let s = &list[0];
        assert_eq!(s["id"], 1);
        assert_eq!(s["name"], "Entrance");
        assert_eq!(s["type"], "motion");
        assert_eq!(s["devices"], json!([1]));
        assert_eq!(s["object_classes"], json!(["human", "vehicle"]));
        assert_eq!(s["filters"][0]["type"], "timeShortLivedLimit");
        assert_eq!(s["triggers"][0]["vertices"][2], json!([0.9, 0.9]));
        // A field the summary does not know is kept, not dropped.
        assert_eq!(s["other"]["metadataOverlay"][0]["id"], 1);
        assert_eq!(list[1]["triggers"][0]["type"], "fence");
        assert!(list[1].get("other").is_none());
    }

    /// The answer of a real camera (AXIS OS 12): filters carry named fields, a scenario
    /// has `presets`, `perspectives` and a null `metadataOverlay`, and the area is in
    /// the -1..1 frame.
    const REAL: &str = r#"{"apiVersion":"1.0","context":"vapx","method":"getConfiguration","data":{
        "devices":[{"id":1,"isActive":true,"rotation":180,"type":"camera"}],"metadataOverlay":[],
        "scenarios":[{"devices":[{"id":1}],
          "filters":[{"distance":5,"type":"distanceSwayingObject"},{"time":1,"type":"timeShortLivedLimit"},
                     {"height":3,"type":"sizePercentage","width":3}],
          "id":1,"metadataOverlay":null,"name":"Scenario 1",
          "objectClassifications":[{"type":"vehicle"},{"type":"human"}],"perspectives":[],"presets":[],
          "triggers":[{"type":"includeArea","vertices":[[-0.97,-0.97],[-0.92879,0.61125],[0.97,-0.97]]}],
          "type":"motion"}]}}"#;

    #[test]
    fn a_real_camera_answer_keeps_filter_values_and_the_area() {
        let srv = TestServer::start(|_| Reply::Json(200, REAL));
        let list = list_scenarios(&get_configuration(&srv.client()).unwrap());
        let s = &list[0];
        assert_eq!(s["object_classes"], json!(["vehicle", "human"]));
        assert_eq!(s["filters"][1], json!({"type": "timeShortLivedLimit", "time": 1}));
        assert_eq!(s["filters"][2]["width"], 3);
        assert_eq!(s["triggers"][0]["vertices"].as_array().unwrap().len(), 3);
        assert_eq!(s["other"], json!({"metadataOverlay": null, "perspectives": [], "presets": []}));
    }

    #[test]
    fn the_request_is_a_json_rpc_get_configuration() {
        let srv = TestServer::start(|_| Reply::Json(200, CONFIG));
        get_configuration(&srv.client()).unwrap();
        let req = srv.requests().join("\n");
        assert!(req.contains("POST /local/objectanalytics/control.cgi"), "{req}");
        assert!(req.contains("\"getConfiguration\""), "{req}");
    }

    #[test]
    fn a_configuration_without_scenarios_gives_an_empty_list() {
        assert_eq!(list_scenarios(&json!({"devices": []})), json!([]));
    }

    #[test]
    fn a_camera_without_object_analytics_says_so() {
        let srv = TestServer::start(|_| Reply::Text(404, "Not Found"));
        let err = get_configuration(&srv.client()).unwrap_err().to_string();
        assert!(err.contains("Object Analytics is not available"), "{err}");
        assert!(err.contains("acap list"), "{err}");
    }
}
