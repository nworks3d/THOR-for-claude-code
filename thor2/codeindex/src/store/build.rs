use super::*;

/// Insert one file's row and its chunks from freshly read blob content.
/// Callers are responsible for removing any existing row for `path` first
/// (a plain insert, never an upsert, keeps this one code path identical for
/// both a brand new file and a changed one). A binary blob writes nothing
/// and returns `false`, so a caller can tell "indexed" from "skipped".
/// Shared by `build_full` and `refresh`'s single-file reread, so a full
/// build and an incremental update can never disagree about how a file is
/// stored.
fn insert_file(
    tx: &rusqlite::Transaction,
    path: &str,
    blob_id: &str,
    commit: &str,
    content: &[u8],
) -> Result<bool, CodeIndexError> {
    if looks_binary(content) {
        return Ok(false);
    }
    let text = String::from_utf8_lossy(content);
    let chunks = chunk_text(&text);
    tx.execute(
        "INSERT INTO file (path, blob_id, commit_id, size) VALUES (?, ?, ?, ?)",
        params![path, blob_id, commit, content.len() as i64],
    )?;
    let file_id = tx.last_insert_rowid();
    for c in &chunks {
        tx.execute(
            "INSERT INTO chunk (file_id, chunk_index, start_line, end_line, text) VALUES (?, ?, ?, ?, ?)",
            params![file_id, c.chunk_index, c.start_line, c.end_line, c.text],
        )?;
        crate::symbols::record_chunk(tx, tx.last_insert_rowid(), &c.text, c.start_line)?;
    }
    Ok(true)
}

/// Outcome of a full build: everything the index knows was thrown away and
/// rebuilt from the current HEAD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStats {
    pub commit: String,
    pub files_indexed: usize,
    pub files_skipped_binary: usize,
    pub chunks_written: usize,
}

/// Build the index from scratch at the repository's current HEAD. Every
/// existing file/chunk row is discarded first, so the result never carries
/// forward a row a later refresh should have removed. `path` may be any
/// directory inside the working tree; the actual root git reports is what
/// gets stored.
pub fn build_full(store: &mut Store, path: &Path) -> Result<BuildStats, CodeIndexError> {
    match gitutil::git_verdict(path) {
        gitutil::GitVerdict::Repo => {}
        gitutil::GitVerdict::NoRepo => return Err(CodeIndexError::NotAGitRepo(path.to_path_buf())),
        gitutil::GitVerdict::Refused(said) => {
            return Err(CodeIndexError::GitRefusesRepo { path: path.to_path_buf(), said })
        }
    }
    let root = gitutil::repo_root(path)?;
    let commit = gitutil::head_commit(&root)?;
    let entries = gitutil::list_tree(&root, &commit)?;

    let tx = store.conn.unchecked_transaction()?;
    tx.execute("DELETE FROM chunk", [])?;
    tx.execute("DELETE FROM file", [])?;

    let mut files_indexed = 0usize;
    let mut files_skipped_binary = 0usize;
    for entry in &entries {
        let content = gitutil::read_blob(&root, &entry.blob_id)?;
        if insert_file(&tx, &entry.path, &entry.blob_id, &commit, &content)? {
            files_indexed += 1;
        } else {
            files_skipped_binary += 1;
        }
    }
    tx.execute(
        "INSERT INTO repo_meta (id, repo_root, indexed_commit) VALUES (1, ?, ?)
         ON CONFLICT(id) DO UPDATE SET repo_root = excluded.repo_root, indexed_commit = excluded.indexed_commit",
        params![root.to_string_lossy(), commit],
    )?;
    let chunks_written: i64 = tx.query_row("SELECT COUNT(*) FROM chunk", [], |r| r.get(0))?;
    tx.commit()?;

    Ok(BuildStats { commit, files_indexed, files_skipped_binary, chunks_written: chunks_written as usize })
}

/// Outcome of a refresh: which commit the index moved from and to, and how
/// many files were actually reread. `no_op` is true when the index was
/// already at the repository's current HEAD - the cheap path that costs one
/// `git rev-parse` and touches no file content at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshStats {
    pub previous_commit: String,
    pub new_commit: String,
    pub files_changed: usize,
    pub files_deleted: usize,
    pub no_op: bool,
}

/// Bring an existing index up to the repository's current HEAD by rereading
/// only the files git's own tree diff reports as different between the
/// previously indexed commit and the new one (requirement 3: a refresh never
/// needs a full reindex). Errors with `NotIndexed` if `build_full` never ran.
pub fn refresh(store: &mut Store, path: &Path) -> Result<RefreshStats, CodeIndexError> {
    match gitutil::git_verdict(path) {
        gitutil::GitVerdict::Repo => {}
        gitutil::GitVerdict::NoRepo => return Err(CodeIndexError::NotAGitRepo(path.to_path_buf())),
        gitutil::GitVerdict::Refused(said) => {
            return Err(CodeIndexError::GitRefusesRepo { path: path.to_path_buf(), said })
        }
    }
    let root = gitutil::repo_root(path)?;
    let previous_commit = store.indexed_commit()?.ok_or(CodeIndexError::NotIndexed)?;
    let new_commit = gitutil::head_commit(&root)?;

    if previous_commit == new_commit {
        // The cheap no-op path: one git call already answered, nothing else
        // to check, no file content touched.
        return Ok(RefreshStats {
            previous_commit: previous_commit.clone(),
            new_commit,
            files_changed: 0,
            files_deleted: 0,
            no_op: true,
        });
    }

    let changes = gitutil::changed_paths(&root, &previous_commit, &new_commit)?;
    let mut files_changed = 0usize;
    let mut files_deleted = 0usize;

    let tx = store.conn.unchecked_transaction()?;
    for change in &changes {
        match change {
            ChangedPath::Added(path) | ChangedPath::Modified(path) => {
                reread_one(&tx, &root, path, &new_commit)?;
                files_changed += 1;
            }
            ChangedPath::Deleted(path) => {
                tx.execute("DELETE FROM file WHERE path = ?", [path])?;
                files_deleted += 1;
            }
            ChangedPath::Renamed { from, to } => {
                tx.execute("DELETE FROM file WHERE path = ?", [from])?;
                reread_one(&tx, &root, to, &new_commit)?;
                files_changed += 1;
            }
        }
    }
    tx.execute(
        "UPDATE repo_meta SET indexed_commit = ? WHERE id = 1",
        params![new_commit],
    )?;
    tx.commit()?;

    Ok(RefreshStats { previous_commit, new_commit, files_changed, files_deleted, no_op: false })
}

/// Reread exactly one path's current blob at `commit` and replace its row +
/// chunks. Looks up the blob id with a single targeted `ls-tree <path>`
/// (see `gitutil::blob_at`), never a whole-tree listing, so a refresh's
/// cost stays proportional to the number of CHANGED files, never the size
/// of the repository.
fn reread_one(
    tx: &rusqlite::Transaction,
    root: &Path,
    path: &str,
    commit: &str,
) -> Result<(), CodeIndexError> {
    tx.execute("DELETE FROM file WHERE path = ?", [path])?;
    let Some(entry) = gitutil::blob_at(root, commit, path)? else {
        // Reported as added/modified by the diff but gone by the time we
        // looked (e.g. replaced by a directory) - nothing sane to store,
        // treat as removed rather than guessing.
        return Ok(());
    };
    let content = gitutil::read_blob(root, &entry.blob_id)?;
    insert_file(tx, path, &entry.blob_id, commit, &content)?;
    Ok(())
}
