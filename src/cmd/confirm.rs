//! Confirmation for commands that erase or lock out something.

use crate::config::input;
use crate::error::VapxError;

/// Ask before `what` happens. `what` is a sentence without a final stop, like
/// "Removing user bob from 192.0.2.10 cannot be undone". `--yes` goes through; without it a
/// terminal gets a prompt that needs the word `yes`, and anything else (a script, a pipe,
/// `--no-input`) is refused with a `USAGE` error, because nobody can answer.
pub fn confirm(what: &str, yes: bool) -> anyhow::Result<()> {
    // A dry run changes nothing, so it needs no confirmation.
    if yes || crate::vapix::dryrun::is_on() {
        return Ok(());
    }
    if !input::prompts_allowed() {
        return Err(VapxError::usage(format!("{what}. Nothing was done: this needs confirmation."))
            .hint("add --yes to confirm, or --dry-run to see what would happen")
            .into());
    }
    let answer = input::prompt_line(&format!("{what}. Type 'yes' to continue"), None)?;
    if answer != "yes" {
        anyhow::bail!("Aborted, nothing was done.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yes_goes_through_and_without_a_terminal_it_is_refused_with_the_flag_to_pass() {
        assert!(confirm("Removing x", true).is_ok());
        let err = confirm("Removing x", false).unwrap_err();
        let c = crate::error::classify(&err);
        assert_eq!(c.code, "USAGE");
        assert!(c.hint.unwrap().contains("--yes"));
    }
}
