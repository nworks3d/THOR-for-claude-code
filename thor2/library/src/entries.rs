use super::*;

impl Library {
    // ------------------------------------------------------------- entries

    /// File an entry. Refused without a shelf that already exists, and refused
    /// when the same shelf already holds something this close to it.
    pub fn add(&self, shelf: &str, title: &str, body: &str, labels: &[String]) -> Result<i64, Refusal> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Refusal::new(
                "an entry with no title",
                "give it one line that stands on its own - that line IS the index, and it is all a shelf listing shows",
            ));
        }
        if title.contains('\n') {
            return Err(Refusal::new(
                "the title runs over more than one line",
                "keep the title to one line and put the rest in the body",
            ));
        }
        if title.chars().count() > TITLE_AT_MOST {
            return Err(Refusal::new(
                format!("the title is {} characters, and it is the whole index line", title.chars().count()),
                format!("keep it under {TITLE_AT_MOST} - say the one thing it is and move the detail into the body"),
            ));
        }
        let shelves = self.shelves().map_err(|e| Refusal::new(e, "the library could not be read"))?;
        let Some(shelf) = shelves.iter().find(|s| s.name.eq_ignore_ascii_case(shelf.trim())) else {
            return Err(Refusal::new(
                format!("there is no shelf called '{}'", shelf.trim()),
                format!(
                    "put it on one of these: {}. If none of them fits, ASK the owner whether this needs a new shelf and what to call it - never invent one, and never file something where it does not belong just to get past this",
                    shelf_names(&shelves)
                ),
            ));
        };
        if let Some(twin) = self.near_duplicate(&shelf.name, title)? {
            return Err(Refusal::new(
                format!("'{}' is already on this shelf, as entry {}", twin.title, twin.id),
                "revise that one instead of adding a second copy of the same thing",
            ));
        }
        let now = time::today();
        self.conn
            .execute(
                "INSERT INTO entry (shelf, title, body, labels, added, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                (&shelf.name, title, body.trim(), normalize_labels(labels), &now),
            )
            .map_err(|e| Refusal::new(format!("the entry could not be written: {e}"), "try again"))?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Everything on one shelf, oldest first, optionally narrowed to a label.
    pub fn entries(&self, shelf: &str, label: Option<&str>) -> Result<Vec<Entry>, String> {
        let all = self.rows("SELECT id, shelf, title, body, labels, added, updated, retired FROM entry WHERE shelf = ?1 COLLATE NOCASE AND retired = '' ORDER BY added, id", [shelf])?;
        let Some(label) = label.map(str::trim).filter(|l| !l.is_empty()) else { return Ok(all) };
        let want = label.to_lowercase();
        Ok(all.into_iter().filter(|e| e.labels.contains(&want)).collect())
    }

    pub fn get(&self, id: i64) -> Result<Option<Entry>, String> {
        let rows = self.rows(
            "SELECT id, shelf, title, body, labels, added, updated, retired FROM entry WHERE id = ?1",
            rusqlite::params![id],
        )?;
        Ok(rows.into_iter().next())
    }

    /// Retire an entry. NOTHING IS EVER DELETED: it stops appearing in the
    /// shelf listing and in search, and `get` still returns it whole. A
    /// library that can lose things is a library you have to keep a copy of.
    pub fn retire(&self, id: i64, why: &str) -> Result<(), Refusal> {
        let why = why.trim();
        if why.is_empty() {
            return Err(Refusal::new(
                "retiring without a reason",
                "say why in a few words - it is the only thing that explains the gap later",
            ));
        }
        let n = self
            .conn
            .execute("UPDATE entry SET retired = ?2, updated = ?3 WHERE id = ?1 AND retired = ''", (id, why, time::today()))
            .map_err(|e| Refusal::new(e.to_string(), "try again"))?;
        if n == 0 {
            return Err(Refusal::new(format!("no live entry {id}"), "check the id, or it was already retired"));
        }
        Ok(())
    }

    /// Correct an entry that already exists, keeping its number.
    ///
    /// WHY THIS EXISTS. the only way to fix a title, a typo
    /// or a wrong label was to retire the entry and file a new one - which
    /// changes the number every reference points at, and splits one thing's
    /// story across two entries. The code lane has had `revise` from the
    /// start, for exactly the reason its own doctrine gives: a memory is to
    /// MAINTAIN, not only to fill.
    ///
    /// NOTHING IS LOST: the version being replaced is copied into `revision`
    /// first, so `history` can walk what an entry said before. Same promise
    /// the event log makes, kept the cheap way.
    pub fn revise(
        &self,
        id: i64,
        title: Option<&str>,
        body: Option<&str>,
        labels: Option<&[String]>,
    ) -> Result<(), Refusal> {
        let Some(current) = self.get(id).map_err(|e| Refusal::new(e, "the library could not be read"))? else {
            return Err(Refusal::new(format!("no entry {id}"), "check the number in the shelf listing"));
        };
        let new_title = title.map(str::trim).unwrap_or(current.title.as_str());
        if new_title.is_empty() {
            return Err(Refusal::new("a title that is now empty", "give it one line that stands on its own"));
        }
        if new_title.contains('\n') {
            return Err(Refusal::new("the title runs over more than one line", "keep the title to one line"));
        }
        if new_title.chars().count() > TITLE_AT_MOST {
            return Err(Refusal::new(
                format!("the title is {} characters, and it is the whole index line", new_title.chars().count()),
                format!("keep it under {TITLE_AT_MOST}"),
            ));
        }
        if title.is_some() && new_title != current.title {
            if let Some(twin) = self.near_duplicate(&current.shelf, new_title)? {
                if twin.id != id {
                    return Err(Refusal::new(
                        format!("'{}' is already on this shelf, as entry {}", twin.title, twin.id),
                        "revise that one instead, or give this one a title that tells them apart",
                    ));
                }
            }
        }
        let now = time::today();
        self.conn
            .execute(
                "INSERT INTO revision (entry_id, title, body, labels, replaced, shelf) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (id, &current.title, &current.body, current.labels.join(","), &now, &current.shelf),
            )
            .map_err(|e| Refusal::new(format!("the old version could not be kept: {e}"), "nothing was changed"))?;
        self.conn
            .execute(
                "UPDATE entry SET title = ?2, body = ?3, labels = ?4, updated = ?5 WHERE id = ?1",
                (
                    id,
                    new_title,
                    body.map(str::trim).unwrap_or(current.body.as_str()),
                    labels.map(normalize_labels).unwrap_or_else(|| current.labels.join(",")),
                    &now,
                ),
            )
            .map_err(|e| Refusal::new(format!("the entry could not be written: {e}"), "try again"))?;
        Ok(())
    }

    /// What this entry said before, oldest first. Empty when it was never
    /// corrected - which is a different answer from "no such entry", and the
    /// caller can tell because `get` answers that one.
    pub fn history(&self, id: i64) -> Result<Vec<(String, String, String, String)>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT replaced, title, body, shelf FROM revision WHERE entry_id = ?1 ORDER BY rowid")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    /// Move an entry to another shelf, keeping its number and its history.
    ///
    /// The repair for a misfile. Without it the only way was to retire the
    /// entry and file it again, which changes the number every reference
    /// points at and splits one thing's story in two.
    pub fn move_to(&self, id: i64, shelf: &str) -> Result<(), Refusal> {
        let Some(entry) = self.get(id).map_err(|e| Refusal::new(e, "the library could not be read"))? else {
            return Err(Refusal::new(format!("no entry {id}"), "check the number in the shelf listing"));
        };
        let shelves = self.shelves().map_err(|e| Refusal::new(e, "the library could not be read"))?;
        let Some(target) = shelves.iter().find(|s| s.name.eq_ignore_ascii_case(shelf.trim())) else {
            return Err(Refusal::new(
                format!("there is no shelf called '{}'", shelf.trim()),
                format!("move it to one of these: {}", shelf_names(&shelves)),
            ));
        };
        if target.name.eq_ignore_ascii_case(&entry.shelf) {
            return Err(Refusal::new(
                format!("entry {id} is already on '{}'", entry.shelf),
                "name the shelf it should move to",
            ));
        }
        if let Some(twin) = self.near_duplicate(&target.name, &entry.title)? {
            return Err(Refusal::new(
                format!("'{}' is already on '{}', as entry {}", twin.title, target.name, twin.id),
                "fold the two together instead of keeping both",
            ));
        }
        let now = time::today();
        self.conn
            .execute(
                "INSERT INTO revision (entry_id, title, body, labels, replaced, shelf) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                (id, &entry.title, &entry.body, entry.labels.join(","), &now, &entry.shelf),
            )
            .map_err(|e| Refusal::new(format!("the old version could not be kept: {e}"), "nothing was changed"))?;
        self.conn
            .execute("UPDATE entry SET shelf = ?2, updated = ?3 WHERE id = ?1", (id, &target.name, &now))
            .map_err(|e| Refusal::new(format!("the entry could not be moved: {e}"), "try again"))?;
        Ok(())
    }

    // ------------------------------------------------------------ internals

    fn near_duplicate(&self, shelf: &str, title: &str) -> Result<Option<Entry>, Refusal> {
        let existing = self
            .entries(shelf, None)
            .map_err(|e| Refusal::new(e, "the library could not be read"))?;
        let want = tokens(&title.to_lowercase());
        Ok(existing.into_iter().find(|e| overlap(&want, &tokens(&e.title.to_lowercase())) >= DUPLICATE_AT))
    }

    pub(crate) fn rows<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<Vec<Entry>, String> {
        let mut stmt = self.conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params, |r| {
                let labels: String = r.get(4)?;
                let retired: String = r.get(7)?;
                Ok(Entry {
                    id: r.get(0)?,
                    shelf: r.get(1)?,
                    title: r.get(2)?,
                    body: r.get(3)?,
                    labels: labels.split(',').filter(|l| !l.is_empty()).map(str::to_string).collect(),
                    added: r.get(5)?,
                    updated: r.get(6)?,
                    retired: !retired.is_empty(),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }
}
