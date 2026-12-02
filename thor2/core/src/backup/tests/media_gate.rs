use super::*;

// ------------------------------------------ THOR's media gate stays out

fn local_gate_switch(repo: &Path) -> Option<String> {
    git_text(repo, &["config", "--local", "--bool", "--get", MEDIA_GATE_SWITCH])
}

#[test]
fn a_backup_turns_the_media_gate_off_in_its_own_repository_and_touches_nothing_else() {
    let fx = make_git_fixture();
    git_ok(&fx.work, &["config", "--local", "core.hooksPath", "hooks-of-this-repository"]);
    assert_eq!(local_gate_switch(&fx.work), None, "the fixture starts with the gate on");
    let mut store = EventStore::in_memory().unwrap();
    seed(&mut store);

    backup_to_repo(&store, &fx.work, "thor2", true).unwrap();

    assert_eq!(local_gate_switch(&fx.work).as_deref(), Some("false"));
    assert_eq!(
        git_text(&fx.work, &["config", "--local", "--get", "core.hooksPath"]).as_deref(),
        Some("hooks-of-this-repository"),
        "the repository's other hooks are not rerouted"
    );
    assert_eq!(local_gate_switch(&fx.remote), None, "the remote is not touched");
}

#[test]
fn exempting_twice_changes_nothing_and_a_gate_left_on_is_corrected() {
    let fx = make_git_fixture();
    exempt_from_media_gate(&fx.work).unwrap();
    exempt_from_media_gate(&fx.work).unwrap();
    let all = git_text(&fx.work, &["config", "--local", "--get-all", MEDIA_GATE_SWITCH]).unwrap();
    assert_eq!(all, "false", "one value, written once");

    git_ok(&fx.work, &["config", "--local", MEDIA_GATE_SWITCH, "true"]);
    exempt_from_media_gate(&fx.work).unwrap();
    assert_eq!(local_gate_switch(&fx.work).as_deref(), Some("false"));

    // "off" already means false to the gate: it is left as the person wrote it.
    git_ok(&fx.work, &["config", "--local", MEDIA_GATE_SWITCH, "off"]);
    exempt_from_media_gate(&fx.work).unwrap();
    assert_eq!(git_text(&fx.work, &["config", "--local", "--get", MEDIA_GATE_SWITCH]).as_deref(), Some("off"));
}
