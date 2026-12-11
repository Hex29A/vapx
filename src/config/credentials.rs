use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tracing::debug;

use crate::config::cameras::{load_cameras, CamerasConfig, SecretsBackend};
use crate::config::input;
use crate::error::VapxError;

// No `Debug`: the struct holds the password, and a stray `{:?}` would print it.
#[derive(Clone)]
#[allow(dead_code)]
pub struct Credentials {
    pub user: String,
    pub pass: String,
    pub https: bool,
    pub verify_ssl: bool,
    pub port: u16,
    pub timeout: u64,
}

/// Set by the global `--https` flag: talk HTTPS (and WSS) to cameras that are
/// given on the command line with `-u/-p` instead of by name from cameras.yaml.
static FORCE_HTTPS: AtomicBool = AtomicBool::new(false);

/// Whether `--https` (or VAPX_HTTPS) was given.
pub fn force_https() -> bool {
    FORCE_HTTPS.load(Ordering::Relaxed)
}

pub fn set_force_https(on: bool) {
    FORCE_HTTPS.store(on, Ordering::Relaxed);
}

/// Credentials for a camera given on the command line (not in cameras.yaml).
fn flag_credentials(user: &str, pass: &str, https: bool, insecure: bool, port: Option<u16>) -> Credentials {
    Credentials {
        user: user.to_string(),
        pass: pass.to_string(),
        https,
        verify_ssl: !insecure,
        port: port.unwrap_or(if https { 443 } else { 80 }),
        timeout: 10,
    }
}

/// Whether `host` looks like an address rather than a camera name: an IP literal, or anything
/// with a dot or a colon in it (a DNS name, `host:port`).
pub fn looks_like_address(host: &str) -> bool {
    host.parse::<std::net::IpAddr>().is_ok() || host.contains('.') || host.contains(':')
}

fn resolves_in_dns(host: &str) -> bool {
    use std::net::ToSocketAddrs;
    (host, 80).to_socket_addrs().map(|mut a| a.next().is_some()).unwrap_or(false)
}

/// The "no such camera" error, with the closest configured name when there is one.
pub fn unknown_camera(host: &str, config: Option<&crate::config::cameras::CamerasConfig>) -> VapxError {
    let mut names: Vec<&str> = config.map(|c| c.cameras.keys().map(String::as_str).collect()).unwrap_or_default();
    names.sort_unstable();
    let mut message = format!("No camera named '{host}' in the config, and it is not an address that resolves.");
    let mut hint = format!("add it with `vapx add <ip-or-host> --name {host}`");
    if let Some(close) = crate::suggest::closest(host, names.iter().copied()) {
        message.push_str(&format!(" Did you mean '{close}'?"));
        hint = format!("use `{close}`, or add a new camera with `vapx add <ip-or-host> --name {host}`");
    } else if !names.is_empty() {
        let shown: Vec<&str> = names.iter().copied().take(8).collect();
        message.push_str(&format!(" Configured cameras: {}{}.", shown.join(", "), if names.len() > 8 { ", ..." } else { "" }));
    }
    VapxError::new("UNKNOWN_CAMERA", message).hint(hint)
}

/// A camera that was reached with credentials from the command line instead of the config; what
/// `--save <name>` writes into the config after the command succeeded.
#[derive(Clone)]
pub struct AdHoc {
    pub host: String,
    pub user: String,
    pub pass: String,
    pub https: bool,
    pub port: Option<u16>,
}

static LAST_ADHOC: Mutex<Option<AdHoc>> = Mutex::new(None);

/// The ad-hoc camera the last `resolve` used, if it was one.
pub fn take_adhoc() -> Option<AdHoc> {
    LAST_ADHOC.lock().unwrap().take()
}

/// The password of a configured camera from the backend the config chose.
fn stored_password(config: &crate::config::cameras::CamerasConfig, name: &str) -> anyhow::Result<Option<String>> {
    match config.secrets {
        SecretsBackend::File => match crate::config::cameras::config_path() {
            Some(path) => crate::config::secrets::lookup(&path, name),
            None => Ok(None),
        },
        SecretsBackend::Keyring => {
            #[cfg(feature = "keyring")]
            {
                Ok(crate::cmd::config::keyring_lookup(name))
            }
            #[cfg(not(feature = "keyring"))]
            {
                Err(VapxError::new("CONFIG_INVALID", "cameras.yaml says `secrets: keyring`, but this build has no keyring support.")
                    .hint("use `secrets: file` (or remove the line), or install a build with the keyring feature")
                    .into())
            }
        }
    }
}

/// The outside world `pick` needs: where passwords come from, whether the person can be asked,
/// whether a name resolves. Real in `resolve`, faked in the tests.
pub struct Env<'a> {
    pub stored: &'a dyn Fn(&CamerasConfig, &str) -> anyhow::Result<Option<String>>,
    pub explicit: &'a dyn Fn() -> anyhow::Result<Option<String>>,
    pub prompts: bool,
    pub ask_line: &'a dyn Fn(&str, Option<&str>) -> anyhow::Result<String>,
    pub ask_secret: &'a dyn Fn(&str) -> anyhow::Result<String>,
    pub resolves: &'a dyn Fn(&str) -> bool,
    pub force_https: bool,
}

/// Resolve credentials and the effective host.
///
/// Order:
/// 1. A camera in cameras.yaml, by name or by its host. Its password comes from the secrets
///    file; `VAPX_PASS`, `--password-stdin` and `--password-file` override it for this run,
///    and `-u` overrides the user.
/// 2. An address (IP, something with a dot, or a name DNS resolves) that is not in the config:
///    an ad-hoc camera. It needs `-u` and a password from `--password-stdin`,
///    `--password-file`, `VAPX_PASS`, or a prompt in a terminal. Nothing is stored unless
///    `--save <name>` was given.
/// 3. Anything else is `UNKNOWN_CAMERA` with the closest name; there is never a password
///    prompt for a camera that does not exist.
///
/// `pass` is the removed `-p/--pass` flag: any value is refused with the new ways.
pub fn resolve(
    host: &str,
    user: Option<&str>,
    pass: Option<&str>,
    port: Option<u16>,
    insecure: bool,
) -> anyhow::Result<(Credentials, String)> {
    if pass.is_some() {
        return Err(removed_pass_flag().into());
    }
    *LAST_ADHOC.lock().unwrap() = None;
    let config = load_cameras()?;
    let env = Env {
        stored: &stored_password,
        explicit: &input::explicit_password,
        prompts: input::prompts_allowed(),
        ask_line: &input::prompt_line,
        ask_secret: &input::prompt_password,
        resolves: &resolves_in_dns,
        force_https: FORCE_HTTPS.load(Ordering::Relaxed),
    };
    let (creds, host, adhoc) = pick(&env, config.as_ref(), host, user, port, insecure)?;
    *LAST_ADHOC.lock().unwrap() = adhoc;
    Ok((creds, host))
}

fn removed_pass_flag() -> VapxError {
    VapxError::usage("-p/--pass was removed in 0.38: a password on the command line shows in the process list and the shell history.")
        .hint(format!("use {}; a stored camera needs none (see `vapx config set-secret`)", input::PASSWORD_SOURCES))
}

/// The decision behind [`resolve`], with everything it reads passed in.
pub fn pick(
    env: &Env,
    config: Option<&CamerasConfig>,
    host: &str,
    user: Option<&str>,
    port: Option<u16>,
    insecure: bool,
) -> anyhow::Result<(Credentials, String, Option<AdHoc>)> {
    if let Some(config) = config {
        if let Some((name, entry)) = config.find(host) {
            debug!("Found camera '{}' in config (host: {})", host, entry.host);
            let user = user.map(String::from).or_else(|| config.effective_user(entry)).unwrap_or_else(|| "root".to_string());
            let pass = match (env.explicit)()? {
                Some(p) => p,
                None => match (env.stored)(config, name)? {
                    Some(p) => p,
                    None if env.prompts => (env.ask_secret)(&format!("Password for {user}@{name}"))?,
                    None => return Err(input::missing_password(name, false).into()),
                },
            };
            let https = env.force_https || config.effective_https(entry);
            return Ok((
                Credentials {
                    user,
                    pass,
                    https,
                    verify_ssl: if insecure { false } else { config.effective_verify_ssl(entry) },
                    port: port.or(entry.port).unwrap_or(if https { 443 } else { 80 }),
                    timeout: config.effective_timeout(entry),
                },
                entry.host.clone(),
                None,
            ));
        }
    }

    // Not configured: only an address may be used ad hoc.
    if !(looks_like_address(host) || (env.resolves)(host)) {
        return Err(unknown_camera(host, config).into());
    }

    debug!("Ad-hoc camera {}", host);
    let user_s = match user {
        Some(u) => u.to_string(),
        None if env.prompts => (env.ask_line)(&format!("User for {host}"), Some("root"))?,
        None => String::new(),
    };
    let pass_s = match (env.explicit)()? {
        Some(p) => p,
        None if env.prompts => (env.ask_secret)(&format!("Password for {user_s}@{host}"))?,
        None => String::new(),
    };
    if user_s.is_empty() || pass_s.is_empty() {
        if pass_s.is_empty() {
            return Err(input::missing_password(host, user_s.is_empty()).into());
        }
        return Err(VapxError::usage(format!("'{host}' is not in the config, so it needs a user. Missing: -u/--user."))
            .hint(format!("pass -u <user>, or add the camera with `vapx add {host}`"))
            .into());
    }
    let adhoc = AdHoc { host: host.to_string(), user: user_s.clone(), pass: pass_s.clone(), https: env.force_https, port };
    Ok((flag_credentials(&user_s, &pass_s, env.force_https, insecure, port), host.to_string(), Some(adhoc)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_given_by_flags_is_plain_http_on_80_by_default() {
        let c = flag_credentials("root", "pass", false, false, None);
        assert!(!c.https);
        assert_eq!(c.port, 80);
        assert!(c.verify_ssl);
    }

    #[test]
    fn https_flag_means_tls_on_443_unless_a_port_is_given() {
        let c = flag_credentials("root", "pass", true, false, None);
        assert!(c.https);
        assert_eq!(c.port, 443);
        assert!(c.verify_ssl);
        assert_eq!(flag_credentials("root", "pass", true, false, Some(8443)).port, 8443);
    }

    #[test]
    fn insecure_switches_certificate_verification_off() {
        assert!(!flag_credentials("root", "pass", true, true, None).verify_ssl);
    }

    #[test]
    fn addresses_are_told_from_camera_names() {
        assert!(looks_like_address("192.0.2.10"));
        assert!(looks_like_address("::1"));
        assert!(looks_like_address("cam.example.net"));
        assert!(looks_like_address("host:8080"));
        assert!(!looks_like_address("entrance"));
        assert!(!looks_like_address("m1075-lab"));
    }

    #[test]
    fn an_unknown_name_suggests_the_closest_camera_and_never_prompts() {
        let config = crate::config::cameras::parse_config_lenient("cameras:\n  entrance:\n    host: 192.0.2.1\n  garage:\n    host: 192.0.2.2\n").unwrap();
        let e = unknown_camera("entrence", Some(&config));
        assert_eq!(e.code, "UNKNOWN_CAMERA");
        assert!(e.message.contains("Did you mean 'entrance'?"), "{}", e.message);
        assert!(e.hint.unwrap().contains("vapx add"));
        let none = unknown_camera("zzzzzz", Some(&config));
        assert!(none.message.contains("Configured cameras: entrance, garage"), "{}", none.message);
    }

    #[test]
    fn the_removed_pass_flag_is_refused_with_the_new_ways() {
        let err = resolve("192.0.2.1", Some("root"), Some("pw"), None, false).err().expect("refused");
        let c = crate::error::classify(&err);
        assert_eq!(c.code, "USAGE");
        assert!(c.hint.unwrap().contains("--password-stdin"));
        assert!(!c.message.contains("pw'"), "the value is never echoed");
    }

    // ---- the decision, with a fake outside world ----

    fn config() -> CamerasConfig {
        crate::config::cameras::parse_config_lenient(
            "defaults:\n  user: admin\ncameras:\n  entrance:\n    host: 192.0.2.1\n  garage:\n    host: 192.0.2.2\n    user: guard\n    https: true\n    port: 8443\n",
        )
        .unwrap()
    }

    struct Fake {
        stored: Option<&'static str>,
        explicit: Option<&'static str>,
        prompts: bool,
        resolves: bool,
    }

    fn pick_with(f: &Fake, cfg: Option<&CamerasConfig>, host: &str, user: Option<&str>) -> anyhow::Result<(Credentials, String, Option<AdHoc>)> {
        let stored = |_: &CamerasConfig, _: &str| Ok(f.stored.map(String::from));
        let explicit = || Ok(f.explicit.map(String::from));
        let ask_line = |_: &str, d: Option<&str>| Ok(d.unwrap_or("typed-user").to_string());
        let ask_secret = |_: &str| Ok("typed-secret".to_string());
        let resolves = |_: &str| f.resolves;
        let env = Env { stored: &stored, explicit: &explicit, prompts: f.prompts, ask_line: &ask_line, ask_secret: &ask_secret, resolves: &resolves, force_https: false };
        pick(&env, cfg, host, user, None, false)
    }

    fn fake() -> Fake {
        Fake { stored: None, explicit: None, prompts: false, resolves: false }
    }

    #[test]
    fn a_configured_camera_uses_its_stored_password_and_the_configured_user_and_address() {
        let cfg = config();
        let (c, host, adhoc) = pick_with(&Fake { stored: Some("from-file"), ..fake() }, Some(&cfg), "entrance", None).unwrap();
        assert_eq!((c.user.as_str(), c.pass.as_str(), host.as_str()), ("admin", "from-file", "192.0.2.1"));
        assert!(adhoc.is_none(), "a configured camera is never saved again");
        let (c, host, _) = pick_with(&Fake { stored: Some("x"), ..fake() }, Some(&cfg), "garage", None).unwrap();
        assert_eq!((c.user.as_str(), c.https, c.port, host.as_str()), ("guard", true, 8443, "192.0.2.2"));
    }

    #[test]
    fn the_camera_is_found_by_its_address_too() {
        let cfg = config();
        let (c, host, _) = pick_with(&Fake { stored: Some("pw"), ..fake() }, Some(&cfg), "192.0.2.2", None).unwrap();
        assert_eq!((c.pass.as_str(), host.as_str()), ("pw", "192.0.2.2"));
    }

    #[test]
    fn an_explicit_password_and_user_override_the_stored_ones_for_this_run() {
        let cfg = config();
        let (c, _, _) = pick_with(&Fake { stored: Some("stored"), explicit: Some("override"), ..fake() }, Some(&cfg), "entrance", Some("other")).unwrap();
        assert_eq!((c.user.as_str(), c.pass.as_str()), ("other", "override"));
    }

    #[test]
    fn a_configured_camera_without_a_password_fails_fast_when_prompts_are_off() {
        let cfg = config();
        let e = pick_with(&fake(), Some(&cfg), "entrance", None).err().expect("must fail");
        let c = crate::error::classify(&e);
        assert_eq!(c.code, "MISSING_PASSWORD");
        assert!(c.hint.unwrap().contains("set-secret entrance"));
    }

    #[test]
    fn a_configured_camera_without_a_password_asks_only_when_prompts_are_on() {
        let cfg = config();
        let (c, _, _) = pick_with(&Fake { prompts: true, ..fake() }, Some(&cfg), "entrance", None).unwrap();
        assert_eq!(c.pass, "typed-secret");
    }

    #[test]
    fn an_address_that_is_not_configured_is_an_ad_hoc_camera_that_can_be_saved() {
        let cfg = config();
        let (c, host, adhoc) = pick_with(&Fake { explicit: Some("pw"), ..fake() }, Some(&cfg), "198.51.100.7", Some("root")).unwrap();
        assert_eq!((c.user.as_str(), c.pass.as_str(), host.as_str()), ("root", "pw", "198.51.100.7"));
        let a = adhoc.expect("ad hoc");
        assert_eq!((a.host.as_str(), a.user.as_str(), a.pass.as_str()), ("198.51.100.7", "root", "pw"));
    }

    #[test]
    fn an_ad_hoc_camera_needs_a_user_and_a_password_and_never_hangs_for_them() {
        let e = pick_with(&Fake { explicit: Some("pw"), ..fake() }, None, "198.51.100.7", None).err().expect("user missing");
        let c = crate::error::classify(&e);
        assert_eq!(c.code, "USAGE");
        assert!(c.message.contains("-u/--user"));
        let e = pick_with(&fake(), None, "198.51.100.7", Some("root")).err().expect("password missing");
        let c = crate::error::classify(&e);
        assert_eq!(c.code, "MISSING_PASSWORD");
        assert!(c.message.contains("--password-stdin"), "{}", c.message);
        let e = pick_with(&fake(), None, "198.51.100.7", None).err().expect("both missing");
        assert!(crate::error::classify(&e).message.contains("-u/--user"));
    }

    #[test]
    fn with_prompts_an_ad_hoc_camera_is_asked_for_what_is_missing() {
        let (c, _, _) = pick_with(&Fake { prompts: true, ..fake() }, None, "198.51.100.7", None).unwrap();
        assert_eq!((c.user.as_str(), c.pass.as_str()), ("root", "typed-secret"));
    }

    #[test]
    fn a_bare_word_that_is_not_configured_and_does_not_resolve_is_an_unknown_camera_without_a_prompt() {
        let cfg = config();
        // Prompts on: still no prompt, because there is nothing to connect to.
        let e = pick_with(&Fake { prompts: true, explicit: Some("pw"), ..fake() }, Some(&cfg), "entrence", Some("root")).err().expect("unknown");
        let c = crate::error::classify(&e);
        assert_eq!(c.code, "UNKNOWN_CAMERA");
        assert!(c.message.contains("Did you mean 'entrance'?"), "{}", c.message);
    }

    #[test]
    fn a_bare_word_that_resolves_in_dns_is_an_ad_hoc_camera() {
        let (_, host, adhoc) = pick_with(&Fake { explicit: Some("pw"), resolves: true, ..fake() }, None, "labcam", Some("root")).unwrap();
        assert_eq!(host, "labcam");
        assert!(adhoc.is_some());
    }
}
