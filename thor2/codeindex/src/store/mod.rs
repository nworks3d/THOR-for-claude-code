//! The sqlite-backed index: one `repo_meta` row naming the repository root
//! and the commit the whole index is at, one `file` row per indexed text
//! file (path, git blob id, the commit its content was last read from), and
//! one `chunk` row per stored piece of that file's text (see
//! `chunk::chunk_text`).
//!
//! This is a lookup table, not the append-only hash-chained log `thor-core`
//! keeps for facts: code is an archive here (requirement 5 of the design
//! note this crate was built against) - there is no serve path, no
//! injection, nothing fires on its own. The only way anything here is ever
//! read is a caller explicitly asking `search` or `status` a question.

use rusqlite::{params, Connection, OptionalExtension};

use std::path::Path;
use crate::chunk::{chunk_text, looks_binary};
use crate::gitutil::{self, ChangedPath, GitError};

/// Everything that can go wrong building, refreshing or reading the index.
/// Every variant is meant to be shown to the caller - a codeindex operation
/// is always "read and answer" or "write and declare", and per this crate's
/// own status contract (requirement 4) neither one may fail silently.
#[derive(Debug)]
pub enum CodeIndexError {
    /// `path` is not inside a git working tree - refused, not guessed at.
    NotAGitRepo(std::path::PathBuf),
    /// A real repository git will not read as this user. Kept apart from
    /// `NotAGitRepo` because the fix is completely different, and calling
    /// this one "not a repository" sends people looking for the wrong thing.
    GitRefusesRepo { path: std::path::PathBuf, said: String },
    Git(GitError),
    Sql(rusqlite::Error),
    /// `refresh` was called before `build_full` ever ran against this store.
    NotIndexed,
}

impl std::fmt::Display for CodeIndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodeIndexError::NotAGitRepo(p) => {
                write!(f, "{} is not inside a git repository - codeindex only ever indexes from git, so there is nothing to read here. Run `git init` there first if this is meant to be code", p.display())
            }
            CodeIndexError::GitRefusesRepo { path, said } => write!(
                f,
                "{} IS a git repository, but git refuses to read it as you: {said}. This is what a repository on a \
                 network share looks like - the folder is owned by another account. Trust it once with \
                 `git config --global --add safe.directory '%(prefix)///<server>/<share>/<path to the repo>'` and \
                 build the index again",
                path.display()
            ),
            CodeIndexError::Git(e) => write!(f, "{e}"),
            CodeIndexError::Sql(e) => write!(f, "index store error: {e}"),
            CodeIndexError::NotIndexed => {
                write!(f, "no index exists yet for this store - call build_full before refresh or search")
            }
        }
    }
}

impl std::error::Error for CodeIndexError {}

impl From<GitError> for CodeIndexError {
    fn from(e: GitError) -> Self {
        CodeIndexError::Git(e)
    }
}

impl From<rusqlite::Error> for CodeIndexError {
    fn from(e: rusqlite::Error) -> Self {
        CodeIndexError::Sql(e)
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open (creating if needed) a code index at `path`.
    pub fn open(path: &Path) -> Result<Self, CodeIndexError> {
        let conn = Connection::open(path)?;
        Self::init(&conn)?;
        Ok(Store { conn })
    }

    pub fn in_memory() -> Result<Self, CodeIndexError> {
        let conn = Connection::open_in_memory()?;
        Self::init(&conn)?;
        Ok(Store { conn })
    }

    fn init(conn: &Connection) -> Result<(), CodeIndexError> {
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS repo_meta (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                repo_root TEXT NOT NULL,
                indexed_commit TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS file (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                blob_id TEXT NOT NULL,
                commit_id TEXT NOT NULL,
                size INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_file_path ON file(path);
            CREATE TABLE IF NOT EXISTS chunk (
                id INTEGER PRIMARY KEY,
                file_id INTEGER NOT NULL REFERENCES file(id) ON DELETE CASCADE,
                chunk_index INTEGER NOT NULL,
                start_line INTEGER NOT NULL,
                end_line INTEGER NOT NULL,
                text TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_chunk_file ON chunk(file_id);
            ",
        )?;
        // Symbols live in this same database, written in the same transaction
        // as the chunk they came from, so there is no sidecar to drift and no
        // rebuild command anyone has to remember (CONTRACT R7).
        crate::symbols::init(conn)?;
        Ok(())
    }

    /// Read access to the underlying connection for the sibling query modules
    /// in this crate. Not public outside it: everything a caller needs is a
    /// function here or in `symbols`, so nobody assembles their own SQL
    /// against a schema they do not own.
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }

    /// The commit the index as a whole is at, if anything has been indexed.
    pub fn indexed_commit(&self) -> Result<Option<String>, CodeIndexError> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT indexed_commit FROM repo_meta WHERE id = 1", [], |r| r.get(0))
            .optional()?;
        Ok(v)
    }

    pub fn repo_root(&self) -> Result<Option<String>, CodeIndexError> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT repo_root FROM repo_meta WHERE id = 1", [], |r| r.get(0))
            .optional()?;
        Ok(v)
    }

    pub fn file_count(&self) -> Result<i64, CodeIndexError> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM file", [], |r| r.get(0))?)
    }

    pub fn chunk_count(&self) -> Result<i64, CodeIndexError> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM chunk", [], |r| r.get(0))?)
    }
}

mod build;
mod provenance;
mod search;

pub use build::*;
pub use provenance::*;
pub use search::*;

#[cfg(test)]
mod tests;
