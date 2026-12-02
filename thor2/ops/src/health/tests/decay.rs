use super::*;

/// FIELD TEST 12, R5: a project whose working copy is a repository nested
/// one level under the `--checkouts` root (`<root>/<group>/<repo>`) was
/// never found by the scan of immediate subdirectories, so every anchor of
/// it read as dead while `serve why` resolved the same file. The registered
/// working copy, when it lies under the root, is the one doctor reads.
#[test]
fn a_project_registered_in_a_nested_repository_is_not_reported_as_decayed() {
    let dir = tempfile::tempdir().unwrap();
    let checkouts = dir.path().join("dev");
    let nested = checkouts.join("group").join("nested-proj");
    std::fs::create_dir_all(nested.join(".git")).unwrap();
    std::fs::create_dir_all(nested.join("src").join("libs")).unwrap();
    std::fs::write(nested.join(".thor-project"), "nested-proj\n").unwrap();
    std::fs::write(nested.join("src").join("libs").join("Kernel.cpp"), "int main() {}\n").unwrap();

    let db = dir.path().join("t.db");
    let mut s = EventStore::new(&db).unwrap();
    let mut item = rule("nested-rule");
    item.project = Some("nested-proj".to_string());
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/libs/Kernel.cpp".to_string() }];
    legacy_declare(&mut s, &item);
    let mut record = rule(&store::project_opened_id("nested-proj"));
    record.kind = Kind::Report;
    record.bindings = vec![];
    record.falsifier = None;
    record.project = Some("nested-proj".to_string());
    record.tags = vec!["project-record".to_string()];
    let body = store::canonical_body(&record).unwrap();
    let top = serve::project::checkout_top(&nested);
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-10-07T10:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(&top.to_string_lossy()).unwrap()
    );
    s.append_event("install", "install", store::INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
    drop(s);

    let line = decay_line(&db, Some(&checkouts), false);
    assert!(line.starts_with("decay: none"), "an existing file in a nested registered repo is not decay: {line}");

    // The nested repository really is the one judged: take the file away.
    std::fs::remove_file(nested.join("src").join("libs").join("Kernel.cpp")).unwrap();
    let line = decay_line(&db, Some(&checkouts), false);
    assert!(line.contains("1 anchor(s) point at nothing") && line.contains("nested-rule"), "{line}");

    // A registration outside the root is not measured by this root.
    let elsewhere = tempfile::tempdir().unwrap();
    assert!(!is_under(elsewhere.path(), &checkouts));
    assert!(is_under(&checkouts, &nested));
    assert!(!is_under(&checkouts, &checkouts), "the root itself is not under itself");
}

/// One project, two folders that resolve to it: an outer folder with the
/// marker (which the scan finds) and the repository nested in it (the
/// registered working copy). Anchors written relative to either one fire
/// from the folder a session stands in, so neither is decay. Measured on
/// the owner's store: preferring the registered copy alone
/// turned two live anchors into false dead ones.
#[test]
fn an_anchor_alive_in_either_folder_of_one_project_is_not_decay() {
    let dir = tempfile::tempdir().unwrap();
    let checkouts = dir.path().join("dev");
    let outer = checkouts.join("group");
    let nested = outer.join("fw");
    std::fs::create_dir_all(nested.join(".git")).unwrap();
    std::fs::create_dir_all(nested.join("src")).unwrap();
    std::fs::write(outer.join(".thor-project"), "two-folders\n").unwrap();
    std::fs::write(nested.join(".thor-project"), "two-folders\n").unwrap();
    std::fs::write(nested.join("src").join("kernel.cpp"), "int main() {}\n").unwrap();

    let db = dir.path().join("t.db");
    let mut s = EventStore::new(&db).unwrap();
    // One anchor relative to the nested repository, one relative to the outer folder.
    for (id, anchor) in [("rel-nested", "src/kernel.cpp"), ("rel-outer", "fw/src/kernel.cpp")] {
        let mut item = rule(id);
        item.project = Some("two-folders".to_string());
        item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: anchor.to_string() }];
        legacy_declare(&mut s, &item);
    }
    let mut record = rule(&store::project_opened_id("two-folders"));
    record.kind = Kind::Report;
    record.bindings = vec![];
    record.falsifier = None;
    record.project = Some("two-folders".to_string());
    record.tags = vec!["project-record".to_string()];
    let body = store::canonical_body(&record).unwrap();
    let top = serve::project::checkout_top(&nested);
    let body = format!(
        "{},\"root\":{},\"root_at\":\"2026-10-07T10:00:00Z\"}}",
        &body[..body.len() - 1],
        serde_json::to_string(&top.to_string_lossy()).unwrap()
    );
    s.append_event("install", "install", store::INSTALLER_ACTOR, EventKind::FactCreated, &record.id, None, &body).unwrap();
    drop(s);

    let line = decay_line(&db, Some(&checkouts), false);
    assert!(line.starts_with("decay: none"), "{line}");

    // An anchor alive in neither folder is still decay.
    let mut s = EventStore::open_existing(&db).unwrap();
    let mut gone = rule("gone");
    gone.project = Some("two-folders".to_string());
    gone.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/missing.cpp".to_string() }];
    legacy_declare(&mut s, &gone);
    drop(s);
    let line = decay_line(&db, Some(&checkouts), false);
    assert!(line.contains("1 anchor(s) point at nothing") && line.contains("gone"), "{line}");
}
