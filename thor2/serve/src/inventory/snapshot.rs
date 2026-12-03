use super::*;

/// Beside the store: the loose files that existed when THOR was installed.
pub const SNAPSHOT_FILE: &str = "loose-snapshot.json";

pub(crate) fn snapshot_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, SNAPSHOT_FILE)
}

/// The most paths the snapshot keeps: a hard cap so the file stays small on a
/// machine with a very long history. Files beyond it are simply not protected.
pub const SNAPSHOT_CAP: usize = 2000;

/// The existing files that matter for the snapshot, read from EVERY session
/// before any listing cap (`MAX_FILES`) cuts anything: loose files in the home
/// folder, Desktop, Documents or Downloads, and files inside the app's
/// temporary workspace (the AT RISK ones).
pub(crate) fn files_worth_a_snapshot(projects_dir: &Path, home: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for file in transcript_files(projects_dir) {
        let Some((cwd, info)) = read_session(&file) else { continue };
        if !cwd.is_empty() && source_system_place(home, Path::new(&cwd)).is_some() {
            continue;
        }
        for f in info.files {
            if !f.exists {
                continue;
            }
            let parent = Path::new(&f.path).parent().map(Path::to_path_buf).unwrap_or_default();
            let loose = broad_place(home, &parent).is_some_and(|w| w != "drive root");
            if (loose || f.at_risk) && !out.contains(&f.path) {
                out.push(f.path);
                if out.len() >= SNAPSHOT_CAP {
                    return out;
                }
            }
        }
    }
    out
}

/// Record the paths (nothing else) of the existing loose files and of the
/// existing files in the app's temporary workspace, right now. Called once when
/// the tidy note is seeded; files already gone then never appear.
pub fn snapshot_loose_now(db: &Path, home: &Path) -> std::io::Result<usize> {
    let paths = files_worth_a_snapshot(&default_projects_dir(home), home);
    crate::store_dir::write_always(&snapshot_path(db), serde_json::to_string(&paths).unwrap_or_default())?;
    Ok(paths.len())
}

/// The snapshot, `None` for a store seeded before it existed or whose snapshot cannot be read.
pub fn read_snapshot(db: &Path) -> Option<Vec<String>> {
    load_snapshot(db).ok().flatten()
}

/// The snapshot: `Ok(None)` when there is none (a store seeded before it existed), `Err` when it
/// is there but cannot be read.
fn load_snapshot(db: &Path) -> Result<Option<Vec<String>>, ()> {
    match std::fs::read_to_string(snapshot_path(db)) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// Every path a tidy run moved away from (the `from` of every move in every
/// undo log beside the store, undone ones included), in comparable form.
pub(crate) fn moved_by_a_tidy(db: &Path) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let Ok(rd) = std::fs::read_dir(db.parent().unwrap_or_else(|| Path::new("."))) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !(name.starts_with("tidy-") && name.ends_with(".json")) {
            continue;
        }
        let Some(v) = std::fs::read_to_string(e.path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { continue };
        for m in v.get("moves").and_then(|m| m.as_array()).into_iter().flatten() {
            if let Some(from) = m.get("from").and_then(|f| f.as_str()) {
                out.insert(norm(Path::new(from)));
            }
        }
    }
    out
}

/// How long after the install a vanished loose file keeps "nothing to order" away
/// The snapshot exists so that nobody can empty the loose files and then
/// declare the step done without the person's answer. But a file also vanishes
/// for ordinary reasons (the desktop app clears its scratch workspace, a person
/// deletes one), and a proposal about files that no longer exist must not be asked
/// about for ever. The first weeks are when the tidy step is answered; after
/// that a gone file is simply gone. Fourteen days: long enough for the first
/// sessions, short enough that a cleared scratch folder does not hold a person
/// for ever.
pub const VANISHED_COUNTS_FOR: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);

/// How old the snapshot is: how long ago THOR was installed. `None` when it cannot be
/// told, which counts as young.
pub(crate) fn snapshot_age(db: &Path) -> Option<std::time::Duration> {
    std::fs::metadata(snapshot_path(db)).and_then(|m| m.modified()).ok()?.elapsed().ok()
}

/// Fill `inv.vanished` from the snapshot: a loose file of the snapshot that is
/// gone and that no tidy moved, within `VANISHED_COUNTS_FOR` of the install. A
/// store with no snapshot keeps today's behaviour.
pub fn apply_snapshot(inv: &mut Inventory, db: &Path) {
    let snapshot = load_snapshot(db);
    if snapshot_age(db).is_some_and(|age| age > VANISHED_COUNTS_FOR) {
        return;
    }
    let snapshot = match snapshot {
        Ok(Some(snapshot)) => snapshot,
        Ok(None) => return,
        Err(()) => {
            inv.snapshot_unreadable = true;
            return;
        }
    };
    let moved = moved_by_a_tidy(db);
    inv.vanished = snapshot.into_iter().filter(|p| !Path::new(p).exists() && !moved.contains(&norm(Path::new(p)))).collect();
    // A conversation without a folder whose temporary file vanished behind the
    // tidy step's back is not "nothing to move": it stays not in order.
    let gone: std::collections::HashSet<String> = inv.vanished.iter().map(|p| norm(Path::new(p))).collect();
    for f in inv.folders.iter_mut().filter(|f| f.without_folder) {
        if f.sessions.iter().any(|s| s.files.iter().any(|w| gone.contains(&norm(Path::new(&w.path))))) {
            f.nothing_to_move = false;
        }
    }
}

impl Inventory {
    /// Whether there is nothing to put in order: every folder is a project or a
    /// subject folder already (or left no file behind that still exists), no file
    /// lies loose, and none that was loose has vanished.
    pub fn nothing_to_order(&self) -> bool {
        self.folders.iter().all(|f| f.ordered || f.nothing_to_move) && self.loose_files.is_empty() && self.vanished.is_empty() && !self.snapshot_unreadable
    }
}

/// The plain line that says there is nothing to order. The first-session text
/// tells the assistant to stay silent about the whole step when it reads it.
pub const NOTHING_TO_ORDER_LINE: &str = "Nothing to order: every earlier session ran in a folder that is already in order, and no file lies loose.";
