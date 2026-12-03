/// One code hit, translated into a type this crate owns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeHit {
    pub path: String,
    pub commit_id: String,
    pub start_line: i64,
    pub end_line: i64,
    pub text: String,
}

/// Where a code answer came from, and whether the world has moved on since -
/// same fields as the code index's own provenance type, owned here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeProvenance {
    pub indexed_commit: String,
    /// `Err(reason)` when the repository could not be reached just now -
    /// never silently treated as "no drift".
    pub current_commit: Result<String, String>,
    pub files_differ: Option<usize>,
    pub uncommitted_changed: Option<usize>,
    /// Set when the index was read from ANOTHER checkout of the repository than the one the
    /// numbers above describe (a session in a linked worktree): where the index came from,
    /// then the checkout that was measured.
    pub other_checkout: Option<(String, String)>,
}

/// The sentence for an answer whose index came from another checkout than the one the session
/// stands in, or `None` when they are the same. Without it a worktree session read "checkout
/// matches" about files of the main checkout.
pub fn other_checkout_line(p: &CodeProvenance) -> Option<String> {
    let (index_read_from, measured_at) = p.other_checkout.as_ref()?;
    Some(format!(
        "Note: the index was read from {index_read_from}, which is another checkout of this repository than {measured_at} \
         (a linked worktree, for example). The lines below are those of {index_read_from}: open the real file in your own \
         checkout before trusting one."
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSearchAnswer {
    pub hits: Vec<CodeHit>,
    pub provenance: CodeProvenance,
    /// Said under the hits when the limit cut the list: more places exist.
    pub note: Option<String>,
}

pub(crate) fn owned_provenance(p: codeindex::Provenance) -> CodeProvenance {
    CodeProvenance {
        indexed_commit: p.indexed_commit,
        current_commit: p.current_commit,
        files_differ: p.files_differ,
        uncommitted_changed: p.uncommitted_changed,
        other_checkout: p.other_checkout.map(|o| (o.index_read_from, o.measured_at)),
    }
}

/// Search the code index at `index_db_path` for `query`, provenance against
/// the repository at `repo_path` on every answer. This is a human-facing
/// lookup, not an injection surface, so the fail-open rule of the hook
/// surfaces does not apply - a broken index or an unreachable repository is returned
/// as a plain `Err`, never swallowed.
pub fn search_code(
    index_db_path: &std::path::Path,
    repo_path: &std::path::Path,
    query: &str,
    limit: usize,
) -> Result<CodeSearchAnswer, String> {
    let store = codeindex::Store::open(index_db_path).map_err(|e| e.to_string())?;
    let answer = codeindex::search(&store, repo_path, query, limit).map_err(|e| e.to_string())?;
    Ok(CodeSearchAnswer {
        note: answer.note(),
        hits: answer
            .hits
            .into_iter()
            .map(|h| CodeHit {
                path: h.path,
                commit_id: h.commit_id,
                start_line: h.start_line,
                end_line: h.end_line,
                text: h.text,
            })
            .collect(),
        provenance: owned_provenance(answer.provenance),
    })
}

/// One place a name was seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSite {
    pub path: String,
    pub line: i64,
}

/// Where a name is defined and where it is used, plus how stale the index is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeUsage {
    pub name: String,
    pub defined_at: Vec<CodeSite>,
    pub referenced_at: Vec<CodeSite>,
    /// How many places the index holds in all; the two lists are cut at the caller's limit.
    pub defined_total: usize,
    pub referenced_total: usize,
    /// The sentences that belong under the lists: what was left out, and what counts as a use.
    pub notes: Vec<String>,
    pub provenance: CodeProvenance,
}

pub(crate) fn owned_sites(sites: Vec<codeindex::Site>) -> Vec<CodeSite> {
    sites.into_iter().map(|s| CodeSite { path: s.path, line: s.line }).collect()
}

/// Who defines and who uses one bare name. Provenance rides along for the same
/// reason it does on `search_code`: a line number from an index three commits
/// behind is a wrong line number, and the caller has to be able to SEE that
/// rather than infer it.
pub fn where_used(
    index_db_path: &std::path::Path,
    repo_path: &std::path::Path,
    name: &str,
    limit: usize,
) -> Result<CodeUsage, String> {
    let store = codeindex::Store::open(index_db_path).map_err(|e| e.to_string())?;
    let usage = codeindex::where_used(&store, name, limit).map_err(|e| e.to_string())?;
    let provenance = codeindex::provenance(&store, repo_path).map_err(|e| e.to_string())?;
    Ok(CodeUsage {
        notes: usage.notes(),
        defined_total: usage.defined_total,
        referenced_total: usage.referenced_total,
        name: usage.name,
        defined_at: owned_sites(usage.defined_at),
        referenced_at: owned_sites(usage.referenced_at),
        provenance: owned_provenance(provenance),
    })
}

/// `path` as the code index spells it: relative to the repository, with forward
/// slashes. An absolute path inside `repo` (what an Edit call carries), written with
/// either slash and in any case on a system that does not tell them apart, loses
/// the repository's folder; a leading `./` goes too. Anything else is returned as
/// written, with its slashes unified.
pub fn repo_relative(repo: &std::path::Path, path: &str) -> String {
    let flat = path.trim().replace('\\', "/");
    let root = repo.to_string_lossy().replace('\\', "/");
    let root = root.trim_end_matches('/');
    let folds = cfg!(windows) || flat.chars().nth(1) == Some(':');
    let (a, b) = if folds { (flat.to_lowercase(), root.to_lowercase()) } else { (flat.clone(), root.to_string()) };
    let inside = !root.is_empty() && a.len() > b.len() && a.starts_with(&b) && a.as_bytes()[b.len()] == b'/';
    let relative = if inside { flat[root.len() + 1..].to_string() } else { flat };
    relative.trim_start_matches("./").to_string()
}

/// What one file defines, in line order. `Ok(None)` means the index has never
/// seen that path at all, which a caller must report as "not indexed" - a
/// different answer from "this file defines nothing".
pub fn outline(
    index_db_path: &std::path::Path,
    path: &str,
) -> Result<Option<Vec<(String, i64)>>, String> {
    let store = codeindex::Store::open(index_db_path).map_err(|e| e.to_string())?;
    if !codeindex::is_indexed(&store, path).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    codeindex::outline(&store, path).map(Some).map_err(|e| e.to_string())
}

/// The code index's own status: which commit it is at, and how far the
/// working copy has drifted since - the code-index half of the `status`
/// command (`crate::status` folds the fact-store half).
pub fn code_index_status(index_db_path: &std::path::Path, repo_path: &std::path::Path) -> Result<CodeProvenance, String> {
    let store = codeindex::Store::open(index_db_path).map_err(|e| e.to_string())?;
    let provenance = codeindex::provenance(&store, repo_path).map_err(|e| e.to_string())?;
    Ok(owned_provenance(provenance))
}
