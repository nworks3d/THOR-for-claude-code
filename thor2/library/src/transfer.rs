use super::*;

use serde_json::Value;

impl Library {
    // -------------------------------------------------------------- backup

    /// Write the whole library out as one JSON object per line: every shelf
    /// first, then every entry INCLUDING the retired ones, then every
    /// revision.
    ///
    /// The off-site backup of the event log does not reach this file, so the
    /// library needs an export of its own. Text, one line per thing, so a git
    /// history of it is readable and a half-written file costs one line
    /// rather than the lot. All reads happen in one read transaction, so the
    /// lines describe one moment even while another program writes.
    pub fn export_jsonl(&self, out: &mut impl std::io::Write) -> Result<usize, String> {
        let snapshot = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut n = 0;
        for s in self.shelves()? {
            let line = serde_json::json!({"kind": "shelf", "name": s.name, "note": s.note, "created": s.created});
            writeln!(out, "{line}").map_err(|e| e.to_string())?;
            n += 1;
        }
        let mut stmt = self
            .conn
            .prepare("SELECT id, shelf, title, body, labels, added, updated, retired FROM entry ORDER BY id")
            .map_err(|e| e.to_string())?;
        let entries = stmt
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "kind": "entry",
                    "id": r.get::<_, i64>(0)?,
                    "shelf": r.get::<_, String>(1)?,
                    "title": r.get::<_, String>(2)?,
                    "body": r.get::<_, String>(3)?,
                    "labels": r.get::<_, String>(4)?.split(',').filter(|l| !l.is_empty()).map(str::to_string).collect::<Vec<_>>(),
                    "added": r.get::<_, String>(5)?,
                    "updated": r.get::<_, String>(6)?,
                    "retired": r.get::<_, String>(7)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        for row in entries {
            let line = row.map_err(|e| e.to_string())?;
            writeln!(out, "{line}").map_err(|e| e.to_string())?;
            n += 1;
        }
        // The corrections too, or a restore drops every older version.
        let mut stmt = self
            .conn
            .prepare("SELECT entry_id, title, body, labels, replaced, shelf FROM revision ORDER BY rowid")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "kind": "revision",
                    "entry_id": r.get::<_, i64>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "body": r.get::<_, String>(2)?,
                    "labels": r.get::<_, String>(3)?,
                    "replaced": r.get::<_, String>(4)?,
                    "shelf": r.get::<_, String>(5)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let line = row.map_err(|e| e.to_string())?;
            writeln!(out, "{line}").map_err(|e| e.to_string())?;
            n += 1;
        }
        drop(stmt);
        snapshot.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Rebuild a library from an export. Only into an EMPTY one, and ids are
    /// kept exactly as they were, so every reference to an entry number
    /// survives the restore.
    ///
    /// All or nothing: the whole restore runs in one transaction, and a line
    /// that cannot be read stops it with the line number, leaving the library
    /// empty so the restore can be run again.
    pub fn import_jsonl(&self, text: &str) -> Result<usize, String> {
        let restore = self.conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let existing: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM entry", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if existing > 0 {
            return Err("this library already holds entries - restore into an empty one".to_string());
        }
        let mut n = 0;
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let no = index + 1;
            let v: Value = serde_json::from_str(line).map_err(|e| format!("line {no}: {e}"))?;
            self.import_line(&v).map_err(|e| format!("line {no}: {e}"))?;
            n += 1;
        }
        restore.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    fn import_line(&self, v: &Value) -> Result<(), String> {
        match v.get("kind").and_then(|k| k.as_str()) {
            Some("shelf") => {
                self.conn
                    .execute(
                        "INSERT OR IGNORE INTO shelf (name, note, created) VALUES (?1, ?2, ?3)",
                        (text_field(v, "name")?, text_field(v, "note")?, text_field(v, "created")?),
                    )
                    .map_err(|e| e.to_string())?;
            }
            Some("entry") => {
                let labels = v
                    .get("labels")
                    .and_then(|a| a.as_array())
                    .ok_or("the field 'labels' is missing or not a list")?
                    .iter()
                    .map(|l| l.as_str().map(str::to_string).ok_or("a label is not text"))
                    .collect::<Result<Vec<_>, _>>()?;
                self.conn
                    .execute(
                        "INSERT INTO entry (id, shelf, title, body, labels, added, updated, retired) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        (
                            int_field(v, "id")?,
                            text_field(v, "shelf")?,
                            text_field(v, "title")?,
                            text_field(v, "body")?,
                            labels.join(","),
                            text_field(v, "added")?,
                            text_field(v, "updated")?,
                            text_field(v, "retired")?,
                        ),
                    )
                    .map_err(|e| e.to_string())?;
            }
            Some("revision") => {
                // An export from before entries could move has no shelf on its
                // revisions; the column then keeps its empty default.
                let shelf = match v.get("shelf") {
                    None => "",
                    Some(_) => text_field(v, "shelf")?,
                };
                self.conn
                    .execute(
                        "INSERT INTO revision (entry_id, title, body, labels, replaced, shelf) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        (
                            int_field(v, "entry_id")?,
                            text_field(v, "title")?,
                            text_field(v, "body")?,
                            text_field(v, "labels")?,
                            text_field(v, "replaced")?,
                            shelf,
                        ),
                    )
                    .map_err(|e| e.to_string())?;
            }
            _ => return Err("not a shelf, an entry or a revision".to_string()),
        }
        Ok(())
    }
}

fn text_field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key).and_then(|f| f.as_str()).ok_or_else(|| format!("the field '{key}' is missing or not text"))
}

fn int_field(v: &Value, key: &str) -> Result<i64, String> {
    v.get(key).and_then(|f| f.as_i64()).ok_or_else(|| format!("the field '{key}' is missing or not a number"))
}
