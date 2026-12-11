use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use anyhow::Context;
use serde::Deserialize;
use tracing::debug;

static ACTIVE_PROFILE: OnceLock<String> = OnceLock::new();

/// Set the active profile name (called from main.rs).
pub fn set_profile(name: String) {
    ACTIVE_PROFILE.set(name).ok();
}

/// Get the active profile name.
pub fn active_profile() -> Option<&'static str> {
    ACTIVE_PROFILE.get().map(|s| s.as_str())
}

/// Where camera passwords live. One backend per installation, never mixed.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SecretsBackend {
    /// `secrets.yaml` next to cameras.yaml (the default).
    #[default]
    File,
    /// The operating system's keyring (needs a build with the `keyring` feature).
    Keyring,
}

#[derive(Debug, Deserialize, Clone)]
pub struct CamerasConfig {
    /// `secrets: file` (default) or `secrets: keyring`.
    #[serde(default)]
    pub secrets: SecretsBackend,
    #[serde(default)]
    pub defaults: Option<CameraDefaults>,
    pub cameras: HashMap<String, CameraEntry>,
    #[serde(default)]
    pub groups: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub profiles: HashMap<String, CameraDefaults>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct CameraDefaults {
    pub user: Option<String>,
    pub https: Option<bool>,
    pub verify_ssl: Option<bool>,
    pub timeout: Option<u64>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct CameraEntry {
    pub host: String,
    #[serde(default)]
    pub user: Option<String>,
    /// Legacy: passwords moved to the secrets file in 0.38. Read only so that a config that
    /// still has one is recognised (`vapx config migrate-secrets`); never used as a password.
    #[serde(default)]
    pub pass: Option<String>,
    #[serde(default)]
    pub https: Option<bool>,
    #[serde(default)]
    pub verify_ssl: Option<bool>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub timeout: Option<u64>,
    #[serde(default)]
    pub fw_timeout: Option<u64>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Image rotation in degrees (0, 90, 180, 270), for converting privacy mask
    /// coordinates from the displayed image to the sensor (`vapx mcp`).
    #[serde(default)]
    pub mask_rotation: u16,
    /// Whether the image is mirrored (see `mask_rotation`).
    #[serde(default)]
    pub mask_mirror: bool,
    /// The digital outputs (relays) `vapx mcp` may switch on this camera, by
    /// port id. Without the list every port can be switched (with `confirm`).
    #[serde(default)]
    pub allow_io_ports: Option<Vec<String>>,
}

fn default_true() -> bool {
    true
}

impl CamerasConfig {
    /// Find a camera by name or host
    pub fn find(&self, identifier: &str) -> Option<(&String, &CameraEntry)> {
        // Try by name first
        if let Some(entry) = self.cameras.get(identifier) {
            return Some((self.cameras.keys().find(|k| k.as_str() == identifier).unwrap(), entry));
        }
        // Try by host
        self.cameras
            .iter()
            .find(|(_, entry)| entry.host == identifier)
    }

    /// Get all cameras in a group
    #[allow(dead_code)]
    pub fn group(&self, name: &str) -> Vec<(&String, &CameraEntry)> {
        self.groups
            .get(name)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|n| self.cameras.get(n).map(|e| (n, e)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Get the effective user for a camera (camera override > profile > defaults)
    pub fn effective_user(&self, entry: &CameraEntry) -> Option<String> {
        entry
            .user
            .clone()
            .or_else(|| self.profile_defaults().and_then(|p| p.user.clone()))
            .or_else(|| self.defaults.as_ref().and_then(|d| d.user.clone()))
    }

    /// Get the effective https setting for a camera
    pub fn effective_https(&self, entry: &CameraEntry) -> bool {
        entry
            .https
            .or_else(|| self.profile_defaults().and_then(|p| p.https))
            .or_else(|| self.defaults.as_ref().and_then(|d| d.https))
            .unwrap_or(false)
    }

    /// Get the effective verify_ssl setting (secure by default).
    pub fn effective_verify_ssl(&self, entry: &CameraEntry) -> bool {
        entry
            .verify_ssl
            .or_else(|| self.profile_defaults().and_then(|p| p.verify_ssl))
            .or_else(|| self.defaults.as_ref().and_then(|d| d.verify_ssl))
            .unwrap_or(true)
    }

    /// Get the effective timeout
    pub fn effective_timeout(&self, entry: &CameraEntry) -> u64 {
        entry
            .timeout
            .or_else(|| self.profile_defaults().and_then(|p| p.timeout))
            .or_else(|| self.defaults.as_ref().and_then(|d| d.timeout))
            .unwrap_or(10)
    }

    /// Get the active profile's defaults (if any).
    fn profile_defaults(&self) -> Option<&CameraDefaults> {
        active_profile().and_then(|name| self.profiles.get(name))
    }
}

static CONFIG_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Set an explicit config path (from --config flag).
pub fn set_config_path(path: PathBuf) {
    CONFIG_OVERRIDE.set(path).ok();
}

/// The path given with `--config`, whether or not the file exists.
pub fn explicit_config_path() -> Option<&'static PathBuf> {
    CONFIG_OVERRIDE.get()
}

/// Where a command that writes the config puts it: the `--config` path when one was given
/// (it is created if missing, never replaced by the default location), else the file in use,
/// else the default under the user's config directory.
pub fn config_write_path() -> PathBuf {
    explicit_config_path()
        .cloned()
        .or_else(config_path)
        .or_else(|| dirs::config_dir().map(|d| d.join("vapx").join("cameras.yaml")))
        .unwrap_or_else(|| PathBuf::from("cameras.yaml"))
}

/// Resolve the config file path. Search order:
/// 1. --config flag (set via set_config_path). When it is given, nothing else is tried: a file
///    that does not exist is "no config", not a reason to read another one.
/// 2. $VAPX_CONFIG env var ($VAPIX_CONFIG, the Python vapx-mcp server's name, also works)
/// 3. ~/.config/vapx/cameras.yaml (XDG)
pub fn config_path() -> Option<PathBuf> {
    // Explicit --config flag
    if let Some(p) = CONFIG_OVERRIDE.get() {
        return p.exists().then(|| p.clone());
    }

    // Explicit env var
    if let Ok(path) = std::env::var("VAPX_CONFIG").or_else(|_| std::env::var("VAPIX_CONFIG")) {
        let p = PathBuf::from(path);
        if p.exists() {
            return Some(p);
        }
    }

    // XDG config
    if let Some(config_dir) = dirs::config_dir() {
        let xdg = config_dir.join("vapx").join("cameras.yaml");
        if xdg.exists() {
            return Some(xdg);
        }
    }

    None
}

/// Load and parse the cameras config. A config that still holds passwords or `${VAR}`
/// references is refused with `MIGRATION_REQUIRED`: since 0.38 passwords live in the secrets
/// file only (`vapx config migrate-secrets` moves them).
pub fn load_cameras() -> anyhow::Result<Option<CamerasConfig>> {
    let path = match config_path() {
        Some(p) => p,
        None => return Ok(None),
    };

    debug!("Loading cameras config from: {}", path.display());
    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read {}", path.display()))?;

    let config =
        parse_config_str(&content).with_context(|| format!("Failed to parse {}", path.display()))?;

    Ok(Some(config))
}

/// Like [`load_cameras`] but accepts the pre-0.38 forms (`pass:`, `${VAR}`), unsubstituted.
/// For the commands that repair or move such a config.
pub fn load_cameras_lenient() -> anyhow::Result<Option<CamerasConfig>> {
    let Some(path) = config_path() else { return Ok(None) };
    let content = fs::read_to_string(&path).with_context(|| format!("Failed to read {}", path.display()))?;
    Ok(Some(parse_config_lenient(&content).with_context(|| format!("Failed to parse {}", path.display()))?))
}

/// The camera names whose entry still holds a `pass:` value, sorted.
pub fn cameras_with_passwords(config: &CamerasConfig) -> Vec<String> {
    let mut v: Vec<String> = config.cameras.iter().filter(|(_, e)| e.pass.is_some()).map(|(n, _)| n.clone()).collect();
    v.sort();
    v
}

/// Whether the text has a `${VAR}` reference outside comments.
pub fn has_env_references(content: &str) -> bool {
    content.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("${"))
}

/// Parse config content. An empty document yields an empty config rather than an error, so a
/// fresh file can be written into. Passwords in the file are an error (see [`load_cameras`]).
pub fn parse_config_str(content: &str) -> anyhow::Result<CamerasConfig> {
    let config = parse_config_lenient(content)?;
    let with_pass = cameras_with_passwords(&config);
    if !with_pass.is_empty() || has_env_references(content) {
        let what = if with_pass.is_empty() {
            "${VAR} references".to_string()
        } else {
            format!("passwords for: {}", with_pass.join(", "))
        };
        return Err(crate::error::VapxError::new(
            "MIGRATION_REQUIRED",
            format!("cameras.yaml still has {what}. Since 0.38 passwords live in the secrets file, not in cameras.yaml."),
        )
        .into());
    }
    Ok(config)
}

/// Parse without judging the passwords and without substituting `${VAR}`.
pub fn parse_config_lenient(content: &str) -> anyhow::Result<CamerasConfig> {
    if content.trim().is_empty() {
        return Ok(CamerasConfig {
            secrets: SecretsBackend::File,
            defaults: None,
            cameras: HashMap::new(),
            groups: HashMap::new(),
            profiles: HashMap::new(),
        });
    }
    Ok(serde_yaml::from_str(content)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_with_a_password_needs_migration() {
        let err = parse_config_str("cameras:\n  a:\n    host: 192.0.2.1\n    pass: hunter2xyz\n").unwrap_err();
        let c = crate::error::classify(&err);
        assert_eq!(c.code, "MIGRATION_REQUIRED");
        assert!(c.message.contains("a"), "{}", c.message);
        assert!(!c.message.contains("hunter2xyz"), "the password must not be in the message");
    }

    #[test]
    fn a_config_with_an_env_reference_needs_migration() {
        let err = parse_config_str("cameras:\n  a:\n    host: 192.0.2.1\n    user: \"${U}\"\n").unwrap_err();
        assert_eq!(crate::error::classify(&err).code, "MIGRATION_REQUIRED");
        // A comment that mentions the syntax is fine.
        assert!(parse_config_str("# use ${VAR} no more\ncameras:\n  a:\n    host: 192.0.2.1\n").is_ok());
    }

    #[test]
    fn a_clean_config_parses_and_the_backend_defaults_to_file() {
        let c = parse_config_str("cameras:\n  a:\n    host: 192.0.2.1\n").unwrap();
        assert_eq!(c.secrets, SecretsBackend::File);
        let k = parse_config_str("secrets: keyring\ncameras:\n  a:\n    host: 192.0.2.1\n").unwrap();
        assert_eq!(k.secrets, SecretsBackend::Keyring);
    }

    #[test]
    fn the_lenient_parser_accepts_the_old_forms_unsubstituted() {
        let c = parse_config_lenient("cameras:\n  a:\n    host: 192.0.2.1\n    pass: \"${X}\"\n").unwrap();
        assert_eq!(c.cameras["a"].pass.as_deref(), Some("${X}"));
        assert_eq!(cameras_with_passwords(&c), vec!["a".to_string()]);
    }

    #[test]
    fn test_parse_config() {
        let yaml = r#"
defaults:
  user: root
  https: false
  verify_ssl: false
  timeout: 10

cameras:
  testcam:
    host: 192.168.1.100
    pass: "secret"
  othercam:
    host: 192.168.1.101
    user: admin
    pass: "other"
    https: true

groups:
  all:
    - testcam
    - othercam
"#;
        let config: CamerasConfig = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(config.cameras.len(), 2);
        assert_eq!(config.cameras["testcam"].host, "192.168.1.100");
        assert_eq!(config.effective_user(&config.cameras["testcam"]), Some("root".into()));
        assert_eq!(config.effective_user(&config.cameras["othercam"]), Some("admin".into()));
        assert!(!config.effective_https(&config.cameras["testcam"]));
        assert!(config.effective_https(&config.cameras["othercam"]));
        assert_eq!(config.group("all").len(), 2);
    }

    #[test]
    fn test_find_by_name_and_host() {
        let yaml = r#"
cameras:
  mycam:
    host: 10.0.0.5
    pass: "pw"
"#;
        let config: CamerasConfig = serde_yaml::from_str(yaml).unwrap();
        assert!(config.find("mycam").is_some());
        assert!(config.find("10.0.0.5").is_some());
        assert!(config.find("unknown").is_none());
    }

    #[test]
    fn test_verify_ssl_defaults_to_true() {
        let yaml = r#"
cameras:
  mycam:
    host: 10.0.0.5
    pass: "pw"
"#;
        let config: CamerasConfig = serde_yaml::from_str(yaml).unwrap();
        // No verify_ssl set anywhere -> secure by default.
        assert!(config.effective_verify_ssl(&config.cameras["mycam"]));
    }

    #[test]
    fn test_verify_ssl_explicit_false_respected() {
        let yaml = r#"
defaults:
  verify_ssl: false
cameras:
  mycam:
    host: 10.0.0.5
    pass: "pw"
  override:
    host: 10.0.0.6
    pass: "pw"
    verify_ssl: true
"#;
        let config: CamerasConfig = serde_yaml::from_str(yaml).unwrap();
        assert!(!config.effective_verify_ssl(&config.cameras["mycam"]));
        assert!(config.effective_verify_ssl(&config.cameras["override"]));
    }
}
