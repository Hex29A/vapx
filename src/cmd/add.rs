//! `vapx add <host>` (the same code as `vapx config add`): connect to a camera, show what it is,
//! suggest a name, and write the camera and its password together: the camera into cameras.yaml,
//! the password into the secrets file. `--save <name>` on any ad-hoc command ends here too.

use clap::Args;
use serde_json::{json, Value};

use crate::config::cameras::{self, CamerasConfig};
use crate::config::credentials::{self, AdHoc};
use crate::config::secrets::{self, Secrets};
use crate::config::{input, writer};
use crate::enroll::naming;
use crate::error::VapxError;
use crate::output::format;
use crate::vapix::client::VapixClient;
use crate::vapix::{device, systemready};

#[derive(Args, Clone)]
pub struct AddArgs {
    /// Camera IP or hostname
    pub host: String,

    /// Name for the camera in cameras.yaml (suggested from model and serial if left out)
    #[arg(long)]
    pub name: Option<String>,

    /// Account on the camera [default: root]. The password comes from a prompt in a terminal,
    /// --password-stdin, --password-file or VAPX_PASS, and is stored in the secrets file
    #[arg(short, long, env = "VAPX_USER")]
    pub user: Option<String>,

    /// Port number
    #[arg(long)]
    pub port: Option<u16>,

    /// Put the camera in this group (the group is created if it does not exist)
    #[arg(long)]
    pub group: Option<String>,

    /// Skip the connection check (needs --name; the password is stored as given)
    #[arg(long)]
    pub no_verify: bool,

    /// Show what would be written and write nothing
    #[arg(long)]
    pub dry_run: bool,

    /// Accept a self-signed certificate for the connection check
    #[arg(short = 'k', long)]
    pub insecure: bool,
}

/// A camera ready to be written.
struct Planned {
    name: String,
    host: String,
    user: String,
    pass: String,
    https: bool,
    port: Option<u16>,
    group: Option<String>,
}

pub fn run(args: AddArgs) -> anyhow::Result<()> {
    let config_path = cameras::config_write_path();
    let existing = if config_path.exists() { cameras::load_cameras_lenient()? } else { None };
    // `load_cameras_lenient` reads the file in use; with --config pointing elsewhere that is it.
    if let Some(c) = &existing {
        if let Some((name, _)) = c.find(&args.host) {
            return Err(VapxError::new("CAMERA_EXISTS", format!("'{}' is already configured as '{}'.", args.host, name))
                .hint(format!("use it by name: `vapx info {name}`; to change it, `vapx config remove {name}` first"))
                .into());
        }
    }
    let taken: Vec<String> = existing.as_ref().map(|c| c.cameras.keys().cloned().collect()).unwrap_or_default();
    let https = credentials::force_https();
    let prompts = input::prompts_allowed();

    // 1. A factory-default camera has no account to add: point at enroll.
    if !args.no_verify {
        let anon = anonymous_client(&args.host, args.port, https);
        if let Ok(state) = systemready::query(&anon, 5) {
            if state.systemready && state.needsetup {
                return Err(VapxError::new("FACTORY_DEFAULT", format!("{} is a factory-default camera: it has no account yet.", args.host))
                    .hint(format!("set it up with `vapx enroll {}`", args.host))
                    .into());
            }
        }
    }

    // 2. Credentials.
    let user = match &args.user {
        Some(u) => u.clone(),
        None if prompts => input::prompt_line(&format!("User for {}", args.host), Some("root"))?,
        None => "root".to_string(),
    };
    let pass = match input::explicit_password()? {
        Some(p) => p,
        None if prompts => input::prompt_password(&format!("Password for {}@{}", user, args.host))?,
        None => return Err(input::missing_password(&args.host, false).into()),
    };

    // 3. What is it?
    let (model, serial, firmware) = if args.no_verify {
        (None, None, None)
    } else {
        let creds = credentials::Credentials {
            user: user.clone(),
            pass: pass.clone(),
            https,
            verify_ssl: !args.insecure,
            port: args.port.unwrap_or(if https { 443 } else { 80 }),
            timeout: 5,
        };
        let client = VapixClient::new(&args.host, creds.port, creds, 5);
        let info = device::get_all_properties(&client)?;
        let prop = |k: &str| info.pointer(&format!("/data/propertyList/{k}")).and_then(Value::as_str).map(str::to_string);
        let model = device::model_of(&info).map(str::to_string);
        eprintln!("Connected: {} {} (firmware {})", model.as_deref().unwrap_or("unknown model"), prop("SerialNumber").unwrap_or_default(), prop("Version").unwrap_or_else(|| "?".into()));
        (model, prop("SerialNumber"), prop("Version"))
    };

    // 4. Name and group.
    let suggestion = naming::derive_unique(model.as_deref().unwrap_or(""), serial.as_deref().unwrap_or(""), &taken);
    let name = match &args.name {
        Some(n) => n.clone(),
        None if args.no_verify => {
            return Err(VapxError::usage("--no-verify needs --name: without connecting there is nothing to derive a name from.").hint(format!("vapx add {} --name <name> --no-verify", args.host)).into())
        }
        None if prompts => input::prompt_line("Name for this camera", Some(&suggestion))?,
        None => suggestion.clone(),
    };
    if taken.iter().any(|t| t == &name) {
        return Err(VapxError::new("CAMERA_EXISTS", format!("A camera named '{name}' already exists in {}.", config_path.display()))
            .hint("choose another name with --name")
            .into());
    }
    let group = match &args.group {
        Some(g) => Some(g.clone()),
        None if prompts => {
            let mut groups: Vec<&str> = existing.as_ref().map(|c| c.groups.keys().map(String::as_str).collect()).unwrap_or_default();
            groups.sort_unstable();
            let q = if groups.is_empty() { "Group (empty for none)".to_string() } else { format!("Group, one of {} or a new name (empty for none)", groups.join(", ")) };
            Some(input::prompt_line(&q, None)?).filter(|g| !g.is_empty())
        }
        None => None,
    };

    let planned = Planned { name, host: args.host.clone(), user, pass, https, port: args.port, group };
    if args.dry_run {
        format::ok(&json!({
            "dry_run": true,
            "name": planned.name,
            "name_suggested": suggestion,
            "host": planned.host,
            "user": planned.user,
            "model": model,
            "serial": serial,
            "firmware": firmware,
            "group": planned.group,
            "would_write": config_path.display().to_string(),
            "would_store_password_in": secrets::path_for(&config_path).display().to_string(),
        }));
        return Ok(());
    }
    let written = commit(&planned, &config_path, existing.as_ref())?;
    let mut out = json!({
        "name": planned.name,
        "host": planned.host,
        "user": planned.user,
        "model": model,
        "firmware": firmware,
        "config": config_path.display().to_string(),
        "password_stored_in": written,
    });
    if let Some(g) = &planned.group {
        out["group"] = Value::String(g.clone());
    }
    format::ok(&out);
    Ok(())
}

fn anonymous_client(host: &str, port: Option<u16>, https: bool) -> VapixClient {
    let creds = credentials::Credentials {
        user: String::new(),
        pass: String::new(),
        https,
        verify_ssl: false,
        port: port.unwrap_or(if https { 443 } else { 80 }),
        timeout: 5,
    };
    VapixClient::new(host, creds.port, creds, 5)
}

/// Write the secret, then the camera, then the group; undo the secret if the config write fails
/// so no password is left behind for a camera that is not there. Returns where the password went.
fn commit(p: &Planned, config_path: &std::path::Path, existing: Option<&CamerasConfig>) -> anyhow::Result<String> {
    let backend = existing.map(|c| c.secrets).unwrap_or_default();
    let secrets_path = secrets::path_for(config_path);
    let stored_in = match backend {
        cameras::SecretsBackend::File => {
            let mut s = Secrets::load(&secrets_path)?;
            s.set(&p.name, &p.pass);
            s.save(&secrets_path)?;
            secrets_path.display().to_string()
        }
        cameras::SecretsBackend::Keyring => {
            crate::cmd::config::keyring_store(&p.name, &p.pass)?;
            "the OS keyring".to_string()
        }
    };
    let undo = |e: anyhow::Error| -> anyhow::Error {
        if backend == cameras::SecretsBackend::File {
            if let Ok(mut s) = Secrets::load(&secrets_path) {
                if s.remove(&p.name) {
                    let _ = s.save(&secrets_path);
                }
            }
        }
        e
    };
    if !config_path.exists() {
        if let Some(parent) = config_path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(config_path, crate::cmd::config::TEMPLATE_CONFIG).map_err(|e| undo(e.into()))?;
    }
    writer::add_camera(
        config_path,
        &writer::NewCamera { name: p.name.clone(), host: p.host.clone(), user: Some(p.user.clone()), pass: None, https: p.https, port: p.port },
    )
    .map_err(undo)?;
    if let Some(g) = &p.group {
        writer::add_to_group_creating(config_path, g, &p.name)?;
    }
    Ok(stored_in)
}

/// `--save <name>`: write the ad-hoc camera the command just used into the config, with the
/// password it used. Nothing happens if the command did not use an ad-hoc camera.
pub fn save_adhoc(name: &str) -> anyhow::Result<()> {
    let Some(AdHoc { host, user, pass, https, port }) = credentials::take_adhoc() else {
        eprintln!("Note: --save {name} did nothing: the command did not use a camera given by address (nothing to save).");
        return Ok(());
    };
    let config_path = cameras::config_write_path();
    let existing = if config_path.exists() { cameras::load_cameras_lenient()? } else { None };
    if existing.as_ref().is_some_and(|c| c.cameras.contains_key(name)) {
        return Err(VapxError::new("CAMERA_EXISTS", format!("A camera named '{name}' already exists in {}; the command ran, but nothing was saved.", config_path.display()))
            .hint("choose another name with --save <name>")
            .into());
    }
    let p = Planned { name: name.to_string(), host, user, pass, https, port, group: None };
    let stored = commit(&p, &config_path, existing.as_ref())?;
    eprintln!("Saved '{}' to {} (password in {}).", p.name, config_path.display(), stored);
    Ok(())
}
