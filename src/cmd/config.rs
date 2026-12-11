use clap::{Args, Subcommand};

use crate::cmd::add::AddArgs;
use crate::cmd::confirm::confirm;
use crate::config::cameras::{self, CamerasConfig, SecretsBackend};
use crate::config::secrets::{self, Secrets};
use crate::config::{input, legacy, writer};
use crate::error::VapxError;
use crate::output::format;

#[derive(Args)]
pub struct ConfigCmd {
    #[command(subcommand)]
    pub command: ConfigCommands,
}

#[derive(Subcommand)]
pub enum ConfigCommands {
    /// Show resolved config file path
    Path,
    /// Verify the config: it parses, the secrets file is private, every camera has a password
    Check,
    /// List all configured cameras
    List,
    /// Create a template config file
    Init {
        /// Show what would be created and create nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a camera: connect, show model and firmware, store config and password together
    /// (the same as `vapx add`)
    Add(AddArgs),
    /// Rename a camera, updating its group memberships and its password entry too
    Rename {
        /// Current name in cameras.yaml
        from: String,
        /// New name
        to: String,
        /// Show what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a camera: its entry, group memberships, comments and password
    #[command(visible_alias = "delete", visible_alias = "rm")]
    Remove {
        /// Camera name (as defined in cameras.yaml)
        name: String,
        /// Confirm the removal (without it a terminal asks, a script is refused)
        #[arg(short = 'y', long)]
        yes: bool,
        /// Leave the password in the secrets file
        #[arg(long)]
        keep_secret: bool,
        /// Show what would be removed and remove nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Manage camera groups (targets for `vapx batch`)
    Group {
        #[command(subcommand)]
        command: GroupCommands,
    },
    /// Store a camera password in the secrets file (from a prompt, --password-stdin or --password-file)
    SetSecret {
        /// Camera name (as defined in cameras.yaml)
        name: String,
        /// Show what would be stored and store nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Tell whether a camera has a stored password (the password itself is never printed)
    GetSecret {
        /// Camera name (as defined in cameras.yaml)
        name: String,
    },
    /// Remove a camera's stored password
    RemoveSecret {
        /// Camera name (as defined in cameras.yaml)
        name: String,
        /// Confirm the removal
        #[arg(short = 'y', long)]
        yes: bool,
        /// Show what would be removed and remove nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Move passwords from cameras.yaml, ${VAR} references, an env file or the keyring into the
    /// secrets file. Shows the plan; add --yes to apply it
    MigrateSecrets {
        /// Apply the plan (without it nothing is changed)
        #[arg(short = 'y', long)]
        yes: bool,
        /// The env file the ${VAR} references point into [default: `env` next to cameras.yaml]
        #[arg(long, value_name = "PATH")]
        env_file: Option<std::path::PathBuf>,
        /// Migrate the cameras whose password cannot be found; they are left without one
        #[arg(long)]
        skip_unresolved: bool,
    },
}

#[derive(Subcommand)]
pub enum GroupCommands {
    /// List groups and their members
    List,
    /// Add a camera to an existing group
    Add {
        /// Group name
        group: String,
        /// Camera name (as defined in cameras.yaml)
        camera: String,
        /// Show what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a camera from a group
    Remove {
        /// Group name
        group: String,
        /// Camera name
        camera: String,
        /// Confirm the removal
        #[arg(short = 'y', long)]
        yes: bool,
        /// Show what would change and change nothing
        #[arg(long)]
        dry_run: bool,
    },
}

fn no_config() -> VapxError {
    VapxError::new("CONFIG_NOT_FOUND", "No cameras.yaml found.")
}

fn config_in_use() -> anyhow::Result<(std::path::PathBuf, CamerasConfig)> {
    let path = cameras::config_path().ok_or_else(no_config)?;
    let config = cameras::load_cameras_lenient()?.ok_or_else(no_config)?;
    Ok((path, config))
}

/// The camera must be in the config; otherwise the usual "did you mean".
fn require_camera<'a>(config: &'a CamerasConfig, name: &str) -> anyhow::Result<&'a cameras::CameraEntry> {
    match config.cameras.get(name) {
        Some(e) => Ok(e),
        None => Err(crate::config::credentials::unknown_camera(name, Some(config)).into()),
    }
}

impl ConfigCmd {
    pub fn run(self) -> anyhow::Result<()> {
        match self.command {
            ConfigCommands::Path => match cameras::config_path() {
                Some(p) => format::ok(&serde_json::json!({"path": p.display().to_string(), "secrets": secrets::path_for(&p).display().to_string()})),
                None => return Err(no_config().into()),
            },
            ConfigCommands::Check => check()?,
            ConfigCommands::List => {
                let (path, config) = config_in_use()?;
                let secrets = Secrets::load(&secrets::path_for(&path)).ok();
                let mut rows: Vec<(&String, &cameras::CameraEntry)> = config.cameras.iter().collect();
                rows.sort_by(|a, b| a.0.cmp(b.0));
                let out: Vec<serde_json::Value> = rows
                    .into_iter()
                    .map(|(name, entry)| {
                        let user = config.effective_user(entry).unwrap_or_else(|| "-".into());
                        let proto = if config.effective_https(entry) { "https" } else { "http" };
                        let has_secret = match config.secrets {
                            SecretsBackend::File => secrets.as_ref().map(|s| s.contains(name)),
                            SecretsBackend::Keyring => Some(keyring_lookup(name).is_some()),
                        };
                        serde_json::json!({"name": name, "host": entry.host, "protocol": proto, "user": user, "secret": has_secret})
                    })
                    .collect();
                format::ok(&out);
            }
            ConfigCommands::Init { dry_run } => {
                // With --config the template goes there; otherwise to the default location, not
                // to a file that happens to be in use through $VAPX_CONFIG.
                let target = cameras::explicit_config_path().cloned().unwrap_or_else(|| {
                    dirs::config_dir().map(|d| d.join("vapx").join("cameras.yaml")).unwrap_or_else(|| std::path::PathBuf::from("cameras.yaml"))
                });
                if target.exists() {
                    return Err(VapxError::new("CONFIG_EXISTS", format!("Config already exists: {}", target.display()))
                        .hint("add cameras to it with `vapx add <host>`")
                        .into());
                }
                if dry_run {
                    format::ok(&serde_json::json!({"dry_run": true, "would_create": target.display().to_string()}));
                    return Ok(());
                }
                if let Some(parent) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, TEMPLATE_CONFIG)?;
                format::ok_msg(&format!("Created: {}", target.display()));
            }
            ConfigCommands::Add(args) => crate::cmd::add::run(args)?,
            ConfigCommands::Rename { from, to, dry_run } => {
                let (config_path, config) = config_in_use()?;
                require_camera(&config, &from)?;
                if dry_run {
                    format::ok(&serde_json::json!({"dry_run": true, "rename": {"from": from, "to": to}, "also_moves": "group memberships and the stored password"}));
                    return Ok(());
                }
                writer::rename_camera(&config_path, &from, &to)?;
                match config.secrets {
                    SecretsBackend::File => {
                        let sp = secrets::path_for(&config_path);
                        let mut s = Secrets::load(&sp)?;
                        if let Some(p) = s.get(&from).map(str::to_string) {
                            s.set(&to, &p);
                            s.remove(&from);
                            s.save(&sp)?;
                        }
                    }
                    SecretsBackend::Keyring => {
                        if let Some(p) = keyring_lookup(&from) {
                            keyring_store(&to, &p)?;
                            forget_keyring_secret(&from);
                        }
                    }
                }
                format::ok_msg(&format!("Renamed '{}' to '{}' in {}", from, to, config_path.display()));
            }
            ConfigCommands::Remove { name, yes, keep_secret, dry_run } => {
                let (config_path, config) = config_in_use()?;
                let entry = require_camera(&config, &name)?;
                let mut in_groups: Vec<&str> = config.groups.iter().filter(|(_, m)| m.iter().any(|x| x == &name)).map(|(g, _)| g.as_str()).collect();
                in_groups.sort();
                if dry_run {
                    format::ok(&serde_json::json!({
                        "dry_run": true, "would_remove": name, "host": entry.host, "groups": in_groups,
                        "password": if keep_secret { "kept" } else { "would be removed" },
                    }));
                    return Ok(());
                }
                let mut what = format!("Removing '{}' ({}) from {}", name, entry.host, config_path.display());
                if !in_groups.is_empty() {
                    what.push_str(&format!(", and from group(s) {}", in_groups.join(", ")));
                }
                if !keep_secret {
                    what.push_str(", and deleting its stored password");
                }
                confirm(&what, yes)?;
                let removed = writer::remove_camera(&config_path, &name)?;
                let secret = if keep_secret {
                    "kept"
                } else {
                    match config.secrets {
                        SecretsBackend::File => {
                            let sp = secrets::path_for(&config_path);
                            let mut s = Secrets::load(&sp)?;
                            if s.remove(&name) {
                                s.save(&sp)?;
                                "removed"
                            } else {
                                "none"
                            }
                        }
                        SecretsBackend::Keyring => {
                            if forget_keyring_secret(&name) {
                                "removed"
                            } else {
                                "none"
                            }
                        }
                    }
                };
                format::ok(&serde_json::json!({
                    "removed": name,
                    "host": entry.host,
                    "groups": removed.groups,
                    "comment_lines": removed.comment_lines,
                    "secret": secret,
                    "config": config_path.display().to_string(),
                }));
            }
            ConfigCommands::Group { command } => {
                let (config_path, config) = config_in_use()?;
                match command {
                    GroupCommands::List => {
                        let mut names: Vec<&String> = config.groups.keys().collect();
                        names.sort();
                        let out: Vec<serde_json::Value> =
                            names.iter().map(|g| serde_json::json!({"group": g, "members": config.groups[*g]})).collect();
                        format::ok(&out);
                    }
                    GroupCommands::Add { group, camera, dry_run } => {
                        // Fail before writing if the camera is not configured: a group of names
                        // that resolve to nothing is worse than an error here.
                        require_camera(&config, &camera)?;
                        if dry_run {
                            format::ok(&serde_json::json!({"dry_run": true, "would_add": camera, "to_group": group}));
                            return Ok(());
                        }
                        writer::add_to_group(&config_path, &group, &camera)?;
                        format::ok_msg(&format!("'{}' is now in group '{}'", camera, group));
                    }
                    GroupCommands::Remove { group, camera, yes, dry_run } => {
                        if dry_run {
                            format::ok(&serde_json::json!({"dry_run": true, "would_remove": camera, "from_group": group}));
                            return Ok(());
                        }
                        confirm(&format!("Removing '{camera}' from group '{group}' in {}", config_path.display()), yes)?;
                        writer::remove_from_group(&config_path, &group, &camera)?;
                        format::ok_msg(&format!("'{}' is no longer in group '{}'", camera, group));
                    }
                }
            }
            ConfigCommands::SetSecret { name, dry_run } => {
                let (config_path, config) = config_in_use()?;
                require_camera(&config, &name)?;
                let backend = config.secrets;
                let target = match backend {
                    SecretsBackend::File => secrets::path_for(&config_path).display().to_string(),
                    SecretsBackend::Keyring => "the OS keyring".to_string(),
                };
                if dry_run {
                    format::ok(&serde_json::json!({"dry_run": true, "would_store_password_for": name, "in": target}));
                    return Ok(());
                }
                let pass = match input::explicit_password()? {
                    Some(p) => p,
                    None if input::prompts_allowed() => {
                        let first = input::prompt_password(&format!("Password for '{name}'"))?;
                        let again = input::prompt_password("Again")?;
                        if first != again {
                            return Err(VapxError::usage("The two passwords differ, nothing was stored.").into());
                        }
                        first
                    }
                    None => return Err(input::missing_password(&name, false).into()),
                };
                if pass.is_empty() {
                    return Err(VapxError::usage("The password is empty, nothing was stored.").into());
                }
                match backend {
                    SecretsBackend::File => {
                        let sp = secrets::path_for(&config_path);
                        let mut s = Secrets::load(&sp)?;
                        s.set(&name, &pass);
                        s.save(&sp)?;
                    }
                    SecretsBackend::Keyring => keyring_store(&name, &pass)?,
                }
                format::ok_msg(&format!("Password for '{}' stored in {}", name, target));
            }
            ConfigCommands::GetSecret { name } => {
                let (config_path, config) = config_in_use()?;
                require_camera(&config, &name)?;
                let has = match config.secrets {
                    SecretsBackend::File => secrets::lookup(&config_path, &name)?.is_some(),
                    SecretsBackend::Keyring => keyring_lookup(&name).is_some(),
                };
                if !has {
                    return Err(VapxError::new("NOT_FOUND", format!("No stored password for '{name}'."))
                        .hint(format!("store one with `vapx config set-secret {name}`"))
                        .into());
                }
                format::ok(&serde_json::json!({"camera": name, "has_secret": true}));
            }
            ConfigCommands::RemoveSecret { name, yes, dry_run } => {
                let (config_path, config) = config_in_use()?;
                require_camera(&config, &name)?;
                if dry_run {
                    format::ok(&serde_json::json!({"dry_run": true, "would_remove_password_for": name}));
                    return Ok(());
                }
                confirm(&format!("Removing the stored password for '{name}'. The camera stays in the config but cannot be used until a new one is set"), yes)?;
                let removed = match config.secrets {
                    SecretsBackend::File => {
                        let sp = secrets::path_for(&config_path);
                        let mut s = Secrets::load(&sp)?;
                        let r = s.remove(&name);
                        if r {
                            s.save(&sp)?;
                        }
                        r
                    }
                    SecretsBackend::Keyring => forget_keyring_secret(&name),
                };
                if !removed {
                    return Err(VapxError::new("NOT_FOUND", format!("No stored password for '{name}'.")).into());
                }
                format::ok_msg(&format!("Removed the stored password for '{}'", name));
            }
            ConfigCommands::MigrateSecrets { yes, env_file, skip_unresolved } => migrate(yes, env_file, skip_unresolved)?,
        }
        Ok(())
    }
}

/// `config check`: everything that would make a command fail later, found now.
fn check() -> anyhow::Result<()> {
    let path = cameras::config_path().ok_or_else(no_config)?;
    let config = match cameras::load_cameras_lenient() {
        Ok(Some(c)) => c,
        Ok(None) => return Err(VapxError::new("CONFIG_EMPTY", "No config loaded.").into()),
        Err(e) => return Err(VapxError::new("CONFIG_INVALID", format!("{e:#}")).into()),
    };
    let mut problems: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let legacy = cameras::cameras_with_passwords(&config);
    if !legacy.is_empty() {
        problems.push(format!("cameras.yaml still has passwords for: {}", legacy.join(", ")));
    }
    if std::fs::read_to_string(&path).map(|t| cameras::has_env_references(&t)).unwrap_or(false) {
        problems.push("cameras.yaml still has ${VAR} references".to_string());
    }
    if !legacy.is_empty() || !problems.is_empty() {
        // Said once, below.
    }

    let secrets_file = secrets::path_for(&path);
    let mut enabled: Vec<&String> = config.cameras.iter().filter(|(_, e)| e.enabled).map(|(n, _)| n).collect();
    enabled.sort();
    match config.secrets {
        SecretsBackend::File => match Secrets::load(&secrets_file) {
            Ok(s) => {
                for name in &enabled {
                    if !s.contains(name) {
                        problems.push(format!("no password for '{name}' (store one with `vapx config set-secret {name}`)"));
                    }
                }
                for name in s.names() {
                    if !config.cameras.contains_key(name) {
                        warnings.push(format!("the secrets file has a password for '{name}', which is not a camera in the config"));
                    }
                }
            }
            Err(e) => problems.push(crate::error::classify(&e).message),
        },
        SecretsBackend::Keyring => {
            for name in &enabled {
                if keyring_lookup(name).is_none() {
                    problems.push(format!("no keyring entry for '{name}'"));
                }
            }
        }
    }
    if !legacy.is_empty() || problems.iter().any(|p| p.contains("${VAR}")) {
        problems.push("run `vapx config migrate-secrets` to move them".to_string());
    }

    let mut group_names: Vec<&String> = config.groups.keys().collect();
    group_names.sort();
    let report = serde_json::json!({
        "path": path.display().to_string(),
        "secrets_backend": if config.secrets == SecretsBackend::File { "file" } else { "keyring" },
        "secrets_file": secrets_file.display().to_string(),
        "cameras": config.cameras.len(),
        "groups": group_names,
        "problems": problems,
        "warnings": warnings,
    });
    if problems.is_empty() {
        format::ok(&report);
        Ok(())
    } else {
        eprintln!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        Err(VapxError::new("CONFIG_INVALID", format!("{} problem(s): {}", problems.len(), problems.join("; ")))
            .hint("fix the problems listed above, then run `vapx config check` again")
            .into())
    }
}

/// Where a camera's password was found for the migration.
enum Found {
    InSecrets,
    Plain(String),
    EnvVar(String, String),
    Keyring(String),
    Unresolved(String),
    Nothing,
}

fn substitute(value: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = value.to_string();
    while let Some(start) = out.find("${") {
        let Some(end) = out[start + 2..].find('}') else { break };
        let var = out[start + 2..start + 2 + end].to_string();
        match lookup(&var) {
            Some(v) => out = format!("{}{}{}", &out[..start], v, &out[start + 2 + end + 1..]),
            None => return Err(var),
        }
    }
    Ok(out)
}

fn migrate(yes: bool, env_file: Option<std::path::PathBuf>, skip_unresolved: bool) -> anyhow::Result<()> {
    let config_path = cameras::config_path().ok_or_else(no_config)?;
    let config = cameras::load_cameras_lenient()?.ok_or_else(no_config)?;
    if config.secrets == SecretsBackend::Keyring {
        return Err(VapxError::usage("cameras.yaml says `secrets: keyring`; the migration moves passwords into the secrets file.")
            .hint("remove the `secrets: keyring` line first, or keep using the keyring as it is")
            .into());
    }
    let env_path = env_file.unwrap_or_else(|| legacy::default_env_path(&config_path));
    let env_values = legacy::parse_env_file(&env_path)?;
    let lookup = |var: &str| std::env::var(var).ok().filter(|v| !v.is_empty()).or_else(|| env_values.get(var).filter(|v| !v.is_empty()).cloned());
    let secrets_path = secrets::path_for(&config_path);
    let mut store = Secrets::load(&secrets_path)?;

    let mut names: Vec<&String> = config.cameras.keys().collect();
    names.sort();
    let mut plan: Vec<(String, Found)> = Vec::new();
    for name in names {
        let entry = &config.cameras[name];
        let found = if store.contains(name) {
            Found::InSecrets
        } else {
            match entry.pass.as_deref() {
                Some(v) if !v.is_empty() => match substitute(v, &lookup) {
                    Ok(p) if p.is_empty() => Found::Unresolved("the value is empty".into()),
                    Ok(p) if legacy::env_reference(v).is_some() => Found::EnvVar(legacy::env_reference(v).unwrap().to_string(), p),
                    Ok(p) => Found::Plain(p),
                    Err(var) => Found::Unresolved(format!("${{{var}}} is not set in the environment or in {}", env_path.display())),
                },
                Some(_) => Found::Unresolved("the value is empty".into()),
                None => match keyring_lookup(name) {
                    Some(p) => Found::Keyring(p),
                    None => Found::Nothing,
                },
            }
        };
        plan.push((name.clone(), found));
    }

    let has_unresolved = plan.iter().any(|(_, f)| matches!(f, Found::Unresolved(_)));
    let rows: Vec<serde_json::Value> = plan
        .iter()
        .map(|(n, f)| {
            let (source, note) = match f {
                Found::InSecrets => ("secrets file", "already there, kept".to_string()),
                Found::Plain(_) => ("cameras.yaml (plain text)", "will be moved".to_string()),
                Found::EnvVar(v, _) => ("environment / env file", format!("${{{v}}} will be moved")),
                Found::Keyring(_) => ("OS keyring", "will be copied".to_string()),
                Found::Unresolved(why) => ("not found", why.clone()),
                Found::Nothing => ("none", "the camera has no stored password; set one with `vapx config set-secret`".to_string()),
            };
            serde_json::json!({"camera": n, "source": source, "note": note})
        })
        .collect();
    let has_yaml_legacy = !cameras::cameras_with_passwords(&config).is_empty()
        || std::fs::read_to_string(&config_path).map(|t| cameras::has_env_references(&t)).unwrap_or(false);

    if !yes {
        format::ok(&serde_json::json!({
            "dry_run": true,
            "config": config_path.display().to_string(),
            "secrets_file": secrets_path.display().to_string(),
            "env_file": env_path.display().to_string(),
            "cameras": rows,
            "unresolved": has_unresolved,
            "next": if has_unresolved && !skip_unresolved {
                "some passwords were not found: load the environment, pass --env-file, or add --skip-unresolved; then add --yes"
            } else { "run again with --yes to apply" },
        }));
        return Ok(());
    }
    if has_unresolved && !skip_unresolved {
        return Err(VapxError::new("MIGRATION_INCOMPLETE", "Some passwords could not be found, so nothing was changed.")
            .hint("load the environment they come from or pass --env-file <path>; or add --skip-unresolved to migrate the rest")
            .into());
    }

    // 1. The secrets file first (atomic, with a backup). Nothing in cameras.yaml changes until
    //    every password is safely in it.
    let mut moved = 0;
    for (name, f) in &plan {
        match f {
            Found::Plain(p) | Found::EnvVar(_, p) | Found::Keyring(p) => {
                store.set(name, p);
                moved += 1;
            }
            _ => {}
        }
    }
    store.save(&secrets_path)?;
    // Read it back: the file that now holds the passwords is the file vapx will use.
    let check = Secrets::load(&secrets_path)?;
    for (name, f) in &plan {
        if matches!(f, Found::Plain(_) | Found::EnvVar(..) | Found::Keyring(_)) && !check.contains(name) {
            return Err(anyhow::anyhow!("the secrets file did not keep the password for '{name}'; cameras.yaml was not touched"));
        }
    }

    // 2. Then cameras.yaml loses its pass: lines (a private backup keeps the old text).
    let mut backup = None;
    if has_yaml_legacy {
        let original = std::fs::read_to_string(&config_path)?;
        let stripped = writer::strip_passwords(&original);
        cameras::parse_config_str(&stripped).map_err(|e| anyhow::anyhow!("the edited cameras.yaml would not be valid ({e:#}); nothing was written to it"))?;
        let bak = config_path.with_extension("yaml.pre-secrets.bak");
        crate::fsutil::write_private(&bak, original.as_bytes())?;
        writer::write_atomic(&config_path, &stripped)?;
        backup = Some(bak);
    }

    format::ok(&serde_json::json!({
        "migrated": moved,
        "config": config_path.display().to_string(),
        "secrets_file": secrets_path.display().to_string(),
        "backup": backup.as_ref().map(|b| b.display().to_string()),
        "cameras": rows,
        "next": format!(
            "run `vapx config check`; then delete {} (it holds the old plain-text passwords){}",
            backup.as_ref().map(|b| b.display().to_string()).unwrap_or_else(|| "the backup".into()),
            if env_values.is_empty() { String::new() } else { format!(" and {} and any wrapper script that loaded it", env_path.display()) }
        ),
    }));
    Ok(())
}

pub const TEMPLATE_CONFIG: &str = r#"# vapx camera configuration
# Docs: https://github.com/Hex29A/vapx#camerasyaml
# Passwords are not kept here. They live in secrets.yaml next to this file (mode 600), managed
# by `vapx add`, `vapx config set-secret <name>` and `vapx config migrate-secrets`.
# Profiles: define named sets of defaults under profiles:, select with --profile.

defaults:
  user: root
  https: false
  verify_ssl: true     # TLS cert verification (only applies when https: true)
  timeout: 10          # seconds; increase for WAN cameras (e.g. 30)

cameras:
  # my-camera:
  #   host: 192.168.1.100
  #   user: root                  # overrides defaults.user
  #   https: false
  #   verify_ssl: true
  #   port: 80
  #   timeout: 30                 # override for slow links
  #   fw_timeout: 600              # firmware upload timeout (default: 300s)
  #   enabled: true               # set false to skip in batch/watch/health

profiles: {}
  # wan:
  #   timeout: 30
  # secure:
  #   https: true
  #   verify_ssl: true

groups: {}
  # site-a:
  #   - my-camera
"#;

#[cfg(feature = "keyring")]
const KEYRING_SERVICE: &str = "vapx";

/// Store a password in the OS keyring (the `secrets: keyring` backend).
#[cfg(feature = "keyring")]
pub fn keyring_store(name: &str, pass: &str) -> anyhow::Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, name)?.set_password(pass)?;
    Ok(())
}

#[cfg(not(feature = "keyring"))]
pub fn keyring_store(_name: &str, _pass: &str) -> anyhow::Result<()> {
    Err(VapxError::new("CONFIG_INVALID", "Keyring support is not compiled into this build.")
        .hint("use `secrets: file` (the default), or build with: cargo build --features keyring")
        .into())
}

/// Try to look up a password from the OS keyring (if feature enabled).
#[cfg(feature = "keyring")]
pub fn keyring_lookup(name: &str) -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, name)
        .ok()
        .and_then(|e| e.get_password().ok())
}

#[cfg(not(feature = "keyring"))]
pub fn keyring_lookup(_name: &str) -> Option<String> {
    None
}

/// Delete a camera's keyring entry without failing the caller.
///
/// Used by `config remove`, where the camera is going away regardless: no entry
/// (or a build without keyring support) means there was nothing to clean up,
/// which is a fine outcome rather than an error.
#[cfg(feature = "keyring")]
fn forget_keyring_secret(name: &str) -> bool {
    keyring::Entry::new(KEYRING_SERVICE, name)
        .map(|e| e.delete_credential().is_ok())
        .unwrap_or(false)
}

#[cfg(not(feature = "keyring"))]
fn forget_keyring_secret(_name: &str) -> bool {
    false
}
