use super::*;

/// A token in what a call says beside the note (a reason, a disputed call, a place) is
/// refused and never said back; the arguments the write gate reads itself are left to it.
#[test]
fn a_secret_in_an_argument_beside_the_note_is_refused() {
    let token = format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18));
    for raw in [
        serde_json::json!({"id": "x", "because": format!("the deploy logs in with {token}")}),
        serde_json::json!({"id": "x", "reason": format!("wrong since {token} was rotated")}),
        serde_json::json!({"id": "x", "kind": "rule", "text": "t", "legitimate_calls": [format!("curl -H {token} https://a.example")]}),
        serde_json::json!({"id": "x", "place": {"command": format!("gh auth login --with-token {token}")}}),
    ] {
        let refused = secret_in_arguments(&RawArgs(raw)).expect("a token in an argument is refused");
        assert!(refused.starts_with("REFUSED:") && refused.contains("GitHub token") && refused.contains("Nothing was written"), "{refused}");
        assert!(!refused.contains(&token) && !refused.contains("ghp_Q"), "never says the value back: {refused}");
    }
    for raw in [
        serde_json::json!({"id": "x", "because": "the version line moves with every release"}),
        serde_json::json!({"id": "x", "replace_from": token.clone(), "replace_to": "the GH_TOKEN variable in .env"}),
        serde_json::json!({"id": "x", "text": format!("left to the gate: {token}"), "tags": [token.clone()]}),
    ] {
        assert_eq!(secret_in_arguments(&RawArgs(raw)), None);
    }
}

/// A code answer whose index came from another checkout says so, and a list the limit cut
/// says how many there are in all.
#[test]
fn a_code_answer_names_another_checkout_and_a_cut_list() {
    let mut p = serve::lookup::CodeProvenance {
        indexed_commit: "abc1234".to_string(),
        current_commit: Ok("abc1234".to_string()),
        files_differ: Some(0),
        uncommitted_changed: Some(0),
        other_checkout: None,
    };
    assert_eq!(drift_line(&p), "indexed at commit abc1234, checkout matches.");
    p.other_checkout = Some(("C:/work/repo".to_string(), "C:/work/repo-worktree".to_string()));
    let line = drift_line(&p);
    assert!(line.contains("another checkout") && line.contains("C:/work/repo-worktree") && line.contains("open the real file"), "{line}");
    assert_eq!((shown_of(3, 3), shown_of(3, 12)), ("3".to_string(), "3 of 12".to_string()));
}

/// `targets` given as a plain string names the shape wanted.
#[test]
fn a_wrong_targets_shape_names_the_shape_wanted() {
    let remember = |targets: serde_json::Value| {
        serde_json::from_value::<RememberArgs>(serde_json::json!({"id": "x", "kind": "rule", "text": "t", "targets": targets}))
    };
    let revise = |targets: serde_json::Value| serde_json::from_value::<ReviseArgs>(serde_json::json!({"id": "x", "targets": targets}));
    for err in [
        remember(serde_json::json!("git push")).err().unwrap().to_string(),
        remember(serde_json::json!(["git push"])).err().unwrap().to_string(),
        remember(serde_json::json!([{"value": "git push"}])).err().unwrap().to_string(),
        revise(serde_json::json!("git push")).err().unwrap().to_string(),
    ] {
        assert!(err.contains("\"kind\": \"path\"|\"dir\"|\"symbol\"|\"command\"|\"project\"|\"route\"|\"host\""), "{err}");
        assert!(err.contains("\"value\""), "{err}");
    }
    let ok = remember(serde_json::json!([{"kind": "command", "value": "git push"}])).unwrap();
    assert_eq!(ok.targets.len(), 1);
    assert!(remember(serde_json::Value::Null).unwrap().targets.is_empty());
    assert!(revise(serde_json::Value::Null).unwrap().targets.is_none());
}

/// A list given as one string, or an entry that is not a string, names the
/// field and the shape wanted, the same way `targets` does.
#[test]
fn a_wrong_list_shape_names_the_field_and_the_shape_wanted() {
    let remember = |field: &str, value: serde_json::Value| {
        let mut args = serde_json::json!({"id": "x", "kind": "rule", "text": "t"});
        args[field] = value;
        serde_json::from_value::<RememberArgs>(args)
    };
    let revise = |field: &str, value: serde_json::Value| {
        let mut args = serde_json::json!({"id": "x"});
        args[field] = value;
        serde_json::from_value::<ReviseArgs>(args)
    };
    for field in ["moments", "tags", "check_literals", "legitimate_calls", "may_change", "accept_refusing"] {
        let err = remember(field, serde_json::json!("push")).err().unwrap().to_string();
        assert!(err.contains(&format!("{field} was given a string")) && err.contains(&format!("{field}: [\"push\"]")), "{err}");
        assert!(!err.contains("invalid type"), "serde's bare wording must not be what the caller reads: {err}");
        let err = revise(field, serde_json::json!("push")).err().unwrap().to_string();
        assert!(err.contains(&format!("{field} was given a string")) && err.contains("list of strings"), "{err}");
        let err = revise(field, serde_json::json!(["ok", 7])).err().unwrap().to_string();
        assert!(err.contains(&format!("{field}[1] is a number")) && err.contains("must be a string"), "{err}");
        let ok = remember(field, serde_json::json!(["a", "b"]));
        assert!(ok.is_ok(), "{field}: a real list still parses");
        assert!(remember(field, serde_json::Value::Null).is_ok(), "{field}: null reads as no list");
    }
    let err = remember("always", serde_json::json!("true")).err().unwrap().to_string();
    assert!(err.contains("always was given the string \"true\"") && err.contains("always: true"), "{err}");
    let err = revise("always", serde_json::json!(1)).err().unwrap().to_string();
    assert!(err.contains("always was given a number"), "{err}");
    assert!(remember("always", serde_json::json!(true)).unwrap().always);
    assert_eq!(revise("always", serde_json::json!(false)).unwrap().always, Some(false));
    assert_eq!(revise("always", serde_json::Value::Null).unwrap().always, None);
    assert_eq!(revise("moments", serde_json::json!(["push"])).unwrap().moments, Some(vec!["push".to_string()]));
    assert_eq!(revise("tags", serde_json::json!([])).unwrap().tags, Some(Vec::new()));
    assert_eq!(revise("tags", serde_json::Value::Null).unwrap().tags, None);
}

/// Field case: `append` together with `replace_from` was refused with a
/// sentence that did not say what to do, and the tool description did not
/// say that the two cannot be combined.
#[tokio::test]
async fn append_with_replace_from_is_refused_and_says_what_to_do() {
    let srv = server();
    stored(&srv, "combo-1", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "combo-1".to_string(),
            append: Some("and more".to_string()),
            replace_from: Some("CHANGELOG.md".to_string()),
            replace_to: Some("HISTORY.md".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("append and replace_from together"), "it names what was combined: {reply}");
    assert!(reply.contains("two revise calls") && reply.contains("Nothing was changed"), "it names the way on: {reply}");
    assert_eq!(body(&srv, "combo-1").await, "the changelog lives in CHANGELOG.md at the repo root");

    // The two steps it suggests each work on their own.
    let first = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "combo-1".to_string(),
            replace_from: Some("CHANGELOG.md".to_string()),
            replace_to: Some("HISTORY.md".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(first.starts_with("revised"), "{first}");
    let second = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "combo-1".to_string(),
            append: Some("and more".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(second.starts_with("revised"), "{second}");
    assert_eq!(body(&srv, "combo-1").await, "the changelog lives in HISTORY.md at the repo root and more");
}

#[tokio::test]
async fn replace_to_without_replace_from_is_refused_instead_of_ignored() {
    let srv = server();
    stored(&srv, "combo-2", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "combo-2".to_string(),
            replace_to: Some("HISTORY.md".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED") && reply.contains("replace_to was given without replace_from"), "{reply}");
    assert!(reply.contains("Nothing was changed"), "{reply}");
}

#[test]
fn the_revise_description_says_the_body_changes_one_way_per_call() {
    let description = ThorMcpServer::tool_router()
        .list_all()
        .into_iter()
        .find(|tool| tool.name == "revise")
        .and_then(|tool| tool.description.map(|d| d.to_string()))
        .expect("revise has a description");
    assert!(description.contains("exactly ONE way per call") && description.contains("never two of them together"), "{description}");
}

// ----------------------------------------------- the lookup answer's size cap

#[tokio::test]
async fn append_adds_to_the_end_without_retyping_the_body() {
    let srv = server();
    stored(&srv, "app-1", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "app-1".to_string(),
            append: Some("and nowhere else".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("revised "), "{reply}");
    assert_eq!(body(&srv, "app-1").await, "the changelog lives in CHANGELOG.md at the repo root and nowhere else");
}

#[tokio::test]
async fn replace_patches_one_place_and_leaves_the_rest() {
    let srv = server();
    stored(&srv, "rep-1", "the changelog lives in CHANGELOG.md at the repo root").await;
    srv.revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
        id: "rep-1".to_string(),
        replace_from: Some("the repo root".to_string()),
        replace_to: Some("docs/".to_string()),
        ..Default::default()
    }))
    .await;
    assert_eq!(body(&srv, "rep-1").await, "the changelog lives in CHANGELOG.md at docs/");
}

/// The defect this prevents, and it is the quiet one: a substring that is
/// not in the body would replace nothing and still report success, so the
/// caller walks away believing the correction landed.
#[tokio::test]
async fn replacing_something_that_is_not_there_is_refused_not_silently_ignored() {
    let srv = server();
    stored(&srv, "rep-2", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-2".to_string(),
            replace_from: Some("never written".to_string()),
            replace_to: Some("x".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("nothing to replace"), "the refusal must say why: {reply}");
    assert_eq!(
        body(&srv, "rep-2").await,
        "the changelog lives in CHANGELOG.md at the repo root",
        "a refused edit must change nothing"
    );
}

#[tokio::test]
async fn two_edit_modes_at_once_are_refused() {
    let srv = server();
    stored(&srv, "rep-3", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-3".to_string(),
            text: Some("a whole new body that says something else entirely".to_string()),
            append: Some("and more".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("text and append"), "the refusal names the two modes given: {reply}");
    assert_eq!(
        body(&srv, "rep-3").await,
        "the changelog lives in CHANGELOG.md at the repo root",
        "a refused edit must change nothing"
    );
}

#[tokio::test]
async fn replace_from_without_replace_to_is_refused() {
    let srv = server();
    stored(&srv, "rep-4", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-4".to_string(),
            replace_from: Some("CHANGELOG.md".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("replace_from needs replace_to"), "the refusal names what is missing: {reply}");
    assert_eq!(
        body(&srv, "rep-4").await,
        "the changelog lives in CHANGELOG.md at the repo root",
        "a refused edit must change nothing"
    );
}

/// The property that makes the small edits safe: they are a convenience
/// for TYPING, never a way past the gate. An append whose result breaks a
/// rule is refused exactly as if the whole body had been retyped.
#[tokio::test]
async fn a_small_edit_still_faces_the_whole_gate() {
    let srv = server();
    stored(&srv, "rep-5", "the changelog lives in CHANGELOG.md at the repo root").await;
    let reply = srv
        .revise(Meta::new(), RawArgs::default(), Parameters(ReviseArgs {
            id: "rep-5".to_string(),
            append: Some("x".repeat(400)),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "an over-long result must be refused: {reply}");
    assert_eq!(
        body(&srv, "rep-5").await,
        "the changelog lives in CHANGELOG.md at the repo root",
        "and nothing may have been written"
    );
}

// ------------------------------------------------------- write-time notes
