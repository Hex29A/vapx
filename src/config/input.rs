//! How vapx gets what the command line did not give it.
//!
//! * Prompts happen only when stdin and stdout are both terminals, and `--no-input` or
//!   `VAPX_NO_INPUT=1` switches them off. With prompts off a missing value is an error that
//!   lists what to pass; vapx never waits for input nobody can give.
//! * A password is never a flag value (the process list and shell history show those). It
//!   comes from `--password-stdin`, `--password-file`, the `VAPX_PASS` environment variable
//!   (a one-off override), the secrets file, or a hidden prompt.

use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use anyhow::Context;

use crate::error::{no_input_env, VapxError};

#[derive(Default)]
struct Options {
    no_input: bool,
    password_stdin: bool,
    password_file: Option<PathBuf>,
}

static OPTIONS: Mutex<Options> = Mutex::new(Options { no_input: false, password_stdin: false, password_file: None });
static STDIN_PASSWORD: OnceLock<Result<String, String>> = OnceLock::new();

/// Record the global flags (called once from main).
pub fn set_options(no_input: bool, password_stdin: bool, password_file: Option<PathBuf>) {
    let mut o = OPTIONS.lock().unwrap();
    o.no_input = no_input;
    o.password_stdin = password_stdin;
    o.password_file = password_file;
}

/// Whether `--no-input` was given (not counting `VAPX_NO_INPUT`, which children inherit).
pub fn no_input_flag() -> bool {
    OPTIONS.lock().unwrap().no_input
}

/// Whether the process may ask the person at the keyboard anything.
pub fn prompts_allowed() -> bool {
    let no_input = OPTIONS.lock().unwrap().no_input;
    !no_input && !no_input_env() && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// The password given for this run outside the config: `--password-stdin`, `--password-file`
/// or `VAPX_PASS`, in that order. It overrides the stored one.
pub fn explicit_password() -> anyhow::Result<Option<String>> {
    let (use_stdin, file) = {
        let o = OPTIONS.lock().unwrap();
        (o.password_stdin, o.password_file.clone())
    };
    if use_stdin {
        let r = STDIN_PASSWORD.get_or_init(|| {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf).map_err(|e| e.to_string())?;
            Ok(trim_newline(&buf).to_string())
        });
        return match r {
            Ok(p) if !p.is_empty() => Ok(Some(p.clone())),
            Ok(_) => Err(VapxError::new("MISSING_PASSWORD", "--password-stdin was given but stdin was empty.")
                .hint("pipe the password in: printf '%s' \"$PW\" | vapx ... --password-stdin")
                .into()),
            Err(e) => Err(anyhow::anyhow!("cannot read the password from stdin: {e}")),
        };
    }
    if let Some(path) = file {
        let text = crate::vapix::disk::secret_text(Some(&path), "", "password").map_err(|e| {
            let c = VapxError::new("MISSING_PASSWORD", format!("{e:#}"));
            if format!("{e:#}").contains("readable by others") {
                c.hint(format!("run: chmod 600 {}", path.display()))
            } else {
                c
            }
        })?;
        if text.is_empty() {
            return Err(VapxError::new("MISSING_PASSWORD", format!("The password file {} is empty.", path.display())).into());
        }
        return Ok(Some(text));
    }
    if let Ok(p) = std::env::var("VAPX_PASS") {
        if !p.is_empty() {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

pub fn trim_newline(s: &str) -> &str {
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

/// Ask for a line of text on the terminal (stderr carries the question, so stdout stays data).
pub fn prompt_line(question: &str, default: Option<&str>) -> anyhow::Result<String> {
    let mut err = std::io::stderr();
    match default {
        Some(d) if !d.is_empty() => write!(err, "{question} [{d}]: ")?,
        _ => write!(err, "{question}: ")?,
    }
    err.flush().ok();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).context("cannot read the answer")?;
    let line = line.trim().to_string();
    Ok(if line.is_empty() { default.unwrap_or("").to_string() } else { line })
}

/// Ask for a password with the input hidden.
pub fn prompt_password(question: &str) -> anyhow::Result<String> {
    rpassword::prompt_password(format!("{question}: ")).context("cannot read the password")
}

/// The list of flags that supply a camera password, for messages.
pub const PASSWORD_SOURCES: &str = "--password-stdin, --password-file <path>, or the VAPX_PASS environment variable";

/// The error for a password that is needed but cannot be asked for.
pub fn missing_password(camera: &str, user_missing: bool) -> VapxError {
    let mut missing = Vec::new();
    if user_missing {
        missing.push("-u/--user".to_string());
    }
    missing.push(format!("a password ({PASSWORD_SOURCES})"));
    VapxError::new(
        "MISSING_PASSWORD",
        format!("No password for '{camera}', and prompts are off or there is no terminal. Missing: {}.", missing.join(" and ")),
    )
    .hint(format!(
        "store it once with `vapx config set-secret {camera} --password-stdin`, or add the camera with `vapx add {camera}`"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trailing_newline_is_not_part_of_the_password() {
        assert_eq!(trim_newline("pw\n"), "pw");
        assert_eq!(trim_newline("pw\r\n"), "pw");
        assert_eq!(trim_newline("pw\n\n"), "pw\n");
        assert_eq!(trim_newline("pw"), "pw");
    }

    #[test]
    fn under_test_there_is_no_terminal_so_no_prompting() {
        // `cargo test` runs without a terminal on stdin or stdout; this must never block.
        assert!(!prompts_allowed());
    }

    #[test]
    fn the_missing_password_error_lists_what_to_pass() {
        let e = missing_password("cam1", true);
        assert_eq!(e.code, "MISSING_PASSWORD");
        assert!(e.message.contains("-u/--user") && e.message.contains("--password-stdin") && e.message.contains("--password-file"), "{}", e.message);
        assert!(e.hint.unwrap().contains("set-secret"));
    }
}
