use crate::error::VapxError;
use crate::vapix::client::VapixClient;
use serde_json::{json, Value};

/// Run device self-test.
/// Note: This API may require the camera to be in "preview mode" (factory setup).
pub fn run_self_test(client: &VapixClient) -> anyhow::Result<Value> {
    match client.post_json("/axis-cgi/deviceselftest.cgi", &json!({
        "apiVersion": "1.0",
        "method": "runDeviceSelfTest",
    })) {
        Ok(resp) => Ok(resp),
        Err(e) => {
            let msg = format!("{}", e);
            if msg.contains("2105") || msg.contains("preview mode") || msg.contains("401") {
                anyhow::bail!(
                    "Device self-test requires the camera to be in preview mode \
                     (initial factory setup) or admin credentials. \
                     This is normal for deployed cameras."
                )
            } else if msg.contains("2102") {
                Err(VapxError::not_supported_by_camera(
                    "The camera does not have the self-test method (VAPIX error 2102).",
                )
                .into())
            } else if msg.contains("404") {
                anyhow::bail!(
                    "Device self-test API not available on this camera. \
                     Requires AXIS OS 12.x or newer."
                )
            } else {
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::classify;
    use crate::vapix::testserver::{Reply, TestServer};

    const NO_METHOD: &str = r#"{"apiVersion":"1.0","error":{"code":2102,"message":"Method not supported"}}"#;

    #[test]
    fn the_self_test_calls_run_device_self_test() {
        let srv = TestServer::start(|req| {
            if req.contains(r#""method":"runDeviceSelfTest""#) {
                Reply::Json(200, r#"{"apiVersion":"1.0","data":{"testResult":"selftest-passed"}}"#)
            } else {
                Reply::Json(400, NO_METHOD)
            }
        });
        let v = run_self_test(&srv.client()).unwrap();
        assert_eq!(v["data"]["testResult"], "selftest-passed");
    }

    #[test]
    fn a_camera_without_the_method_says_so() {
        let srv = TestServer::start(|_| Reply::Json(400, NO_METHOD));
        let e = classify(&run_self_test(&srv.client()).unwrap_err());
        assert_eq!(e.code, "NOT_SUPPORTED");
        assert!(e.message.contains("self-test method"), "{}", e.message);
    }
}
