use super::*;

/// Why: a health line that goes quiet exactly when it
/// has nothing to read. Without a checkout there is no way to know which
/// pool an item competes in, and guessing would be worse than saying so -
/// the same stance `decay_line` takes one line above.
#[test]
fn crowding_says_what_it_needs_rather_than_guessing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    assert!(crowding_line(&db, None, false).contains("--checkouts"), "{}", crowding_line(&db, None, false));
}

/// The empty case has to read as an answer, not as a failure: a store whose
/// every item wins a place somewhere is healthy, and a line that stays
/// silent about that is indistinguishable from one that broke.
#[test]
fn crowding_on_a_store_with_nothing_to_probe_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    EventStore::new(&db).unwrap();
    let checkouts = dir.path().join("checkouts");
    std::fs::create_dir_all(&checkouts).unwrap();
    let line = crowding_line(&db, Some(&checkouts), false);
    assert!(line.starts_with("crowding:"), "{line}");
    assert!(!line.contains("--checkouts"), "a checkout WAS given: {line}");
}

/// Why: (Investments eval 2):
/// `serve why --command "node tools/push.mjs"` showed 7 items applying
/// and 4 shown, while this line - probing `TargetKind::Path` bindings
/// only - reported nothing for that project at all. More than
/// `serve::render::MAX_ITEMS` live items bound to the same COMMAND must
/// be counted and named too, the invisible ones tagged "(command)" so a
/// reader can tell them apart from a file anchor in the same list.
#[test]
fn crowding_line_also_probes_a_command_anchor_and_names_it_as_such() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let checkouts = dir.path().join("dev");
    let repo = checkouts.join("Cmd-Project");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    {
        let mut store = EventStore::new(&db).unwrap();
        for i in 0..(serve::render::MAX_ITEMS + 1) {
            let mut item = rule(&format!("cmd-crowd-{i}"));
            item.text = format!("fixture command crowd case {i}");
            item.project = Some("Cmd-Project".to_string());
            item.bindings =
                vec![Binding::Target { kind: TargetKind::Command, value: "npm run deploy".to_string() }];
            legacy_declare(&mut store, &item);
        }
        let line = crowding_line(&db, Some(&checkouts), false);
        assert!(line.starts_with("crowding:"), "{line}");
        assert!(!line.contains("none -"), "a real command crowd must not read as healthy: {line}");
        assert!(
            line.contains("npm run deploy (command) in Cmd-Project"),
            "the command anchor must be named, tagged, and scoped to its project: {line}"
        );
    }
}

/// Two registered checkouts, each with one project item at the command
/// "npm run deploy", so both are probed; the first is then crowded with
/// `MAX_ITEMS` irreversible project items, the second is not. Returns the
/// store path and the checkouts root.
fn two_projects_at_one_command(dir: &Path, crowd_alpha: bool) -> (std::path::PathBuf, std::path::PathBuf) {
    let db = dir.join("t.db");
    let checkouts = dir.join("dev");
    let deploy = || vec![Binding::Target { kind: TargetKind::Command, value: "npm run deploy".to_string() }];
    let mut store = EventStore::new(&db).unwrap();
    for project in ["Alpha-Crowded", "Beta-Quiet"] {
        std::fs::create_dir_all(checkouts.join(project).join(".git")).unwrap();
        let count = if project == "Alpha-Crowded" && crowd_alpha { serve::render::MAX_ITEMS } else { 1 };
        for i in 0..count {
            let mut item = rule(&format!("{}-owner-{i}", project.to_lowercase()));
            item.text = format!("fixture project rule {i} for {project}");
            item.project = Some(project.to_string());
            item.severity = Some(model::item::Severity::Irreversible);
            item.bindings = deploy();
            legacy_declare(&mut store, &item);
        }
    }
    let mut global = rule("global-deploy-note");
    global.text = "fixture global rule about deploying".to_string();
    global.bindings = deploy();
    legacy_declare(&mut store, &global);
    (db, checkouts)
}

/// Why: a GLOBAL item was never
/// probed at its own anchor, and counted only when a project's probe
/// reached it - so a global rule outranked in the one project of an
/// incident, but shown in another, was invisible to this line.
#[test]
fn crowding_line_names_a_global_item_outranked_in_one_project() {
    let dir = tempfile::tempdir().unwrap();
    let (db, checkouts) = two_projects_at_one_command(dir.path(), true);
    let line = crowding_line(&db, Some(&checkouts), false);
    assert!(line.contains("crowding (global): 1 global item(s)"), "{line}");
    assert!(
        line.contains("outranked: global-deploy-note (global) at npm run deploy (command) in Alpha-Crowded"),
        "{line}"
    );
    assert!(!line.contains("Beta-Quiet"), "it wins in the quiet project, which must not be named: {line}");
}

/// The other half: a global item that is shown in every project it
/// applies in is healthy and must not be counted.
#[test]
fn crowding_line_does_not_count_a_global_item_shown_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let (db, checkouts) = two_projects_at_one_command(dir.path(), false);
    let line = crowding_line(&db, Some(&checkouts), false);
    assert!(!line.contains("global"), "{line}");
    assert!(line.starts_with("crowding: none"), "{line}");
}
