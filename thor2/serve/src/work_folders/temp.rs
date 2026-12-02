use super::*;

/// The first non-empty line of a file, trimmed; `None` when the file cannot be
/// read or has no such line.
pub(crate) fn first_line_of(file: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(file).ok()?.take(FIRST_LINE_BYTES).read_to_end(&mut bytes).ok()?;
    decode_text(&bytes).lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_string)
}

pub(crate) fn entry_is_dir(entry: &std::fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(kind) if kind.is_dir() => true,
        // A junction or a link to a folder is a folder.
        Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
        _ => false,
    }
}

pub(crate) fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.') || name == "__pycache__"
}

pub(crate) fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(3)).collect();
    format!("{cut}...")
}

/// `a, b, c and 2 more`, each name cut to a sensible length.
pub(crate) fn names_list(names: &[String], shown: usize) -> String {
    let mut parts: Vec<String> = names.iter().take(shown).map(|name| shorten(name, NAME_CHARS)).collect();
    if names.len() > shown {
        parts.push(format!("and {} more", names.len() - shown));
    }
    parts.join(", ")
}

// ------------------------------------------------- temp-until-live folder

/// One production folder as read from disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempEntry {
    pub name: String,
    /// The first non-empty line of its `STATUS.txt`; `None` when there is none.
    pub status_line: Option<String>,
}

/// Read the folder: its sub-folders and the first line of each `STATUS.txt`.
/// Files directly in the folder are not productions and are ignored.
pub fn read_temp_folder(root: &Path) -> std::io::Result<Vec<TempEntry>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().to_string();
        if is_hidden_name(&name) || !entry_is_dir(&entry) {
            continue;
        }
        let status_line = first_line_of(&entry.path().join(STATUS_FILE));
        out.push(TempEntry { name, status_line });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Whether a status line says the production is live, and so may be deleted:
/// `STATUS: live`, in any letter case, followed by the end of the line or a
/// character that is not part of a word (`STATUS: live (site online)` counts,
/// `STATUS: lives`, `STATUS: not live` do not).
pub fn is_live(status_line: &str) -> bool {
    let lower = status_line.trim().to_lowercase();
    let Some(rest) = lower.strip_prefix("status:") else { return false };
    let Some(after) = rest.trim_start().strip_prefix("live") else { return false };
    !after.chars().next().is_some_and(char::is_alphanumeric)
}

/// The unix time of the date a production's name starts with
/// (`2026-09-03_shop_banner`), or `None` when the name has no such prefix.
pub fn date_prefix_unix(name: &str) -> Option<i64> {
    let date = name.get(..10)?;
    let rest = name.get(10..)?;
    if !(rest.is_empty() || rest.starts_with('_')) {
        return None;
    }
    let shape_ok = date.char_indices().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
    if !shape_ok {
        return None;
    }
    time::unix_from_iso8601(&format!("{date}T00:00:00Z"))
}

/// What the temp-until-live folder holds, in numbers and names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TempReport {
    pub total: usize,
    pub max_age_days: i64,
    /// Productions whose status says live: they may be deleted.
    pub live: Vec<String>,
    /// Productions older than the limit that are not live.
    pub old: Vec<String>,
}

/// Judge the folder's entries at `now`. A production with no date in its name
/// has no age and is never called old.
pub fn judge_temp(entries: &[TempEntry], now: i64, max_age_days: i64) -> TempReport {
    let mut report = TempReport { total: entries.len(), max_age_days, ..Default::default() };
    for entry in entries {
        if entry.status_line.as_deref().is_some_and(is_live) {
            report.live.push(entry.name.clone());
            continue;
        }
        let too_old = date_prefix_unix(&entry.name).is_some_and(|made| now - made > max_age_days * 86_400);
        if too_old {
            report.old.push(entry.name.clone());
        }
    }
    report
}

impl TempReport {
    pub fn is_quiet(&self) -> bool {
        self.live.is_empty() && self.old.is_empty()
    }

    pub(crate) fn parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.live.is_empty() {
            parts.push(format!(
                "{} production folder(s) say they may be deleted ({})",
                self.live.len(),
                names_list(&self.live, SHOWN_NAMES)
            ));
        }
        if !self.old.is_empty() {
            parts.push(format!(
                "{} folder(s) are older than {} days and not marked live ({})",
                self.old.len(),
                self.max_age_days,
                names_list(&self.old, SHOWN_NAMES)
            ));
        }
        parts
    }

    /// The session-start line, or `None` when there is nothing to say.
    pub fn session_line(&self) -> Option<String> {
        (!self.is_quiet()).then(|| {
            format!(
                "temp-until-live: {}. THOR deletes nothing: tell the owner, and delete a folder only when he agrees.",
                self.parts().join(", ")
            )
        })
    }

    pub(crate) fn doctor_detail(&self, root: &str) -> String {
        let said = if self.is_quiet() { "nothing to clean up".to_string() } else { self.parts().join(", ") };
        format!("work folders: temp-until-live {root}: {} production folder(s); {said}", self.total)
    }
}

// ------------------------------------------------------------ tools folder
