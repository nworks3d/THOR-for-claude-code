use super::*;

impl Library {
    /// Open (or create) the library beside wherever the caller keeps it.
    /// Its own file, always - never the event store's.
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| format!("cannot open the library at {}: {e}", path.display()))?;
        // Three programs reach this file (the connector when it files
        // something, the drain when it replays a captured filing, the backup
        // while it reads), so a busy writer is waited for instead of failing
        // the second program with "database is locked".
        conn.busy_timeout(BUSY_WAIT)
            .map_err(|e| format!("cannot prepare the library: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS shelf (
                 name    TEXT PRIMARY KEY,
                 note    TEXT NOT NULL DEFAULT '',
                 created TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS entry (
                 id      INTEGER PRIMARY KEY AUTOINCREMENT,
                 shelf   TEXT NOT NULL REFERENCES shelf(name),
                 title   TEXT NOT NULL,
                 body    TEXT NOT NULL DEFAULT '',
                 labels  TEXT NOT NULL DEFAULT '',
                 added   TEXT NOT NULL,
                 updated TEXT NOT NULL,
                 retired TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS entry_by_shelf ON entry(shelf);
             CREATE TABLE IF NOT EXISTS revision (
                 entry_id INTEGER NOT NULL REFERENCES entry(id),
                 title    TEXT NOT NULL,
                 body     TEXT NOT NULL,
                 labels   TEXT NOT NULL DEFAULT '',
                 replaced TEXT NOT NULL,
                 shelf    TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS revision_by_entry ON revision(entry_id);",
        )
        .map_err(|e| format!("cannot prepare the library: {e}"))?;
        // A library created before entries could move has no `shelf` column on
        // its revisions; it is added on open so no separate migration step is
        // needed.
        let has_shelf: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('revision') WHERE name = 'shelf'", [], |r| r.get(0))
            .map_err(|e| format!("cannot prepare the library: {e}"))?;
        if has_shelf == 0 {
            conn.execute_batch("ALTER TABLE revision ADD COLUMN shelf TEXT NOT NULL DEFAULT '';")
                .map_err(|e| format!("cannot prepare the library: {e}"))?;
        }
        Ok(Library { conn })
    }

    // ------------------------------------------------------------- shelves

    pub fn shelves(&self) -> Result<Vec<Shelf>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT s.name, s.note, s.created,
                        (SELECT COUNT(*) FROM entry e WHERE e.shelf = s.name AND e.retired = '')
                 FROM shelf s ORDER BY s.name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(Shelf {
                    name: r.get(0)?,
                    note: r.get(1)?,
                    created: r.get(2)?,
                    entries: r.get::<_, i64>(3)? as usize,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Create a shelf. This is the owner's call, never an agent's: an agent
    /// that finds no fitting shelf asks. The function cannot tell who calls
    /// it, so it guarantees what it can: the ceiling, the flat-name rule, and
    /// the creation date on every shelf, which makes an invented shelf visible
    /// afterwards.
    pub fn create_shelf(&self, name: &str, note: &str) -> Result<(), Refusal> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Refusal::new("a shelf with no name", "give it a short, plain name - the word you would use out loud"));
        }
        // Shelves are flat: nesting starts with one reasonable-looking
        // "eten/bbq" and ends in sprawl, so it is refused here.
        if name.contains(['/', '\\', ':', '.']) {
            return Err(Refusal::new(
                format!("'{name}' looks like a path, and shelves do not nest"),
                "use one flat name. If a shelf is getting broad, that is what labels inside it are for",
            ));
        }
        if name.chars().count() > SHELF_NAME_AT_MOST {
            return Err(Refusal::new(
                format!("'{name}' is too long for a shelf name"),
                format!("keep it to {SHELF_NAME_AT_MOST} characters or fewer - a shelf name is a label on a spine, not a description"),
            ));
        }
        let existing = self.shelves().map_err(|e| Refusal::new(e, "the library could not be read"))?;
        if let Some(hit) = existing.iter().find(|s| s.name.eq_ignore_ascii_case(name)) {
            return Err(Refusal::new(
                format!("a shelf called '{}' already exists", hit.name),
                "put the entry on that one",
            ));
        }
        if existing.len() >= MAX_SHELVES {
            return Err(Refusal::new(
                format!("the library already holds {MAX_SHELVES} shelves, which is the ceiling"),
                "merge two that overlap before adding another. The ceiling is deliberate: a list you cannot hold in your head is the crowding this library was built to avoid",
            ));
        }
        self.conn
            .execute("INSERT INTO shelf (name, note, created) VALUES (?1, ?2, ?3)", (name, note.trim(), time::today()))
            .map_err(|e| Refusal::new(format!("the shelf could not be written: {e}"), "try again"))?;
        Ok(())
    }

    /// The labels in use on one shelf, with how many entries carry each. What
    /// a big shelf is filtered by, and the answer to "what is in here".
    pub fn labels(&self, shelf: &str) -> Result<Vec<(String, usize)>, String> {
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for entry in self.entries(shelf, None)? {
            for label in entry.labels {
                *counts.entry(label).or_default() += 1;
            }
        }
        Ok(counts.into_iter().collect())
    }
}
