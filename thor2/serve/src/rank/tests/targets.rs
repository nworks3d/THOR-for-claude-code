use super::*;

#[test]
fn a_target_binding_matches_by_full_normalized_value() {
    let mut c = base("x3", Kind::Orientation);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: r"Src\Main.rs".to_string() }];
    let input = ServeInput {
        moments: vec![],
        targets: vec![(TargetKind::Path, "src/main.rs".to_string())],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert_eq!(select(&[c], &input).len(), 1);
}

#[test]
fn a_target_bound_by_full_path_still_fires_on_its_bare_name() {
    // The defect this test names: an item declared against its full path
    // (as the migration's real data does) must still fire when the touched
    // target is given only by its last segment, and vice versa - the same
    // "same target" doctrine `normalize::last_segment` documents.
    let mut c = base("x4", Kind::Orientation);
    c.item.bindings =
        vec![Binding::Target { kind: TargetKind::Path, value: r"C:\repo\swap-binary.ps1".to_string() }];
    let input = ServeInput {
        moments: vec![],
        targets: vec![(TargetKind::Path, "swap-binary.ps1".to_string())],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert_eq!(select(&[c], &input).len(), 1);
}

/// THE DEFECT, reproduced against the real store before it
/// was fixed here: a Command binding was compared the way a path is, so a
/// rule anchored to "gh repo edit" applied to a bare `gh repo edit` and
/// was SILENT for `gh repo edit <repo> --visibility public` - the only
/// form anyone actually types, and the one the rule exists for. A whole
/// binding kind that does not fire at its own moment is the worst failure
/// this system has, because nothing reports it.
#[test]
fn a_command_binding_fires_on_the_real_invocation_not_only_the_bare_words() {
    let mut c = base("x4b", Kind::Rule);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "gh repo edit".to_string() }];
    let with_args = ServeInput {
        moments: vec![],
        targets: vec![(TargetKind::Command, "gh repo edit nworks3d/x --visibility public".to_string())],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert_eq!(select(&[c.clone_for_test()], &with_args).len(), 1, "the arguments are the normal case");

    // And the narrowness the guard arm already proved: a different
    // subcommand is a different command, and a mention is not a run.
    for miss in ["gh repo view nworks3d/x", "echo remember to gh repo edit later"] {
        let input = ServeInput {
            moments: vec![],
            targets: vec![(TargetKind::Command, miss.to_string())],
            context: String::new(),
            project: None,
            command: None,
            file: None,
            root: None,
            shell_call: false,
            dialect: Default::default(),
            routes: vec![],
        };
        assert!(select(&[c.clone_for_test()], &input).is_empty(), "must not fire on: {miss}");
    }
}

/// THE DOOR: serving reads the same segments the guards do,
/// so a rule anchored to a command is served when that command is ANY
/// segment of the call - after a `cd`, behind a pipe, inside `$(...)` -
/// and still not for a mere mention in an `echo`.
#[test]
fn a_command_binding_fires_on_every_segment_of_a_compound_call() {
    let mut c = base("x4c", Kind::Rule);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "gh repo edit".to_string() }];
    let input_for = |command: &str| ServeInput {
        moments: vec![],
        targets: vec![(TargetKind::Command, command.to_string())],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    for hit in [
        "cd repo && gh repo edit acme/x --visibility public",
        "git status | head -3; gh repo edit acme/x --description y",
        "x=$(gh repo edit acme/x --visibility public)",
    ] {
        assert_eq!(select(&[c.clone_for_test()], &input_for(hit)).len(), 1, "must fire on: {hit}");
    }
    for miss in ["echo gh repo edit acme/x; ls", "cd repo && gh repo view acme/x"] {
        assert!(select(&[c.clone_for_test()], &input_for(miss)).is_empty(), "must not fire on: {miss}");
    }
}

#[test]
fn a_target_binding_never_matches_a_different_kind() {
    let mut c = base("x5", Kind::Orientation);
    c.item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "main.rs".to_string() }];
    let input = ServeInput {
        moments: vec![],
        targets: vec![(TargetKind::Path, "main.rs".to_string())],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert!(select(&[c], &input).is_empty(), "a Command binding must not answer a Path target");
}

// --------------------------------------------------------- ranking
