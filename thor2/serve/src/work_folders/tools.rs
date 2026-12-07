use super::*;

/// A README as the disk lists it, without its contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadmeMeta {
    pub file: &'static str,
    pub size: u64,
    pub modified_ms: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolListing {
    pub name: String,
    pub readme: Option<ReadmeMeta>,
}

/// The tools folder as a listing: no file is opened but to ask its size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolsListing {
    pub tools: Vec<ToolListing>,
    /// Script files directly in the tools folder, which belong in a folder of their own.
    pub loose_scripts: Vec<String>,
}

pub fn is_script_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| SCRIPT_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
}

pub(crate) fn readme_meta(dir: &Path) -> Option<ReadmeMeta> {
    README_NAMES.iter().find_map(|file| {
        let meta = std::fs::metadata(dir.join(file)).ok().filter(|m| m.is_file())?;
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|since| since.as_millis())
            .unwrap_or(0);
        Some(ReadmeMeta { file, size: meta.len(), modified_ms })
    })
}

pub fn list_tools_folder(root: &Path) -> std::io::Result<ToolsListing> {
    let mut listing = ToolsListing::default();
    for entry in std::fs::read_dir(root)? {
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().to_string();
        if is_hidden_name(&name) {
            continue;
        }
        if entry_is_dir(&entry) {
            listing.tools.push(ToolListing { readme: readme_meta(&entry.path()), name });
        } else if is_script_name(&name) {
            listing.loose_scripts.push(name);
        }
    }
    listing.tools.sort_by(|a, b| a.name.cmp(&b.name));
    listing.loose_scripts.sort();
    Ok(listing)
}

/// What changes when the overview has to be built again: the names of the tool
/// folders and loose scripts, and the size and time of every README.
pub fn fingerprint(listing: &ToolsListing) -> String {
    let mut out = String::from("v2");
    for tool in &listing.tools {
        match &tool.readme {
            Some(r) => out.push_str(&format!("|{}:{}:{}:{}", tool.name, r.file, r.size, r.modified_ms)),
            None => out.push_str(&format!("|{}:-", tool.name)),
        }
    }
    for script in &listing.loose_scripts {
        out.push_str(&format!("|file:{script}"));
    }
    out
}

/// What a tool's README says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadmeState {
    Missing,
    /// There is a README but no usable first line.
    NoFirstLine,
    /// The first line, cleaned and cut to length.
    Line(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolEntry {
    pub name: String,
    pub readme: ReadmeState,
}

/// A README's first line as the overview shows it: a markdown heading mark is
/// dropped, spaces are squeezed, the line is cut to length. `None` when nothing
/// is left.
pub(crate) fn clean_summary(raw: &str) -> Option<String> {
    let squeezed = raw.trim_start_matches('#').split_whitespace().collect::<Vec<_>>().join(" ");
    (!squeezed.is_empty()).then(|| shorten(&squeezed, SUMMARY_CHARS))
}

/// Open every README of the listing and read its first line.
pub fn read_summaries(root: &Path, listing: &ToolsListing) -> Vec<ToolEntry> {
    listing
        .tools
        .iter()
        .map(|tool| {
            let readme = match &tool.readme {
                None => ReadmeState::Missing,
                Some(meta) => match first_line_of(&root.join(&tool.name).join(meta.file)).as_deref().and_then(clean_summary) {
                    Some(line) => ReadmeState::Line(line),
                    None => ReadmeState::NoFirstLine,
                },
            };
            ToolEntry { name: tool.name.clone(), readme }
        })
        .collect()
}

/// What is wrong with the tools folder, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolsFindings {
    #[serde(default)]
    pub no_readme: Vec<String>,
    #[serde(default)]
    pub empty_readme: Vec<String>,
    #[serde(default)]
    pub loose_scripts: Vec<String>,
}

impl ToolsFindings {
    pub fn is_empty(&self) -> bool {
        self.no_readme.is_empty() && self.empty_readme.is_empty() && self.loose_scripts.is_empty()
    }

    pub(crate) fn parts(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.no_readme.is_empty() {
            parts.push(format!(
                "{} tool folder(s) have no README.txt or README.md ({})",
                self.no_readme.len(),
                names_list(&self.no_readme, SHOWN_NAMES)
            ));
        }
        if !self.empty_readme.is_empty() {
            parts.push(format!(
                "{} README(s) have no first line saying what the tool does ({})",
                self.empty_readme.len(),
                names_list(&self.empty_readme, SHOWN_NAMES)
            ));
        }
        if !self.loose_scripts.is_empty() {
            parts.push(format!(
                "{} loose script file(s) sit directly in the tools folder ({})",
                self.loose_scripts.len(),
                names_list(&self.loose_scripts, SHOWN_NAMES)
            ));
        }
        parts
    }

    /// The session-start line, or `None` when the folder is in order.
    pub fn session_line(&self, root: &str) -> Option<String> {
        (!self.is_empty()).then(|| {
            format!(
                "tools folder check ({root}): {}. To fix it, give each tool its own sub-folder with a README.txt whose first line says in one sentence what the tool does, and move a loose script into such a folder. Tell the owner first; THOR changes nothing itself.",
                self.parts().join("; ")
            )
        })
    }

    pub(crate) fn doctor_detail(&self, root: &str, tool_count: usize) -> String {
        let said = if self.is_empty() { "in order".to_string() } else { self.parts().join("; ") };
        format!("work folders: tools {root}: {tool_count} tool folder(s); {said}")
    }
}

pub(crate) fn more_line(count: usize, root: &str) -> String {
    format!("... and {count} more in {root}")
}

/// The overview text and the findings, from what was read. The overview is
/// kept to about `OVERVIEW_BYTES`: tool lines are added in name order while
/// they fit, then one line says how many more there are.
pub fn assemble(root: &str, tools: &[ToolEntry], loose_scripts: &[String]) -> (String, ToolsFindings) {
    let mut findings = ToolsFindings { loose_scripts: loose_scripts.to_vec(), ..Default::default() };
    let mut lines = Vec::new();
    for tool in tools {
        let summary = match &tool.readme {
            ReadmeState::Line(line) => line.clone(),
            ReadmeState::NoFirstLine => {
                findings.empty_readme.push(tool.name.clone());
                "(README has no first line)".to_string()
            }
            ReadmeState::Missing => {
                findings.no_readme.push(tool.name.clone());
                "(no README)".to_string()
            }
        };
        lines.push(format!("{} - {summary}", tool.name));
    }

    let header = format!("Helper tools available in {root}:");
    let mut used = header.len() + 1 + OVERVIEW_ADVICE.len();
    let mut kept = 0;
    for (i, line) in lines.iter().enumerate() {
        let after = lines.len() - i - 1;
        let reserve = if after > 0 { more_line(after, root).len() + 1 } else { 0 };
        if used + line.len() + 1 + reserve > OVERVIEW_BYTES {
            break;
        }
        used += line.len() + 1;
        kept += 1;
    }
    let mut out = vec![header];
    if lines.is_empty() {
        out.push("none yet".to_string());
    }
    out.extend(lines.iter().take(kept).cloned());
    if kept < lines.len() {
        out.push(more_line(lines.len() - kept, root));
    }
    out.push(OVERVIEW_ADVICE.to_string());
    (out.join("\n"), findings)
}

/// What every overview starts with (also the cached one that says it is old).
pub const OVERVIEW_PREFIX: &str = "Helper tools available in ";

/// The smallest form of the overview: one line with how many tools there are,
/// where the folder is, and to look there first.
pub fn overview_one_line(root: &str, total: usize) -> String {
    format!("Helper tools in {root}: {total} tool(s). Look there before writing a new helper script.")
}

/// `overview` made to fit `budget` bytes, never longer than it was: unchanged
/// when it fits; otherwise as many tool lines as fit, with the rest counted in
/// the "... and N more in <folder>" line; at the smallest the one line of
/// `overview_one_line`. `None` when not even that fits. A text that is not an
/// overview built by `assemble` is returned whole or not at all.
pub fn shrink_overview(overview: &str, budget: usize) -> Option<String> {
    if overview.len() <= budget {
        return Some(overview.to_string());
    }
    let mut lines: Vec<&str> = overview.lines().collect();
    let header = *lines.first()?;
    let rest = header.strip_prefix(OVERVIEW_PREFIX)?;
    if lines.last() != Some(&OVERVIEW_ADVICE) {
        return None;
    }
    lines.pop();
    lines.remove(0);
    let mut root = match rest.find(" (list from") {
        Some(at) => rest[..at].to_string(),
        None => rest.trim_end_matches(':').to_string(),
    };
    let mut more_before = 0;
    if let Some((count, named_root)) = lines.last().and_then(|l| l.strip_prefix("... and ")).and_then(|l| l.split_once(" more in ")) {
        more_before = count.parse::<usize>().ok()?;
        root = named_root.to_string();
        lines.pop();
    }
    lines.retain(|l| *l != "none yet");
    let total = lines.len() + more_before;
    for kept in (1..=lines.len()).rev() {
        let mut out = vec![header.to_string()];
        out.extend(lines[..kept].iter().map(|l| l.to_string()));
        if total > kept {
            out.push(more_line(total - kept, &root));
        }
        out.push(OVERVIEW_ADVICE.to_string());
        let text = out.join("\n");
        if text.len() <= budget {
            return Some(text);
        }
    }
    Some(overview_one_line(&root, total)).filter(|line| line.len() <= budget)
}
