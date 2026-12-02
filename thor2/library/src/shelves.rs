use super::*;

impl Library {
    /// Open (or create) the library beside wherever the caller keeps it.
    /// Its own file, always - never the event store's.
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| format!("cannot open the library at {}: {e}", path.display()))?;
        // WAIT FOR A BUSY WRITER INSTEAD OF FAILING AT ONCE. Three programs
        // reach this file - the connector when it files something, the drain
        // when it replays a filing captured away from the desk, and the hourly
        // backup while it reads - and without this the second one gets
        // "database is locked" the instant they overlap. The event store has
        // done exactly this since it was written; the library was missing it.
        conn.busy_timeout(std::time::Duration::from_secs(5))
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
        // A library made before entries could move has no `shelf` on its
        // revisions. Added here rather than in a migration step somebody has
        // to remember to run.
        let has_shelf = conn
            .prepare("SELECT shelf FROM revision LIMIT 1")
            .map(|_| true)
            .unwrap_or(false);
        if !has_shelf {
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

    /// Create a shelf. THE OWNER'S CALL, NEVER AN AGENT'S.
    ///
    /// An agent that finds no fitting shelf has exactly one correct move: ask.
    /// This function cannot tell who is calling it, so the honest guarantee is
    /// the one it CAN give - the ceiling below, the flat-name rule, and the
    /// fact that every shelf carries the date it appeared, so a shelf that was
    /// invented rather than asked for is visible afterwards.
    pub fn create_shelf(&self, name: &str, note: &str) -> Result<(), Refusal> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Refusal::new("a shelf with no name", "give it a short, plain name - the word you would use out loud"));
        }
        // Flat, and it has to be enforced rather than assumed: nesting is
        // exactly how the code side sprawled, and it always starts with one
        // reasonable-looking "eten/bbq".
        if name.contains(['/', '\\', ':', '.']) {
            return Err(Refusal::new(
                format!("'{name}' looks like a path, and shelves do not nest"),
                "use one flat name. If a shelf is getting broad, that is what labels inside it are for",
            ));
        }
        if name.chars().count() > 24 {
            return Err(Refusal::new(
                format!("'{name}' is too long for a shelf name"),
                "keep it under 25 characters - a shelf name is a label on a spine, not a description",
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
