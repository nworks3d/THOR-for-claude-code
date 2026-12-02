use super::*;

/// Where an answer comes from, and whether the world has moved on since:
/// requirement 2 of the design note - every answer names its commit AND
/// whether the working copy diverges from it. Being behind is fine; being
/// silently behind is not, so a field that could not be determined is
/// `None`, never defaulted to a value that would claim "nothing changed".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub indexed_commit: String,
    /// `Err(reason)` when the repository could not be reached right now
    /// (moved, deleted, no git on PATH, ...) - never silently treated as "no
    /// drift".
    pub current_commit: Result<String, String>,
    /// Files whose blob differs between `indexed_commit` and `current_commit`.
    /// `None` only when `current_commit` itself is `Err`.
    pub files_differ: Option<usize>,
    /// Tracked files with uncommitted changes in the working tree right now.
    /// `None` only when `current_commit` itself is `Err`.
    pub uncommitted_changed: Option<usize>,
    /// Set when the checkout the numbers above describe is NOT the one the
    /// index was read from: a session in a linked worktree measures its own
    /// branch and its own files, while the index holds the main checkout.
    /// `None` when they are the same checkout (or the repository could not be
    /// reached), so a caller that does not print it loses nothing it had.
    pub other_checkout: Option<OtherCheckout>,
}

/// The two checkouts of one repository an answer can be about (see
/// `Provenance::other_checkout`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherCheckout {
    /// Where the index was read from (the folder recorded when it was built).
    pub index_read_from: String,
    /// The checkout the answer's numbers describe.
    pub measured_at: String,
}

/// Whether two folder names given by git are the same place. Both come from
/// `git rev-parse --show-toplevel`, so they share one spelling; slashes and case
/// are folded anyway, because a mismatch here would hide the notice.
fn same_place(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

/// Compute the provenance of the current index state against `path`'s
/// repository. Degrades instead of failing: a repository that cannot be
/// reached right now still returns a `Provenance` (with `current_commit` as
/// `Err`), because "I don't know if this is stale" is itself a valid, honest
/// answer this crate must be able to give.
pub fn provenance(store: &Store, path: &Path) -> Result<Provenance, CodeIndexError> {
    let indexed_commit = store.indexed_commit()?.ok_or(CodeIndexError::NotIndexed)?;

    let not_confirmed = match gitutil::git_verdict(path) {
        gitutil::GitVerdict::Repo => None,
        gitutil::GitVerdict::NoRepo => Some(format!("{} is not inside a git repository", path.display())),
        gitutil::GitVerdict::Refused(said) => Some(format!("git refuses to read {} as you: {said}", path.display())),
        gitutil::GitVerdict::Unavailable(e) => Some(e.to_string()),
    };
    if let Some(why) = not_confirmed {
        return Ok(Provenance {
            indexed_commit,
            current_commit: Err(why),
            files_differ: None,
            uncommitted_changed: None,
            other_checkout: None,
        });
    }
    let root = match gitutil::repo_root(path) {
        Ok(r) => r,
        Err(e) => {
            return Ok(Provenance {
                indexed_commit,
                current_commit: Err(e.to_string()),
                files_differ: None,
                uncommitted_changed: None,
                other_checkout: None,
            })
        }
    };
    let current_commit = gitutil::head_commit(&root).map_err(|e| e.to_string());
    let files_differ = match &current_commit {
        Ok(current) => gitutil::changed_path_count(&root, &indexed_commit, current).ok(),
        Err(_) => None,
    };
    let uncommitted_changed = match &current_commit {
        Ok(_) => gitutil::dirty_file_count(&root).ok(),
        Err(_) => None,
    };
    // A session in a linked worktree is judged against its own branch, but the index
    // may have been read from the main checkout: "checkout matches" about the wrong
    // folder is a stale answer that looks fresh. The numbers above are about `root`;
    // this says when `root` is not where the index came from.
    let measured_at = root.to_string_lossy().into_owned();
    let other_checkout = store
        .repo_root()?
        .filter(|recorded| !same_place(recorded, &measured_at))
        .map(|index_read_from| OtherCheckout { index_read_from, measured_at });
    Ok(Provenance { indexed_commit, current_commit, files_differ, uncommitted_changed, other_checkout })
}

/// A human status line: requirement 4 of the design note. One template
/// covers every reachable state (clean or behind) so there is no branch that
/// can drift from the numbers it reports; only the "repository unreachable"
/// case is genuinely a different sentence, because there is nothing to
/// compare against.
pub fn human_status(p: &Provenance) -> String {
    match &p.current_commit {
        Ok(current) => {
            let differ = p
                .files_differ
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            let uncommitted = p
                .uncommitted_changed
                .map(|n| n.to_string())
                .unwrap_or_else(|| "an unknown number of".to_string());
            let mut line = format!(
                "Index is at commit {}. Your branch is at commit {}. {} file(s) differ between the two. {} file(s) in your working copy are uncommitted changes.",
                p.indexed_commit, current, differ, uncommitted
            );
            if let Some(other) = &p.other_checkout {
                line.push_str(&format!(
                    " Note: the index was read from {}, which is another checkout of this repository than {} (a linked worktree, for example); the numbers above describe {}.",
                    other.index_read_from, other.measured_at, other.measured_at
                ));
            }
            line
        }
        Err(reason) => format!(
            "Index is at commit {}. The repository could not be checked just now ({}), so it is unknown whether your branch or working copy have moved on.",
            p.indexed_commit, reason
        ),
    }
}
