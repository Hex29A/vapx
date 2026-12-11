//! Help text and the hint on a command line that does not parse.
//!
//! Every command's `--help` ends with an EXAMPLES section. The important commands have
//! hand-written examples (`EXAMPLES` below, each one checked by a test to parse); the rest get
//! one built from their own arguments, like `vapx rule info cam1 --id <ID>`.

use clap::Command;

/// Hand-written examples, by command path. Every line is a complete command line.
const EXAMPLES: &[(&str, &[&str])] = &[
    ("info", &["vapx info cam1", "vapx info cam1 --filter model,serial", "vapx info 192.0.2.10 -u root --password-stdin < pw.txt"]),
    ("add", &[
        "vapx add 192.0.2.10                          # asks for user and password in a terminal",
        "vapx add 192.0.2.10 --name lobby --group site-a --password-file pw.txt",
        "vapx add 192.0.2.10 --dry-run --password-file pw.txt",
    ]),
    ("snap", &["vapx snap cam1 -o front.jpg", "vapx snap cam1 --interval 60 --count 10"]),
    ("fw status", &["vapx fw status cam1"]),
    ("fw upgrade", &["vapx fw upgrade cam1 --file firmware.bin --yes", "vapx batch site-a fw status"]),
    ("ptz move", &["vapx ptz move cam1 left", "vapx ptz move cam1 stop"]),
    ("ptz goto", &["vapx ptz goto cam1 --pan 90 --tilt -10 --zoom 2000"]),
    ("param get", &["vapx param get cam1 root.Brand.ProdNbr", "vapx param get cam1 root.Network"]),
    ("param set", &["vapx param set cam1 root.Time.NTP.Server=pool.ntp.org"]),
    ("user add", &["vapx user add cam1 --name viewer1 --role viewer --pwd-file new-pw.txt"]),
    ("user remove", &["vapx user remove cam1 --name viewer1 --dry-run", "vapx user remove cam1 --name viewer1 --yes"]),
    ("net set", &["vapx net set cam1 --dhcp"]),
    ("backup save", &["vapx backup save cam1 -o cam1-params.json"]),
    ("rule list", &["vapx rule list cam1"]),
    ("rule info", &["vapx rule info cam1 --id 3"]),
    ("acap list", &["vapx acap list cam1"]),
    ("acap install", &["vapx acap install cam1 --eap app_1_0_0_aarch64.eap --dry-run"]),
    ("acap remove", &["vapx acap remove cam1 myapp --dry-run", "vapx acap remove cam1 myapp --yes"]),
    ("overlay remove", &["vapx overlay remove cam1 --id 2 --yes"]),
    ("cert remove", &["vapx cert remove cam1 --id mycert --yes"]),
    ("rule remove", &["vapx rule remove cam1 --id 3 --yes"]),
    ("clip delete", &["vapx clip delete cam1 doorbell --yes"]),
    ("acap unsigned", &["vapx acap unsigned cam1 status", "vapx acap unsigned cam1 on --yes"]),
    ("disk status", &["vapx disk status cam1"]),
    ("disk encrypt", &["vapx disk encrypt cam1 on", "vapx disk encrypt cam1 on --yes"]),
    ("o3c mode", &["vapx o3c mode cam1 oneclick"]),
    ("stream rtsp", &["vapx stream rtsp cam1 --resolution 1280x720"]),
    ("events", &["vapx events cam1 --count 5"]),
    ("watch", &["vapx watch site-a --count 20"]),
    ("health", &["vapx health site-a", "vapx health cam1,cam2 --plain"]),
    ("batch", &["vapx batch site-a info --filter model", "vapx batch site-a fw status", "vapx batch cam1,cam2 disk status"]),
    ("diff", &["vapx diff cam1 cam2 --group root.Network"]),
    ("audit", &["vapx audit cam1"]),
    ("enroll", &["vapx enroll 192.0.2.10 --dry-run", "vapx enroll 192.0.2.10 --name lobby --to-group site-a"]),
    ("systemready", &["vapx systemready 192.0.2.10"]),
    ("config path", &["vapx config path"]),
    ("config check", &["vapx config check"]),
    ("config list", &["vapx config list"]),
    ("config add", &["vapx config add 192.0.2.10 --name lobby --password-file pw.txt"]),
    ("config rename", &["vapx config rename lobby entrance --dry-run", "vapx config rename lobby entrance"]),
    ("config remove", &["vapx config remove lobby --dry-run", "vapx config remove lobby --yes"]),
    ("config set-secret", &["printf '%s' \"$PW\" | vapx config set-secret lobby --password-stdin", "vapx config set-secret lobby --password-file pw.txt"]),
    ("config migrate-secrets", &["vapx config migrate-secrets                 # shows the plan, changes nothing", "vapx config migrate-secrets --yes           # applies it"]),
    ("config group add", &["vapx config group add site-a lobby"]),
    ("config group remove", &["vapx config group remove site-a lobby --yes"]),
    ("mcp", &["vapx mcp                                             # stdio, for an MCP client that starts it", "vapx mcp --transport http --bind 127.0.0.1:8080 --mode read"]),
    ("completions", &["vapx completions bash > ~/.local/share/bash-completion/completions/vapx"]),
];

fn handwritten(path: &str) -> Option<&'static [&'static str]> {
    EXAMPLES.iter().find(|(p, _)| *p == path).map(|(_, e)| *e)
}

/// A command line built from the command's own arguments: its positionals and its required
/// flags, with `<NAME>` where a value is wanted.
fn generated(cmd: &Command, path: &str) -> String {
    let mut parts = vec!["vapx".to_string()];
    parts.extend(path.split_whitespace().map(String::from));
    for a in cmd.get_arguments().filter(|a| a.is_positional() && a.is_required_set()) {
        let id = a.get_id().as_str();
        parts.push(match id {
            "host" | "host_a" => "cam1".to_string(),
            "host_b" => "cam2".to_string(),
            "targets" => "site-a".to_string(),
            _ => {
                let name = a.get_value_names().and_then(|v| v.first()).map(|v| v.to_string()).unwrap_or_else(|| id.to_string());
                format!("<{}>", name.to_lowercase())
            }
        });
    }
    for a in cmd.get_arguments().filter(|a| !a.is_positional() && a.is_required_set()) {
        if let Some(long) = a.get_long() {
            let takes_value = a.get_action().takes_values();
            if takes_value {
                let name = a.get_value_names().and_then(|v| v.first()).map(|v| v.to_string()).unwrap_or_else(|| long.to_string());
                parts.push(format!("--{long} <{}>", name.to_lowercase()));
            } else {
                parts.push(format!("--{long}"));
            }
        }
    }
    parts.join(" ")
}

/// The EXAMPLES text of a command.
fn examples_for(cmd: &Command, path: &str) -> String {
    let lines: Vec<String> = if let Some(h) = handwritten(path) {
        h.iter().map(|l| l.to_string()).collect()
    } else if cmd.has_subcommands() {
        // An area: show how to ask for its help and one of its verbs.
        let mut v = vec![format!("vapx {path} --help")];
        if let Some(first) = cmd.get_subcommands().find(|s| s.get_name() != "help") {
            let sub_path = format!("{path} {}", first.get_name());
            v.push(handwritten(&sub_path).and_then(|h| h.first().map(|l| l.to_string())).unwrap_or_else(|| generated(first, &sub_path)));
        }
        v
    } else {
        vec![generated(cmd, path)]
    };
    let mut out = String::from("EXAMPLES:\n");
    for l in lines {
        out.push_str("  ");
        out.push_str(&l);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// Add an EXAMPLES section to a command and, recursively, to all its subcommands.
pub fn decorate(cmd: Command) -> Command {
    decorate_node(cmd, "")
}

fn decorate_node(mut cmd: Command, path: &str) -> Command {
    let names: Vec<String> = cmd.get_subcommands().map(|s| s.get_name().to_string()).filter(|n| n != "help").collect();
    for name in names {
        let sub_path = if path.is_empty() { name.clone() } else { format!("{path} {name}") };
        cmd = cmd.mut_subcommand(name, |s| decorate_node(s, &sub_path));
    }
    if path.is_empty() {
        return cmd.after_help(
            "EXAMPLES:\n  vapx add 192.0.2.10                 add a camera (asks in a terminal)\n  vapx info cam1                      what is this camera\n  vapx health site-a                  check a group\n  vapx config check                   verify config and passwords\n\nEXIT CODES: 0 ok, 1 other error, 2 usage, 3 authentication failed, 4 not supported,\n5 camera unreachable. Errors are JSON on stderr when it is not a terminal:\n{\"status\":\"error\",\"code\":...,\"message\":...,\"hint\":...}",
        );
    }
    let text = examples_for(&cmd, path);
    cmd.after_help(text)
}

/// Words people type for the verb a command really has.
const SYNONYMS: &[(&str, &[&str])] = &[
    ("show", &["info", "status", "list", "get"]),
    ("get", &["info", "show", "status"]),
    ("view", &["info", "show", "list"]),
    ("status", &["info", "show"]),
    ("ls", &["list"]),
    ("delete", &["remove"]),
    ("del", &["remove"]),
    ("rm", &["remove"]),
    ("create", &["add", "new"]),
    ("new", &["add"]),
    ("edit", &["set", "update"]),
    ("update", &["set"]),
    ("change", &["set", "update"]),
    ("start", &["enable"]),
    ("stop", &["disable"]),
];

/// The words of a command line that are not flags or the values of flags: `--config x.yaml
/// rule show` has the words `rule` and `show`. Global flags that take a value are found on the
/// root command; for others a lone `--name value` cannot be told from a positional, and the
/// value then counts as a word (it will simply not match a subcommand).
pub fn words(root: &Command, args: &[String]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(long) = a.strip_prefix("--") {
            if !long.contains('=') {
                let takes_value = root.get_arguments().any(|x| x.get_long() == Some(long) && x.get_action().takes_values());
                if takes_value {
                    i += 1;
                }
            }
        } else if !a.starts_with('-') {
            out.push((i, a.clone()));
        }
        i += 1;
    }
    out
}

/// For a command line whose verb is not one of the area's: the verb it probably means, and what
/// that command looks like. None when nothing is close.
pub fn suggest_verb(root: &Command, args: &[String]) -> Option<String> {
    let mut node = root;
    let mut path: Vec<String> = Vec::new();
    for (_, tok) in &words(root, args) {
        if let Some(sub) = node.find_subcommand(tok) {
            node = sub;
            path.push(tok.clone());
            continue;
        }
        if !node.has_subcommands() {
            return None;
        }
        let names: Vec<String> = node.get_subcommands().map(|s| s.get_name().to_string()).filter(|n| n != "help").collect();
        let lower = tok.to_lowercase();
        let by_synonym = SYNONYMS
            .iter()
            .find(|(w, _)| *w == lower)
            .and_then(|(_, alts)| alts.iter().find(|a| names.iter().any(|n| n == *a)))
            .map(|a| a.to_string());
        let pick = by_synonym.or_else(|| crate::suggest::closest(tok, names.iter()).map(String::from))?;
        let sub = node.find_subcommand(&pick)?;
        let sub_path = path.iter().cloned().chain(std::iter::once(pick.clone())).collect::<Vec<_>>().join(" ");
        let example = handwritten(&sub_path).and_then(|h| h.first().map(|l| l.split("  ").next().unwrap_or(l).to_string())).unwrap_or_else(|| generated(sub, &sub_path));
        return Some(format!("did you mean `vapx {sub_path}`? For example: {example}"));
    }
    None
}

/// The hint for a usage error: a suggested verb, else clap's own "similar" tip, else a pointer at
/// the help of the command that was typed.
pub fn usage_hint(args: &[String], rendered: &str) -> String {
    use clap::CommandFactory;
    if let Some(s) = suggest_verb(&crate::Cli::command(), args) {
        return s;
    }
    if let Some(tip) = rendered.lines().find_map(|l| l.trim().strip_prefix("tip:")) {
        return tip.trim().to_string();
    }
    let root = crate::Cli::command();
    let mut node = &root;
    let mut path: Vec<&str> = Vec::new();
    for (_, tok) in &words(&root, args) {
        match node.find_subcommand(tok) {
            Some(sub) => {
                node = sub;
                path.push(sub.get_name());
            }
            None => break,
        }
    }
    if path.is_empty() {
        "run `vapx --help` for the commands".to_string()
    } else {
        format!("run `vapx {} --help` for usage and examples", path.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    fn leaves<'a>(cmd: &'a Command, path: &str, out: &mut Vec<(String, &'a Command)>) {
        let subs: Vec<&Command> = cmd.get_subcommands().filter(|s| s.get_name() != "help").collect();
        if subs.is_empty() && !path.is_empty() {
            out.push((path.to_string(), cmd));
        }
        for s in subs {
            let p = if path.is_empty() { s.get_name().to_string() } else { format!("{path} {}", s.get_name()) };
            leaves(s, &p, out);
        }
    }

    #[test]
    fn every_command_help_has_an_examples_section() {
        let cmd = decorate(crate::Cli::command());
        let mut all = Vec::new();
        leaves(&cmd, "", &mut all);
        assert!(all.len() > 100, "the command tree is walked ({} leaves)", all.len());
        for (path, c) in all {
            let mut c = c.clone();
            let help = c.render_long_help().to_string();
            assert!(help.contains("EXAMPLES:"), "`vapx {path} --help` has no EXAMPLES section");
            assert!(help.contains(&format!("vapx {}", path.split_whitespace().next().unwrap())), "`vapx {path}`: examples name the command");
        }
        // The areas too.
        for name in ["rule", "config", "disk", "acap"] {
            let mut c = cmd.find_subcommand(name).unwrap().clone();
            assert!(c.render_long_help().to_string().contains("EXAMPLES:"), "{name}");
        }
    }

    #[test]
    fn every_handwritten_example_is_a_command_line_that_parses() {
        let cmd = decorate(crate::Cli::command());
        for (path, lines) in EXAMPLES {
            assert!(
                path.is_empty() || cmd.clone().get_subcommands().any(|s| s.get_name() == path.split_whitespace().next().unwrap()),
                "example for unknown command `{path}`"
            );
            for line in *lines {
                let line = line.split("  #").next().unwrap().trim();
                // Only the first command of a pipeline or redirect.
                let line = line.split(" < ").next().unwrap();
                let line = line.rsplit(" | ").next().unwrap();
                let line = line.split(" > ").next().unwrap().trim();
                let words: Vec<String> = line.split_whitespace().map(|w| w.trim_matches('"').trim_matches('\'').to_string()).collect();
                assert_eq!(words[0], "vapx", "{line}");
                let r = cmd.clone().try_get_matches_from(words.iter().map(String::as_str));
                assert!(r.is_ok(), "`{line}` does not parse: {}", r.err().map(|e| e.to_string()).unwrap_or_default());
            }
        }
    }

    #[test]
    fn a_wrong_verb_gets_the_right_one_and_an_example() {
        let root = crate::Cli::command();
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let hint = suggest_verb(&root, &args(&["rule", "show", "cam1"])).unwrap();
        assert!(hint.contains("vapx rule info") && hint.contains("--id"), "{hint}");
        assert!(suggest_verb(&root, &args(&["config", "del", "x"])).unwrap().contains("vapx config remove"));
        assert!(suggest_verb(&root, &args(&["user", "ls", "cam1"])).unwrap().contains("vapx user list"));
        assert!(suggest_verb(&root, &args(&["info", "cam1"])).is_none(), "a valid command needs no hint");
        assert!(suggest_verb(&root, &args(&["rule", "zzzzzzzz"])).is_none());
    }

    #[test]
    fn the_camera_is_the_first_positional_after_the_verb_everywhere() {
        let cmd = crate::Cli::command();
        let mut all = Vec::new();
        leaves(&cmd, "", &mut all);
        for (path, c) in all {
            let pos: Vec<&str> = c.get_arguments().filter(|a| a.is_positional()).map(|a| a.get_id().as_str()).collect();
            if let Some(i) = pos.iter().position(|p| matches!(*p, "host" | "host_a")) {
                assert_eq!(i, 0, "`vapx {path}`: the camera must come first, got {pos:?}");
            }
        }
    }

    #[test]
    fn usage_hint_prefers_the_suggested_verb() {
        let args = vec!["rule".to_string(), "show".to_string()];
        assert!(usage_hint(&args, "error: unrecognized subcommand 'show'").contains("vapx rule info"));
        let args = vec!["info".to_string(), "--bogus".to_string()];
        assert!(usage_hint(&args, "error: unexpected argument").contains("vapx info --help"));
    }

    #[test]
    fn every_command_can_be_asked_for_a_dry_run_and_every_removal_needs_yes() {
        let cmd = crate::Cli::command();
        let dry = cmd.get_arguments().find(|a| a.get_long() == Some("dry-run")).expect("a global --dry-run");
        assert!(dry.is_global_set(), "--dry-run reaches every subcommand");
        let mut all = Vec::new();
        leaves(&cmd, "", &mut all);
        for (path, c) in all {
            let last = path.split_whitespace().last().unwrap();
            let erases = matches!(last, "remove" | "rm" | "delete" | "remove-secret" | "format" | "factory-default");
            let skip = path == "config group remove"; // takes --yes too, listed for clarity
            let _ = skip;
            if erases {
                assert!(c.get_arguments().any(|a| a.get_long() == Some("yes")), "`vapx {path}` erases or removes something, so it needs --yes");
            }
        }
    }
}
