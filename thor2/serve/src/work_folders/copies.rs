use super::*;

/// The line of a tool's README that names the files of that tool folder which repos keep as
/// copies: `Copied into repos: <file>[, <file>...]`, matched without regard to letter case.
const MARKER: &str = "copied into repos:";

/// The most bytes of a README read to find the marker.
const README_BYTES: u64 = 64 * 1024;

/// The largest copy compared byte by byte; a file of another length differs without being read.
const COPY_BYTES: u64 = 4 * 1024 * 1024;

/// The most files one tool may declare.
const FILES_PER_TOOL: usize = 20;

/// The files of one tool folder that its README says repos keep as copies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCopies {
    pub tool: String,
    pub files: Vec<String>,
}

/// The file names the marker line of `readme` declares. A name that is not a plain file name
/// (a path, `..`) is ignored: only the root of a repo is ever compared.
pub(crate) fn declared_files(readme: &str) -> Vec<String> {
    let Some(line) = readme.lines().map(str::trim).find(|line| line.to_lowercase().starts_with(MARKER)) else {
        return Vec::new();
    };
    let names = line.get(MARKER.len()..).unwrap_or_default();
    let plain = |name: &&str| !name.is_empty() && *name != ".." && !name.contains(['/', '\\']);
    names.split(',').map(str::trim).filter(plain).take(FILES_PER_TOOL).map(str::to_string).collect()
}

/// The declarations of every tool in `listing`, read from its README.
pub(crate) fn read_declared(root: &Path, listing: &ToolsListing) -> Vec<ToolCopies> {
    let mut found = Vec::new();
    for tool in &listing.tools {
        let Some(meta) = &tool.readme else { continue };
        let mut bytes = Vec::new();
        let read = std::fs::File::open(root.join(&tool.name).join(meta.file)).and_then(|file| file.take(README_BYTES).read_to_end(&mut bytes));
        if read.is_err() {
            continue;
        }
        let files = declared_files(&decode_text(&bytes));
        if !files.is_empty() {
            found.push(ToolCopies { tool: tool.name.clone(), files });
        }
    }
    found
}

/// Whether the two files hold different bytes. A file that cannot be read is not different.
fn bytes_differ(tool_file: &Path, repo_file: &Path) -> bool {
    let (Ok(tool_meta), Ok(repo_meta)) = (std::fs::metadata(tool_file), std::fs::metadata(repo_file)) else { return false };
    if !tool_meta.is_file() || !repo_meta.is_file() {
        return false;
    }
    if tool_meta.len() != repo_meta.len() {
        return true;
    }
    if tool_meta.len() > COPY_BYTES {
        return false;
    }
    matches!((std::fs::read(tool_file), std::fs::read(repo_file)), (Ok(a), Ok(b)) if a != b)
}

/// The reader of the two files: `(tool, file)` of every declared file the repo root holds with
/// other bytes than the tool folder's. Only declared files that the repo root holds are opened.
pub type Compare = fn(&Path, &[ToolCopies], &Path) -> Vec<(String, String)>;

/// The real reader.
pub const COMPARE: Compare = differing;

fn differing(tools_root: &Path, copies: &[ToolCopies], repo: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for copy in copies {
        for file in &copy.files {
            if bytes_differ(&tools_root.join(&copy.tool).join(file), &repo.join(file)) {
                out.push((copy.tool.clone(), file.clone()));
            }
        }
    }
    out
}

/// One plain line per file of the repo root that differs from the shared tool's. Silent when no
/// tools folder is named, no README declares a copy, the repo holds none of them, or the folder
/// does not answer within `limit` (a switched-off share is never waited for). It writes nothing.
pub fn outdated_copy_lines(db: &Path, repo: &Path, limit: Duration, compare: Compare) -> Vec<String> {
    if limit.is_zero() {
        return Vec::new();
    }
    let Some(root) = settings(db).tools else { return Vec::new() };
    let label = root.display().to_string();
    let Some(cache) = read_cache(db, &label) else { return Vec::new() };
    let present: Vec<ToolCopies> = cache
        .copies
        .iter()
        .map(|copy| ToolCopies { tool: copy.tool.clone(), files: copy.files.iter().filter(|f| repo.join(f).is_file()).cloned().collect() })
        .filter(|copy| !copy.files.is_empty())
        .collect();
    if present.is_empty() {
        return Vec::new();
    }
    let repo = repo.to_path_buf();
    let Some(found) = within(limit, move || compare(&root, &present, &repo)) else { return Vec::new() };
    found
        .into_iter()
        .map(|(tool, file)| {
            format!(
                "[THOR] {file} in this repo differs from the shared tool '{tool}' ({label}). Copy the tool's version over it, run it, and commit it with the repo's own flow."
            )
        })
        .collect()
}
