use super::*;

/// Every registration is listed, with its date and where it moved from;
/// a registration that can no longer be used says why; and the projects
/// that own rules but have no registered working copy are named with the
/// command that registers one, carrying `--db` (F7).
#[test]
fn doctor_lists_every_working_copy_and_the_projects_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let hooks = dir.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let checkout = |path: &Path, key: &str| {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(path).args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        std::fs::create_dir_all(path).unwrap();
        git(&["init", "--quiet"]);
        git(&["config", "core.hooksPath", &hooks.display().to_string()]);
        git(&["config", "user.email", "fixture@example.invalid"]);
        git(&["config", "user.name", "fixture"]);
        std::fs::write(path.join(".thor-project"), format!("{key}\n")).unwrap();
        git(&["add", "-A"]);
        git(&["commit", "--quiet", "-m", "initial"]);
    };
    let alpha = dir.path().join("alpha");
    checkout(&alpha, "alpha");
    let beta = dir.path().join("beta");
    checkout(&beta, "beta");
    {
        let mut s = EventStore::new(&db).unwrap();
        crate::install::register_root(&mut s, &alpha, "alpha", None).unwrap();
        crate::install::register_root(&mut s, &beta, "beta", None).unwrap();
        let mut owned = rule("gamma-rule");
        owned.project = Some("gamma".to_string());
        store::declare(&mut s, "s", "l", "a", &owned).unwrap();
    }
    let moved = dir.path().join("beta-moved");
    std::fs::rename(&beta, &moved).unwrap();
    {
        let mut s = EventStore::new(&db).unwrap();
        crate::install::register_root(&mut s, &moved, "beta", None).unwrap();
    }
    std::fs::write(alpha.join(".thor-project"), "renamed\n").unwrap();

    let lines = working_copy_lines(&db);
    let slash = |p: &Path| p.display().to_string().replace('\\', "/");
    let alpha_line = lines.iter().find(|l| l.starts_with("working copy: alpha ->")).expect("alpha is listed");
    assert!(alpha_line.contains(&slash(&alpha)), "{alpha_line}");
    assert!(alpha_line.contains("NOT USABLE") && alpha_line.contains("resolves to project 'renamed'"), "{alpha_line}");
    let beta_line = lines.iter().find(|l| l.starts_with("working copy: beta ->")).expect("beta is listed");
    assert!(beta_line.starts_with(&format!("working copy: beta -> {} (registered ", slash(&moved))), "{beta_line}");
    assert!(beta_line.ends_with(&format!("), moved from {}", slash(&beta))), "{beta_line}");
    let missing = lines.iter().find(|l| l.starts_with("working copies:")).expect("the unregistered line");
    assert!(missing.contains("1 project(s) own rules but have no registered working copy: gamma (1 rule(s))"), "{missing}");
    assert!(missing.contains(&format!("--register-root --db \"{}\"", db.display())), "{missing}");
}

/// Doctor says in ONE line in how many registered projects standing rules
/// do not fit at a session start (smallest and largest hidden count), lists
/// the ids only with --full, and is silent when everything fits.
#[test]
fn doctor_counts_the_projects_where_standing_rules_do_not_fit() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let hooks = dir.path().join("no-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let alpha = dir.path().join("alpha");
    std::fs::create_dir_all(&alpha).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&alpha).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "--quiet"]);
    git(&["config", "core.hooksPath", &hooks.display().to_string()]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "fixture"]);
    std::fs::write(alpha.join(".thor-project"), "alpha\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "--quiet", "-m", "initial"]);
    {
        let mut s = EventStore::new(&db).unwrap();
        crate::install::register_root(&mut s, &alpha, "alpha", None).unwrap();
        for n in 0..5 {
            let mut small = rule(&format!("small-{n}"));
            small.text = format!("small fixture {n} {}", ["alpha", "bravo", "charlie", "delta", "echo"][n]);
            store::declare(&mut s, "s", "l", "a", &small).unwrap();
        }
    }
    assert_eq!(standing_rules_overflow_lines(&db, false), Vec::<String>::new(), "everything fits: no such line");
    {
        let mut s = EventStore::new(&db).unwrap();
        for n in 0..80 {
            let mut big = rule(&format!("big-{n:03}"));
            big.text = format!("big fixture {n:03} about {} {}", ["pins", "paths", "plugs", "pipes"][n % 4], "w".repeat(200));
            // Past the write gate: this is a store that already overflows.
            let body = store::canonical_body(&big).unwrap();
            s.append_event("legacy", &big.id, "migration", thor_core::event_store::EventKind::FactCreated, &big.id, None, &body).unwrap();
        }
    }
    let opened = EventStore::open_existing(&db).unwrap();
    let expected = serve::session_start::render_for_project(
        &serve::session_start::DoctorStart::load(&opened, &db).unwrap(),
        &db,
        Some("alpha"),
        serve::time::now_unix(),
    )
    .unwrap();
    assert!(expected.hidden > 0, "fixture: some do not fit");
    let lines = standing_rules_overflow_lines(&db, false);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("in 1 of 1 registered project(s)"), "{}", lines[0]);
    assert!(lines[0].contains(&format!("smallest {0}, largest {0}", expected.hidden)), "{}", lines[0]);
    assert!(lines[0].contains("--full"), "{}", lines[0]);
    let full = standing_rules_overflow_lines(&db, true);
    assert_eq!(full.len(), 2, "{full:?}");
    assert!(full[1].contains("'alpha'") && full[1].contains(&expected.hidden_ids[0]), "{}", full[1]);
}

// ------------------------------------------------------- semantic_line

#[test]
fn semantic_line_is_never_blank_regardless_of_the_store() {
    // Named after the defect it prevents: doctor must always state the
    // active search mode, in every build - this is the one health line
    // that never even opens the store to answer.
    let line = semantic_line(None);
    assert!(line.starts_with("semantic search:"), "{line}");
}

#[test]
fn semantic_line_agrees_with_serves_own_search_mode() {
    // Deliberately never relies on which --features flag built THIS
    // binary (that would make the test's own expectation a guess): it
    // reads `serve::semantic_paths::search_mode` for the same explicit,
    // deliberately-empty directory and checks doctor's line agrees with
    // it - meaningful in either build. Passes an explicit temp dir
    // rather than `None`, since a real model may already be installed
    // at this machine's own default model directory.
    let dir = tempfile::tempdir().unwrap(); // no model files at all
    let line = semantic_line(Some(dir.path()));
    match serve::semantic_paths::search_mode(Some(dir.path())) {
        serve::semantic_paths::SearchMode::CompiledOut => assert!(line.contains("not compiled"), "{line}"),
        serve::semantic_paths::SearchMode::ModelMissing => assert!(line.contains("no model found"), "{line}"),
        serve::semantic_paths::SearchMode::ModelPresent => panic!("an empty directory must never read as present"),
    }
}

/// Why this line exists: an item can
/// named a project that resolution could never produce, and every time it
/// was invisible: a scoped-out rule looks exactly like a rule that never
/// matched. This asserts the report NAMES such a key and says how many
/// items hold it, rather than counting them as healthy.
#[test]
fn a_project_key_no_checkout_answers_to_is_named_with_its_weight() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut owned = rule("orphan-1");
        owned.project = Some("Nobody-Answers-To-This".to_string());
        store::declare(&mut store, "s", "l", "a", &owned).unwrap();
    }
    // A checkouts root with one real checkout that resolves to something else.
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Some-Other-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();

    let line = orphan_projects_line(&db, Some(&checkouts));
    assert!(line.contains("Nobody-Answers-To-This"), "the key must be named: {line}");
    assert!(line.contains("1 item"), "and weighted by how many items hold it: {line}");
}

#[test]
fn a_store_whose_keys_all_resolve_says_so_plainly() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Real-Repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    {
        let mut store = EventStore::new(&db).unwrap();
        let mut owned = rule("ok-1");
        owned.project = Some("Real-Repo".to_string());
        store::declare(&mut store, "s", "l", "a", &owned).unwrap();
    }
    let line = orphan_projects_line(&db, Some(&checkouts));
    assert!(line.contains("every key in use resolves"), "{line}");
}
