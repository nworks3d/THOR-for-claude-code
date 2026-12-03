use super::*;

/// Whether `s` (a path with forward slashes) starts with a drive letter, `X:`.
pub(crate) fn has_drive_letter(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':')
}

/// The text form of a path for comparing its IDENTITY: forward slashes, no
/// trailing slash, `.` and `..` resolved lexically (never looking at the disk),
/// and lower case when `system_folds_case` (Windows) or when the path starts
/// with a drive letter. `norm` calls this with the system's answer; a test calls
/// it with `false` to see what Linux does.
pub fn norm_with(p: &Path, system_folds_case: bool) -> String {
    let s = p.display().to_string().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut parts: Vec<&str> = Vec::new();
    for (i, part) in s.split('/').enumerate() {
        match part {
            "" if i > 0 => {}
            "." => {}
            ".." => {
                // Go up one level, but never above the root or a drive.
                if parts.last().is_some_and(|l| !l.is_empty() && !l.ends_with(':') && *l != "..") {
                    parts.pop();
                } else if parts.is_empty() {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    let t = joined.trim_end_matches('/');
    if system_folds_case || has_drive_letter(t) {
        t.to_lowercase()
    } else {
        t.to_string()
    }
}

/// `norm_with` for this system: the identity form of a path.
pub fn norm(p: &Path) -> String {
    norm_with(p, cfg!(windows))
}

/// The form of a path in which NAMES and patterns are recognised: always lower
/// case, whatever the system (see the comment above).
pub(crate) fn pattern_form(p: &Path) -> String {
    norm_with(p, true)
}

/// Is this folder one of the places that are far too broad to be one subject:
/// the home folder, Desktop, Documents, Downloads (also below a OneDrive
/// folder) or a drive root? The word it gives is for the person's eyes.
pub fn broad_place(home: &Path, dir: &Path) -> Option<String> {
    broad_place_with(home, dir, cfg!(windows))
}

/// Whether `file` is a loose file: one that still exists and sits straight in a broad folder (the
/// home folder, Desktop, Documents, Downloads). A file that is gone is not loose any more: it was
/// moved or deleted. A drive root is never a place for the person's files, so it does not count.
pub(crate) fn is_loose_file(home: &Path, file: &WrittenFile) -> bool {
    let parent = Path::new(&file.path).parent().map(Path::to_path_buf).unwrap_or_default();
    file.exists && broad_place(home, &parent).is_some_and(|place| place != "drive root")
}

/// `broad_place` with the system's case answer given (see `norm_with`). The
/// home folder is an identity question; the folder names are recognised in any case.
pub fn broad_place_with(home: &Path, dir: &Path, system_folds_case: bool) -> Option<String> {
    let id = |p: &Path| norm_with(p, system_folds_case);
    let d = id(dir);
    if d.is_empty() || d.ends_with(':') || dir.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return Some("drive root".to_string());
    }
    let h = id(home);
    if d == h {
        return Some("home folder".to_string());
    }
    let name = dir.file_name().and_then(|n| n.to_str()).map(str::to_lowercase).unwrap_or_default();
    let parent = dir.parent().map(id).unwrap_or_default();
    let under_home = parent == h;
    let under_onedrive =
        parent.strip_prefix(&format!("{h}/")).is_some_and(|rest| !rest.contains('/') && rest.to_lowercase().starts_with("onedrive"));
    if under_home || under_onedrive {
        // The names of the broad folders are ONE list, in `model::checkout`, which the
        // yes-or-no question `is_too_broad_folder` reads too.
        if let Some(label) = model::checkout::broad_folder_label(&name) {
            return Some(label.to_string());
        }
    }
    None
}

/// A folder that belongs to a program, not to the person's work (application
/// data, program files, Claude's own settings folder).
pub fn system_place(home: &Path, dir: &Path) -> Option<&'static str> {
    system_place_with(home, dir, cfg!(windows))
}

/// `system_place` with the system's case answer given (see `norm_with`). Where
/// the home folder ends is an identity question; the program folder names after
/// it are recognised in any case.
pub fn system_place_with(home: &Path, dir: &Path, system_folds_case: bool) -> Option<&'static str> {
    // Only the part below the home folder counts: the home folder itself may
    // sit anywhere (a test folder under a temp folder, say).
    let full = norm_with(dir, system_folds_case);
    let h = format!("{}/", norm_with(home, system_folds_case));
    let below = full.strip_prefix(&h).unwrap_or(&full).to_lowercase();
    let d = format!("/{below}/");
    for (needle, label) in [("/appdata/", "application data"), ("/program files/", "program files"), ("/program files (x86)/", "program files"), ("/.claude/", "Claude's own settings")] {
        if d.contains(needle) {
            return Some(label);
        }
    }
    None
}

/// Whether a path lies in a Claude desktop app SCRATCH WORKSPACE: where the app
/// runs a conversation that has no folder ("No folder" in its sidebar). Under
/// application data, below a folder named `claude` or `claude-...` (the
/// `Claude` and `Claude-Data\\claude-<id>` folders), then `scratch-workspaces`.
pub fn is_app_scratch(p: &Path) -> bool {
    let n = pattern_form(p);
    let parts: Vec<&str> = n.split('/').collect();
    let Some(at) = parts.iter().position(|s| *s == "scratch-workspaces") else { return false };
    let before = &parts[..at];
    before.contains(&"appdata") && before.iter().any(|s| *s == "claude" || s.starts_with("claude-"))
}

/// Is `p` inside a per-session scratchpad Claude Code keeps under the system's
/// temporary folder (`AppData\Local\Temp\claude\...\scratchpad`)? A
/// conversation without a folder often writes its files there, and that folder
/// is cleared by a restart or a clean-up, so such a file is at risk too.
pub fn is_temp_scratchpad(p: &Path) -> bool {
    let n = pattern_form(p);
    let parts: Vec<&str> = n.split('/').collect();
    // Every AppData\Local\Temp in the path is tried, not only the first: a home
    // folder can itself sit under another one (a test sandbox does).
    (0..parts.len().saturating_sub(3)).any(|i| {
        parts[i..i + 3] == ["appdata", "local", "temp"] && parts[i + 3] == "claude" && parts[i + 4..].contains(&"scratchpad")
    })
}

/// A written file that sits in a place the app or the system may clear.
pub fn is_at_risk(p: &Path) -> bool {
    is_app_scratch(p) || is_temp_scratchpad(p)
}

/// `system_place` for a FILE that is to be moved out: a file in a temporary
/// place (`is_at_risk`) is the person's work and may be moved out of it.
pub fn file_source_system_place(home: &Path, file: &Path) -> Option<&'static str> {
    if is_at_risk(file) {
        None
    } else {
        system_place(home, file)
    }
}

/// `system_place` for a place THOR READS FROM: a scratch workspace of the
/// desktop app is the person's work (loose conversations), not a program's own
/// folder. Never use this for a place something is put INTO.
pub fn source_system_place(home: &Path, dir: &Path) -> Option<&'static str> {
    if is_app_scratch(dir) {
        None
    } else {
        system_place(home, dir)
    }
}

/// Is `p` somewhere below `home` (not `home` itself)?
pub fn is_inside(home: &Path, p: &Path) -> bool {
    is_inside_with(home, p, cfg!(windows))
}

/// `is_inside` with the system's case answer given (see `norm_with`).
pub fn is_inside_with(home: &Path, p: &Path, system_folds_case: bool) -> bool {
    let h = norm_with(home, system_folds_case);
    let n = norm_with(p, system_folds_case);
    n.starts_with(&format!("{h}/"))
}
