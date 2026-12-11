//! The 0.38 credential model through the real binary: the secrets file, camera resolution,
//! prompts that never block, `vapx add`, `--save`, `migrate-secrets`, and the error codes with
//! their exit statuses. A local stub stands in for a camera.

#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// What the stub camera does.
#[derive(Clone, Copy, PartialEq)]
enum Cam {
    /// Answers systemready (set up) and basicdeviceinfo.
    Normal,
    /// A factory-default camera: needsetup=yes.
    FactoryDefault,
    /// Refuses every credential (401 with a Digest challenge).
    RejectsLogin,
    /// Has no basicdeviceinfo endpoint (404).
    NoEndpoint,
}

fn camera(kind: Cam) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    return;
                }
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                let line = head.lines().next().unwrap_or("");
                let (status, extra, body) = if line.contains("systemready.cgi") {
                    let needsetup = if kind == Cam::FactoryDefault { "yes" } else { "no" };
                    ("200 OK", "", format!(r#"{{"apiVersion":"1.4","data":{{"systemready":"yes","needsetup":"{needsetup}","passphrasepolicy":"none"}}}}"#))
                } else if line.contains("basicdeviceinfo.cgi") {
                    match kind {
                        Cam::RejectsLogin => ("401 Unauthorized", "WWW-Authenticate: Digest realm=\"AXIS\", nonce=\"abc123\", qop=\"auth\", algorithm=MD5\r\n", String::new()),
                        Cam::NoEndpoint => ("404 Not Found", "", String::new()),
                        _ => ("200 OK", "", r#"{"apiVersion":"1.0","data":{"propertyList":{"ProdNbr":"P3245-LVE","SerialNumber":"ACCC00000001","Version":"11.11.0"}}}"#.to_string()),
                    }
                } else {
                    ("404 Not Found", "", String::new())
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

struct Env {
    dir: PathBuf,
}

impl Env {
    fn new(tag: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("vapx-secrets-cli-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Env { dir }
    }
    fn config(&self) -> PathBuf {
        self.dir.join("cameras.yaml")
    }
    fn secrets(&self) -> PathBuf {
        self.dir.join("secrets.yaml")
    }
    fn write_config(&self, yaml: &str) {
        std::fs::write(self.config(), yaml).unwrap();
    }
    fn write_secrets(&self, body: &str, mode: u32) {
        std::fs::write(self.secrets(), body).unwrap();
        std::fs::set_permissions(self.secrets(), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    fn yaml(&self) -> String {
        std::fs::read_to_string(self.config()).unwrap_or_default()
    }
    fn secrets_text(&self) -> String {
        std::fs::read_to_string(self.secrets()).unwrap_or_default()
    }

    /// Run vapx with the config of this environment. Stdin is `input` (empty = closed). A watchdog
    /// fails the test if the command blocks: nothing here may ever wait for a person.
    fn run(&self, args: &[&str], input: &str, envs: &[(&str, &str)]) -> Run {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vapx"));
        cmd.arg("--config").arg(self.config()).args(args);
        cmd.env_remove("VAPX_PASS").env_remove("VAPX_USER").env_remove("VAPX_NO_INPUT").env_remove("VAPX_SECRETS").env_remove("VAPX_CONFIG");
        cmd.env("HOME", &self.dir).env("XDG_CONFIG_HOME", self.dir.join("xdg"));
        cmd.envs(envs.iter().copied());
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        {
            let mut stdin = child.stdin.take().unwrap();
            let _ = stdin.write_all(input.as_bytes());
        }
        let start = Instant::now();
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            if start.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                panic!("vapx {args:?} blocked: it must never wait for input");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let out: Output = child.wait_with_output().unwrap();
        Run { code: out.status.code(), out: String::from_utf8_lossy(&out.stdout).into_owned(), err: String::from_utf8_lossy(&out.stderr).into_owned() }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Run {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Run {
    /// The JSON error on stderr.
    fn error(&self) -> Value {
        // `config check` prints its report before the error; the error is the last JSON object.
        let start = self.err.rfind("{\n  \"code\"").unwrap_or_else(|| panic!("no JSON error on stderr: {}", self.err));
        serde_json::from_str(&self.err[start..]).unwrap_or_else(|e| panic!("bad error JSON ({e}): {}", self.err))
    }
    fn data(&self) -> Value {
        let v: Value = serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", self.out));
        assert_eq!(v["status"], "ok", "{}", self.out);
        v["data"].clone()
    }
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

// ---- camera resolution ----

#[test]
fn an_unknown_name_is_exit_2_with_the_closest_camera_and_never_asks_for_a_password() {
    let e = Env::new("unknown");
    e.write_config("cameras:\n  entrance:\n    host: 192.0.2.1\n  garage:\n    host: 192.0.2.2\n");
    e.write_secrets("entrance: pw\ngarage: pw\n", 0o600);
    let r = e.run(&["info", "entrence", "-u", "root"], "", &[]);
    assert_eq!(r.code, Some(2), "{}", r.err);
    let err = r.error();
    assert_eq!(err["code"], "UNKNOWN_CAMERA");
    assert!(err["message"].as_str().unwrap().contains("Did you mean 'entrance'?"), "{err}");
    assert!(err["hint"].as_str().unwrap().contains("vapx add"), "{err}");
    assert!(!r.err.to_lowercase().contains("password:"), "no credential prompt: {}", r.err);
}

#[test]
fn a_missing_password_fails_at_once_and_lists_what_to_pass() {
    let e = Env::new("nopass");
    e.write_config("cameras:\n  entrance:\n    host: 192.0.2.1\n");
    // Configured camera, no stored password.
    let r = e.run(&["info", "entrance"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "MISSING_PASSWORD");
    assert!(r.error()["hint"].as_str().unwrap().contains("set-secret entrance"));
    // Ad-hoc camera without user and password, with and without the switches.
    for (args, envs) in [(vec!["info", "198.51.100.7"], vec![]), (vec!["--no-input", "info", "198.51.100.7"], vec![]), (vec!["info", "198.51.100.7"], vec![("VAPX_NO_INPUT", "1")])] {
        let r = e.run(&args, "", &envs);
        assert_eq!(r.code, Some(2), "{args:?}: {}", r.err);
        let err = r.error();
        assert_eq!(err["code"], "MISSING_PASSWORD");
        let m = err["message"].as_str().unwrap();
        assert!(m.contains("-u/--user") && m.contains("--password-stdin") && m.contains("--password-file"), "{m}");
    }
}

#[test]
fn the_pass_flag_is_gone_and_the_value_is_never_echoed() {
    let e = Env::new("passflag");
    e.write_config("cameras: {}\n");
    let r = e.run(&["info", "198.51.100.7", "-u", "root", "-p", "hunter2-secret"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "USAGE");
    assert!(r.error()["hint"].as_str().unwrap().contains("--password-stdin"));
    assert!(!r.err.contains("hunter2-secret"), "{}", r.err);
    let r = e.run(&["info", "198.51.100.7", "-u", "root", "--pass", "hunter2-secret"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert!(!r.err.contains("hunter2-secret"));
}

#[test]
fn a_configured_camera_is_reached_with_the_stored_password_and_the_password_never_leaks() {
    let port = camera(Cam::Normal);
    let e = Env::new("stored");
    e.write_config(&format!("cameras:\n  lab:\n    host: 127.0.0.1\n    port: {port}\n    user: root\n"));
    e.write_secrets("lab: stored-secret-1\n", 0o600);
    let r = e.run(&["info", "lab"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(!r.out.contains("stored-secret-1") && !r.err.contains("stored-secret-1"));
}

#[test]
fn a_password_from_stdin_or_a_file_reaches_an_ad_hoc_camera_and_nothing_is_stored() {
    let port = camera(Cam::Normal);
    let e = Env::new("adhoc");
    e.write_config("cameras: {}\n");
    let p = port.to_string();
    let r = e.run(&["info", "127.0.0.1", "--port", &p, "-u", "root", "--password-stdin"], "pw-from-stdin\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    let pwfile = e.dir.join("pw");
    std::fs::write(&pwfile, "pw-from-file\n").unwrap();
    std::fs::set_permissions(&pwfile, std::fs::Permissions::from_mode(0o600)).unwrap();
    let r = e.run(&["info", "127.0.0.1", "--port", &p, "-u", "root", "--password-file", pwfile.to_str().unwrap()], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(!e.secrets().exists(), "without --save nothing is stored");
    assert!(!e.yaml().contains("127.0.0.1"));
    // A password file others can read is refused.
    std::fs::set_permissions(&pwfile, std::fs::Permissions::from_mode(0o644)).unwrap();
    let r = e.run(&["info", "127.0.0.1", "--port", &p, "-u", "root", "--password-file", pwfile.to_str().unwrap()], "", &[]);
    assert_ne!(r.code, Some(0));
    assert!(r.err.contains("chmod 600"), "{}", r.err);
}

#[test]
fn save_writes_the_camera_and_password_after_a_successful_ad_hoc_command() {
    let port = camera(Cam::Normal);
    let e = Env::new("save");
    let p = port.to_string();
    let r = e.run(&["info", "127.0.0.1", "--port", &p, "-u", "root", "--password-stdin", "--save", "lab"], "saved-secret\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(e.yaml().contains("lab:") && e.yaml().contains("127.0.0.1") && !e.yaml().contains("saved-secret") && !e.yaml().contains("pass:"), "{}", e.yaml());
    assert!(e.secrets_text().contains("lab: saved-secret"), "{}", e.secrets_text());
    assert_eq!(mode(&e.secrets()), 0o600);
    // The camera is now configured, so its address is no longer ad hoc: there is nothing to save.
    let r = e.run(&["info", "127.0.0.1", "--port", &p, "-u", "root", "--password-stdin", "--save", "again"], "x\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(r.err.contains("nothing to save") && !e.yaml().contains("again:"), "{}", r.err);
    // Saving under a name that exists is refused, after the command has run.
    let r = e.run(&["info", "localhost", "--port", &p, "-u", "root", "--password-stdin", "--save", "lab"], "x\n", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "CAMERA_EXISTS");
}

#[test]
fn a_failed_command_saves_nothing() {
    let port = camera(Cam::RejectsLogin);
    let e = Env::new("save-fail");
    let r = e.run(&["info", "127.0.0.1", "--port", &port.to_string(), "-u", "root", "--password-stdin", "--save", "lab"], "wrong\n", &[]);
    assert_eq!(r.code, Some(3), "{}", r.err);
    assert!(!e.config().exists() && !e.secrets().exists());
}

// ---- the secrets file ----

#[test]
fn a_secrets_file_that_others_can_read_is_refused_with_the_fix() {
    let port = camera(Cam::Normal);
    let e = Env::new("perm");
    e.write_config(&format!("cameras:\n  lab:\n    host: 127.0.0.1\n    port: {port}\n    user: root\n"));
    for m in [0o644, 0o640, 0o604] {
        e.write_secrets("lab: pw\n", m);
        let r = e.run(&["info", "lab"], "", &[]);
        assert_eq!(r.code, Some(1), "{m:o}: {}", r.err);
        let err = r.error();
        assert_eq!(err["code"], "SECRETS_PERMISSIONS");
        assert!(err["hint"].as_str().unwrap().contains("chmod 600"), "{err}");
    }
    e.write_secrets("lab: pw\n", 0o600);
    assert_eq!(e.run(&["info", "lab"], "", &[]).code, Some(0));
}

#[test]
fn config_check_finds_open_permissions_missing_and_stray_secrets() {
    let e = Env::new("check");
    e.write_config("cameras:\n  a:\n    host: 192.0.2.1\n  b:\n    host: 192.0.2.2\n");
    e.write_secrets("a: pw\nghost: pw\n", 0o600);
    let r = e.run(&["config", "check"], "", &[]);
    assert_eq!(r.code, Some(1));
    assert!(r.err.contains("no password for 'b'") && r.err.contains("ghost"), "{}", r.err);
    e.write_secrets("a: pw\nb: pw\n", 0o600);
    let r = e.run(&["config", "check"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert_eq!(r.data()["cameras"], 2);
    std::fs::set_permissions(e.secrets(), std::fs::Permissions::from_mode(0o666)).unwrap();
    let r = e.run(&["config", "check"], "", &[]);
    assert_eq!(r.code, Some(1));
    assert!(r.err.contains("readable by others"), "{}", r.err);
}

#[test]
fn set_secret_get_secret_and_remove_secret() {
    let e = Env::new("setsecret");
    e.write_config("cameras:\n  lab:\n    host: 192.0.2.1\n");
    let r = e.run(&["config", "get-secret", "lab"], "", &[]);
    assert_eq!(r.code, Some(1));
    assert_eq!(r.error()["code"], "NOT_FOUND");
    let r = e.run(&["config", "set-secret", "lab", "--dry-run"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(!e.secrets().exists());
    let r = e.run(&["config", "set-secret", "lab", "--password-stdin"], "s3cret value\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(e.secrets_text().contains("s3cret value"));
    assert_eq!(mode(&e.secrets()), 0o600);
    let r = e.run(&["config", "get-secret", "lab"], "", &[]);
    assert_eq!(r.data()["has_secret"], true);
    assert!(!r.out.contains("s3cret"), "the password is never printed");
    // Without a camera of that name: did you mean.
    let r = e.run(&["config", "set-secret", "lap", "--password-stdin"], "x\n", &[]);
    assert_eq!(r.code, Some(2));
    assert!(r.error()["message"].as_str().unwrap().contains("Did you mean 'lab'?"));
    // Removing needs --yes.
    let r = e.run(&["config", "remove-secret", "lab"], "", &[]);
    assert_eq!(r.code, Some(2), "{}", r.err);
    assert!(r.error()["hint"].as_str().unwrap().contains("--yes"));
    assert!(e.secrets_text().contains("lab"));
    assert_eq!(e.run(&["config", "remove-secret", "lab", "--yes"], "", &[]).code, Some(0));
    assert!(!e.secrets_text().contains("s3cret"));
}

#[test]
fn rename_and_remove_move_and_delete_the_secret_too() {
    let e = Env::new("renamerm");
    e.write_config("cameras:\n  lab:\n    host: 192.0.2.1\n  other:\n    host: 192.0.2.2\ngroups:\n  all:\n    - lab\n    - other\n");
    e.write_secrets("lab: lab-pw\nother: other-pw\n", 0o600);
    let r = e.run(&["config", "rename", "lab", "hall", "--dry-run"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(e.yaml().contains("lab:") && e.secrets_text().contains("lab: lab-pw"), "a dry run changes nothing");
    assert_eq!(e.run(&["config", "rename", "lab", "hall"], "", &[]).code, Some(0));
    let s = e.secrets_text();
    assert!(s.contains("hall: lab-pw") && !s.contains("lab:"), "{s}");
    assert_eq!(mode(&e.secrets()), 0o600);
    // Remove: refused without --yes, nothing changes.
    let r = e.run(&["config", "remove", "hall"], "", &[]);
    assert_eq!(r.code, Some(2), "{}", r.err);
    assert!(e.yaml().contains("hall:") && e.secrets_text().contains("hall:"));
    let r = e.run(&["config", "remove", "hall", "--yes"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(!e.yaml().contains("hall") && !e.secrets_text().contains("hall") && e.secrets_text().contains("other: other-pw"));
}

// ---- migrate-secrets ----

#[test]
fn a_config_with_passwords_is_refused_until_it_is_migrated() {
    let e = Env::new("legacy");
    e.write_config("cameras:\n  lab:\n    host: 192.0.2.1\n    user: root\n    pass: \"hunter2xyz\"\n");
    let r = e.run(&["info", "lab"], "", &[]);
    assert_eq!(r.code, Some(1), "{}", r.err);
    let err = r.error();
    assert_eq!(err["code"], "MIGRATION_REQUIRED");
    assert!(err["hint"].as_str().unwrap().contains("migrate-secrets"));
    assert!(!r.err.contains("hunter2xyz"), "the password is not in the message");
}

#[test]
fn migrate_secrets_shows_a_plan_first_then_moves_plain_env_and_env_file_passwords() {
    let e = Env::new("migrate");
    let original = "# my cameras\ndefaults:\n  user: root\ncameras:\n  plain:\n    host: 192.0.2.1\n    pass: \"plain-pw\"   # not great\n  viaenv:\n    host: 192.0.2.2\n    pass: \"${VAPX_PASS_VIAENV}\"\n  viafile:\n    host: 192.0.2.3\n    pass: \"${VAPX_PASS_VIAFILE}\"\n  already:\n    host: 192.0.2.4\ngroups:\n  all:\n    - plain\n";
    e.write_config(original);
    std::fs::write(e.dir.join("env"), "VAPX_PASS_VIAFILE=from-env-file\n").unwrap();
    e.write_secrets("already: kept-pw\n", 0o600);
    let envs = [("VAPX_PASS_VIAENV", "from-environment")];

    // Dry run by default: a plan without passwords, nothing changed.
    let r = e.run(&["config", "migrate-secrets"], "", &envs);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(!r.out.contains("plain-pw") && !r.out.contains("from-env"), "the plan never shows a password: {}", r.out);
    let d = r.data();
    assert_eq!(d["dry_run"], true);
    assert_eq!(d["cameras"].as_array().unwrap().len(), 4);
    assert_eq!(e.yaml(), original);
    assert_eq!(e.secrets_text(), "already: kept-pw\n");

    // --yes applies it.
    let r = e.run(&["config", "migrate-secrets", "--yes"], "", &envs);
    assert_eq!(r.code, Some(0), "{}", r.err);
    let s = e.secrets_text();
    for want in ["plain: plain-pw", "viaenv: from-environment", "viafile: from-env-file", "already: kept-pw"] {
        assert!(s.contains(want), "{want} missing from {s}");
    }
    assert_eq!(mode(&e.secrets()), 0o600);
    let y = e.yaml();
    assert!(!y.contains("pass:") && !y.contains("${") && !y.contains("plain-pw"), "{y}");
    assert!(y.contains("# my cameras") && y.contains("host: 192.0.2.3") && y.contains("- plain"), "comments and structure are kept:\n{y}");
    let bak = e.dir.join("cameras.yaml.pre-secrets.bak");
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), original, "the old file is kept");
    assert_eq!(mode(&bak), 0o600, "it holds the old passwords");
    assert_eq!(e.run(&["config", "check"], "", &[]).code, Some(0));

    // Running it again changes nothing.
    let before = (e.yaml(), e.secrets_text());
    assert_eq!(e.run(&["config", "migrate-secrets", "--yes"], "", &[]).code, Some(0));
    assert_eq!(before, (e.yaml(), e.secrets_text()));
}

#[test]
fn migrate_secrets_stops_when_a_password_cannot_be_found() {
    let e = Env::new("migrate-missing");
    let original = "cameras:\n  a:\n    host: 192.0.2.1\n    pass: plain\n  b:\n    host: 192.0.2.2\n    pass: \"${NOT_SET_ANYWHERE_XYZ}\"\n";
    e.write_config(original);
    let r = e.run(&["config", "migrate-secrets", "--yes"], "", &[]);
    assert_eq!(r.code, Some(1), "{}", r.out);
    assert_eq!(r.error()["code"], "MIGRATION_INCOMPLETE");
    assert_eq!(e.yaml(), original, "nothing was changed");
    assert!(!e.secrets().exists());
    // With --skip-unresolved the rest moves; the missing one is left without a password.
    let r = e.run(&["config", "migrate-secrets", "--yes", "--skip-unresolved"], "", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(e.secrets_text().contains("a: plain") && !e.secrets_text().contains("b:"));
    assert!(!e.yaml().contains("pass:"));
    let r = e.run(&["config", "check"], "", &[]);
    assert!(r.err.contains("no password for 'b'"), "{}", r.err);
}

// ---- vapx add ----

#[test]
fn add_connects_names_the_camera_from_model_and_serial_and_stores_config_and_password_apart() {
    let port = camera(Cam::Normal);
    let e = Env::new("add");
    let p = port.to_string();
    let r = e.run(&["add", "127.0.0.1", "--port", &p, "--password-stdin"], "add-secret\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    let d = r.data();
    let name = d["name"].as_str().unwrap().to_string();
    assert!(name.starts_with("p3245-lve"), "name from model and serial: {name}");
    assert_eq!(d["model"], "P3245-LVE");
    assert_eq!(d["firmware"], "11.11.0");
    assert!(r.err.contains("Connected: P3245-LVE"), "model and firmware are shown: {}", r.err);
    assert!(e.yaml().contains(&format!("{name}:")) && !e.yaml().contains("add-secret") && !e.yaml().contains("pass:"));
    assert!(e.secrets_text().contains(&format!("{name}: add-secret")));
    assert_eq!(mode(&e.secrets()), 0o600);
    // The camera works by name afterwards, with no password anywhere on the command line.
    assert_eq!(e.run(&["info", &name], "", &[]).code, Some(0));
    // The same camera again is refused.
    let r = e.run(&["add", "127.0.0.1", "--port", &p, "--password-stdin"], "x\n", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "CAMERA_EXISTS");
}

#[test]
fn config_add_is_the_same_command() {
    let port = camera(Cam::Normal);
    let e = Env::new("configadd");
    let r = e.run(&["config", "add", "127.0.0.1", "--port", &port.to_string(), "--name", "lobby", "--password-stdin"], "pw\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert!(e.yaml().contains("lobby:") && e.secrets_text().contains("lobby: pw"));
}

#[test]
fn add_with_a_group_creates_it_and_dry_run_writes_nothing() {
    let port = camera(Cam::Normal);
    let e = Env::new("addgroup");
    let p = port.to_string();
    let r = e.run(&["add", "127.0.0.1", "--port", &p, "--name", "lobby", "--group", "site-a", "--dry-run", "--password-stdin"], "pw\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    assert_eq!(r.data()["dry_run"], true);
    assert!(!e.config().exists() && !e.secrets().exists());
    let r = e.run(&["add", "127.0.0.1", "--port", &p, "--name", "lobby", "--group", "site-a", "--password-stdin"], "pw\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    let r = e.run(&["config", "group", "list"], "", &[]);
    let groups = r.data();
    assert_eq!(groups[0]["group"], "site-a");
    assert_eq!(groups[0]["members"][0], "lobby");
    // A second camera joins the existing group.
    let r = e.run(&["add", "127.0.0.1", "--port", &p, "--name", "hall", "--group", "site-a", "--password-stdin"], "pw2\n", &[]);
    assert_eq!(r.code, Some(2), "the same address is already configured: {}", r.err);
}

#[test]
fn add_points_a_factory_default_camera_at_enroll() {
    let port = camera(Cam::FactoryDefault);
    let e = Env::new("addfactory");
    let r = e.run(&["add", "127.0.0.1", "--port", &port.to_string(), "--password-stdin"], "pw\n", &[]);
    assert_eq!(r.code, Some(1), "{}", r.err);
    let err = r.error();
    assert_eq!(err["code"], "FACTORY_DEFAULT");
    assert!(err["hint"].as_str().unwrap().contains("vapx enroll 127.0.0.1"), "{err}");
    assert!(!e.config().exists() && !e.secrets().exists());
}

#[test]
fn add_without_a_password_source_never_waits() {
    let e = Env::new("addnopass");
    let r = e.run(&["add", "198.51.100.7", "--name", "x", "--no-verify"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "MISSING_PASSWORD");
    assert!(!e.config().exists() && !e.secrets().exists());
}

#[test]
fn a_rejected_login_stores_nothing() {
    let port = camera(Cam::RejectsLogin);
    let e = Env::new("addrejected");
    let r = e.run(&["add", "127.0.0.1", "--port", &port.to_string(), "--name", "x", "--password-stdin"], "bad\n", &[]);
    assert_eq!(r.code, Some(3), "{}", r.err);
    assert_eq!(r.error()["code"], "AUTH_FAILED");
    assert!(!e.config().exists() && !e.secrets().exists());
}

// ---- error codes and exit statuses ----

#[test]
fn errors_carry_a_class_code_hint_and_exit_status() {
    let e = Env::new("codes");
    e.write_config("cameras: {}\n");
    let args = |port: u16| vec!["info".to_string(), "127.0.0.1".to_string(), "--port".to_string(), port.to_string(), "-u".to_string(), "root".to_string(), "--password-stdin".to_string()];
    for (kind, code, status, hint_word) in [(Cam::RejectsLogin, "AUTH_FAILED", 3, "config"), (Cam::NoEndpoint, "NOT_SUPPORTED", 4, "discover")] {
        let port = camera(kind);
        let a = args(port);
        let r = e.run(&a.iter().map(String::as_str).collect::<Vec<_>>(), "pw\n", &[]);
        assert_eq!(r.code, Some(status), "{code}: {}", r.err);
        let err = r.error();
        assert_eq!(err["code"], code);
        assert_eq!(err["exit_code"], status);
        assert!(err["hint"].as_str().unwrap().contains(hint_word), "{err}");
        assert!(r.out.is_empty(), "stdout stays data only: {}", r.out);
    }
    let a = args(closed_port());
    let r = e.run(&a.iter().map(String::as_str).collect::<Vec<_>>(), "pw\n", &[]);
    assert_eq!(r.code, Some(5), "{}", r.err);
    assert_eq!(r.error()["code"], "UNREACHABLE");
    assert!(r.error()["hint"].as_str().unwrap().contains("systemready"));
}

#[test]
fn an_unknown_flag_or_verb_is_a_usage_error_with_a_suggestion() {
    let e = Env::new("usage");
    let r = e.run(&["rule", "show", "cam1"], "", &[]);
    assert_eq!(r.code, Some(2));
    let err = r.error();
    assert_eq!(err["code"], "USAGE");
    assert!(err["hint"].as_str().unwrap().contains("vapx rule info"), "{err}");
    let r = e.run(&["info", "cam1", "--bogus"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert_eq!(r.error()["code"], "USAGE");
    // A missing required argument is a usage error too.
    let r = e.run(&["rule", "info", "cam1"], "", &[]);
    assert_eq!(r.code, Some(2));
    assert!(r.error()["message"].as_str().unwrap().contains("--id"));
}

#[test]
fn help_runs_nothing_and_has_examples() {
    let e = Env::new("help");
    // No config at all: help must not need one, and must exit 0.
    for args in [vec!["--help"], vec!["rule", "--help"], vec!["rule", "info", "--help"], vec!["config", "migrate-secrets", "--help"], vec!["add", "--help"]] {
        let r = e.run(&args, "", &[]);
        assert_eq!(r.code, Some(0), "{args:?}: {}", r.err);
        assert!(r.out.contains("EXAMPLES:"), "{args:?}: {}", r.out);
        assert!(!e.config().exists());
    }
    let r = e.run(&["--help"], "", &[]);
    assert!(r.out.contains("EXIT CODES"), "{}", r.out);
}

#[test]
fn stdout_is_data_and_stderr_is_messages() {
    let port = camera(Cam::Normal);
    let e = Env::new("streams");
    let r = e.run(&["add", "127.0.0.1", "--port", &port.to_string(), "--name", "lobby", "--password-stdin"], "pw\n", &[]);
    assert_eq!(r.code, Some(0), "{}", r.err);
    // stdout is exactly one JSON document; the "Connected" line went to stderr.
    let v: Value = serde_json::from_str(&r.out).expect("stdout is JSON only");
    assert_eq!(v["status"], "ok");
    assert!(r.err.contains("Connected:"));
}
