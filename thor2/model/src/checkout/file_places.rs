use super::*;

// ------------------------------------------------- the blocker, at read time

/// Whether `item` is anchored to the file `path`: a Path binding on exactly
/// it, or a Dir binding on a directory that holds it (slashes compared
/// alike). A file check on a rule anchored nowhere near its file never
/// reaches a write to it.
pub fn binds_the_file(item: &Item, path: &str) -> bool {
    let fold = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_string();
    let file = fold(path);
    item.bindings.iter().any(|b| match b {
        Binding::Target { kind: crate::item::TargetKind::Path, value } => fold(value) == file,
        Binding::Target { kind: crate::item::TargetKind::Dir, value } => {
            let dir = fold(value);
            dir.is_empty() || dir == "." || file.starts_with(&format!("{dir}/"))
        }
        _ => false,
    })
}

/// `Blocker::AnchorFull` for a contains or absent check on `path`
/// that the rule is not anchored to, when the file is really in the
/// registered checkout `root` and the one fix - anchoring the rule to it - is
/// refused because that place already holds the most facts a place ever
/// shows, AND no fact there honestly gives way (every one is a rule
/// whose check can refuse and is heavier). The same rule `crowded_path_anchor`
/// applies to a `path_exists` check: the rule keeps its true check and is
/// counted apart. With an honest exit the place is the agent's to clear
/// (`full_file_place`).
pub fn crowded_file_anchor(store: &EventStore, item: &Item, root: &Path, path: &str) -> Option<Blocker> {
    full_file_place(store, item, root, path)
        .filter(|place| !place.honest_exit)
        .map(|_| Blocker::AnchorFull { path: path.to_string() })
}

/// The full place a contains or absent check on `path` needs as its anchor
/// (the rule is not anchored to it, the file is really in the registered
/// checkout `root`), with its occupants and whether an honest exit exists -
/// `None` while the place has room. With an exit, making room is
/// the AGENT's (`FullPlace::agent_line`); without one, it is THOR's own point
/// (`crowded_file_anchor`).
pub fn full_file_place(store: &EventStore, item: &Item, root: &Path, path: &str) -> Option<crate::store::FullPlace> {
    if binds_the_file(item, path) || !root.join(path).exists() {
        return None;
    }
    // An unreadable log is no machine blocker: the rule stays owed to the agent (asks more).
    crate::store::FullPlace::of(store, item, path).ok().flatten()
}

/// Whether a check reads a file, and so needs a working copy to be tried.
pub fn is_file_check(check: &Check) -> bool {
    matches!(check, Check::Contains { .. } | Check::Absent { .. } | Check::AbsentAll { .. } | Check::PathExists { .. })
}

/// `Blocker::AnchorFull` for a `path_exists` check on `path` that the rule is
/// not anchored to (the anchor gate refuses it), when the file is really in the registered
/// checkout `root` and the one fix - anchoring the rule to it - is refused
/// because that place already holds the most facts a place ever shows
/// (`store::full_place_occupants`) and no fact there honestly gives way (every
/// occupant is a rule whose check can refuse and is heavier). `None`
/// for any other state: a file that is gone is a rotten check with a different
/// fix, and a place with room - or a full one with an honest exit - is the
/// agent's to make.
pub fn crowded_path_anchor(store: &EventStore, item: &Item, root: &Path, path: &str) -> Option<Blocker> {
    full_path_place(store, item, root, path)
        .filter(|place| !place.honest_exit)
        .map(|_| Blocker::AnchorFull { path: path.to_string() })
}

/// `full_file_place` for a `path_exists` check on `path` whose literal the
/// text does not name (the anchor gate refuses it): the full place, its occupants and
/// whether an honest exit exists - `None` while it has room.
pub fn full_path_place(store: &EventStore, item: &Item, root: &Path, path: &str) -> Option<crate::store::FullPlace> {
    if crate::gate::unnamed_literals(item).is_empty() || !root.join(path).exists() {
        return None;
    }
    // An unreadable log is no machine blocker: the rule stays owed to the agent (asks more).
    crate::store::FullPlace::of(store, item, path).ok().flatten()
}

/// Whether `path` is absolute on any system THOR runs on: a Windows drive
/// (`C:\x`, `C:/x`), a UNC path (`\\server\share`, `//server/share`) or a
/// Unix path (`/srv/x`).
pub fn is_absolute_path(path: &str) -> bool {
    let b = path.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\');
    drive || path.starts_with('/') || path.starts_with("\\\\")
}

/// The absolute path of a `path_exists` or `absent` check of a rule with NO
/// project. Such a check is tried directly (its root does not matter); a
/// relative path, or a rule with a project, keeps the registered working copy.
pub fn absolute_path_check_without_project(item: &Item) -> Option<&str> {
    if crate::normalize::normalize_project(item.project.as_deref()).is_some() {
        return None;
    }
    match item.check.as_ref()? {
        Check::PathExists { path } | Check::Absent { path, .. } if is_absolute_path(path) => Some(path),
        _ => None,
    }
}

/// The folder a file check of `item` is tried in: the registered working copy
/// of its project, or - for a no-project rule with an absolute path - the
/// store's own folder (the path overrides it; an in-memory store has no
/// folder, so the temp folder stands in - an absolute path never reads it).
pub fn check_root(store: &EventStore, item: &Item) -> Result<PathBuf, RootProblem> {
    if absolute_path_check_without_project(item).is_some() {
        return Ok(store.path().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(std::env::temp_dir));
    }
    registered_checkout(store, item.project.as_deref())
}

/// What holds `item` from being decided right now, judged at READ time the
/// same way `serve::teeth::retest` judges it, so a reader never demands a
/// retest whose answer is "blocked":
/// - `NoWorkingCopy` - a file check of a project whose registered working
///   copy cannot be used (`registered_checkout` fails: none registered, the
///   folder gone, not a checkout top, a linked worktree, or resolving to
///   another project). A rule with NO project whose check reads a file is
///   `Blocker::global_rules`: it has no working copy anywhere,
///   and giving it a project would narrow a rule meant for every repository.
/// - `WorkingTreeDiffers` - a `contains` check whose literals the text names
///   (A4 holds, which the retest asks first), whose file is in the registered
///   checkout without the literal, while the default branch's HEAD still has
///   it: the owner's checkout is mid-change or on another branch.
///
/// Reads the log and the filesystem; runs `git show` only for a contains
/// check whose file lacks its literal. `None` for every item nothing blocks.
pub fn read_time_blocker(store: &EventStore, item: &Item) -> Option<Blocker> {
    let check = item.check.as_ref().filter(|c| is_file_check(c))?;
    // A rule with no project whose check names an ABSOLUTE path needs no
    // working copy: the path is the same on this machine whatever the folder.
    if absolute_path_check_without_project(item).is_some() {
        return None;
    }
    // A rule with no project has no working copy at all to try a file check
    // in: blocked, counted apart, the owner's to decide.
    let Some(project) = crate::normalize::normalize_project(item.project.as_deref()) else {
        return Some(Blocker::global_rules());
    };
    let root = match registered_checkout(store, Some(&project)) {
        Ok(root) => root,
        Err(_) => return Some(Blocker::NoWorkingCopy { project }),
    };
    if let Check::PathExists { path } = check {
        return crowded_path_anchor(store, item, &root, path);
    }
    // A contains or absent check the rule is not anchored to, on a place that
    // is already full: the owner's decision, as for path_exists.
    if let Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } = check {
        if let Some(blocker) = crowded_file_anchor(store, item, &root, path) {
            return Some(blocker);
        }
    }
    let Check::Contains { path, literal } = check else { return None };
    if !crate::gate::unnamed_literals(item).is_empty() || !root.join(path).is_file() {
        return None;
    }
    if crate::check::run(check, &root) != crate::check::Outcome::Fails {
        return None;
    }
    in_blob(&root, &default_branch(&root), path, literal).then(|| Blocker::WorkingTreeDiffers { path: path.clone() })
}
