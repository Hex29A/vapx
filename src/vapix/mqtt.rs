use crate::vapix::client::VapixClient;
use crate::vapix::discover;
use serde_json::{json, Value};

/// The newest `mqtt-client` API version vapx's requests are written for.
const MQTT_CLIENT_API: &str = "1.6";

/// The `apiVersion` to send to `client.cgi`: what the device reports in API
/// discovery, but never newer than [`MQTT_CLIENT_API`]. AXIS OS 10.12 reports
/// 1.5 and refuses 1.6 with error 2100. Without an answer from discovery,
/// fall back to the newest known version.
fn client_api_version(client: &VapixClient) -> String {
    pick_version(discover::api_version(client, "mqtt-client").as_deref())
}

fn pick_version(reported: Option<&str>) -> String {
    match reported {
        Some(v) if discover::version_key(v) < discover::version_key(MQTT_CLIENT_API) => v.to_string(),
        _ => MQTT_CLIENT_API.to_string(),
    }
}

fn client_call(client: &VapixClient, method: &str, params: Option<&Value>) -> anyhow::Result<Value> {
    let mut body = json!({
        "apiVersion": client_api_version(client),
        "method": method,
    });
    if let Some(p) = params {
        body["params"] = p.clone();
    }
    client.post_json("/axis-cgi/mqtt/client.cgi", &body)
}

const EVENT_CGI: &str = "/axis-cgi/mqtt/event.cgi";

/// The newest MQTT event bridge API version vapx's requests are written for.
const MQTT_EVENT_API: &str = "1.2";

/// Older versions to try when the device refuses [`MQTT_EVENT_API`] and does
/// not list its versions.
const MQTT_EVENT_FALLBACK: [&str; 2] = ["1.1", "1.0"];

/// Whether `err` is VAPIX error 2100, "the specified version is not supported".
fn is_version_refused(err: &anyhow::Error) -> bool {
    err.to_string().starts_with("VAPIX error 2100")
}

/// One call to the MQTT event bridge. It is sent as [`MQTT_EVENT_API`] first;
/// AXIS OS 9.80 refuses 1.2 with error 2100, and the event bridge is not in API
/// discovery there, so on that error vapx asks the CGI for its versions
/// (`getSupportedVersions`) and tries the newest older 1.x it lists. A refused
/// version changes nothing on the device, so a write may be repeated.
fn event_call(client: &VapixClient, method: &str, params: Option<&Value>) -> anyhow::Result<Value> {
    let send = |version: &str| {
        let mut body = json!({ "apiVersion": version, "method": method });
        if let Some(p) = params {
            body["params"] = p.clone();
        }
        client.post_json(EVENT_CGI, &body)
    };
    let first = match send(MQTT_EVENT_API) {
        Err(e) if is_version_refused(&e) => e,
        other => return other,
    };
    let reported = supported_event_versions(client);
    let candidates = older_versions(reported.as_deref());
    let mut tried = vec![MQTT_EVENT_API.to_string()];
    for version in candidates {
        match send(&version) {
            Err(e) if is_version_refused(&e) => tried.push(version),
            other => return other,
        }
    }
    let listed = match reported {
        Some(v) if !v.is_empty() => format!(" The camera lists {}.", v.join(", ")),
        _ => String::new(),
    };
    Err(crate::error::Quoting::new(format!(
        "The MQTT event bridge on this camera does not accept an API version vapx supports (tried {}).",
        tried.join(", ")
    ))
    .camera(listed)
    .own(" (")
    .cause(&first)
    .own(")")
    .into())
}

/// The versions `event.cgi` lists through `getSupportedVersions`, or `None`
/// if the call fails.
fn supported_event_versions(client: &VapixClient) -> Option<Vec<String>> {
    let resp = client.post_json(EVENT_CGI, &json!({ "method": "getSupportedVersions" })).ok()?;
    let list = resp.pointer("/data/apiVersions")?.as_array()?;
    Some(list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
}

/// Versions to try after [`MQTT_EVENT_API`] was refused, newest first: the
/// 1.x versions older than it that the device lists, or the known older ones
/// when it lists nothing.
fn older_versions(reported: Option<&[String]>) -> Vec<String> {
    let newest = discover::version_key(MQTT_EVENT_API);
    let mut out: Vec<String> = match reported {
        Some(list) if !list.is_empty() => list
            .iter()
            .filter(|v| {
                let k = discover::version_key(v);
                k.0 == newest.0 && k < newest
            })
            .cloned()
            .collect(),
        _ => MQTT_EVENT_FALLBACK.iter().map(|v| v.to_string()).collect(),
    };
    out.sort_by_key(|v| std::cmp::Reverse(discover::version_key(v)));
    out.dedup();
    out
}

/// Get MQTT client status and configuration.
pub fn get_client_status(client: &VapixClient) -> anyhow::Result<Value> {
    client_call(client, "getClientStatus", None)
}

/// Configure the MQTT client.
pub fn configure_client(client: &VapixClient, params: &Value) -> anyhow::Result<Value> {
    client_call(client, "configureClient", Some(params))
}

/// Activate (enable) the MQTT client.
pub fn activate_client(client: &VapixClient) -> anyhow::Result<Value> {
    client_call(client, "activateClient", None)
}

/// Deactivate (disable) the MQTT client.
pub fn deactivate_client(client: &VapixClient) -> anyhow::Result<Value> {
    client_call(client, "deactivateClient", None)
}

/// Get event publication configuration from the MQTT event bridge.
pub fn get_event_config(client: &VapixClient) -> anyhow::Result<Value> {
    event_call(client, "getEventPublicationConfig", None)
}

/// Set event publication configuration on the MQTT event bridge.
///
/// `config` is the full event publication config object (the same shape that
/// [`get_event_config`] returns under `data.eventPublicationConfig`): it carries
/// `eventFilterList` plus fields like `topicPrefix` / `appendEventTopic`. Callers
/// should read the current config, modify only the field(s) they care about
/// (typically `eventFilterList`), and pass the whole object back so unrelated
/// fields are preserved. Axis only enables publication once the filter list is
/// non-empty.
///
/// Note the request/response asymmetry: `getEventPublicationConfig` wraps the
/// config in an `eventPublicationConfig` object, but `configureEventPublication`
/// expects those fields (notably `eventFilterList`) directly under `params`.
pub fn set_event_config(client: &VapixClient, config: &Value) -> anyhow::Result<Value> {
    event_call(client, "configureEventPublication", Some(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vapix::testserver::{Reply, TestServer};

    #[test]
    fn picks_the_device_version_but_never_a_newer_one() {
        assert_eq!(pick_version(Some("1.5")), "1.5");
        assert_eq!(pick_version(Some("1.6")), "1.6");
        assert_eq!(pick_version(Some("1.7")), "1.6");
        assert_eq!(pick_version(None), "1.6");
    }

    /// A camera on AXIS OS 10.12: discovery lists mqtt-client 1.5 and the
    /// client API refuses anything else with error 2100.
    fn camera_with_mqtt_1_5() -> TestServer {
        TestServer::start(|req| {
            if req.contains("apidiscovery.cgi") {
                Reply::Json(200, r#"{"apiVersion":"1.0","data":{"apiList":[{"id":"mqtt-client","version":"1.5"}]}}"#)
            } else if req.contains(r#""apiVersion":"1.5""#) {
                Reply::Json(200, r#"{"apiVersion":"1.5","data":{"status":{"state":"inactive"}}}"#)
            } else {
                Reply::Json(200, r#"{"apiVersion":"1.5","error":{"code":2100,"message":"API version not supported: 'apiVersion' value (1.6) not supported"}}"#)
            }
        })
    }

    #[test]
    fn status_and_writes_use_the_version_the_camera_reports() {
        let srv = camera_with_mqtt_1_5();
        let c = srv.client();
        assert!(get_client_status(&c).is_ok());
        assert!(activate_client(&c).is_ok());
        assert!(deactivate_client(&c).is_ok());
        assert!(configure_client(&c, &json!({"server":{"host":"192.0.2.1"}})).is_ok());
        let sent: Vec<String> = srv.requests().into_iter().filter(|r| r.contains("client.cgi")).collect();
        assert_eq!(sent.len(), 4);
        assert!(sent.iter().all(|r| r.contains(r#""apiVersion":"1.5""#)));
    }

    #[test]
    fn falls_back_to_1_6_when_discovery_is_unavailable() {
        let srv = TestServer::start(|req| {
            if req.contains("apidiscovery.cgi") {
                Reply::Json(404, "{}")
            } else {
                Reply::Json(200, r#"{"data":{}}"#)
            }
        });
        get_client_status(&srv.client()).unwrap();
        let sent = srv.requests().into_iter().find(|r| r.contains("client.cgi")).unwrap();
        assert!(sent.contains(r#""apiVersion":"1.6""#));
    }

    #[test]
    fn older_event_versions_newest_first_and_same_major() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(older_versions(Some(&list(&["1.0", "1.1", "1.2", "2.0"]))), list(&["1.1", "1.0"]));
        assert_eq!(older_versions(Some(&list(&["1.0"]))), list(&["1.0"]));
        assert_eq!(older_versions(None), list(&["1.1", "1.0"]));
        assert_eq!(older_versions(Some(&[])), list(&["1.1", "1.0"]));
    }

    /// AXIS OS 9.80: event.cgi refuses 1.2 with error 2100 and lists 1.0 and
    /// 1.1 through getSupportedVersions.
    fn camera_with_event_bridge_1_1() -> TestServer {
        TestServer::start(|req| {
            if req.contains("getSupportedVersions") {
                Reply::Json(200, r#"{"data":{"apiVersions":["1.0","1.1"]}}"#)
            } else if req.contains(r#""apiVersion":"1.1""#) {
                Reply::Json(200, r#"{"apiVersion":"1.1","data":{"eventPublicationConfig":{"eventFilterList":[]}}}"#)
            } else {
                Reply::Json(200, r#"{"apiVersion":"1.1","error":{"code":2100,"message":"The specified version is not supported: 'apiVersion' value (1.2) not supported for method 'getEventPublicationConfig'"}}"#)
            }
        })
    }

    #[test]
    fn event_config_falls_back_to_the_version_the_camera_lists() {
        let srv = camera_with_event_bridge_1_1();
        let resp = get_event_config(&srv.client()).unwrap();
        assert!(resp.pointer("/data/eventPublicationConfig").is_some(), "{resp}");
        set_event_config(&srv.client(), &json!({"eventFilterList": []})).unwrap();
        let writes: Vec<String> =
            srv.requests().into_iter().filter(|r| r.contains("configureEventPublication")).collect();
        assert!(writes.last().unwrap().contains(r#""apiVersion":"1.1""#));
    }

    #[test]
    fn event_config_on_1_2_sends_one_request() {
        let srv = TestServer::start(|_| Reply::Json(200, r#"{"apiVersion":"1.2","data":{}}"#));
        get_event_config(&srv.client()).unwrap();
        assert_eq!(srv.count(), 1);
    }

    #[test]
    fn no_accepted_event_version_gives_a_plain_message() {
        let srv = TestServer::start(|req| {
            if req.contains("getSupportedVersions") {
                Reply::Json(404, "{}")
            } else {
                Reply::Json(200, r#"{"error":{"code":2100,"message":"The specified version is not supported"}}"#)
            }
        });
        let msg = get_event_config(&srv.client()).unwrap_err().to_string();
        assert!(msg.starts_with("The MQTT event bridge on this camera does not accept"), "{msg}");
        assert!(msg.contains("tried 1.2, 1.1, 1.0"), "{msg}");
    }
}
