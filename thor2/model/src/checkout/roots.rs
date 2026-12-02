use super::*;

/// Walk `start_dir` and its ancestors (inclusive) looking for the nearest one
/// that contains a `.git` entry, and return THAT DIRECTORY. `None` when no
/// ancestor up to the filesystem root has one.
///
/// Public because the checkout a project lives in is the other half of
/// resolving it, and callers that need both (the MCP server picking which
/// code index applies to the directory it was started in) must not walk for
/// it themselves - the whole point of this module is that project resolution
/// happens in exactly one place (CONTRACT R6).
/// A LINKED WORKTREE resolves to the repository it belongs to, not to itself.
///
/// Why: found by auditing the migration. In a
/// linked worktree `.git` is a FILE, not a directory, holding a line like
/// `gitdir: <main>/.git/worktrees/<slug>`. The old walk stopped there and
/// handed back the worktree directory, whose basename is a generated slug.
/// Reproduced live: starting a session inside one of the owner's worktrees
/// resolved the project to `hungry-wright-171e5d`, so every rule that repo
/// owns was scoped out of every pushed surface - in the very checkout where
/// the work was happening. This build's own agent tooling creates worktrees,
/// so it is not a corner case.
///
/// Read from the file rather than by running git: this is on the path of a
/// hook that fires on every tool call, and it must never block on a
/// subprocess. Anything unexpected in the file falls back to the directory
/// itself, which is the old behaviour and never worse than it.
pub fn git_root(start_dir: &Path) -> Option<PathBuf> {
    if too_long_to_walk(start_dir) {
        return None;
    }
    let mut dir: Option<&Path> = Some(start_dir);
    while let Some(d) = dir {
        let dot_git = d.join(".git");
        if dot_git.is_dir() {
            return Some(d.to_path_buf());
        }
        if dot_git.is_file() {
            return Some(main_root_of_worktree(&dot_git).unwrap_or_else(|| d.to_path_buf()));
        }
        dir = d.parent();
    }
    None
}

/// A folder path longer than this many characters is never walked upward: every parent costs
/// a few file system calls, and a path of 32,000 characters once cost 26 to 47 seconds per hook.
/// It is treated as no folder at all.
pub const MAX_WALK_PATH_CHARS: usize = 4096;

fn too_long_to_walk(dir: &Path) -> bool {
    let os = dir.as_os_str();
    os.len() > MAX_WALK_PATH_CHARS && os.to_string_lossy().chars().count() > MAX_WALK_PATH_CHARS
}

/// The top of a PLAIN TOPIC FOLDER: the nearest folder at or above `start_dir`
/// that carries a `.thor-project` marker, when no git repository sits above
/// `start_dir` at all. `None` inside a repository (git decides there, exactly
/// as before) and for a folder nobody marked.
///
/// WHY A MARKER AND NOT THE FOLDER NAME ALONE. A session is always started in
/// some folder, including the home folder or a drive root; naming those a
/// project by their basename would put everything a person ever does there
/// into one memory. A topic folder is one somebody asked for (`install
/// --topic`), and the marker is the proof of that. Only the current marker
/// name counts above `start_dir`: the old `.thor` name is still honoured in
/// the folder itself, but never inherited by every folder below it.
pub fn plain_root(start_dir: &Path) -> Option<PathBuf> {
    if too_long_to_walk(start_dir) || git_root(start_dir).is_some() {
        return None;
    }
    let mut dir: Option<&Path> = Some(start_dir);
    while let Some(d) = dir {
        let named = std::fs::read_to_string(d.join(MARKER_FILE_NAME))
            .ok()
            .is_some_and(|content| content.lines().next().is_some_and(|line| !line.trim().is_empty()));
        // A marker an earlier install left on a far too broad folder (Documents,
        // Desktop, Downloads) is not inherited by the folders below it: each of
        // those can have a memory of its own. In the broad folder itself it is
        // still found, so the earlier memory is reported and not forgotten.
        if named && (d == start_dir || !is_too_broad_folder(d)) {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// The names of the three broad folders in every language THOR offers (nl, en,
/// de, fr, es, it), lower case, with and without accents, each with the word the
/// person is told. ONE list for both questions about a broad folder: the yes or
/// no here (`is_too_broad_folder`, which `plain_root` needs) and the naming of
/// it for a person (`serve::inventory::broad_place_with`) read it, so the two can
/// never disagree about a folder: a German person's `Dokumente` is a broad folder
/// for both.
pub const BROAD_FOLDER_NAMES: [(&str, &str); 17] = [
    ("desktop", "Desktop"),
    ("bureaublad", "Desktop"),
    ("schreibtisch", "Desktop"),
    ("bureau", "Desktop"),
    ("escritorio", "Desktop"),
    ("scrivania", "Desktop"),
    ("documents", "Documents"),
    ("documenten", "Documents"),
    ("dokumente", "Documents"),
    ("documentos", "Documents"),
    ("documenti", "Documents"),
    ("downloads", "Downloads"),
    ("download", "Downloads"),
    ("t\u{e9}l\u{e9}chargements", "Downloads"),
    ("telechargements", "Downloads"),
    ("descargas", "Downloads"),
    ("scaricati", "Downloads"),
];

/// The word for a person ("Desktop", "Documents" or "Downloads") when `name`
/// (any case) is the name of a broad folder in one of the languages, else `None`.
pub fn broad_folder_label(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    BROAD_FOLDER_NAMES.iter().find(|(known, _)| *known == lower).map(|(_, label)| *label)
}

/// Whether `dir` is far too broad to be one project: the home folder, a drive
/// root, or Desktop, Documents or Downloads (in any of the languages of
/// `BROAD_FOLDER_NAMES`) directly in the home folder (also inside a OneDrive
/// folder there). Twin of `serve::inventory::broad_place`, which names the
/// folder for a person; this one only answers yes or no and lives here because
/// `plain_root` needs it. The home folder is `USERPROFILE`, then `HOME`.
pub fn is_too_broad_folder(dir: &Path) -> bool {
    let home = crate::claude_dirs::home_dir();
    is_too_broad_folder_with(home.as_deref(), dir)
}

/// `is_too_broad_folder` with the home folder given, so a test never has to
/// change the environment of a process that other tests share.
pub fn is_too_broad_folder_with(home: Option<&Path>, dir: &Path) -> bool {
    let form = |p: &Path| p.display().to_string().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let d = form(dir);
    if d.is_empty() || d.ends_with(':') || dir.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return true;
    }
    let Some(home) = home else { return false };
    let h = form(home);
    if d == h {
        return true;
    }
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let parent = dir.parent().map(form).unwrap_or_default();
    let in_home = parent == h
        || parent.strip_prefix(&format!("{h}/")).is_some_and(|rest| !rest.contains('/') && rest.starts_with("onedrive"));
    in_home && broad_folder_label(name).is_some()
}

/// The root of the LINKED WORKTREE `start_dir` sits in - the directory that
/// carries the `.git` file - or `None` when the nearest `.git` above it is a
/// real repository (a directory) or a file this does not recognise as a
/// worktree pointer.
///
/// Exists for the one question `git_root` deliberately hides: "is the place
/// I am working in a worktree, and where is it". Every check is judged
/// against the main checkout (`git_root`), which is what doctor and the
/// commit gates see - and a session attached a
/// `contains` check to code that existed only in its own worktree: stored
/// without complaint, it then blocked every commit on main for eleven
/// minutes. A caller that knows the worktree can refuse that before it is
/// written (the tool server's `remember`/`revise`).
pub fn linked_worktree_root(start_dir: &Path) -> Option<PathBuf> {
    if too_long_to_walk(start_dir) {
        return None;
    }
    let mut dir: Option<&Path> = Some(start_dir);
    while let Some(d) = dir {
        let dot_git = d.join(".git");
        if dot_git.is_dir() {
            return None;
        }
        if dot_git.is_file() {
            return main_root_of_worktree(&dot_git).map(|_| d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// The checkout a directory of checkouts should be judged as: the main
/// repository for a linked worktree's root, the directory itself otherwise.
/// Never walks upward - only a directory whose OWN `.git` is a worktree
/// pointer is redirected, so a plain folder is never swapped for some
/// unrelated repository above it.
pub fn checkout_for(dir: &Path) -> PathBuf {
    let dot_git = dir.join(".git");
    if dot_git.is_file() {
        if let Some(main) = main_root_of_worktree(&dot_git) {
            return main;
        }
    }
    dir.to_path_buf()
}

/// The main repository root a linked worktree points at, read from its `.git`
/// file. `None` for any shape this does not recognise, so the caller keeps
/// the old answer instead of inventing one.
fn main_root_of_worktree(dot_git_file: &Path) -> Option<PathBuf> {
    let content = std::fs::read_to_string(dot_git_file).ok()?;
    let gitdir = content.lines().find_map(|l| l.trim().strip_prefix("gitdir:"))?.trim();
    let gitdir = Path::new(gitdir);
    // <main>/.git/worktrees/<slug> -> <main>
    let worktrees = gitdir.parent()?;
    if worktrees.file_name()? != "worktrees" {
        return None;
    }
    let git_dir = worktrees.parent()?;
    if git_dir.file_name()? != ".git" {
        return None;
    }
    git_dir.parent().map(Path::to_path_buf)
}

/// The top of the checkout `cwd` sits in: a linked worktree's own root when
/// `cwd` is inside one, else the repository root (`git_root`), else `cwd`
/// itself. Unlike `git_root` it never swaps a worktree for its main checkout -
/// the place a session works in is where its files are. A plain topic folder
/// (`plain_root`) is its own top.
pub fn checkout_top(cwd: &Path) -> PathBuf {
    linked_worktree_root(cwd)
        .or_else(|| git_root(cwd))
        .or_else(|| plain_root(cwd))
        .unwrap_or_else(|| cwd.to_path_buf())
}

/// Why a project's registered working copy cannot be used right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootProblem {
    /// Nothing registered for this project (`install.exe --register-root`
    /// was never run from its checkout).
    NotRegistered,
    /// The item names no project, so it has no working copy of its own.
    GlobalRule,
    /// The registered folder no longer exists.
    Gone(PathBuf),
    /// The registered folder is not the top of a git checkout (no `.git` in
    /// it, or it sits inside a larger checkout).
    NotCheckoutTop(PathBuf),
    /// The registered folder is a linked worktree, not a main checkout.
    Worktree(PathBuf),
    /// The registered folder now resolves to another project, or to none.
    ResolvesTo(PathBuf, Option<String>),
}

impl std::fmt::Display for RootProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let show = |p: &PathBuf| p.display().to_string().replace('\\', "/");
        match self {
            RootProblem::NotRegistered => write!(f, "no working copy is registered"),
            RootProblem::GlobalRule => write!(f, "a global item has no working copy of its own"),
            RootProblem::Gone(p) => write!(f, "the registered folder {} no longer exists", show(p)),
            RootProblem::NotCheckoutTop(p) => write!(f, "{} is not the top of a project folder (a git checkout, or a topic folder with a .thor-project file)", show(p)),
            RootProblem::Worktree(p) => write!(f, "{} is a linked worktree, not a main checkout", show(p)),
            RootProblem::ResolvesTo(p, Some(other)) => write!(f, "{} now resolves to project '{other}'", show(p)),
            RootProblem::ResolvesTo(p, None) => write!(f, "{} now resolves to no project", show(p)),
        }
    }
}

/// The working copy `project` is registered at, checked every time it is
/// read: the folder exists, it is the top of a git checkout, that checkout is
/// a main one (not a linked worktree), and it still resolves to `project`.
///
/// Read from the registration alone (`crate::store::registered_root_raw`,
/// installer events only). No fallback to the current folder, a server's
/// startup folder or any sidecar: each of those can be pointed at a copy by
/// whoever runs the session, which is exactly what a registration exists to
/// rule out.
pub fn registered_checkout(
    store: &EventStore,
    project: Option<&str>,
) -> Result<PathBuf, RootProblem> {
    let Some(project) = project else { return Err(RootProblem::GlobalRule) };
    let Some((root, _seq)) = crate::store::registered_root_raw(store, project) else {
        return Err(RootProblem::NotRegistered);
    };
    validate_checkout(&root, project)
}

/// The checks `registered_checkout` applies to a registered folder, on their
/// own - `Ok(root)` when all four hold.
pub fn validate_checkout(root: &Path, project: &str) -> Result<PathBuf, RootProblem> {
    let root = root.to_path_buf();
    if !root.exists() {
        return Err(RootProblem::Gone(root));
    }
    if checkout_for(&root) != root {
        return Err(RootProblem::Worktree(root));
    }
    // The top of a git checkout, or the top of a plain topic folder (the
    // marked folder itself, with no repository anywhere above it).
    let is_top = git_root(&root).as_deref() == Some(root.as_path()) || plain_root(&root).as_deref() == Some(root.as_path());
    if !is_top {
        return Err(RootProblem::NotCheckoutTop(root));
    }
    let resolved = resolve_project(&root);
    // The same project spelled another way (case, spaces, hyphens) is still it.
    if !resolved.as_deref().is_some_and(|r| same_project_name(r, project)) {
        return Err(RootProblem::ResolvesTo(root, resolved));
    }
    Ok(root)
}
