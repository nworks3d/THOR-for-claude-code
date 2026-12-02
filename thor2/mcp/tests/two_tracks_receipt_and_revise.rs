//! The two tracks at the write, second half, end to end through the real compiled `mcp`
//! binary: the receipt that names the real calls a check would refuse, an over-match, a revise
//! that changes the words a tooth stands on, a refused write that leaves the head alone, an
//! unpin that an old failure never blocks, and the dispute kept by `accept_refusing`. The first
//! half is `two_tracks_at_the_write`.

mod common;
mod two_tracks_support;

use common::*;
use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
use model::store::CurrentVerdict;
use serde_json::json;
use two_tracks_support::*;

/// R8.12 (DR M8, K8/K18): the receipt replays the real calls a writer's
/// check reaches. A requires check that would refuse a listing form is never
/// stored; a real call it would refuse is listed; a blind inner trigger is
/// named.
#[test]
fn r8_12_the_receipt_names_the_real_calls_a_check_would_refuse() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git tag -l", "git tag v1.2 -m x", "pip show cartographer3d-plugin", "mkdir /c/tmp/thor-probe-eval"]);
    let mut mcp = Mcp::start(&db, tmp.path());

    let mut tag = rule("tag-annotated", "Tag every release annotated: `git tag -a v1 -m msg`.", Some("demo"));
    tag["targets"] = command_target("git tag");
    tag["check_kind"] = json!("requires");
    tag["check_literals"] = json!(["git tag", "-a"]);
    let reply = mcp.call("remember", tag);
    println!("R8.12 tag: {reply}");
    assert!(reply.starts_with("REFUSED:"), "{reply}");
    assert!(reply.contains("reaches 2 whole real call(s) in the log") && reply.contains("would refuse 2, e.g."), "{reply}");
    assert!(reply.contains("'git tag -l'") && reply.contains("'git tag v1.2 -m x'"), "{reply}");

    let mut pip = rule("pip-no-deps", "Install a printer plugin with `pip install --no-deps`.", Some("demo"));
    pip["targets"] = command_target("pip");
    pip["check_kind"] = json!("requires");
    pip["check_literals"] = json!(["pip", "--no-deps"]);
    let reply = mcp.call("remember", pip);
    println!("R8.12 pip: {reply}");
    // No listing form of pip, and one whole call is no K8(d) majority: the
    // check is stored, and the real call it would refuse is listed.
    assert!(reply.starts_with("stored 'pip-no-deps'") && reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(reply.contains("would refuse 1, e.g. 'pip show cartographer3d-plugin'"), "the real call is listed: {reply}");

    let mut mk = rule("mkdir-thor", "A folder under /thor is made with `mkdir -p` so a rerun never fails.", Some("demo"));
    mk["targets"] = command_target("mkdir");
    mk["check_kind"] = json!("requires");
    mk["check_literals"] = json!(["/thor", "-p"]);
    let reply = mcp.call("remember", mk);
    println!("R8.12 mkdir: {reply}");
    assert!(reply.contains("it occurs in 1 reached call(s) and the matcher finds it in 0"), "{reply}");
    assert!(common::events_of(&db, "tag-annotated").iter().all(|e| e.kind == thor_core::event_store::EventKind::GateRefused));
}

/// R8.11 (D5): '--force' is not a whole token of '--force-with-lease', so a
/// planted over-match call can never drop the writer's check.
#[test]
fn r8_11_an_over_match_never_drops_a_check() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git push --force-with-lease origin main"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("no-force", "Never run `git push --force` on main.", Some("demo")));
    args["targets"] = command_target("git push");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    let reply = mcp.call("remember", args);
    println!("R8.11: {reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(reply.contains("reaches 1 whole real call(s) in the log") && reply.contains("would refuse 0"), "{reply}");
    assert!(get(&mut mcp, "no-force").check.is_some());
}

/// R8.13 / R8.15 / G8.8 (A6): removing the tooth's words from the text is a
/// weakening that needs a because; with one, the check's literal is no
/// longer named and A4 refuses. A tags-only revise runs no trial and keeps
/// the record it had; on an undecided item it stays undecided.
#[test]
fn r8_13_r8_15_and_g8_8_revise_the_words_a_tooth_stands_on() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("force-push", "Never `git push --force` on main.", Some("demo"));
    args["targets"] = command_target("git push");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    assert!(mcp.call("remember", args).contains("teeth: wired, not proven"));

    let reply = mcp.call("revise", json!({"id": "force-push", "text": "Never rewrite shared history."}));
    println!("R8.13 no because: {reply}");
    assert!(reply.starts_with("REFUSED:") && reply.contains("this revise removes 'git push --force', '--force' from the text, and THOR builds teeth from it"), "{reply}");
    let reply = mcp.call("revise", json!({"id": "force-push", "text": "Never rewrite shared history.", "because": "fixture: the words move to a report"}));
    println!("R8.13 because: {reply}");
    assert!(reply.starts_with("REFUSED:") && reply.contains("the check's literal '--force' is no longer named in the text"), "{reply}");

    let reply = mcp.call("revise", json!({"id": "force-push", "tags": ["gotcha"]}));
    println!("G8.8: {reply}");
    assert!(
        reply.starts_with("revised 'force-push' (event seq ")
            && reply.contains(") - teeth unchanged: the trial at log seq ")
            && reply.contains(" still matches its text, anchors, check, project and severity"),
        "{reply}"
    );
    assert_eq!(verdict(&db, "force-push"), CurrentVerdict::RuleWired);

    // R8.15: a no-literal reason on an item no trial decided changes nothing.
    seed_raw(
        &db,
        &Item {
            id: "undecided-x".to_string(),
            kind: Kind::Rule,
            text: "A fixture rule that was never tried.".to_string(),
            bindings: vec![Binding::Always],
            severity: Some(Severity::Costly),
            project: Some("demo".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it turns out to have been tried".to_string()),
            check: None,
        },
    );
    let reply = mcp.call("revise", json!({"id": "undecided-x", "tags": ["no-literal:a judgement with no text to catch at all"]}));
    println!("R8.15: {reply}");
    assert!(reply.starts_with("revised") && reply.contains("teeth: undecided - it has never been tried"), "{reply}");
    assert!(matches!(verdict(&db, "undecided-x"), CurrentVerdict::Undecided { .. }));
}

/// R8.16 / G8.9: a writer may not set a note's label; a revise hanging a
/// check that bites moves the note onto the rule track.
#[test]
fn r8_16_and_g8_9_a_note_moves_to_the_rule_track_only_through_the_trial() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("n1", "Never run `sshpass` here; use keys.", Some("demo"));
    args["severity"] = json!("costly");
    args["always"] = json!(true);
    owners_go(&db, tmp.path(), &mut args);
    let reply = mcp.call("remember", args);
    println!("G8.9 first: {reply}");
    let reply = mcp.call("revise", json!({"id": "n1", "tags": ["teeth:proven-guard"]}));
    assert!(reply.starts_with("invalid 'tags': 'teeth:proven-guard' starts with 'teeth:'"), "{reply}");

    let reply = mcp.call("revise", json!({"id": "n1", "check_kind": "forbidden", "check_literals": ["sshpass"]}));
    println!("G8.9: {reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(get(&mut mcp, "n1").tags.contains(&"teeth:wired-not-proven".to_string()));
}

/// R8.18 (Z2 b): a contains literal present twice - the forbidden attempt
/// removes BOTH occurrences and is refused, so a working tooth is never
/// judged toothless.
#[test]
fn r8_18_the_forbidden_attempt_removes_every_occurrence() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["beta"]);
    let beta = checkout(tmp.path(), "beta", &[("NOTES.md", "keep me\nsecond line keep me\nplain line\n")], true);
    register(&db, "beta", &beta);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("twice", "NOTES.md must keep the line `keep me`.", Some("beta"));
    args["targets"] = json!([{ "kind": "path", "value": "NOTES.md" }]);
    args["check_kind"] = json!("contains");
    args["check_path"] = json!("NOTES.md");
    args["check_literal"] = json!("keep me");
    let reply = mcp.call("remember", args);
    println!("R8.18: {reply}");
    assert!(reply.contains("tried an Edit removing 'keep me' (refused)"), "{reply}");
    assert!(reply.contains("the file without line 3 (let through)"), "{reply}");
}

/// G8.11 (R7): a refused write, then the write that hangs the named tooth -
/// the item's own head chain holds only the stored write; the refusal is on
/// the log, head-neutral.
#[test]
fn g8_11_a_refused_write_is_head_neutral() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("refused-then-hung", "Never force-push: `git push --force` rewrites shared history.", Some("demo")));
    args["targets"] = command_target("git push");
    assert!(mcp.call("remember", args.clone()).starts_with("REFUSED:"));
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    assert!(mcp.call("remember", args).starts_with("stored"));
    let events = common::events_of(&db, "refused-then-hung");
    let facts = events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::FactCreated).count();
    let refusals = events.iter().filter(|e| e.kind == thor_core::event_store::EventKind::GateRefused).count();
    assert_eq!((facts, refusals), (1, 1));
    let heads = thor_core::cas::compute_head_sets(&events);
    assert_eq!(heads["refused-then-hung"].heads.len(), 1);
    assert_eq!(verdict(&db, "refused-then-hung"), CurrentVerdict::RuleWired);
}

/// G8.12 (F12, K23): unpin of a pinned rule whose literal is partly unnamed
/// lands, undecided with the reason; a revise naming it gives the verdict.
#[test]
fn g8_12_an_old_a4_failure_never_blocks_an_unpin() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    seed_raw(
        &db,
        &Item {
            id: "pinned-old".to_string(),
            kind: Kind::Rule,
            text: "Never run `git push --force` on main.".to_string(),
            bindings: vec![Binding::Always, Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
            severity: None,
            project: Some("demo".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("A force push to main turns out harmless.".to_string()),
            check: Some(Check::Forbidden { literals: vec!["--force".to_string(), "--mirror".to_string()] }),
        },
    );
    let mut mcp = Mcp::start(&db, tmp.path());
    // The rule carries a check that holds, so only the owner's own words take it down:
    // his whole message quoted in `because`, witnessed by the hook (`serve::unpin_gate`).
    let message = "Haal pinned-old maar los, ik heb hem vervangen door een betere.";
    let transcript = tmp.path().join("owner-session.jsonl");
    std::fs::write(&transcript, format!("{}
", json!({"type": "user", "message": {"role": "user", "content": message}}))).unwrap();
    let because = format!("the owner asked for it: \"{message}\"");
    serve::prompt_record::record(&db, "", message, serve::time::now_unix());
    serve::unpin_gate::witness(
        &db,
        &json!({"tool_input": {"id": "pinned-old", "because": because}, "transcript_path": transcript}),
        serve::time::now_unix(),
    );
    let reply = mcp.call("unpin", json!({"id": "pinned-old", "because": because}));
    println!("G8.12 unpin: {reply}");
    assert!(reply.starts_with("unpinned 'pinned-old'"), "{reply}");
    assert!(reply.contains("teeth: undecided - A4: '--mirror' not named in the text"), "{reply}");
    assert!(matches!(verdict(&db, "pinned-old"), CurrentVerdict::Undecided { .. }));
    let reply = mcp.call("revise", json!({"id": "pinned-old", "text": "Never run `git push --force` or `git push --mirror` on main."}));
    println!("G8.12 named: {reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert_eq!(verdict(&db, "pinned-old"), CurrentVerdict::RuleWired);
}

/// G8.7 (DR M8): a check that refuses none of the real calls it reaches
/// says so, and the stored item is the same with and without them.
#[test]
fn g8_7_the_real_call_replay_changes_words_never_state() {
    let with_calls = {
        let tmp = tempfile::tempdir().unwrap();
        let db = store(tmp.path(), &["demo"]);
        served(&db, OTHER_SESSION, &["git push origin main", "git push origin topic"]);
        let mut mcp = Mcp::start(&db, tmp.path());
        let mut args = rule("replay", "Never run `git push --force` on main.", Some("demo"));
        args["targets"] = command_target("git push");
        args["check_kind"] = json!("forbidden");
        args["check_literals"] = json!(["--force"]);
        let reply = mcp.call("remember", args);
        assert!(reply.contains("reaches 2 whole real call(s) in the log") && reply.contains("would refuse 0"), "{reply}");
        get(&mut mcp, "replay")
    };
    let without = {
        let tmp = tempfile::tempdir().unwrap();
        let db = store(tmp.path(), &["demo"]);
        let mut mcp = Mcp::start(&db, tmp.path());
        let mut args = rule("replay", "Never run `git push --force` on main.", Some("demo"));
        args["targets"] = command_target("git push");
        args["check_kind"] = json!("forbidden");
        args["check_literals"] = json!(["--force"]);
        mcp.call("remember", args);
        get(&mut mcp, "replay")
    };
    assert_eq!(with_calls, without, "the replay changes the receipt, never the item");
}

/// G8.14 (K8(d), K19): a whole-command ban of a "never push until the owner
/// says so" rule refuses every real push; naming one in accept_refusing keeps
/// it on the rule track.
#[test]
fn g8_14_a_ban_meant_to_refuse_every_push_is_kept_by_accept_refusing() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(
        &db,
        OTHER_SESSION,
        &["git push origin main", "git push origin topic", "git push", "git push origin fix", "git push -u origin feature"],
    );
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("no-push-yet", "Never run `git push` in this repository until the owner says go.", Some("demo")));
    args["targets"] = command_target("git push");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["git push"]);
    let reply = mcp.call("remember", args.clone());
    println!("G8.14 red: {reply}");
    assert!(reply.starts_with("REFUSED:") && reply.contains("accept_refusing"), "{reply}");
    args["accept_refusing"] = json!(["git push origin main"]);
    args["because"] = json!(WHY);
    let reply = mcp.call("remember", args);
    println!("G8.14: {reply}");
    assert!(reply.contains("teeth: wired, not proven - a whole-command ban"), "{reply}");
    assert!(reply.contains("refusing these real calls is accepted: git push origin main"), "{reply}");
}

/// Field test 5 (D3): THOR's "Hang it" line was refused whenever the rule also
/// carried a no-literal reason tag - four of five first tries. Hanging a
/// check that refuses on a rule whose tags the call does not touch now drops
/// the reason tag itself, and the reply says so. A call that names the tags
/// and keeps the reason is still held to the contradiction.
#[test]
fn d3_hanging_a_check_drops_the_no_literal_reason_tag_by_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    seed_raw(
        &db,
        &Item {
            id: "force-old".to_string(),
            kind: Kind::Rule,
            text: "Never force-push: `git push --force` rewrites shared history.".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
            severity: Some(Severity::Costly),
            project: Some("demo".to_string()),
            tags: vec!["no-literal:force pushing leaves no fixed text in the command".to_string()],
            expires: None,
            key: None,
            falsifier: Some("A force push turns out to be harmless here.".to_string()),
            check: None,
        },
    );
    let mut mcp = Mcp::start(&db, tmp.path());

    // Naming the tags and keeping the reason is still the contradiction.
    let reply = mcp.call(
        "revise",
        json!({"id": "force-old", "check_kind": "forbidden", "check_literals": ["--force"],
               "tags": ["no-literal:force pushing leaves no fixed text in the command"]}),
    );
    assert!(reply.starts_with("REFUSED:") && reply.contains("AND the tag"), "{reply}");

    // The call THOR's own "Hang it" line names: no tags in it.
    let reply = mcp.call("revise", json!({"id": "force-old", "check_kind": "forbidden", "check_literals": ["--force"]}));
    println!("D3: {reply}");
    assert!(reply.starts_with("revised 'force-old'"), "{reply}");
    assert!(reply.contains("dropped the tag 'no-literal:force pushing leaves no fixed text in the command'"), "{reply}");
    let item = get(&mut mcp, "force-old");
    assert!(!item.tags.iter().any(|t| t.starts_with("no-literal:")), "{:?}", item.tags);
    assert!(item.check.is_some());
}

/// A revise never wires a tooth THOR built from the new text: a command-bound
/// rule whose text names a flag as advice ("install --uninstall, then install
/// again") is refused with the check named and the exact call to hang it, and
/// nothing is stored. An explicit check_kind still wires; a check the rule
/// already carried is kept by a text revise; remember answers the same way.
#[test]
fn a_revise_never_wires_a_derived_tooth_silently() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let advice = "Bij een dubbele hook: install --uninstall, dan opnieuw install.";

    // remember with the same text: refused, the check named.
    let mut fresh = rule("hook-advice", "Install the hook once per machine.", Some("demo"));
    fresh["targets"] = command_target("install");
    assert!(mcp.call("remember", fresh.clone()).contains("teeth: note"));
    let mut direct = fresh.clone();
    direct["id"] = json!("hook-direct");
    direct["text"] = json!(advice);
    let reply = mcp.call("remember", direct);
    assert!(reply.starts_with("REFUSED: THOR built a tooth from your own text and it bites"), "{reply}");

    // revise of the note: not wired, the reply names the check, nothing stored.
    let reply = mcp.call("revise", json!({"id": "hook-advice", "text": advice}));
    println!("revise advice: {reply}");
    assert!(reply.starts_with("REFUSED: THOR built a tooth from your own text and it bites"), "{reply}");
    assert!(reply.contains("Hang it: check_kind forbidden, check_literals ['--uninstall']"), "{reply}");
    let item = get(&mut mcp, "hook-advice");
    assert!(item.check.is_none() && item.text == "Install the hook once per machine.", "{item:?}");

    // An explicit check_kind still wires.
    let reply = mcp.call(
        "revise",
        json!({"id": "hook-advice", "text": advice, "check_kind": "forbidden", "check_literals": ["--uninstall"]}),
    );
    assert!(reply.starts_with("revised 'hook-advice'") && reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(get(&mut mcp, "hook-advice").check.is_some());

    // An existing check is kept by a later text revise.
    let reply = mcp.call(
        "revise",
        json!({"id": "hook-advice", "text": "Bij een dubbele hook: install --uninstall, dan opnieuw install. Nooit ook install --uninstall tweemaal."}),
    );
    assert!(reply.starts_with("revised 'hook-advice'"), "{reply}");
    assert_eq!(
        get(&mut mcp, "hook-advice").check,
        Some(Check::Forbidden { literals: vec!["--uninstall".to_string()] })
    );
}
