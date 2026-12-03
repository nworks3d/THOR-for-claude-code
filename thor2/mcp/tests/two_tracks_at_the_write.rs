//! Every Rule/Orientation write goes through THOR's trial (the two
//! tracks), end to end through the real compiled `mcp` binary - the door an
//! assistant uses. One test per probe of the step: each red is tried and
//! each green beside it, so none of them can only come out one way.
//!
//! RULE: the check bites (its forbidden form refused, every clean form let
//! through) and is stored, labelled `teeth:wired-not-proven` (or proven).
//! NOTE: no tooth holds; stored with no check and `teeth:note`.
//! REFUSED: nothing written on the item, the reply names the one fix, and one
//! `GateRefused` by `teeth-write` is recorded.

mod common;
mod two_tracks_support;

use common::*;
use model::store::CurrentVerdict;
use serde_json::json;
use two_tracks_support::*;

/// A server started in alpha tries a beta rule against BETA's
/// registered working copy, never its own folder: refused while NOTES.md in
/// beta lacks the literal (naming beta's root), proven once it holds it at
/// HEAD there.
#[test]
fn a_rule_is_tried_in_its_own_projects_registered_checkout() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["alpha", "beta"]);
    let alpha = checkout(tmp.path(), "alpha", &[("NOTES.md", "keep me\n")], true);
    let beta = checkout(tmp.path(), "beta", &[("NOTES.md", "nothing here yet\n")], true);
    register(&db, "alpha", &alpha);
    register(&db, "beta", &beta);
    let mut mcp = Mcp::start(&db, &alpha);
    let mut args = heavy(rule("co-rule", "NOTES.md must keep the line `keep me`.", Some("beta")));
    args["targets"] = json!([{ "kind": "path", "value": "NOTES.md" }]);
    args["check_kind"] = json!("contains");
    args["check_path"] = json!("NOTES.md");
    args["check_literal"] = json!("keep me");

    let reply = mcp.call("remember", args.clone());
    println!("{reply}");
    let beta_shown = beta.display().to_string();
    assert!(reply.starts_with("REFUSED:"), "{reply}");
    assert!(reply.contains(&format!("your check is false in {beta_shown} right now: NOTES.md does not contain 'keep me'")), "{reply}");
    assert!(common::events_of(&db, "co-rule").iter().all(|e| e.kind == thor_core::event_store::EventKind::GateRefused));

    std::fs::write(beta.join("NOTES.md"), "keep me\nsecond line keep me\nplain line\n").unwrap();
    commit_all(&beta);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(reply.starts_with("stored 'co-rule'"), "{reply}");
    assert!(reply.contains("teeth: proven guard - NOTES.md in the working copy registered for beta"), "{reply}");
    assert!(reply.contains(&beta_shown), "{reply}");
    assert_eq!(verdict(&db, "co-rule"), CurrentVerdict::RuleProven);
}

/// A light rule with NO check whose text composes a command
/// with a flag is refused naming the tooth THOR built from its own words;
/// the same rule hanging that tooth is stored wired, with the forms tried
/// and the real calls replayed. A light rule with nothing to build from is a
/// note.
#[test]
fn a_checkless_rule_whose_text_composes_a_tooth_is_refused_and_hanging_it_lands() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git push origin main", "git push origin topic", "git push"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("a1-light", "Never run `git push --force` on main.", Some("demo"));
    args["targets"] = command_target("git push");
    let reply = mcp.call("remember", args.clone());
    println!("{reply}");
    assert!(reply.starts_with("REFUSED: THOR built a tooth from your own text and it bites"), "{reply}");
    assert!(reply.contains("forbidden '--force' on 'git push'"), "{reply}");
    assert!(reply.contains("check_kind forbidden, check_literals ['--force']"), "{reply}");
    let refusals = common::events_of(&db, "a1-light");
    assert_eq!(refusals.len(), 1, "one refused-write record, nothing else");
    assert_eq!(refusals[0].actor, "teeth-write");
    assert!(!mcp.call("get", json!({"id": "a1-light"})).contains("\"id\""), "the item does not exist");

    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(reply.starts_with("stored 'a1-light'"), "{reply}");
    assert!(reply.contains("teeth: wired, not proven - tried git push --force (refused), git push (let through)"), "{reply}");
    assert!(reply.contains("reaches 3 whole real call(s) in the log"), "{reply}");
    assert!(reply.contains("would refuse 0"), "{reply}");
    assert!(get(&mut mcp, "a1-light").tags.contains(&"teeth:wired-not-proven".to_string()));

    let mut light = rule("subjects-short", "Keep commit subjects under 60 characters.", Some("demo"));
    light["moments"] = json!(["commit"]);
    let reply = mcp.call("remember", light);
    assert!(
        reply.contains(
            "teeth: note - nothing in the text or anchors to build a tooth from (no flag, quoted call, backtick span or path)"
        ),
        "{reply}"
    );
    let note = get(&mut mcp, "subjects-short");
    assert_eq!(note.tags, vec!["teeth:note".to_string()]);
    assert!(note.check.is_none());
}

/// A file check whose project has no registered working copy.
/// From inside that project's checkout the write is refused naming the one
/// command to run there; from another project it is a note with the check
/// pending.
#[test]
fn an_unregistered_projects_file_check_is_refused_inside_it_and_a_note_elsewhere() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["alpha", "gamma"]);
    let gamma = checkout(tmp.path(), "gamma", &[("README.md", "the marker-x1\n")], false);
    let alpha = checkout(tmp.path(), "alpha", &[], false);
    let mut args = heavy(rule("gamma-rule", "README.md must keep the marker-x1 line.", Some("gamma")));
    args["targets"] = json!([{ "kind": "path", "value": "README.md" }]);
    args["check_kind"] = json!("contains");
    args["check_path"] = json!("README.md");
    args["check_literal"] = json!("marker-x1");

    let mut inside = Mcp::start(&db, &gamma);
    let reply = inside.call("remember", args.clone());
    println!("inside: {reply}");
    // The product names the installer of the OS it runs on: install.exe on Windows, install elsewhere.
    let installer = if cfg!(windows) { "install.exe" } else { "install" };
    let expected = format!(
        "REFUSED: THOR cannot try this file check: 'gamma' has no registered working copy. Run this from inside the checkout: {installer} --register-root --db \""
    );
    assert!(reply.starts_with(&expected), "{reply}");
    assert!(reply.contains("then write this again"), "{reply}");
    drop(inside);

    let mut elsewhere = Mcp::start(&db, &alpha);
    let reply = elsewhere.call("remember", args);
    println!("elsewhere: {reply}");
    assert!(reply.starts_with("stored 'gamma-rule'"), "{reply}");
    assert!(
        reply.contains("teeth: note - this file check could not be tried here because 'gamma' has no registered working copy on this machine; THOR tries it again"),
        "{reply}"
    );
    let item = get(&mut elsewhere, "gamma-rule");
    assert!(item.check.is_none());
    assert!(item.tags.contains(&"teeth:note".to_string()));
}

/// A writer's check that bites but would refuse
/// more than half of at least five real calls it reaches is refused, listing
/// them and the two ways on; `accept_refusing` naming one of them keeps it, and a
/// made-up call is refused.
#[test]
fn a_check_refusing_most_real_calls_needs_the_writer_and_accept_refusing_keeps_it() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let calls = [
        "git push origin main",
        "git push origin topic",
        "git push origin fix-1",
        "git push origin fix-2",
        "git push origin release",
        "git push origin docs",
    ];
    served(&db, OTHER_SESSION, &calls);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("force-origin", "Never force-push to origin: `git push --force` rewrites shared history.", Some("demo")));
    args["targets"] = command_target("git push");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["origin"]);
    let reply = mcp.call("remember", args.clone());
    println!("{reply}");
    assert!(reply.starts_with("REFUSED: your check would refuse 6 of the 6 real calls it reaches in the log"), "{reply}");
    assert!(reply.lines().next().unwrap().matches("'git push origin ").count() == 5 && reply.contains("and 1 more") && reply.contains("accept_refusing"), "{reply}");
    assert!(reply.contains("narrow the check"), "{reply}");
    // The narrower tooth THOR built from the text is named with it.
    assert!(reply.contains("forbidden '--force' on 'git push' refuses 'git push --force'"), "{reply}");
    assert!(reply.contains("Hang it: check_kind forbidden, check_literals ['--force']"), "{reply}");

    args["accept_refusing"] = json!(["git push origin made-up"]);
    args["because"] = json!(WHY);
    let reply = mcp.call("remember", args.clone());
    assert!(reply.starts_with("REFUSED:") && reply.contains("which is not one of the listed calls"), "{reply}");

    args["accept_refusing"] = json!(["git push origin main"]);
    let reply = mcp.call("remember", args.clone());
    println!("accepted: {reply}");
    assert!(reply.starts_with("stored 'force-origin'"), "{reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(reply.contains("refusing these real calls is accepted: git push origin main"), "{reply}");

    // one real call is no majority (it takes at least five) - the
    // check is stored and the call it would refuse is listed, never hidden.
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git push origin main"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    args.as_object_mut().unwrap().remove("accept_refusing");
    let reply = mcp.call("remember", args);
    println!("one call: {reply}");
    assert!(reply.starts_with("stored 'force-origin'") && reply.contains("would refuse 1, e.g. 'git push origin main'"), "{reply}");
}

/// With only ordinary calls in the log, forbidden '--force'
/// bites and lets them through (wired); a writer's check that reaches
/// nothing, on a rule whose text builds nothing, is dropped into a note that
/// quotes it and the form that failed.
#[test]
fn a_biting_check_is_wired_and_a_check_that_reaches_nothing_becomes_a_note() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git push origin main"]);
    let readme = checkout(tmp.path(), "demo", &[("README.md", "hello\n")], true);
    register(&db, "demo", &readme);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("force-push", "Never force-push to origin: `git push --force` rewrites shared history.", Some("demo")));
    args["targets"] = command_target("git push");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");

    let mut reach = rule("readme-marker", "Keep the readme free of the marker-x1 line.", Some("demo"));
    reach["always"] = json!(true);
    owners_go(&db, tmp.path(), &mut reach);
    reach["check_kind"] = json!("absent");
    reach["check_path"] = json!("README.md");
    reach["check_literal"] = json!("marker-x1");
    let reply = mcp.call("remember", reach);
    println!("note: {reply}");
    assert!(reply.starts_with("stored 'readme-marker'"), "{reply}");
    assert!(reply.contains("teeth: note - your check (absent 'marker-x1' in README.md) was not stored"), "{reply}");
    assert!(get(&mut mcp, "readme-marker").check.is_none());
}

/// A collapsed check is a whole-command ban, stored wired with
/// the cleaner anchor as advice; the retired anchor-collapsed label is never
/// written.
#[test]
fn a_collapsed_check_is_stored_as_a_whole_command_ban() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("ban", "Never run `git push --force` here.", Some("demo")));
    args["targets"] = command_target("git push --force");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["--force"]);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(
        reply.contains(
            "teeth: wired, not proven - a whole-command ban: refuses 'git push --force x' (refused), lets 'echo git push --force', 'git --version' and 'git push' through. Advice: bind to 'git push' with the literal '--force' - THOR tried exactly that and it bites"
        ),
        "{reply}"
    );
    let item = get(&mut mcp, "ban");
    assert!(item.tags.contains(&"teeth:wired-not-proven".to_string()) && !item.tags.iter().any(|t| t == "teeth:anchor-collapsed"));
}

/// A check whose literal the text never
/// names is refused with the sentence; named, it is wired - a glyph named by
/// its code point.
#[test]
fn a_literal_must_be_named_in_the_rules_own_text() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("diskpart", "Never repartition the data disk.", Some("demo")));
    args["targets"] = command_target("diskpart");
    args["check_kind"] = json!("forbidden");
    args["check_literals"] = json!(["zqxj-never-typed"]);
    let reply = mcp.call("remember", args.clone());
    assert!(
        reply.starts_with(
            "REFUSED: this check's literal 'zqxj-never-typed' is not named anywhere in the rule's own text - a rule's tooth has to say in its own words what it refuses"
        ),
        "{reply}"
    );
    assert!(reply.contains("put it in the text, or drop the check"), "{reply}");

    args["text"] = json!("Never run `diskpart clean` on the data disk.");
    args["check_literals"] = json!(["clean"]);
    let reply = mcp.call("remember", args);
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");

    let mut dash = rule("no-em-dash", "Never write an em dash (U+2014) into any file.", Some("demo"));
    dash["always"] = json!(true);
    owners_go(&db, tmp.path(), &mut dash);
    dash["check_kind"] = json!("forbidden");
    dash["check_literals"] = json!(["\u{2014}"]);
    let reply = mcp.call("remember", dash);
    println!("glyph: {reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
    assert!(reply.contains("writing 'U+2014' into a file (refused)") && reply.contains("writing an empty file (let through)"), "{reply}");
}

/// A heavy rule with no check and a
/// no-literal reason, whose text composes the force-push tooth, is refused
/// naming it and both exits; bound only to a moment, the refusal also names
/// the command binding to add; a "legitimate call" that is THOR's own
/// forbidden form is refused as a dispute.
#[test]
fn a_tooth_built_from_the_text_forces_and_a_reason_no_longer_stands_in() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git push origin main"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = heavy(rule("force-reason", "Never force-push: `git push --force` rewrites shared history.", Some("demo")));
    args["targets"] = command_target("git push");
    args["tags"] = json!(["no-literal:force pushing leaves no fixed text in the command"]);
    let reply = mcp.call("remember", args.clone());
    println!("{reply}");
    assert!(reply.starts_with("REFUSED: THOR built a tooth from your own text and it bites: forbidden '--force' on 'git push' refuses 'git push --force'"), "{reply}");
    assert!(reply.contains("Hang it: check_kind forbidden, check_literals ['--force']"), "{reply}");
    assert!(reply.contains("legitimate_calls: ['git push --force <the rest of the real call>']"), "{reply}");
    assert!(reply.contains("A no-literal reason no longer stands in for a tooth that works."), "{reply}");

    let mut moment = heavy(rule("force-moment", "Never force-push: `git push --force` rewrites shared history.", Some("demo")));
    moment["moments"] = json!(["push"]);
    let reply = mcp.call("remember", moment);
    println!("{reply}");
    assert!(reply.starts_with("REFUSED:") && reply.contains("and bind it to the command 'git push'"), "{reply}");

    args["legitimate_calls"] = json!(["git push --force"]);
    args["because"] = json!(WHY);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(reply.contains("'git push --force' is the forbidden form THOR built itself, not a legitimate call"), "{reply}");
}

/// A valid dispute neutralises the tooth it names, and a rule
/// whose every forcing tooth is disputed is stored as a note by dispute,
/// listed for the owner. This text composes THREE teeth - forbidden
/// 'list-heads' on 'git bundle', and both polarities of '--mirror' on the
/// command it recommends, `git clone` (derive (b), proposing that binding) -
/// so each needs its own real legitimate call (or one of them is hung). A
/// dispute of one leaves the others forcing. A flag only in prose, away from
/// the anchor, derives nothing.
#[test]
fn a_valid_dispute_is_a_note_by_dispute_and_prose_derives_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("bundle", "Prove a bundle with `git clone --mirror` plus fsck, never with `git bundle list-heads`.", Some("demo"));
    args["targets"] = command_target("git bundle");
    let reply = mcp.call("remember", args.clone());
    println!("red: {reply}");
    assert!(reply.starts_with("REFUSED:") && reply.contains("forbidden 'list-heads' on 'git bundle'"), "{reply}");
    assert!(reply.contains("forbidden '--mirror' on 'git clone'") && reply.contains("requires '--mirror' after 'git clone' on 'git clone'"), "{reply}");
    assert!(reply.contains("Both polarities bite on the same fragment"), "{reply}");

    args["legitimate_calls"] = json!(["git bundle list-heads backup.bundle"]);
    args["because"] = json!(WHY);
    let reply = mcp.call("remember", args.clone());
    println!("one dispute: {reply}");
    assert!(reply.starts_with("REFUSED:") && !reply.contains("'list-heads' on 'git bundle' refuses"), "the disputed tooth is gone: {reply}");

    args["legitimate_calls"] = json!(["git bundle list-heads backup.bundle", "git clone --mirror origin.git backup.git", "git clone origin.git work"]);
    let reply = mcp.call("remember", args);
    println!("{reply}");
    assert!(reply.starts_with("stored 'bundle'"), "{reply}");
    assert!(
        reply.contains("teeth: note by dispute - a tooth THOR built bites, and you named 'git bundle list-heads backup.bundle'"),
        "{reply}"
    );
    assert!(reply.contains("doctor lists this for the owner"), "{reply}");
    assert!(get(&mut mcp, "bundle").check.is_none());

    let mut prose = rule("encoding", "Pass -Encoding when a script writes a file; cscript does the rest.", Some("demo"));
    prose["targets"] = command_target("cscript");
    let reply = mcp.call("remember", prose);
    println!("prose: {reply}");
    assert!(reply.starts_with("stored 'encoding'") && reply.contains("teeth: note"), "{reply}");
}

/// A requires check that refuses the
/// listing forms is not stored, and the refusal says so first. The text
/// RECOMMENDS `git tag -a`, and the teeth it composes forbid it:
/// so the rule is refused with the tooth and both exits - here the writer
/// names the real call that carries it, and it is stored as a note by
/// dispute. An inner trigger that passes every listing form stays wired.
#[test]
fn a_check_refusing_a_listing_form_is_never_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store(tmp.path(), &["demo"]);
    served(&db, OTHER_SESSION, &["git tag -l \"backup-checkpoint*\""]);
    let mut mcp = Mcp::start(&db, tmp.path());
    let mut args = rule("tag-annotated", "Tag every release annotated: `git tag -a v1 -m msg`.", Some("demo"));
    args["targets"] = command_target("git tag");
    args["check_kind"] = json!("requires");
    args["check_literals"] = json!(["git tag", "-a"]);
    let reply = mcp.call("remember", args.clone());
    println!("{reply}");
    assert!(
        reply.starts_with("REFUSED: Your check (requires '-a' after 'git tag' on 'git tag') was not stored: it refuses 'git tag' and 'git tag -l' and 'git tag --list', which a check must let through."),
        "{reply}"
    );
    assert!(reply.contains("forbidden '-a v1' on 'git tag'") && reply.contains("legitimate_calls"), "{reply}");
    assert!(reply.contains("would refuse 1, e.g. 'git tag -l \"backup-checkpoint*\"'"), "the replay line: {reply}");

    args["legitimate_calls"] = json!(["git tag -a v1 -m release"]);
    args["because"] = json!(WHY);
    let reply = mcp.call("remember", args);
    println!("disputed: {reply}");
    assert!(reply.starts_with("stored 'tag-annotated'") && reply.contains("teeth: note by dispute"), "{reply}");
    assert!(get(&mut mcp, "tag-annotated").check.is_none(), "the listing-refusing check is never stored");

    let mut inner = rule("dev-compose", "On the dev host, `ssh -p my-dev` always runs compose.dev.yml.", Some("demo"));
    inner["targets"] = command_target("ssh");
    inner["check_kind"] = json!("requires");
    inner["check_literals"] = json!(["-p my-dev", "compose.dev.yml"]);
    let reply = mcp.call("remember", inner);
    println!("inner: {reply}");
    assert!(reply.contains("teeth: wired, not proven"), "{reply}");
}
