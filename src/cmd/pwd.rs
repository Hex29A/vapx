//! Where the password of an account comes from. A value on the command line shows in the
//! process list and in the shell history, so it is never a flag value: it is read from an
//! environment variable, a file or stdin, or asked for in a terminal (like disk passphrases).

use std::path::PathBuf;

use anyhow::{bail, Context};
use clap::Args;

use crate::vapix::disk::secret_text;

#[derive(Args, Clone, Debug, Default)]
pub struct PwdArgs {
    /// Read the password from this environment variable (asked for in a terminal when none of
    /// --pwd-env, --pwd-file and --pwd-stdin is given)
    #[arg(long, value_name = "VAR", conflicts_with_all = ["pwd_file", "pwd_stdin"])]
    pub pwd_env: Option<String>,

    /// Read the password from this file (mode 0600; one trailing newline is dropped)
    #[arg(long, value_name = "FILE", conflicts_with = "pwd_stdin")]
    pub pwd_file: Option<PathBuf>,

    /// Read the password from stdin (one trailing newline is dropped)
    #[arg(long)]
    pub pwd_stdin: bool,
}

impl PwdArgs {
    /// The password from `--pwd-env`, `--pwd-file` or `--pwd-stdin`; None when none was given.
    pub fn given(&self) -> anyhow::Result<Option<String>> {
        let value = if self.pwd_stdin {
            let mut buf = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf).context("cannot read the password from stdin")?;
            crate::config::input::trim_newline(&buf).to_string()
        } else if let Some(var) = &self.pwd_env {
            secret_text(None, var, "password")?
        } else if let Some(path) = &self.pwd_file {
            secret_text(Some(path), "", "password")?
        } else {
            return Ok(None);
        };
        if value.is_empty() {
            bail!("the password is empty");
        }
        Ok(Some(value))
    }

    /// The password, asked for in a terminal when none was given. `what` says whose it is, like
    /// "new account bob". With `twice` the prompt asks again to catch a typing mistake.
    pub fn read(&self, what: &str, twice: bool) -> anyhow::Result<String> {
        if let Some(p) = self.given()? {
            return Ok(p);
        }
        if !crate::config::input::prompts_allowed() {
            return Err(crate::error::VapxError::new(
                "MISSING_PASSWORD",
                format!("No password for {what}, and prompts are off or there is no terminal. Missing: --pwd-env <VAR>, --pwd-file <path> or --pwd-stdin."),
            )
            .hint("for example: printf '%s' \"$NEWPW\" | vapx ... --pwd-stdin")
            .into());
        }
        let first = rpassword::prompt_password(format!("Password for {what}: ")).context("cannot read the password")?;
        if first.is_empty() {
            bail!("the password is empty");
        }
        if twice {
            let again = rpassword::prompt_password("Again: ").context("cannot read the password")?;
            if again != first {
                bail!("the two passwords differ, nothing was done");
            }
        }
        Ok(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(pwd: Option<&str>, env: Option<&str>, file: Option<PathBuf>) -> PwdArgs {
        let _ = pwd;
        PwdArgs { pwd_env: env.map(Into::into), pwd_file: file, pwd_stdin: false }
    }

    #[test]
    fn nothing_given_is_none() {
        assert_eq!(args(None, None, None).given().unwrap(), None);
    }

    #[test]
    fn the_value_comes_from_the_environment_variable() {
        std::env::set_var("VAPX_TEST_PWD_ENV", "from-env\n");
        assert_eq!(args(None, Some("VAPX_TEST_PWD_ENV"), None).given().unwrap().as_deref(), Some("from-env"));
        assert!(args(None, Some("VAPX_TEST_PWD_ENV_MISSING"), None).given().is_err());
    }

    #[test]
    #[cfg(unix)]
    fn the_value_comes_from_a_private_file_and_not_from_an_open_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("vapx-pwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pwd");
        std::fs::write(&file, "from-file\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = args(None, None, Some(file.clone())).given().unwrap_err().to_string();
        assert!(err.contains("readable by others"), "{err}");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(args(None, None, Some(file)).given().unwrap().as_deref(), Some("from-file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_empty_password_is_refused() {
        std::env::set_var("VAPX_TEST_PWD_EMPTY", "");
        assert!(args(None, Some("VAPX_TEST_PWD_EMPTY"), None).given().is_err());
    }

    #[test]
    fn without_a_terminal_and_without_a_value_there_is_an_error_that_names_the_ways() {
        // stdin is not a terminal under `cargo test`
        let err = args(None, None, None).read("account bob", true).unwrap_err().to_string();
        assert!(err.contains("--pwd-env") && err.contains("--pwd-file"), "{err}");
    }
}
