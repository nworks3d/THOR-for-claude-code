use super::*;

// --------------------------------------------------------- gate_verdict

/// Why: a cloud session with no thor.db at all
/// getting blocked by --gate for the absence of something it was never
/// going to have. FAIL OPEN on a missing store is not a nicety here - it
/// is the one behaviour --gate must never regress on.
#[test]
fn gate_verdict_fails_open_when_the_store_does_not_exist() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope.db");
    assert_eq!(gate_verdict(&missing, None, None), GateVerdict::NotAvailable);
    assert!(!missing.exists(), "judging the gate must never create a store");
}

/// Why: a store that is present but corrupt or
/// mid-sync (a half-written replica, a file that is not a database at
/// all) turning --gate into a build failure that says nothing about
/// whether the change actually being gated is wrong.
#[test]
fn gate_verdict_fails_open_when_the_store_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("not-a-store.db");
    std::fs::write(&db, b"not a sqlite file").unwrap();
    assert_eq!(gate_verdict(&db, None, None), GateVerdict::NotAvailable);
}

/// Why: --gate failing every single commit just
/// because decay could never be checked (no --checkouts given) or
/// because most rules are prose-only - neither is a defect in what
/// changed, both are whole-store debt, and failing on either is exactly
/// the noise that trains people to bypass a gate.
#[test]
fn gate_verdict_is_clean_on_a_healthy_store_with_nothing_gate_worthy() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("prose-only")).unwrap();
    }
    assert_eq!(gate_verdict(&db, None, None), GateVerdict::Clean);
}

/// Why: an item whose anchor points at nothing - it
/// fires nowhere - reading as a clean gate, the exact rot that sat
/// undetected across 128 anchors in four projects until `decay_line` was
/// built (see `decay_check`'s own doc comment).
#[test]
fn gate_verdict_fails_on_a_dead_anchor() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut item = rule("dead-anchor-1");
        item.project = Some("Real-Repo".to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "missing.txt".to_string() }];
        store::declare(&mut s, "s", "l", "a", &item).unwrap();
    }
    assert_eq!(gate_verdict(&db, Some(&checkouts), None), GateVerdict::Failing);
}

/// A main checkout at `main` holding `file` with `main_text`, and a
/// linked worktree of it at `worktree` holding the same file with
/// `worktree_text` - the `.git` file and the `.git/worktrees/<slug>`
/// directory laid out the way git itself lays them out.
fn main_and_worktree(main: &Path, worktree: &Path, file: &str, main_text: &str, worktree_text: &str) {
    let slug = worktree.file_name().unwrap().to_string_lossy().to_string();
    std::fs::create_dir_all(main.join(".git").join("worktrees").join(&slug)).unwrap();
    std::fs::create_dir_all(worktree).unwrap();
    let gitdir = main.join(".git").join("worktrees").join(&slug);
    std::fs::write(worktree.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    std::fs::write(main.join(file), main_text).unwrap();
    std::fs::write(worktree.join(file), worktree_text).unwrap();
}

/// Why: doctor, run from a detached
/// worktree kept in a scratch folder, took that scratch folder as its
/// checkouts root and judged every check against a worktree that was
/// behind main - it called a true fact false, and the session revised
/// the fact backwards. Standing in a worktree must infer the parent of
/// the MAIN checkout.
#[test]
fn standing_in_a_worktree_infers_the_main_checkouts_parent() {
    let dir = tempfile::tempdir().unwrap();
    let dev = dir.path().join("dev");
    let main = dev.join("Real-Repo");
    let worktree = dir.path().join("scratch").join("fresh-1");
    main_and_worktree(&main, &worktree, "code.js", "new code\n", "old code\n");
    assert_eq!(infer_checkouts_root(&worktree).as_deref(), Some(dev.as_path()));
}

/// And a worktree met under a checkouts root is judged as its main
/// checkout: the proof below holds on main, is false in the lagging
/// worktree, and must read as clean.
#[test]
fn a_worktree_under_the_checkouts_root_is_judged_as_its_main_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let main = dir.path().join("elsewhere").join("Real-Repo");
    let scratch = dir.path().join("scratch");
    main_and_worktree(&main, &scratch.join("fresh-1"), "code.js", "handles res.ok\n", "ignores the reply\n");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut item = rule("true-on-main");
        item.project = Some("Real-Repo".to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "code.js".to_string() }];
        item.check = Some(model::item::Check::Contains { path: "code.js".to_string(), literal: "res.ok".to_string() });
        legacy_declare(&mut s, &item);
    }
    assert_eq!(gate_verdict(&db, Some(&scratch), None), GateVerdict::Clean, "judged on main, where it holds");
}

/// The contrast case for the test above: an anchor that DOES resolve
/// must never fail the gate, or every project would fail on day one.
#[test]
fn gate_verdict_is_clean_when_every_anchor_resolves() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("present.txt"), "content").unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut item = rule("live-anchor-1");
        item.project = Some("Real-Repo".to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "present.txt".to_string() }];
        store::declare(&mut s, "s", "l", "a", &item).unwrap();
    }
    assert_eq!(gate_verdict(&db, Some(&checkouts), None), GateVerdict::Clean);
}

/// Why: a rule whose own machine-runnable claim is
/// presently false reading as a clean gate because nothing besides the
/// anchor was ever checked.
#[test]
fn gate_verdict_fails_on_a_proof_that_now_comes_out_false() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut item = rule("false-proof-1");
        item.project = Some("Real-Repo".to_string());
        item.check = Some(Check::PathExists { path: "missing.txt".to_string() });
        legacy_declare(&mut s, &item);
    }
    assert_eq!(gate_verdict(&db, Some(&checkouts), None), GateVerdict::Failing);
}

/// Why: two checkouts sharing one --checkouts
/// directory means one repository's rot could fail a DIFFERENT
/// repository's gate - the exact reason --project exists.
#[test]
fn gate_verdict_with_a_project_filter_ignores_another_projects_rot() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    std::fs::create_dir_all(checkouts.join("Repo-A").join(".git")).unwrap();
    std::fs::create_dir_all(checkouts.join("Repo-B").join(".git")).unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut rotten = rule("rotten-in-a");
        rotten.project = Some("Repo-A".to_string());
        rotten.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "missing.txt".to_string() }];
        store::declare(&mut s, "s", "l", "a", &rotten).unwrap();

        let mut clean = rule("clean-in-b");
        clean.project = Some("Repo-B".to_string());
        store::declare(&mut s, "s", "l", "a", &clean).unwrap();
    }

    assert_eq!(
        gate_verdict(&db, Some(&checkouts), None),
        GateVerdict::Failing,
        "unscoped, Repo-A's dead anchor must still fail the gate"
    );
    assert_eq!(
        gate_verdict(&db, Some(&checkouts), Some("Repo-B")),
        GateVerdict::Clean,
        "Repo-B's own items are fine, and Repo-A's rot must not reach it"
    );
    assert_eq!(
        gate_verdict(&db, Some(&checkouts), Some("Repo-A")),
        GateVerdict::Failing,
        "scoped to its own project, Repo-A's dead anchor must still fail"
    );
}

/// Why: a tampered event log reading as a clean
/// gate because --gate only ever looked at decay. A broken chain is
/// worse than any single item's rot, so it fails regardless of
/// --project, exactly as `gate_verdict`'s own doc comment says it must.
#[test]
fn gate_verdict_fails_on_a_broken_chain_regardless_of_project() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("r1")).unwrap();
    }
    {
        // Tamper the row directly, the same way
        // `test_fsck_recomputes_hashes_on_tampered_fields` (core::auditor)
        // proves a stale body_ch does not hide a body flip: this_hash was
        // computed over the ORIGINAL body at write time, so recomputing it
        // over the tampered body can never match again.
        let s = EventStore::open_existing(&db).unwrap();
        s.conn().execute("UPDATE event SET body = 'tampered' WHERE seq = 1", []).unwrap();
    }
    assert_eq!(gate_verdict(&db, None, None), GateVerdict::Failing);
    assert_eq!(
        gate_verdict(&db, None, Some("some-project-that-does-not-exist")),
        GateVerdict::Failing,
        "a broken chain must not be scoped away by --project"
    );
}

/// Why: an incomplete --checkouts directory (one
/// sibling checkout missing, a project renamed or archived on purpose)
/// failing a commit for a reason that has nothing to do with the commit
/// itself - exactly the false positive `gate_verdict`'s own doc comment
/// names as the reason orphan project keys are left out of --gate.
#[test]
fn gate_verdict_does_not_fail_when_a_projects_own_checkout_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    std::fs::create_dir_all(&checkouts).unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut item = rule("ghost-1");
        item.project = Some("Ghost-Project".to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "missing.txt".to_string() }];
        store::declare(&mut s, "s", "l", "a", &item).unwrap();
    }
    assert_eq!(gate_verdict(&db, Some(&checkouts), None), GateVerdict::Clean);
}
