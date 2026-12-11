//! The secrets file: every camera password, keyed by camera name, in one file next to
//! cameras.yaml. cameras.yaml itself never holds a password.
//!
//! * The file must be private (mode 0600). vapx refuses to read a file that others can read,
//!   and says how to fix it.
//! * Writes are atomic: the new content goes to a private temp file in the same directory and
//!   replaces the old file with a rename, after the old file was copied to `<file>.bak`. A
//!   crash can lose the write, never half of the file.
//! * The format is a YAML map, `camera-name: password`, so it can be read by a person and
//!   mounted read-only into a container.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::error::VapxError;

/// Name of the secrets file next to cameras.yaml.
pub const FILE_NAME: &str = "secrets.yaml";

/// The secrets file for a given cameras.yaml: `$VAPX_SECRETS` when set, else `secrets.yaml` in
/// the same directory.
pub fn path_for(config: &Path) -> PathBuf {
    if let Some(p) = std::env::var_os("VAPX_SECRETS").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    config.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.join(FILE_NAME)).unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

/// Camera name to password. No `Debug`: a stray `{:?}` would print every password.
#[derive(Default, Clone)]
pub struct Secrets {
    map: BTreeMap<String, String>,
}

impl Secrets {
    pub fn get(&self, camera: &str) -> Option<&str> {
        self.map.get(camera).map(String::as_str).filter(|p| !p.is_empty())
    }

    pub fn contains(&self, camera: &str) -> bool {
        self.get(camera).is_some()
    }

    pub fn set(&mut self, camera: &str, password: &str) {
        self.map.insert(camera.to_string(), password.to_string());
    }

    pub fn remove(&mut self, camera: &str) -> bool {
        self.map.remove(camera).is_some()
    }

    pub fn names(&self) -> Vec<&str> {
        self.map.keys().map(String::as_str).collect()
    }

    /// Read the file. A file that does not exist is empty; one that others can read is an error.
    pub fn load(path: &Path) -> anyhow::Result<Secrets> {
        check_private(path)?;
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Secrets::default()),
            Err(e) => {
                return Err(VapxError::new("SECRETS_UNREADABLE", format!("Cannot read the secrets file {}: {e}.", path.display()))
                    .hint(format!("check that {} exists and that this user may read it", path.display()))
                    .into())
            }
        };
        Self::parse(&text).with_context(|| format!("cannot parse {}", path.display()))
    }

    pub fn parse(text: &str) -> anyhow::Result<Secrets> {
        if text.trim().is_empty() {
            return Ok(Secrets::default());
        }
        let raw: BTreeMap<String, serde_yaml::Value> = serde_yaml::from_str(text)?;
        let mut map = BTreeMap::new();
        for (k, v) in raw {
            let s = match v {
                serde_yaml::Value::String(s) => s,
                // A hand-edited `cam: 123456` is a number to YAML; it is still the password.
                serde_yaml::Value::Number(n) => n.to_string(),
                serde_yaml::Value::Bool(b) => b.to_string(),
                serde_yaml::Value::Null => String::new(),
                _ => anyhow::bail!("the secret for '{}' is not a plain value", k),
            };
            map.insert(k, s);
        }
        Ok(Secrets { map })
    }

    pub fn render(&self) -> String {
        let mut out = String::from("# vapx secrets: camera name -> password. Keep this file private (chmod 600), never commit it.\n");
        // serde_yaml quotes whatever YAML would read as another type (yes, 123, null).
        let body = serde_yaml::to_string(&self.map).unwrap_or_default();
        if body.trim() != "{}" {
            out.push_str(&body);
        }
        out
    }

    /// Write the file atomically with mode 0600, keeping the previous one as `<file>.bak`.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        }
        write_atomic_private(path, self.render().as_bytes(), true)
    }
}

/// Refuse a secrets file that other users can read.
pub fn check_private(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path) {
            let mode = meta.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                return Err(VapxError::new(
                    "SECRETS_PERMISSIONS",
                    format!("The secrets file {} is readable by others (mode {:o}); vapx will not use it.", path.display(), mode),
                )
                .hint(format!("run: chmod 600 {}", path.display()))
                .into());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Write `bytes` to `path` through a private temp file in the same directory, then rename it
/// over the target. With `backup`, the old file is first copied to `<path>.bak` (also private).
pub fn write_atomic_private(path: &Path, bytes: &[u8], backup: bool) -> anyhow::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    if backup && path.exists() {
        let bak = dir.join(format!("{name}.bak"));
        let old = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        crate::fsutil::write_private(&bak, &old)?;
    }
    let tmp = dir.join(format!(".{name}.tmp{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let result = (|| -> anyhow::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The password of one camera from the secrets file next to `config`.
pub fn lookup(config: &Path, camera: &str) -> anyhow::Result<Option<String>> {
    Ok(Secrets::load(&path_for(config))?.get(camera).map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vapx-secrets-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_secrets_file_sits_next_to_the_config() {
        // VAPX_SECRETS is not set under test; the path follows the config's directory.
        if std::env::var_os("VAPX_SECRETS").is_none() {
            assert_eq!(path_for(Path::new("/etc/vapx/cameras.yaml")), PathBuf::from("/etc/vapx/secrets.yaml"));
            assert_eq!(path_for(Path::new("cameras.yaml")), PathBuf::from("secrets.yaml"));
        }
    }

    #[test]
    fn round_trip_keeps_awkward_passwords() {
        let mut s = Secrets::default();
        for (k, v) in [("a", "plain"), ("b", "123456"), ("c", "yes"), ("d", "null"), ("e", "has: colon # and hash"), ("f", "quote\"s'n\\"), ("g", "ünïcode")] {
            s.set(k, v);
        }
        let back = Secrets::parse(&s.render()).unwrap();
        for (k, v) in [("a", "plain"), ("b", "123456"), ("c", "yes"), ("d", "null"), ("e", "has: colon # and hash"), ("f", "quote\"s'n\\"), ("g", "ünïcode")] {
            assert_eq!(back.get(k), Some(v), "{k}");
        }
    }

    #[test]
    fn a_hand_written_number_is_still_a_password() {
        assert_eq!(Secrets::parse("cam: 123456\n").unwrap().get("cam"), Some("123456"));
    }

    #[test]
    fn a_missing_file_is_empty_and_an_empty_password_is_no_secret() {
        let d = dir("missing");
        assert!(Secrets::load(&d.join("secrets.yaml")).unwrap().names().is_empty());
        let mut s = Secrets::default();
        s.set("cam", "");
        assert!(!s.contains("cam"));
    }

    #[test]
    #[cfg(unix)]
    fn saving_creates_a_private_file_and_keeps_a_backup() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("save");
        let p = d.join("secrets.yaml");
        let mut s = Secrets::default();
        s.set("one", "first");
        s.save(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        s.set("two", "second");
        s.save(&p).unwrap();
        let bak = d.join("secrets.yaml.bak");
        assert_eq!(std::fs::metadata(&bak).unwrap().permissions().mode() & 0o777, 0o600);
        let old = Secrets::parse(&std::fs::read_to_string(&bak).unwrap()).unwrap();
        assert!(old.contains("one") && !old.contains("two"), "the backup is the previous version");
        let now = Secrets::load(&p).unwrap();
        assert_eq!(now.get("two"), Some("second"));
        // No temp file is left behind.
        let leftovers: Vec<_> = std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    #[cfg(unix)]
    fn a_file_others_can_read_is_refused_with_the_fix() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("perm");
        let p = d.join("secrets.yaml");
        std::fs::write(&p, "cam: pw\n").unwrap();
        for mode in [0o644, 0o640, 0o604] {
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            let err = Secrets::load(&p).err().expect("must refuse");
            let c = crate::error::classify(&err);
            assert_eq!(c.code, "SECRETS_PERMISSIONS", "{mode:o}");
            assert!(c.hint.unwrap().contains("chmod 600"));
        }
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(Secrets::load(&p).unwrap().get("cam"), Some("pw"));
    }

    #[test]
    #[cfg(unix)]
    fn a_failed_write_leaves_the_old_file_untouched() {
        let d = dir("fail");
        let p = d.join("secrets.yaml");
        let mut s = Secrets::default();
        s.set("keep", "me");
        s.save(&p).unwrap();
        // The target is a directory: the rename cannot succeed.
        let blocked = d.join("blocked");
        std::fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(write_atomic_private(&blocked, b"new", false).is_err());
        assert!(blocked.is_dir(), "the directory is still there");
        assert_eq!(Secrets::load(&p).unwrap().get("keep"), Some("me"));
        let leftovers = std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().contains(".tmp"));
        assert!(!leftovers, "the temp file is cleaned up");
    }
}
