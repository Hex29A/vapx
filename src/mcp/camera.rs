//! Camera lookup for tool calls: the same `cameras.yaml` and secrets file the CLI uses, both read
//! again on every call so a camera added with `vapx add` (or a changed password) works at once,
//! without restarting the server.

use anyhow::anyhow;
use serde_json::{json, Value};

use crate::config::cameras::{load_cameras, SecretsBackend};
use crate::error::VapxError;
use crate::config::credentials::Credentials;
use crate::vapix::client::VapixClient;

pub struct Cam {
    pub id: String,
    pub mask_rotation: u16,
    pub mask_mirror: bool,
    /// The outputs `set_io_port` may switch on this camera; `None` = any.
    pub allow_io_ports: Option<Vec<String>>,
    pub host: String,
    pub creds: Credentials,
    pub client: VapixClient,
}

/// Camera IDs are the keys of `cameras.yaml`, as in the Python server.
pub fn open(id: &str) -> anyhow::Result<Cam> {
    open_as(id, false)
}

/// Like [`open`], with the camera's firmware timeout (`fw_timeout`, default
/// 300 s) instead of the ordinary request timeout, for firmware uploads.
pub fn open_for_firmware(id: &str) -> anyhow::Result<Cam> {
    open_as(id, true)
}

fn open_as(id: &str, firmware: bool) -> anyhow::Result<Cam> {
    let config = load_cameras()?.ok_or_else(|| VapxError::new("CONFIG_NOT_FOUND", "No cameras.yaml found."))?;
    let entry = match config.cameras.get(id) {
        Some(e) => e,
        None => return Err(crate::config::credentials::unknown_camera(id, Some(&config)).into()),
    };
    if !entry.enabled {
        return Err(VapxError::usage(format!("Camera '{id}' is disabled in cameras.yaml.")).hint("set `enabled: true` on it in cameras.yaml").into());
    }
    let user = config
        .effective_user(entry)
        .ok_or_else(|| anyhow!("Camera '{}' has no user in cameras.yaml", id))?;
    let stored = match config.secrets {
        SecretsBackend::File => match crate::config::cameras::config_path() {
            Some(path) => crate::config::secrets::lookup(&path, id)?,
            None => None,
        },
        SecretsBackend::Keyring => crate::cmd::config::keyring_lookup(id),
    };
    let pass = stored.ok_or_else(|| {
        VapxError::new("MISSING_PASSWORD", format!("Camera '{id}' has no stored password."))
            .hint(format!("store one with `vapx config set-secret {id} --password-stdin`"))
    })?;
    let https = config.effective_https(entry);
    let creds = Credentials {
        user,
        pass,
        https,
        verify_ssl: config.effective_verify_ssl(entry),
        port: entry.port.unwrap_or(if https { 443 } else { 80 }),
        timeout: config.effective_timeout(entry),
    };
    let timeout = if firmware { entry.fw_timeout.unwrap_or(300) } else { creds.timeout };
    let client = VapixClient::new(&entry.host, creds.port, creds.clone(), timeout);
    Ok(Cam {
        id: id.to_string(),
        mask_rotation: entry.mask_rotation,
        mask_mirror: entry.mask_mirror,
        allow_io_ports: entry.allow_io_ports.clone(),
        host: entry.host.clone(),
        creds,
        client,
    })
}

/// All enabled cameras, sorted by ID: `[{id, name, host, capabilities}]`.
///
/// `capabilities` is empty: the CLI's config has no capability list, and the
/// server does not probe cameras just to list them. Calling a tool on a camera
/// that lacks the feature gives the camera's own error.
pub fn list() -> anyhow::Result<Value> {
    let config = load_cameras()?.ok_or_else(|| anyhow!("No cameras.yaml found"))?;
    let mut rows: Vec<(&String, &crate::config::cameras::CameraEntry)> =
        config.cameras.iter().filter(|(_, e)| e.enabled).collect();
    rows.sort_by(|a, b| a.0.cmp(b.0));
    Ok(Value::Array(
        rows.into_iter()
            .map(|(id, e)| json!({"id": id, "name": id, "host": e.host, "capabilities": []}))
            .collect(),
    ))
}
