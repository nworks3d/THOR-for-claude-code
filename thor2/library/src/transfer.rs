use super::*;

impl Library {
    // -------------------------------------------------------------- backup

    /// Write the whole library out as one JSON object per line: every shelf
    /// first, then every entry INCLUDING the retired ones.
    ///
    /// WHY THIS EXISTS. The hourly off-site backup exports the event log and
    /// nothing else, so the library was 84 entries living in one
    /// file on one machine with no copy anywhere - the exact shape of loss the
    /// event log was built to make impossible. Text, one line per thing, so a
    /// git history of it is readable and a half-written file costs one line
    /// rather than the lot.
    pub fn export_jsonl(&self, out: &mut impl std::io::Write) -> Result<usize, String> {
        let mut n = 0;
        for s in self.shelves()? {
            let line = serde_json::json!({"kind": "shelf", "name": s.name, "note": s.note, "created": s.created});
            writeln!(out, "{line}").map_err(|e| e.to_string())?;
            n += 1;
        }
        let all = self.rows(
            "SELECT id, shelf, title, body, labels, added, updated, retired FROM entry ORDER BY id",
            [],
        )?;
        let mut retired_reason = std::collections::BTreeMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT id, retired FROM entry").map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (id, why) = row.map_err(|e| e.to_string())?;
                retired_reason.insert(id, why);
            }
        }
        for e in all {
            let line = serde_json::json!({
                "kind": "entry",
                "id": e.id,
                "shelf": e.shelf,
                "title": e.title,
                "body": e.body,
                "labels": e.labels,
                "added": e.added,
                "updated": e.updated,
                "retired": retired_reason.get(&e.id).cloned().unwrap_or_default(),
            });
            writeln!(out, "{line}").map_err(|e| e.to_string())?;
            n += 1;
        }
        // The corrections too, or a restore quietly drops every older version
        // and "nothing is ever lost" stops being true the moment you need it.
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
        Ok(n)
    }

    /// Rebuild a library from an export. Only into an EMPTY one, and ids are
    /// kept exactly as they were, so every reference to an entry number
    /// survives the restore - a backup that renumbers what it restores is a
    /// backup that quietly breaks every pointer into it.
    pub fn import_jsonl(&self, text: &str) -> Result<usize, String> {
        let existing: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM entry", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if existing > 0 {
            return Err("this library already holds entries - restore into an empty one".to_string());
        }
        let mut n = 0;
        for (no, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let v: serde_json::Value =
                serde_json::from_str(line).map_err(|e| format!("line {}: {e}", no + 1))?;
            match v.get("kind").and_then(|k| k.as_str()) {
                Some("shelf") => {
                    self.conn
                        .execute(
                            "INSERT OR IGNORE INTO shelf (name, note, created) VALUES (?1, ?2, ?3)",
                            (
                                v["name"].as_str().unwrap_or_default(),
                                v["note"].as_str().unwrap_or_default(),
                                v["created"].as_str().unwrap_or_default(),
                            ),
                        )
                        .map_err(|e| e.to_string())?;
                }
                Some("entry") => {
                    let labels: Vec<String> = v["labels"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    self.conn
                        .execute(
                            "INSERT INTO entry (id, shelf, title, body, labels, added, updated, retired)                              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                            (
                                v["id"].as_i64().unwrap_or_default(),
                                v["shelf"].as_str().unwrap_or_default(),
                                v["title"].as_str().unwrap_or_default(),
                                v["body"].as_str().unwrap_or_default(),
                                labels.join(","),
                                v["added"].as_str().unwrap_or_default(),
                                v["updated"].as_str().unwrap_or_default(),
                                v["retired"].as_str().unwrap_or_default(),
                            ),
                        )
                        .map_err(|e| e.to_string())?;
                }
                Some("revision") => {
                    self.conn
                        .execute(
                            "INSERT INTO revision (entry_id, title, body, labels, replaced) \
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            (
                                v["entry_id"].as_i64().unwrap_or_default(),
                                v["title"].as_str().unwrap_or_default(),
                                v["body"].as_str().unwrap_or_default(),
                                v["labels"].as_str().unwrap_or_default(),
                                v["replaced"].as_str().unwrap_or_default(),
                            ),
                        )
                        .map_err(|e| e.to_string())?;
                }
                _ => return Err(format!("line {}: not a shelf, an entry or a revision", no + 1)),
            }
            n += 1;
        }
        Ok(n)
    }
}
