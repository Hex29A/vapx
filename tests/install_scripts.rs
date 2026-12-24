//! The install scripts end with a "Next:" line. It must not suggest a flag that is gone.

#[test]
fn the_next_step_does_not_use_the_removed_password_flag() {
    for (name, text) in [("install.sh", include_str!("../install.sh")), ("install.ps1", include_str!("../install.ps1"))] {
        let next = text.lines().find(|l| l.contains("Next:")).expect(name);
        assert!(!next.contains(" -p "), "{name}: {next}");
        assert!(next.contains("vapx add"), "{name}: {next}");
    }
}
