//! The three hard guards that read only the TEXT of a call - the requires
//! guard, the command guard and the always-forbidden content guard - refuse
//! only for rules that apply to the session's own project, end to end
//! through the real compiled `serve hook` binary.
//!
//! A rule written for one repository ("a pip install of the fork must carry
//! --no-deps", scoped to that repository) must not refuse a plain `pip install`
//! in a different repository. Nothing in a command's text says which checkout it
//! belongs to, so the guards judge a call under the project it runs in. A false
//! block is the most expensive outcome this system has, so these tests pin both
//! halves: another project's rule stays silent, and the rule still refuses inside
//! its own project - and a global rule refuses everywhere.
//!
//! Each test sends at least one call through the compiled `serve hook`. Where a
//! test only varies the spelling of a command, the other spellings are judged by
//! `serve::guard_verdict::pre_tool` on the same store, which is what the hook calls.

mod common;
#[path = "common/rules.rs"]
mod rules;
#[path = "common/checkout.rs"]
mod checkout;
use checkout::marker_checkout as checkout;
#[path = "common/register.rs"]
mod register;
#[path = "common/named.rs"]
mod named;
use named::named;
#[path = "common/hook.rs"]
mod hook;
use hook::run_hook;

use model::item::{Binding, Check, Item, Severity, TargetKind};
use std::path::{Path, PathBuf};

fn blocked(out: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(out.trim()).ok().and_then(|v| v.get("decision").cloned())
        == Some(serde_json::json!("block"))
}

fn bash(session: &str, cwd: &Path, command: &str) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session,
        "cwd": cwd.to_string_lossy(),
        "tool_name": "Bash",
        "tool_input": {"command": command},
    })
    .to_string()
}

fn write_file(session: &str, cwd: &Path, file: &str, content: &str) -> String {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session,
        "cwd": cwd.to_string_lossy(),
        "tool_name": "Write",
        "tool_input": {"file_path": cwd.join(file).to_string_lossy(), "content": content},
    })
    .to_string()
}

fn rule(id: &str, project: Option<&str>, bindings: Vec<Binding>, check: Check) -> Item {
    Item {
        bindings,
        severity: Some(Severity::Costly),
        project: project.map(str::to_string),
        falsifier: Some("the guard turns out to refuse nothing in its own project".to_string()),
        check: Some(check),
        ..rules::rule_item(id, &format!("probe rule {id} for the project scope of the hard guards"))
    }
}

fn command(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn store_with(dir: &Path, items: &[Item]) -> PathBuf {
    let db = dir.join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
    for item in items {
        model::store::declare(&mut store, "s", "l", "a", &named(item)).unwrap_or_else(|e| panic!("{}: {e}", item.id));
    }
    db
}

fn gate_refusals(db: &Path, id: &str) -> usize {
    let store = thor_core::event_store::EventStore::open_existing(db).unwrap();
    store
        .get_events_by_entity(id)
        .unwrap()
        .iter()
        .filter(|e| e.kind == thor_core::event_store::EventKind::GateRefused)
        .count()
}

#[test]
fn a_requires_rule_from_another_project_never_refuses_an_ordinary_call_here() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "fork-install-needs-no-deps",
            Some("printer-project"),
            vec![command("pip")],
            Check::Requires { when: "pip".to_string(), required: vec!["--no-deps".to_string()], exempt: Vec::new() },
        )],
    );
    let elsewhere = checkout(tmp.path(), "memory-project");
    let out = run_hook(&db, &bash("s1", &elsewhere, "pip install trimesh"));
    assert!(!blocked(&out), "another project's requires rule must not refuse a plain pip install here: {out}");
    assert_eq!(gate_refusals(&db, "fork-install-needs-no-deps"), 0, "nothing was refused, so nothing is recorded");
}

#[test]
fn a_requires_rule_still_refuses_inside_its_own_project_and_the_refusal_is_recorded() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "fork-install-needs-no-deps",
            Some("printer-project"),
            vec![command("pip")],
            Check::Requires { when: "pip".to_string(), required: vec!["--no-deps".to_string()], exempt: Vec::new() },
        )],
    );
    let home = checkout(tmp.path(), "printer-project");
    let out = run_hook(&db, &bash("s1", &home, "pip install ./fork"));
    assert!(blocked(&out), "the rule must still refuse inside its own project: {out}");
    assert_eq!(gate_refusals(&db, "fork-install-needs-no-deps"), 1, "a requires refusal must leave a record in the log");
    let out = run_hook(&db, &bash("s1", &home, "pip install ./fork --no-deps"));
    assert!(!blocked(&out), "the satisfied form must pass: {out}");
}

#[test]
fn a_forbidden_command_rule_from_another_project_never_refuses_here() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "fork-never-force-pushed",
            Some("printer-project"),
            vec![command("git push")],
            Check::Forbidden { literals: vec!["--force".to_string()] },
        )],
    );
    let elsewhere = checkout(tmp.path(), "memory-project");
    let out = run_hook(&db, &bash("s1", &elsewhere, "git push --force origin topic"));
    assert!(!blocked(&out), "another project's forbidden rule must not refuse here: {out}");
    let home = checkout(tmp.path(), "printer-project");
    let out = run_hook(&db, &bash("s1", &home, "git push --force origin main"));
    assert!(blocked(&out), "the rule must still refuse inside its own project: {out}");
}

#[test]
fn a_global_forbidden_command_rule_still_refuses_in_every_project() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "never-make-a-repo-public",
            None,
            vec![command("gh repo edit")],
            Check::Forbidden { literals: vec!["--visibility public".to_string()] },
        )],
    );
    for project in ["memory-project", "printer-project"] {
        let cwd = checkout(tmp.path(), project);
        let out = run_hook(&db, &bash("s1", &cwd, "gh repo edit acme/x --visibility public"));
        assert!(blocked(&out), "a global rule must refuse in {project}: {out}");
    }
}

// ------------------------------------------------ a session that drifts
//
// The guards use the session's project (`project::session_project`) - the
// folder's own, else the project the session last worked in. One `cd` into a
// folder of no project therefore never switches off a guard of the project the
// session was working in.
// These tests cover the guards that read only the text of a call; the
// path-anchored half (the root after a drift is the project's registered
// checkout, `project::guard_root`) is
// `absent_check_guard.rs::a_session_that_drifted_out_of_its_project_keeps_its_file_guards`.

const SESSION: &str = "5f0c3a2e-8d41-4b7a-9e0f-2c6d8b1a7e53";

/// The work clock stamps whole seconds, so two projects touched in the same
/// second tie. Moves every stamp already on disk ten seconds back, so the next
/// project the session touches is the newest one without waiting for the clock.
fn age_the_work_clock(db: &Path) {
    let mut state = serve::usefulness::read_eval_debt_state(db);
    for project in state.values_mut() {
        for session in project.sessions.values_mut() {
            session.last_event_unix = session.last_event_unix.map(|at| at - 10);
        }
    }
    std::fs::write(serve::usefulness::eval_debt_state_path(db), serde_json::to_string(&state).unwrap()).unwrap();
}

/// What `serve::guard_verdict::pre_tool` says about a Bash `command` run from `cwd` in
/// `session`: the refusal's reason, or `None` when it lets the call through. It resolves
/// the project and the root the way the hook does, and records nothing.
fn judged(db: &Path, session: &str, cwd: &Path, command: &str) -> Option<String> {
    let store = thor_core::event_store::EventStore::open_read_only(db).unwrap();
    let folder = serve::project::resolve_project(cwd);
    let project = serve::project::session_project(db, session, Some(cwd));
    let root = serve::project::guard_root(&store, Some(cwd), folder.as_deref(), project.as_deref());
    let input = serde_json::json!({ "command": command });
    serve::guard_verdict::pre_tool(&store, "Bash", Some(&input), project.as_deref(), root.as_deref(), Some(cwd), None)
        .verdict
        .map(|verdict| verdict.reason)
}

fn two_projects_with_push_rules(dir: &Path) -> PathBuf {
    store_with(
        dir,
        &[
            rule(
                "alpha-never-pushes",
                Some("alpha"),
                vec![command("git push")],
                Check::Forbidden { literals: vec!["git push".to_string()] },
            ),
            rule(
                "beta-never-force-pushes",
                Some("beta"),
                vec![command("git push")],
                Check::Forbidden { literals: vec!["--force".to_string()] },
            ),
            rule(
                "never-make-a-repo-public",
                None,
                vec![command("gh repo edit")],
                Check::Forbidden { literals: vec!["--visibility public".to_string()] },
            ),
        ],
    )
}

fn reason(out: &str) -> String {
    serde_json::from_str::<serde_json::Value>(out.trim()).unwrap_or_default()["reason"].as_str().unwrap_or("").to_string()
}

#[test]
fn a_session_that_drifted_out_of_its_project_keeps_its_guards() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = checkout(tmp.path(), "alpha");
    let beta = checkout(tmp.path(), "beta");
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();

    assert!(!blocked(&run_hook(&db, &bash(SESSION, &alpha, "git status"))));
    let out = run_hook(&db, &bash(SESSION, &scratch, "git push origin main"));
    assert!(blocked(&out), "a cd into a folder of no project must keep alpha's guards: {out}");
    assert!(reason(&out).contains("alpha-never-pushes"), "{out}");
    assert_eq!(gate_refusals(&db, "alpha-never-pushes"), 1, "the refusal is recorded like any other");

    // A folder of ANOTHER project is judged under that project's rules.
    age_the_work_clock(&db);
    let out = run_hook(&db, &bash(SESSION, &beta, "git push origin main"));
    assert!(!blocked(&out), "alpha's rule must not follow the session into beta: {out}");
    let out = run_hook(&db, &bash(SESSION, &beta, "git push --force origin main"));
    assert!(blocked(&out) && reason(&out).contains("beta-never-force-pushes"), "beta's own rule applies there: {out}");

    // Drifting out of beta keeps beta's rules, not alpha's.
    let out = run_hook(&db, &bash(SESSION, &scratch, "git push origin main"));
    assert!(!blocked(&out), "the session last worked in beta: {out}");
    let out = run_hook(&db, &bash(SESSION, &scratch, "git push --force origin main"));
    assert!(blocked(&out) && reason(&out).contains("beta-never-force-pushes"), "{out}");

    // Back to alpha well inside the work clock's one-minute write throttle:
    // the switch back is on disk at once, so drifting out keeps alpha again.
    age_the_work_clock(&db);
    assert!(blocked(&run_hook(&db, &bash(SESSION, &alpha, "git push origin main"))));
    let out = run_hook(&db, &bash(SESSION, &scratch, "git push origin main"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "back in alpha, then out again: {out}");

    // A global rule applies wherever the session stands.
    let out = run_hook(&db, &bash(SESSION, &scratch, "gh repo edit acme/x --visibility public"));
    assert!(blocked(&out) && reason(&out).contains("never-make-a-repo-public"), "{out}");
}

#[test]
fn a_session_that_never_had_a_project_gets_only_global_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = checkout(tmp.path(), "alpha");
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();

    // Another session worked in alpha; this one never did.
    assert!(!blocked(&run_hook(&db, &bash(SESSION, &alpha, "git status"))));
    let other = "0d9e7a61-3b2c-4f58-a1e4-7c5b9d2f8a06";
    let out = run_hook(&db, &bash(other, &scratch, "git push origin main"));
    assert!(!blocked(&out), "a session with no project never gets alpha's rules: {out}");
    let out = run_hook(&db, &bash(other, &scratch, "git push --force origin main"));
    assert!(!blocked(&out), "nor beta's: {out}");
    let out = run_hook(&db, &bash(other, &scratch, "gh repo edit acme/x --visibility public"));
    assert!(blocked(&out), "a global rule still refuses: {out}");
    assert_eq!(gate_refusals(&db, "alpha-never-pushes"), 0);
}

#[test]
fn an_always_forbidden_text_from_another_project_never_refuses_a_write_here() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "no-customer-code-in-files",
            Some("shop-project"),
            vec![Binding::Always],
            Check::Forbidden { literals: vec!["CUST-SECRET-42".to_string()] },
        )],
    );
    let elsewhere = checkout(tmp.path(), "memory-project");
    let out = run_hook(&db, &write_file("s1", &elsewhere, "notes.md", "a test fixture: CUST-SECRET-42\n"));
    assert!(!blocked(&out), "another project's forbidden text must not refuse a write here: {out}");
    let home = checkout(tmp.path(), "shop-project");
    let out = run_hook(&db, &write_file("s1", &home, "notes.md", "a note: CUST-SECRET-42\n"));
    assert!(blocked(&out), "the rule must still refuse inside its own project: {out}");
}

// ------------------------------------------- each segment in its own project
//
// The text guards do not pre-filter by the session's project; each segment of a
// call is judged under the project it runs in (`guard_verdict::segment_projects`). A `cd` into another checkout the store
// knows moves the segment there, a `cd` into a folder of no known project keeps
// the session's, and a network path is never walked.

/// A checkout that also carries an (empty) `.git` folder, so `GIT_DIR` and
/// `git -C` can point at it. No git runs here.
fn repo(root: &Path, project: &str) -> PathBuf {
    let dir = checkout(root, project);
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    dir
}

#[test]
fn a_cd_into_another_checkout_is_judged_by_that_checkouts_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    repo(tmp.path(), "beta");
    // From alpha, into beta: alpha's push ban is not beta's business...
    let out = run_hook(&db, &bash("s-cd", &alpha, "cd ../beta && git push origin main"));
    assert!(!blocked(&out), "a push run in beta is judged by beta's rules: {out}");
    // ... and beta's own rule applies there.
    let out = run_hook(&db, &bash("s-cd", &alpha, "cd ../beta && git push --force origin main"));
    assert!(blocked(&out) && reason(&out).contains("beta-never-force-pushes"), "{out}");
    // The same session pushing alpha itself is still refused.
    let out = run_hook(&db, &bash("s-cd", &alpha, "cd ../beta && git -C ../alpha push"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "git -C names the folder: {out}");
    for (how, command) in [("GIT_DIR", "cd ../beta && GIT_DIR=../alpha/.git git push"), ("--git-dir", "cd ../beta && git --git-dir=../alpha/.git push")] {
        let out = judged(&db, "s-cd", &alpha, command).unwrap_or_default();
        assert!(out.contains("alpha-never-pushes"), "{how} names the folder: {out}");
    }
}

/// A folder of no project, a folder that is not there, and every folder no
/// reader can resolve all keep the session's project: none of them silences
/// alpha's push ban. (A real scratch repository, and a folder whose marker
/// names a project this store does not know, are repositories of no project
/// the memory knows: `git` acts on the repository that holds its folder, so a
/// push there is not alpha's - `a_push_in_a_repository_of_no_known_project_is_not_the_sessions`.)
#[test]
fn a_cd_into_no_project_or_a_network_path_keeps_the_sessions_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    repo(tmp.path(), "beta");
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
    for command in [
        format!("cd {} && git push origin main", text(&scratch)),
        "cd ../beta/not-there; git push origin main".to_string(),
        "cd //nas-share/docker/x && git push origin main".to_string(),
        "cd $HOME/x && git push origin main".to_string(),
        "cd ~/x && git push origin main".to_string(),
        "cd - && git push origin main".to_string(),
    ] {
        // `$HOME` and `~` are expanded from the environment of the judging process, so those
        // two go through the hook, which runs in the sandbox home.
        let out = if command.contains("$HOME") || command.contains('~') {
            reason(&run_hook(&db, &bash("s-cd", &alpha, &command)))
        } else {
            judged(&db, "s-cd", &alpha, &command).unwrap_or_default()
        };
        assert!(out.contains("alpha-never-pushes"), "{command} must keep alpha's rules: {out}");
    }
}

/// A real scratch repository (`git init` gives it a `.git`, so its folder name
/// resolves as a project nobody ever named) and a folder whose marker names a
/// project this store does not know are repositories of no project the memory
/// knows: a `git push` run there pushes that repository, not alpha.
#[test]
fn a_push_in_a_repository_of_no_known_project_is_not_the_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    repo(tmp.path(), "beta");
    let scratch_repo = tmp.path().join("scratch-repo");
    std::fs::create_dir_all(scratch_repo.join(".git")).unwrap();
    let stranger = repo(tmp.path(), "gamma");
    let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
    for folder in [&scratch_repo, &stranger] {
        let out = run_hook(&db, &bash("s-cd", &alpha, &format!("cd {} && git push origin main", text(folder))));
        assert!(!blocked(&out), "a push in {} is not alpha's: {out}", text(folder));
        let out = judged(&db, "s-cd", &alpha, &format!("git -C {} push origin main", text(folder)));
        assert!(out.is_none(), "git -C {} names that repository: {out:?}", text(folder));
    }
    let out = run_hook(&db, &bash("s-cd", &alpha, "git push origin main"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "alpha itself is still refused: {out}");
}

/// The false block still closed per segment: another
/// project's requires rule never reaches a call, whatever folder the call
/// names, unless the segment really runs in that project.
#[test]
fn the_pip_no_deps_case_still_holds_per_segment() {
    let tmp = tempfile::tempdir().unwrap();
    let db = store_with(
        tmp.path(),
        &[rule(
            "fork-install-needs-no-deps",
            Some("printer-project"),
            vec![command("pip")],
            Check::Requires { when: "pip".to_string(), required: vec!["--no-deps".to_string()], exempt: Vec::new() },
        )],
    );
    let elsewhere = checkout(tmp.path(), "memory-project");
    checkout(tmp.path(), "printer-project");
    let scratch = tmp.path().join("scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let out = run_hook(&db, &bash("s1", &elsewhere, &format!("cd {} && pip install trimesh", scratch.to_string_lossy().replace('\\', "/"))));
    assert!(!blocked(&out), "a folder of no project keeps the session's project: {out}");
    let out = run_hook(&db, &bash("s1", &elsewhere, "cd ../printer-project && pip install ./fork"));
    assert!(blocked(&out), "a segment run in the printer project owes that project's answer: {out}");
    let out = run_hook(&db, &bash("s1", &elsewhere, "cd ../printer-project && pip install ./fork --no-deps"));
    assert!(!blocked(&out), "{out}");
}

/// A `cd` the shell refuses and a `--work-tree` both leave a push in alpha: `cd ../beta extra`
/// fails with "too many arguments", and `git --work-tree=../beta rev-parse --git-dir` names
/// alpha's `.git`, so alpha's push ban refuses them.
#[test]
fn a_refused_cd_or_a_work_tree_keeps_the_sessions_rules() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    repo(tmp.path(), "beta");
    for command in [
        "cd ../beta extra; git push origin main",
        "cd -x ../beta; git push origin main",
        "git --work-tree=../beta push origin main",
        "GIT_WORK_TREE=../beta git push origin main",
    ] {
        let out = judged(&db, "s-cd", &alpha, command).unwrap_or_default();
        assert!(out.contains("alpha-never-pushes"), "{command} pushes alpha: {out}");
    }
    let out = run_hook(&db, &bash("s-cd", &alpha, "cd -P ../beta; git push origin main"));
    assert!(!blocked(&out), "a cd bash takes still moves the push into beta: {out}");
    let out = run_hook(&db, &bash("s-cd", &alpha, "cd ../beta extra; git push origin main"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "a cd the shell refuses pushes alpha: {out}");
}

// ------------------------------------- a clone of a known project's repository
//
// A repository of no known project is not the session's (above), but a second
// clone of a known project's repository, in a folder of another name, is still
// that project's: it shares a remote with the project's registered working
// copy, so the project's push ban reaches a push from it. Remotes are read from
// the git config files alone; the URLs here are neutral fixtures.

/// Register `root` as `key`'s working copy, the way the installer writes it.
fn register_root(db: &Path, key: &str, root: &Path) {
    let mut store = thor_core::event_store::EventStore::open_existing(db).unwrap();
    register::register_project_at(&mut store, key, &root.to_string_lossy(), "2026-09-28T10:00:00Z");
}

/// A repository folder named `name` (no project marker, so its folder name is
/// the project nobody ever named) with `remote` as its origin, if any.
fn clone_of(root: &Path, name: &str, remote: Option<&str>) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    let config = match remote {
        Some(url) => format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n"),
        None => "[core]\n\tbare = false\n".to_string(),
    };
    std::fs::write(dir.join(".git").join("config"), config).unwrap();
    dir
}

fn alpha_with_a_remote(tmp: &Path, remote: &str) -> (PathBuf, PathBuf) {
    let db = two_projects_with_push_rules(tmp);
    let alpha = repo(tmp, "alpha");
    std::fs::write(alpha.join(".git").join("config"), format!("[remote \"origin\"]\n\turl = {remote}\n")).unwrap();
    repo(tmp, "beta");
    register_root(&db, "alpha", &alpha);
    (db, alpha)
}

#[test]
fn a_clone_of_a_known_projects_repository_in_another_folder_is_that_project() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, _alpha) = alpha_with_a_remote(tmp.path(), "https://example.invalid/owner/alpha.git");
    let beta = tmp.path().join("beta");
    let second = clone_of(tmp.path(), "alpha-second-copy", Some("https://example.invalid/owner/alpha.git"));
    let text = second.to_string_lossy().replace('\\', "/");
    let out = run_hook(&db, &bash("s-clone", &beta, &format!("git -C {text} push origin main")));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "git -C pushes alpha's repository: {out}");
    let out = judged(&db, "s-clone", &beta, &format!("cd {text} && git push origin main")).unwrap_or_default();
    assert!(out.contains("alpha-never-pushes"), "a cd into the clone pushes alpha's repository: {out}");
    // Only alpha's rule reaches it: beta's force-push rule is not this clone's.
    let out = run_hook(&db, &bash("s-clone", &beta, &format!("git -C {text} status")));
    assert!(!blocked(&out), "{out}");
}

#[test]
fn the_https_and_the_ssh_spelling_of_one_remote_match() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, _alpha) = alpha_with_a_remote(tmp.path(), "https://example.invalid/Owner/Alpha.git");
    let beta = tmp.path().join("beta");
    for (i, url) in ["git@example.invalid:owner/alpha.git", "ssh://git@example.invalid:22/owner/alpha", "https://example.invalid/owner/alpha/"]
        .iter()
        .enumerate()
    {
        let clone = clone_of(tmp.path(), &format!("spelling-{i}"), Some(url));
        let text = clone.to_string_lossy().replace('\\', "/");
        let out = judged(&db, "s-clone", &beta, &format!("git -C {text} push origin main")).unwrap_or_default();
        assert!(out.contains("alpha-never-pushes"), "{url} is alpha's remote: {out}");
    }
}

#[test]
fn an_unrelated_remote_or_none_is_still_not_the_sessions_nor_alphas() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, alpha) = alpha_with_a_remote(tmp.path(), "https://example.invalid/owner/alpha.git");
    let unrelated = clone_of(tmp.path(), "unrelated-clone", Some("https://example.invalid/owner/other.git"));
    let other_owner = clone_of(tmp.path(), "other-owner-clone", Some("https://example.invalid/stranger/alpha.git"));
    let scratch = clone_of(tmp.path(), "scratch-no-remote", None);
    let local_only = clone_of(tmp.path(), "local-only-clone", Some(&alpha.to_string_lossy().replace('\\', "/")));
    let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
    for folder in [&unrelated, &other_owner, &scratch, &local_only] {
        for session_cwd in [&alpha, &tmp.path().join("beta")] {
            let out = judged(&db, "s-clone", session_cwd, &format!("git -C {} push origin main", text(folder)));
            assert!(out.is_none(), "{} shares no remote with a known project: {out:?}", text(folder));
        }
    }
    let out = run_hook(&db, &bash("s-clone", &alpha, "git push origin main"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "alpha itself is still refused: {out}");
}

#[test]
fn an_unreadable_config_keeps_todays_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let (db, _alpha) = alpha_with_a_remote(tmp.path(), "https://example.invalid/owner/alpha.git");
    let beta = tmp.path().join("beta");
    let broken = clone_of(tmp.path(), "broken-config", None);
    std::fs::remove_file(broken.join(".git").join("config")).unwrap();
    std::fs::create_dir(broken.join(".git").join("config")).unwrap();
    let text = broken.to_string_lossy().replace('\\', "/");
    let out = run_hook(&db, &bash("s-clone", &beta, &format!("git -C {text} push origin main")));
    assert!(!blocked(&out), "no remote could be read, so it is a repository of no known project: {out}");
}

/// A push ban on project alpha, the session in alpha's checkout,
/// and `git -C <another repository> push`: the push targets that repository,
/// so alpha's ban is not its business, however the folder is spelled. A bare
/// `git push` from alpha is still refused.
#[test]
fn a_push_naming_another_repository_with_dash_c_is_not_the_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    let other = tmp.path().join("other-repo");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    std::fs::create_dir_all(other.join("sub")).unwrap();
    let bare = tmp.path().join("other-bare.git");
    std::fs::create_dir_all(bare.join("objects")).unwrap();
    std::fs::create_dir_all(bare.join("refs")).unwrap();
    std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let text = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let native = other.to_string_lossy().to_string();
    for command in [
        format!("git -C \"{}\" push origin main", text(&other)),
        format!("git -C '{}' push origin main", text(&other)),
        format!("git -C \"{native}\" push origin main"),
        format!("git -C {} push origin main", text(&other.join("sub"))),
        format!("git -C {} push origin main", text(&bare)),
        format!("git -C \"{}\" -c core.x=1 push origin main", text(&other)),
    ] {
        let out = judged(&db, "s-59", &alpha, &command);
        assert!(out.is_none(), "{command} pushes another repository: {out:?}");
    }
    let out = run_hook(&db, &bash("s-59", &alpha, "git push origin main"));
    assert!(blocked(&out) && reason(&out).contains("alpha-never-pushes"), "alpha itself is still refused: {out}");
}

/// The `~` spelling: `git -C ~/other-repo push` names a folder under
/// the home folder of the judging process.
#[test]
fn a_push_naming_another_repository_under_the_home_folder_is_not_the_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let db = two_projects_with_push_rules(tmp.path());
    let alpha = repo(tmp.path(), "alpha");
    std::fs::create_dir_all(tmp.path().join("other-repo").join(".git")).unwrap();
    let payload = bash("s-59h", &alpha, "git -C ~/other-repo push origin main");
    let out = hook::hook(&db).home(tmp.path()).run(&payload).stdout;
    assert!(!blocked(&out), "git -C ~/other-repo pushes that repository: {out}");
}
