use rusqlite::{Connection, OpenFlags, Result as SqlResult, params};
use sha2::{Sha256, Digest};
use uuid::Uuid;
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

/// A verdict event: seq, kind, item id and the place its body names, when it names one.
pub type VerdictPlace = (i64, EventKind, String, Option<String>);

/// A firing or verdict event: seq, kind, item id, actor and session.
pub type FiringOrVerdict = (i64, EventKind, String, String, String);

pub struct EventStore {
    conn: Connection,
    /// Opt-in memo of the two by-session reads (`served_ids_in_session`,
    /// `events_of_kinds_in_session`). `None` (the default) means every call
    /// asks SQLite, exactly as before. See `cache_session_reads`.
    session_reads: std::cell::RefCell<Option<SessionReads>>,
}

/// What `EventStore::cache_session_reads` keeps: each by-session read answered
/// from ONE pass over the log instead of one pass per call. `tip` is the
/// highest seq the maps were built at; the log is append-only, so any write
/// (this connection's or another process's) moves the tip and throws the
/// maps away - a stale answer is never served.
#[derive(Default)]
struct SessionReads {
    tip: i64,
    /// session -> the entity ids it was served, sorted, once each.
    served: Option<std::collections::HashMap<String, Vec<String>>>,
    /// the kinds asked for (sorted names joined) -> session -> its events of
    /// those kinds, oldest first.
    by_kinds: std::collections::HashMap<String, std::collections::HashMap<String, Vec<Event>>>,
}

mod append;
mod canonical;
mod event;
mod fts;
mod heads;
mod ingest;
mod open;
mod reads;
mod rows;
mod schema;

pub use canonical::*;
pub use event::*;
pub use fts::*;
use rows::*;

#[cfg(test)]
mod tests;
