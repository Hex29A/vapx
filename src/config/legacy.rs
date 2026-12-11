//! What 0.37 and earlier did with passwords, read only so that `vapx config migrate-secrets`
//! can move them into the secrets file: a `pass:` value in cameras.yaml, a `${VAR}` reference
//! to the environment or to an env file (`NAME=value` lines, loaded by a wrapper script or
//! `docker --env-file`), or an OS keyring entry.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;

/// The env file the old tooling kept next to cameras.yaml.
pub fn default_env_path(config: &Path) -> PathBuf {
    config.parent().map(|d| d.join("env")).unwrap_or_else(|| PathBuf::from("env"))
}

/// Parse a `NAME=value` file the way a shell would read the simple cases: `export ` prefixes,
/// comments, and one pair of single or double quotes around the value. A file that does not
/// exist defines nothing.
pub fn parse_env_file(path: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    Ok(parse_env_text(&text))
}

pub fn parse_env_text(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        if k.is_empty() {
            continue;
        }
        let v = v.trim_end_matches(['\r', '\n']);
        let v = match (v.chars().next(), v.chars().last()) {
            (Some(a @ ('"' | '\'')), Some(b)) if a == b && v.len() >= 2 => &v[1..v.len() - 1],
            _ => v,
        };
        out.insert(k.to_string(), v.to_string());
    }
    out
}

/// The variable name inside a value that is exactly `${NAME}`.
pub fn env_reference(value: &str) -> Option<&str> {
    value.strip_prefix("${").and_then(|r| r.strip_suffix('}')).filter(|n| !n.is_empty() && !n.contains('$'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_text_handles_export_quotes_and_comments() {
        let m = parse_env_text("# c\nA=one\nexport B=two\nC=\"three\"\nD='four'\nE=a=b\n\nnonsense\n");
        assert_eq!(m["A"], "one");
        assert_eq!(m["B"], "two");
        assert_eq!(m["C"], "three");
        assert_eq!(m["D"], "four");
        assert_eq!(m["E"], "a=b");
        assert_eq!(m.len(), 5);
    }

    #[test]
    fn only_a_whole_value_is_a_reference() {
        assert_eq!(env_reference("${VAPX_PASS_A}"), Some("VAPX_PASS_A"));
        assert_eq!(env_reference("pre${X}"), None);
        assert_eq!(env_reference("${}"), None);
        assert_eq!(env_reference("plain"), None);
    }

    #[test]
    fn a_missing_env_file_defines_nothing() {
        assert!(parse_env_file(Path::new("/nonexistent/vapx-env")).unwrap().is_empty());
    }
}
