use super::*;

/// `serve inventory`: see `serve::inventory`. Read-only, exit 0 unless the
/// home folder cannot be found or the digest file cannot be read.
pub(crate) fn cmd_inventory(db_path: &Path, json: bool, projects_dir: Option<PathBuf>, home: Option<PathBuf>, digest: Option<PathBuf>) {
    if let Some(file) = digest {
        match serve::inventory::digest(&file) {
            Ok(text) => print!("{text}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let Some(home) = home.or_else(serve::claude_dirs::home_dir) else {
        eprintln!("could not find the home folder; name it with --home");
        std::process::exit(1);
    };
    let real_folders = projects_dir.is_none();
    let dir = projects_dir.unwrap_or_else(|| serve::inventory::default_projects_dir(&home));
    let mut inv = serve::inventory::inventory(&dir, &home);
    serve::inventory::apply_snapshot(&mut inv, db_path);
    // Nothing to order, found in the real transcripts folder: THOR's own proof
    // for the tidy step (`model::store::order_settled`). Never for a folder
    // named by hand: an empty one proves nothing. The folder is recorded so
    // that a changed home folder in the environment cannot pass for the real one.
    if real_folders && inv.nothing_to_order() && db_path.is_file() {
        if let Ok(mut store) = EventStore::open_existing(db_path) {
            if model::store::show(&store, model::store::ORDER_NOTE_ID).is_ok() {
                let body = serde_json::json!({
                    "projects_dir": model::store::norm_path(&dir),
                    "sessions": inv.sessions_found,
                    "folders": inv.folders.len(),
                    "loose_files": inv.loose_files.len(),
                });
                let _ = model::store::record_order_evidence(&mut store, "nothing", body);
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&inv).unwrap_or_default());
    } else {
        print!("{}", serve::inventory::render_text(&inv));
    }
}

/// `serve said --project <name>`: see `serve::said`. Read-only; exit 1 when no
/// open evaluation of the project holds a list.
pub(crate) fn cmd_said(db_path: &Path, project: &str, projects_dir: Option<PathBuf>) {
    project::load_known_scopes(db_path);
    let Ok(store) = EventStore::open_read_only(db_path) else {
        eprintln!("could not open store at {}", db_path.display());
        std::process::exit(1);
    };
    let spelled = model::checkout::existing_scope_for(&model::store::movable_scope_counts(&store), project);
    let project = spelled.as_deref().unwrap_or(project);
    let root = projects_dir.or_else(serve::claude_dirs::projects_dir);
    match serve::said::print_for(&store, root.as_deref(), project) {
        Ok(text) => print!("{text}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// `serve thor-changes`: list the THOR change points, or mark one done or not.
pub(crate) fn cmd_thor_changes(db_path: &Path, project: Option<&str>, all: bool, done: Option<(&str, &str)>, undo: Option<&str>) {
    let store = open_store_or_die(db_path);
    let marked = match (done, undo) {
        (Some((id, note)), _) => Some(serve::thor_changes::mark_done(&store, db_path, id, note, time::now_unix()).map(|()| format!("{id} is marked done."))),
        (None, Some(id)) => Some(serve::thor_changes::undo_done(db_path, id).map(|()| format!("{id} is open again."))),
        (None, None) => None,
    };
    match marked {
        Some(Ok(line)) => println!("{line}"),
        Some(Err(why)) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
        None => print!("{}", serve::thor_changes::listing(&store, db_path, project, all)),
    }
}

pub(crate) fn cmd_audit(db_path: &Path) {
    let store = open_store_or_die(db_path);
    let rows = read_or_die(serve::audit::audit_rows(&store));
    println!("{:<28} {:<12} {:<13} {:>5}  last served", "id", "kind", "severity", "count");
    for row in &rows {
        let severity = row.item.severity.map(|s| format!("{s:?}")).unwrap_or_else(|| "none".to_string());
        let last = row.stats.last_served_at.clone().unwrap_or_else(|| "never".to_string());
        println!(
            "{:<28} {:<12} {:<13} {:>5}  {}",
            row.id,
            format!("{:?}", row.item.kind),
            severity,
            row.stats.times_served,
            last
        );
    }
    let never = rows.iter().filter(|r| r.stats.times_served == 0).count();
    println!("\ndeclared, never delivered: {never} of {}", rows.len());
}
