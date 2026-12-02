use super::*;

// ------------------------------------------------------ the checkouts root
//
// Why: reported at the end of two separate sessions:
// "decay and crowding not measured (requires --checkouts)". `decay_line` and
// `crowding_line` below already say so when `checkouts` is `None` - but that
// left a new reader to somehow already know the flag exists, and what a
// working value even looks like, with nothing here to suggest one. Doctor
// now tries the same thing a person would: the directory holding the repo
// you are standing in is usually a directory of sibling checkouts, which is
// exactly what `--checkouts` has always wanted (see `Cli::checkouts`'s own
// doc comment in `bin/doctor.rs`).

/// The nearest ancestor of `start_dir` (inclusive) that is itself a repo: it
/// carries a THOR project marker (`serve::project::MARKER_FILE_NAMES`,
/// checked directly in the directory - never inherited from a parent, same
/// scope `serve::project::resolve_project` gives a marker) or a `.git` entry,
/// directory or file (a linked worktree's own shape). `None` all the way to
/// the filesystem root.
///
/// A LINKED WORKTREE counts as its MAIN checkout (`serve::project::
/// checkout_for`). a session standing in a detached
/// worktree kept in a scratch folder got that scratch folder as its inferred
/// checkouts root, so doctor judged every check against a worktree six
/// commits behind main, called a true fact false, and the session revised
/// the fact backwards. What doctor measures is the main checkout, the same
/// one the commit gates read.
pub(crate) fn nearest_repo_root(start_dir: &Path) -> Option<std::path::PathBuf> {
    let mut dir: Option<&Path> = Some(start_dir);
    while let Some(d) = dir {
        let has_marker = serve::project::MARKER_FILE_NAMES.iter().any(|name| d.join(name).is_file());
        let dot_git = d.join(".git");
        if has_marker || dot_git.is_dir() || dot_git.is_file() {
            return Some(serve::project::checkout_for(d));
        }
        dir = d.parent();
    }
    None
}

/// Every project under `root` - an immediate subdirectory that resolves to a
/// project key - mapped to the checkout its checks are judged against. The
/// one place decay, contradictions and crowding learn where a project lives.
///
/// A linked worktree is judged as its MAIN checkout (`serve::project::
/// checkout_for`), and a main checkout found under `root` always wins over
/// a worktree of it: a worktree is a place someone works, its files lag or
/// lead main, and a check read there says nothing about the memory's own
/// truth (see `nearest_repo_root` for the day that mattered).
///
/// THE REGISTERED WORKING COPY WINS when it lies under `root` at any depth
/// and is still valid (`serve::project::registered_checkout`: the runtime's own
/// reading). Found by the scan above it, a repository nested one level deeper
/// (`<root>/<group>/<repo>`) was never seen, so every anchor of its project
/// read as dead while `serve why` resolved the same file correctly
/// Field test 12). A registered folder outside `root` is left to
/// the scan: `--checkouts` still bounds what doctor measures.
pub(crate) fn checkout_roots(store: &EventStore, root: &Path) -> std::collections::BTreeMap<String, std::path::PathBuf> {
    let mut roots = scanned_roots(root);
    let projects: std::collections::BTreeSet<String> =
        serve::live::live_items(store).into_iter().filter_map(|li| li.item.project).collect();
    for project in projects {
        if let Ok(registered) = serve::project::registered_checkout(store, Some(&project)) {
            if is_under(root, &registered) {
                roots.insert(project, registered);
            }
        }
    }
    roots
}

/// The immediate subdirectories of `root` that resolve to a project key, each
/// mapped to its checkout: the scan half of `checkout_roots`.
pub(crate) fn scanned_roots(root: &Path) -> std::collections::BTreeMap<String, std::path::PathBuf> {
    let mut roots: std::collections::BTreeMap<String, std::path::PathBuf> = Default::default();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(key) = serve::project::resolve_project(&path) {
                    roots.insert(key, serve::project::checkout_for(&path));
                }
            }
        }
    }
    roots
}

/// Whether `path` lies inside `root`, compared as text with one separator,
/// without case and without a Windows verbatim prefix.
pub(crate) fn is_under(root: &Path, path: &Path) -> bool {
    let plain = |p: &Path| {
        let text = p.to_string_lossy().replace('\\', "/").to_lowercase();
        text.trim_start_matches("//?/").trim_end_matches('/').to_string()
    };
    let (root, path) = (plain(root), plain(path));
    path.strip_prefix(&root).is_some_and(|rest| rest.starts_with('/'))
}

/// Doctor's own inferred `--checkouts` root when the flag itself is absent:
/// the PARENT of the repo `start_dir` sits in - the directory whose
/// immediate children are checkouts, exactly what `--checkouts` has always
/// asked for. `None` when no ancestor is a repo, or the repo has no parent
/// to use (sitting at a filesystem root).
pub fn infer_checkouts_root(start_dir: &Path) -> Option<std::path::PathBuf> {
    nearest_repo_root(start_dir)?.parent().map(Path::to_path_buf)
}

/// Where doctor's own effective `--checkouts` root came from this run -
/// `report`'s/`main`'s own "checkouts root" line names exactly this, once,
/// so `decay_line`/`crowding_line` never go quiet without saying why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckoutsRoot {
    /// `--checkouts <path>` was given directly - always wins over inference
    /// (see `resolve_checkouts_root`): a caller who stated a root outright
    /// is never second-guessed by a convenience this replaces silence with.
    Explicit(std::path::PathBuf),
    /// No flag - `infer_checkouts_root` found one instead.
    Inferred(std::path::PathBuf),
    /// Neither a flag nor an inferable repo: decay and crowding go
    /// unmeasured this run, and the report says so in one plain line rather
    /// than the previous silence.
    Unresolved,
}

impl CheckoutsRoot {
    /// The path to actually feed `decay_line`/`crowding_line`/
    /// `orphan_projects_line`/`gate_verdict` - `None` for `Unresolved`,
    /// which is exactly the `Option<&Path>` those already accept.
    pub fn as_path(&self) -> Option<&Path> {
        match self {
            CheckoutsRoot::Explicit(p) | CheckoutsRoot::Inferred(p) => Some(p),
            CheckoutsRoot::Unresolved => None,
        }
    }
}

/// Decide the checkouts root doctor actually uses this run: an explicit
/// `--checkouts` always wins; otherwise fall back to `infer_checkouts_root`
/// from `start_dir` (doctor's own working directory).
pub fn resolve_checkouts_root(explicit: Option<&Path>, start_dir: &Path) -> CheckoutsRoot {
    if let Some(p) = explicit {
        return CheckoutsRoot::Explicit(p.to_path_buf());
    }
    match infer_checkouts_root(start_dir) {
        Some(p) => CheckoutsRoot::Inferred(p),
        None => CheckoutsRoot::Unresolved,
    }
}

/// The report's own line naming which root fed `decay_line`/`crowding_line`
/// this run, and that `--checkouts` overrides it - or, when neither an
/// explicit flag nor an inferable repo gave one, ONE plain line saying so
/// instead of the silence two sessions in a row ended on.
pub fn checkouts_root_line(root: &CheckoutsRoot) -> String {
    match root {
        CheckoutsRoot::Explicit(p) => format!("checkouts root: {} (from --checkouts)", p.display()),
        CheckoutsRoot::Inferred(p) => format!(
            "checkouts root: {} (inferred: the parent of the repo you are standing in; pass --checkouts <dir> to use a different one)",
            p.display()
        ),
        CheckoutsRoot::Unresolved => "checkouts root: none found (not standing inside a git repo or a THOR-marked \
             directory, and no parent to fall back to) - decay and crowding were NOT measured; pass --checkouts \
             <dir> (a directory whose immediate subdirectories are checkouts) to measure them"
            .to_string(),
    }
}
