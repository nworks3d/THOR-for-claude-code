use super::*;

/// A file named this, sitting directly in a directory, wins over any git-root
/// inference for that directory - see [`resolve_project`].
pub const MARKER_FILE_NAME: &str = ".thor-project";

/// Resolve the project key for `start_dir`, or `None` for "global only".
/// Never panics, never blocks, never returns an error: every failure mode
/// (missing directory, unreadable marker file, no git root anywhere above
/// `start_dir`) collapses to `None`, the same "nothing to say" the rest of
/// the read/serve boundary uses.
///
/// THE NAME IS MATCHED TO AN EXISTING PROJECT. When the process has told this
/// module which project scopes the memory already holds
/// (`use_known_scopes`), the name the folder gives is spelled the way an
/// existing scope spells it when the two differ only in case, spaces and
/// hyphens ("Acme tool tracking" and "Acme-tool-tracking"), so a folder can
/// never open a second scope for a project that already has one. A plain
/// folder (no repository above it, no marker) whose own name matches a scope
/// that way belongs to that project too. With no scopes told - a unit test, a
/// process that never loaded them - the answer is the folder's own name, as
/// it always was. Nothing stored is renamed or merged by this.
pub fn resolve_project(start_dir: &Path) -> Option<String> {
    match folder_own_name(start_dir) {
        Some(name) => Some(known_scope_for(&name).unwrap_or(name)),
        None => start_dir.file_name().and_then(|n| n.to_str()).and_then(known_scope_for),
    }
}

/// The name the folder itself gives, with no memory consulted: a marker, else
/// the repository's, else none.
pub fn folder_own_name(start_dir: &Path) -> Option<String> {
    if let Some(name) = read_marker(start_dir) {
        return Some(name);
    }
    // A worktree's root is not the project - see `git_root`'s own note.
    let Some(root) = git_root(start_dir) else {
        // No repository anywhere above: a plain topic folder is still a
        // project when it (or a folder above it) carries a marker.
        return plain_root(start_dir).and_then(|top| read_marker(&top));
    };
    if root != start_dir {
        if let Some(name) = read_marker(&root) {
            return Some(name);
        }
    }
    root.file_name().and_then(|n| n.to_str()).map(str::to_string)
}

thread_local! {
    /// The project scopes the memory holds, with their item counts, as
    /// `use_known_scopes` was last told on THIS thread (a hook is one short
    /// process; a test runs on its own thread, so nothing leaks between them).
    static KNOWN_SCOPES: std::cell::RefCell<Vec<(String, i64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Tell this module which project scopes exist, so `resolve_project` spells a
/// folder's name the way the memory already does. Replaces what was told
/// before; an empty list switches the matching off.
pub fn use_known_scopes(scopes: Vec<(String, i64)>) {
    KNOWN_SCOPES.with(|known| *known.borrow_mut() = scopes);
}

fn known_scope_for(name: &str) -> Option<String> {
    KNOWN_SCOPES.with(|known| existing_scope_for(&known.borrow(), name))
}

/// The key two spellings of one project name share: lower case, and every run
/// of spaces and hyphens one hyphen ("Acme tool tracking", "Acme-tool-tracking"
/// and "acme Tool-Tracking" are one key). Outer separators are dropped.
/// Nothing else is folded: "acme_tool" is another name.
pub fn project_match_key(name: &str) -> String {
    let mut key = String::new();
    let mut pending_separator = false;
    for c in name.trim().chars() {
        if c == ' ' || c == '-' {
            pending_separator = !key.is_empty();
            continue;
        }
        if pending_separator {
            key.push('-');
            pending_separator = false;
        }
        key.extend(c.to_lowercase());
    }
    key
}

/// Whether two project names are one name written two ways
/// (`project_match_key`). An empty name is nobody's.
pub fn same_project_name(a: &str, b: &str) -> bool {
    let key = project_match_key(a);
    !key.is_empty() && key == project_match_key(b)
}

/// The existing scope a folder's name stands for. `scopes` is every project
/// scope the store holds with how many items it has. In order: the name itself
/// when it is a scope (exact spelling wins); else the scope that spells it the
/// same way apart from case, spaces and hyphens - and when several do, the
/// one with most items (ties: the first by name), so a new split is never
/// made and the choice never depends on order. `None` when no scope matches
/// (the name is then genuinely new).
///
/// Only a lookup: no stored scope is ever renamed or merged by it.
pub fn existing_scope_for(scopes: &[(String, i64)], name: &str) -> Option<String> {
    if scopes.iter().any(|(s, _)| s == name) {
        return Some(name.to_string());
    }
    let wanted = project_match_key(name);
    if wanted.is_empty() {
        return None;
    }
    let mut best: Option<&(String, i64)> = None;
    for scope in scopes.iter().filter(|(s, _)| project_match_key(s) == wanted) {
        if best.is_none_or(|b| scope.1 > b.1) {
            best = Some(scope);
        }
    }
    best.map(|(s, _)| s.clone())
}

/// Groups of existing scopes that are one name written differently (they share
/// a `project_match_key`), each group sorted by name with its item counts, the
/// groups sorted too. The split `existing_scope_for` prevents and `doctor`
/// reports. Scopes with a single spelling are left out.
pub fn split_scopes(scopes: &[(String, i64)]) -> Vec<Vec<(String, i64)>> {
    let mut groups: std::collections::BTreeMap<String, Vec<(String, i64)>> = Default::default();
    for scope in scopes {
        let key = project_match_key(&scope.0);
        if !key.is_empty() {
            groups.entry(key).or_default().push(scope.clone());
        }
    }
    groups
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort();
            g.dedup();
            g
        })
        .filter(|g| g.len() > 1)
        .collect()
}

/// Marker file names, in the order they are tried. `.thor-project` is this
/// build's own name; `.thor` is 1.0's, and it is honoured because it is the
/// one that actually exists on disk.
///
/// Why: found by auditing the migration.
/// 2.0 invented a new marker name and nothing ever wrote it: a filesystem
/// walk finds five `.thor` markers and zero `.thor-project`. So resolution
/// always fell through to the git-root basename. For four of the five repos
/// the basename happens to equal the key, which is why this stayed hidden.
/// For the fifth the directory is spelled with a space where the key has a
/// hyphen, so `applies_to` compared two different strings and 110 fireable
/// items - 92 rules and 18 orientations, one of them irreversible - could
/// never be selected in their own checkout. Reproduced live: asking that
/// repo what governs one of its own files answered "no item governs this".
///
/// Harmless until the moment surface started scoping by project earlier the
/// same day, exactly like the `project: "global"` case. A correct filter over
/// an identity nobody translated deletes whatever the identity names.
///
/// Public so `ops::health`'s own `--checkouts` inference (walking ancestors
/// for "is this directory a repo" - a THOR marker or a `.git` entry) can ask
/// the same two names this module already treats as authoritative, instead
/// of keeping a second, driftable copy of the list.
pub const MARKER_FILE_NAMES: &[&str] = &[MARKER_FILE_NAME, ".thor"];

/// The first marker file's first non-blank line, trimmed - `None` when none
/// is present, unreadable, or empty/whitespace-only (an empty marker names
/// nothing, so resolution falls through rather than stopping on a blank
/// answer).
fn read_marker(dir: &Path) -> Option<String> {
    for name in MARKER_FILE_NAMES {
        let Ok(content) = std::fs::read_to_string(dir.join(name)) else { continue };
        let Some(line) = content.lines().next().map(str::trim) else { continue };
        if !line.is_empty() {
            return Some(line.to_string());
        }
    }
    None
}
