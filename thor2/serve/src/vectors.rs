//! The precomputed dense vector sidecar for surface 4's meaning search
//! (feature `semantic`) - a separate SQLite file next to the main event log,
//! never inside it: DERIVED, not authoritative. Delete this file and
//! `lookup::search_best_effort` silently degrades to plain text match;
//! rebuilding is always `build` run once more, over whatever is live right
//! now. Keeping it out of the append-only log preserves that log's purity
//! (a pure hash-chained fact history) and makes the vectors trivially
//! rebuildable and deletable without ever touching the source of truth.
//!
//! Keyed by the item's own `id` (the same stable entity id every other
//! surface in this workspace already uses - `lookup::LookupHit::id`,
//! `audit::audit_rows`, ...), never by event seq: a `revise` keeps the id but
//! changes the body, so a vector recorded under an id can go stale in place.
//! That is exactly what `content_hash` catches (`report`'s `stale` count) -
//! a revised item's text changed, but its stored vector still describes the
//! OLD text, and using it for scoring without noticing would be exactly the
//! "silently wrong answer" this workspace exists to prevent.

use crate::embed::Embedder;
use crate::live::{live_items, LiveItem};
use crate::semantic_paths::{DIM, MODEL_ID};
use anyhow::{bail, Result};
use model::item::Kind;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use thor_core::event_store::EventStore;

/// The dense sidecar. Owns its own SQLite connection.
pub struct VectorStore {
    conn: Connection,
}

impl VectorStore {
    /// Open (creating if absent) the sidecar at `path`, ensuring the schema.
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        // WAL so a search READ never blocks behind a `vectors build` WRITE.
        // synchronous=NORMAL is enough: this sidecar is derived and always
        // rebuildable, so it does not need the main log's FULL-fsync
        // durability.
        conn.execute_batch("PRAGMA journal_mode = WAL")?;
        conn.execute_batch("PRAGMA synchronous = NORMAL")?;
        conn.execute_batch(
            // `part` is which piece of the item's text this vector covers, 0
            // for the first. One row per part instead of one per item: see
            // `get_many_best` for the defect that change closes. An older
            // sidecar has no `part` column at all, so it is simply rebuilt -
            // this file is derived and always rebuildable, which is exactly
            // why it may carry a schema that moves.
            "CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS vec(id TEXT NOT NULL, part INTEGER NOT NULL DEFAULT 0, content_hash TEXT NOT NULL, v BLOB NOT NULL, PRIMARY KEY (id, part));",
        )?;

        // A sidecar written before parts existed still has the one-row-per-id
        // table, and `CREATE TABLE IF NOT EXISTS` leaves it exactly as it is -
        // so the first write would fail with "no column named part". Drop and
        // recreate rather than ALTER: this file is derived and rebuilt from the
        // log in one command, so throwing it away costs a rebuild and nothing
        // else, while a half-migrated sidecar would keep answering with vectors
        // whose provenance nobody can state.
        let has_part: bool = conn
            .prepare("PRAGMA table_info(vec)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .flatten()
            .any(|name| name == "part");
        if !has_part {
            conn.execute_batch(
                "DROP TABLE vec;
                 CREATE TABLE vec(id TEXT NOT NULL, part INTEGER NOT NULL DEFAULT 0, content_hash TEXT NOT NULL, v BLOB NOT NULL, PRIMARY KEY (id, part));
                 DELETE FROM meta WHERE k='model_id';",
            )?;
        }
        Ok(Self { conn })
    }

    /// The `model_id` that produced the stored vectors, if any build ever ran.
    pub fn model_id(&self) -> Option<String> {
        self.conn.query_row("SELECT v FROM meta WHERE k='model_id'", [], |r| r.get(0)).ok()
    }

    /// Stamp the producing model id (called once at the start of a build).
    pub fn set_model_id(&self, id: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO meta(k,v) VALUES('model_id', ?)", params![id])?;
        Ok(())
    }

    /// Number of stored vectors.
    pub fn count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM vec", [], |r| r.get(0))?)
    }

    /// Drop every stored vector (used before a full rebuild). The caller
    /// re-stamps `model_id` via `set_model_id` right after.
    pub fn clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM vec", [])?;
        Ok(())
    }

    /// Insert/replace a batch of `(id, content_hash, vector)` rows in one
    /// transaction. Rejects a wrong-dimension vector loudly rather than
    /// storing a corrupt row - a bad row here would silently poison every
    /// future cosine comparison it takes part in.
    pub fn upsert_batch(&mut self, rows: &[(String, String, Vec<f32>)]) -> Result<()> {
        let parts: Vec<(String, usize, String, Vec<f32>)> =
            rows.iter().map(|(id, h, v)| (id.clone(), 0usize, h.clone(), v.clone())).collect();
        self.upsert_parts(&parts)
    }

    /// Insert/replace vectors that may cover SEVERAL parts of one item. Every
    /// part of an id must be written in the same call: the id's old rows are
    /// cleared first, so a rebuild can never leave a stale part behind that a
    /// later query would still score against.
    pub fn upsert_parts(&mut self, rows: &[(String, usize, String, Vec<f32>)]) -> Result<()> {
        for (id, _, _, v) in rows {
            if v.len() != DIM {
                bail!("refusing to store id '{id}' with dim {} (expected {DIM})", v.len());
            }
        }
        let tx = self.conn.transaction()?;
        {
            let mut del = tx.prepare("DELETE FROM vec WHERE id = ?")?;
            let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
            for (id, _, _, _) in rows {
                if seen.insert(id.as_str()) {
                    del.execute(params![id])?;
                }
            }
            let mut st = tx.prepare("INSERT OR REPLACE INTO vec(id, part, content_hash, v) VALUES(?,?,?,?)")?;
            for (id, part, hash, v) in rows {
                st.execute(params![id, *part as i64, hash, f32_to_blob(v)])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Delete every stored row (every part) for each id in `ids` - how
    /// `refresh` drops a vector whose item is no longer live. An id with no
    /// stored row at all is simply a no-op, never an error.
    pub fn delete_ids(&self, ids: &[String]) -> Result<()> {
        for id in ids {
            self.conn.execute("DELETE FROM vec WHERE id = ?", params![id])?;
        }
        Ok(())
    }

    /// Every stored `(id, content_hash)` pair - used by `report` to compare
    /// against live content without paying to decode every vector blob.
    /// One row per ITEM, never per part: every part of an item shares the same
    /// content hash, so counting parts here would report an item as several
    /// and make `report`'s stale/missing arithmetic nonsense.
    pub fn all_ids_and_hashes(&self) -> Result<Vec<(String, String)>> {
        let mut st = self.conn.prepare("SELECT id, content_hash FROM vec WHERE part = 0")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Fetch the vectors for a candidate set of ids. An id with no stored
    /// vector, or a corrupt blob, is simply absent from the map, never an
    /// error - the caller (`lookup::search_best_effort`) treats an absent id
    /// as "no semantic opinion" and falls back to the text-only hits.
    /// For each id, the vector of the part that best matches `query_vec`.
    ///
    /// Why: on the owner's own store.
    /// One vector per item averages a whole document into a point that is close
    /// to nothing in particular, and the longer the item the worse it gets. A
    /// stored pizza recipe scored 0.490 against a question about its own
    /// hydration - just under the 0.50 floor, so the answer came back empty.
    /// Its best paragraph scored 0.628. A research report scored 0.287 whole
    /// and 0.509 by its best paragraph. Short items do not move at all, which
    /// is what makes this safe: it can only raise a score, never lower one.
    ///
    /// Returning the best PART's vector rather than a score keeps every caller
    /// downstream unchanged - the ranking core still works on one vector per
    /// EVERY stored part of each id, in part order - the whole vector set an
    /// item carries, not one chosen chunk.
    ///
    /// WHY THIS EXISTS. `get_many_best` above needs the query
    /// vector to pick a chunk, so a caller that scores MANY queries against
    /// the same store either re-reads the sidecar once per query or scores
    /// the wrong chunk. The recall harness took the second road by calling
    /// `get_many` (part 0 only) once for the whole battery, which silently
    /// measured first-chunk similarity while live measures best-chunk - a
    /// divergence at the data layer, in a file whose own header warns about
    /// exactly that class of divergence in the ranking layer. With this, a
    /// batch caller reads the parts once and applies live's own max-over-
    /// chunks rule itself, per query, with no second trip to the database.
    pub fn get_many_parts(&self, ids: &[String]) -> Result<HashMap<String, Vec<Vec<f32>>>> {
        let mut out = HashMap::with_capacity(ids.len());
        let mut st = self.conn.prepare("SELECT v FROM vec WHERE id = ? ORDER BY part")?;
        for id in ids {
            let Ok(rows) = st.query_map(params![id], |r| r.get::<_, Vec<u8>>(0)) else { continue };
            let parts: Vec<Vec<f32>> = rows.flatten().filter_map(|blob| blob_to_f32(&blob)).collect();
            if !parts.is_empty() {
                out.insert(id.clone(), parts);
            }
        }
        Ok(out)
    }

    /// id, and never learns that parts exist.
    pub fn get_many_best(&self, ids: &[String], query_vec: &[f32]) -> Result<HashMap<String, Vec<f32>>> {
        let mut out = HashMap::with_capacity(ids.len());
        let mut st = self.conn.prepare("SELECT v FROM vec WHERE id = ? ORDER BY part")?;
        for id in ids {
            let Ok(rows) = st.query_map(params![id], |r| r.get::<_, Vec<u8>>(0)) else { continue };
            let mut best: Option<(f32, Vec<f32>)> = None;
            for blob in rows.flatten() {
                let Some(v) = blob_to_f32(&blob) else { continue };
                if v.len() != query_vec.len() {
                    continue;
                }
                let score: f32 = v.iter().zip(query_vec).map(|(a, b)| a * b).sum();
                if best.as_ref().is_none_or(|(b, _)| score > *b) {
                    best = Some((score, v));
                }
            }
            if let Some((_, v)) = best {
                out.insert(id.clone(), v);
            }
        }
        Ok(out)
    }

    pub fn get_many(&self, ids: &[String]) -> Result<HashMap<String, Vec<f32>>> {
        let mut out = HashMap::with_capacity(ids.len());
        let mut st = self.conn.prepare("SELECT v FROM vec WHERE id = ? AND part = 0")?;
        for id in ids {
            if let Ok(blob) = st.query_row(params![id], |r| r.get::<_, Vec<u8>>(0)) {
                if let Some(v) = blob_to_f32(&blob) {
                    out.insert(id.clone(), v);
                }
            }
        }
        Ok(out)
    }
}

/// Encode a vector as little-endian f32 bytes.
fn f32_to_blob(v: &[f32]) -> Vec<u8> {
    let mut b = Vec::with_capacity(v.len() * 4);
    for x in v {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b
}

/// Decode little-endian f32 bytes. `None` on a length that is not a whole
/// number of f32s (a corrupt blob), so a bad row is skipped, never misread.
fn blob_to_f32(b: &[u8]) -> Option<Vec<f32>> {
    if b.is_empty() || !b.len().is_multiple_of(4) {
        return None;
    }
    Some(b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

/// A content fingerprint for staleness detection: two different texts almost
/// certainly hash differently, so a stored hash that no longer matches an
/// item's current text means the item was revised after it was embedded.
fn content_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// One embedded part of an item: id, part, content hash, vector.
type EmbeddedPart = (String, usize, String, Vec<f32>);

/// Turn a batch of live items into the flat `(id, part, hash, vector)` rows
/// `upsert_parts` expects. THE ONE PLACE `build` and `refresh` both chunk and
/// embed an item, so the two can never silently drift apart on how one is
/// turned into vectors - a refreshed item that embedded even slightly
/// differently from a rebuilt one would be exactly the kind of split-brain
/// this file's own top-of-file doc comment warns a STALE vector already is,
/// except self-inflicted by this crate rather than caused by a revise.
///
/// One vector per PART, not per item. Two defects close together here: the
/// embedder truncates at 1000 characters, so everything past that in a long
/// item never reached the model at all; and a single vector for a whole
/// document averages every subject in it into a point near none of them.
/// - see `VectorStore::get_many_best` for the numbers.
///
/// A short item yields exactly one part, so its stored vector is bit for bit
/// what it was before parts existed. That is what keeps the ranking that was
/// tuned on short, identifier-shaped items from moving underneath it.
///
/// PART 0 IS ALWAYS THE WHOLE ITEM, and the pieces follow from 1. That is not
/// tidiness: a binary built before parts existed reads this sidecar with a
/// plain "give me this id's vector" and takes what comes back first. If part
/// 0 were the first paragraph, every older binary reading a rebuilt sidecar
/// would silently start scoring questions against opening lines only - a live
/// behaviour change nobody asked for, from a data migration. With the whole
/// item at 0, an older binary behaves exactly as it always did, and only a
/// binary that knows about parts sees the improvement.
fn embed_rows(embedder: &mut Embedder, items: &[&LiveItem]) -> Result<Vec<EmbeddedPart>> {
    let mut flat_ids: Vec<(String, usize, String)> = Vec::new();
    let mut flat_texts: Vec<String> = Vec::new();
    for li in items {
        let hash = content_hash(&li.item.text);
        flat_ids.push((li.id.clone(), 0usize, hash.clone()));
        flat_texts.push(li.item.text.clone());

        let pieces = split_for_embedding(&li.item.text);
        if pieces.len() > 1 {
            for (i, part) in pieces.into_iter().enumerate() {
                flat_ids.push((li.id.clone(), i + 1, hash.clone()));
                flat_texts.push(part);
            }
        }
    }
    let vectors = embedder.embed_many(&flat_texts)?;
    Ok(flat_ids.into_iter().zip(vectors).map(|((id, part, hash), v)| (id, part, hash, v)).collect())
}

/// Rebuild the sidecar from scratch: every live item except `Lookup` - the
/// same population `lookup::search` itself covers (any project, archive
/// kinds `Report`/`Chunk` fully included; CONTRACT: "opzoeken is geen
/// injectie"). Always a clean, whole-store re-embedding, never a partial
/// patch, so a build's result never depends on what was there before. See
/// `refresh` below for the incremental complement that keeps a store fresh
/// in between full rebuilds.
pub fn build(store: &EventStore, model_dir: &Path, vectors_path: &Path) -> Result<usize> {
    let candidates: Vec<_> = live_items(store).into_iter().filter(|li| li.item.kind != Kind::Lookup).collect();
    let mut vs = VectorStore::open(vectors_path)?;
    vs.clear()?;
    vs.set_model_id(MODEL_ID)?;
    if candidates.is_empty() {
        return Ok(0);
    }
    let mut embedder = Embedder::load(model_dir)?;
    let refs: Vec<&LiveItem> = candidates.iter().collect();
    let rows = embed_rows(&mut embedder, &refs)?;
    let n = candidates.len();
    vs.upsert_parts(&rows)?;
    Ok(n)
}

/// What one `refresh` call actually did. `build` returns a plain count
/// because it always does the same kind of work (rebuild everything);
/// `refresh` needs to tell "embedded N" apart from "there was nothing to do"
/// apart from "refused outright", so a struct beats a single number here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RefreshOutcome {
    /// Items actually embedded this call: missing or stale, up to `budget`.
    /// Never counts a part - the same "one row per ITEM" unit `report`'s own
    /// `missing`/`stale` counts use.
    pub embedded: usize,
    /// Vectors deleted because their id is no longer a live item. Never
    /// budgeted - see `refresh`'s own doc comment for why that is cheap
    /// enough to always do in full.
    pub deleted: usize,
    /// How many more items still needed embedding when this call's budget
    /// ran out. 0 whenever every missing/stale item got embedded this call.
    pub remaining: usize,
    /// Whether this call had to stamp `model_id` - true exactly when the
    /// sidecar had none yet and this call just wrote its first real vector.
    pub model_id_written: bool,
    /// True when the sidecar's stored `model_id` did not match this binary's
    /// own: refresh refused to touch the store at all, and every other field
    /// above is 0/false. The fix is always the same regardless of how far out
    /// of date the sidecar is: run `vectors-build`.
    pub model_id_mismatch: bool,
}

/// Embed only what changed since the store was last built or refreshed, and
/// drop vectors whose id is no longer live - the incremental complement to
/// `build`'s full from-scratch rebuild, so a fact written an hour ago does
/// not sit unfindable by meaning until a human remembers to run
/// `vectors-build`.
///
/// SAME WRITE PATH AS `build`, ON PURPOSE: both call `embed_rows` (this
/// file's one chunk-and-embed routine) and the same `upsert_parts`, so an
/// item refreshed here and the same item rebuilt from scratch produce BIT
/// IDENTICAL stored rows - proven by this file's own equivalence test, which
/// compares the actual float rows, not just which ids exist.
///
/// REFUSES OUTRIGHT on a model_id mismatch, checked before a single live item
/// is even read - the same "cheap, before the embedder ever loads" guard
/// `lookup::search_best_effort_cached` applies at query time (see its own doc
/// comment). On the WRITE side refusing is the only safe move: `build` fixes
/// a mismatch by clearing everything first, but `refresh` only ever adds or
/// drops individual rows, so writing even one new vector next to old foreign
/// ones would leave the sidecar half in one embedding space and half in
/// another, with nothing left on the row itself to tell them apart
/// afterwards. `report`'s own `model_id_matches` is the read-side version of
/// this same stance.
///
/// `budget` caps how many ITEMS (never a part) this call embeds; 0 means
/// unlimited. Orphan deletion always runs in full, unbudgeted - deleting a
/// row is one cheap statement, not a roughly-a-second model call, so there is
/// nothing there worth spreading across runs.
pub fn refresh(store: &EventStore, model_dir: &Path, vectors_path: &Path, budget: usize) -> Result<RefreshOutcome> {
    let mut vs = VectorStore::open(vectors_path)?;
    let stored_model_id = vs.model_id();
    if let Some(id) = &stored_model_id {
        if id != MODEL_ID {
            return Ok(RefreshOutcome { model_id_mismatch: true, ..Default::default() });
        }
    }

    let live: Vec<_> = live_items(store).into_iter().filter(|li| li.item.kind != Kind::Lookup).collect();
    let live_ids: std::collections::HashSet<&str> = live.iter().map(|li| li.id.as_str()).collect();
    let stored: HashMap<String, String> = vs.all_ids_and_hashes()?.into_iter().collect();

    let orphan_ids: Vec<String> = stored.keys().filter(|id| !live_ids.contains(id.as_str())).cloned().collect();
    vs.delete_ids(&orphan_ids)?;
    let deleted = orphan_ids.len();

    let needs: Vec<&LiveItem> = live
        .iter()
        .filter(|li| match stored.get(&li.id) {
            None => true,
            Some(h) => *h != content_hash(&li.item.text),
        })
        .collect();
    let total_needed = needs.len();
    let take = if budget == 0 { total_needed } else { budget.min(total_needed) };
    let to_embed = &needs[..take];
    let remaining = total_needed - take;

    let mut model_id_written = false;
    if !to_embed.is_empty() {
        if stored_model_id.is_none() {
            vs.set_model_id(MODEL_ID)?;
            model_id_written = true;
        }
        let mut embedder = Embedder::load(model_dir)?;
        let rows = embed_rows(&mut embedder, to_embed)?;
        vs.upsert_parts(&rows)?;
    }

    Ok(RefreshOutcome { embedded: to_embed.len(), deleted, remaining, model_id_written, model_id_mismatch: false })
}

/// The most a single part may carry, comfortably under the embedder's own
/// 1000-character truncation so a part is never cut in half by it.
const PART_CHARS: usize = 700;

/// Split an item's text into pieces small enough to be embedded whole.
///
/// Paragraphs first, because a paragraph is where one subject lives. A
/// paragraph longer than the bound is cut on the last sentence end that fits,
/// and only failing that on the bound itself - a piece that ends mid-sentence
/// still embeds, it just carries less. Short items come back as one piece,
/// unchanged.
pub fn split_for_embedding(text: &str) -> Vec<String> {
    if text.chars().count() <= PART_CHARS {
        return vec![text.to_string()];
    }
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    for para in text.split("\n\n") {
        let para = para.trim();
        if para.is_empty() {
            continue;
        }
        if current.chars().count() + para.chars().count() <= PART_CHARS {
            if !current.is_empty() {
                current.push_str("\n\n");
            }
            current.push_str(para);
            continue;
        }
        if !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        // A single paragraph over the bound: cut it into sentence-sized pieces.
        let mut rest: Vec<char> = para.chars().collect();
        while rest.len() > PART_CHARS {
            // Prefer a sentence end, then any word boundary, and only cut
            // blind if the text offers neither. Cutting on the bound alone
            // splits a word in half and feeds the model a fragment that means
            // nothing - caught by `splitting_keeps_every_word`, which counted
            // one word more coming out than went in.
            // A cut of 0 would drain nothing and spin here forever - a text
            // beginning with whitespace is enough to trigger it, and a build
            // that hangs is worse than one that splits a word. Never below 1,
            // and fall back to the bound when the boundary found is useless.
            let cut = rest[..PART_CHARS]
                .windows(2)
                .rposition(|w| w[0] == '.' && w[1].is_whitespace())
                .map(|i| i + 1)
                .or_else(|| rest[..PART_CHARS].iter().rposition(|c| c.is_whitespace()))
                .filter(|c| *c > 0)
                .unwrap_or(PART_CHARS);
            let head: String = rest[..cut].iter().collect();
            parts.push(head.trim().to_string());
            rest.drain(..cut);
        }
        current = rest.iter().collect::<String>().trim().to_string();
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() {
        parts.push(text.to_string());
    }
    parts
}


/// "Hoeveel er zijn en of ze bij de huidige inhoud passen" - the count-and-
/// freshness half of the `vectors` commands. Never loads the embedder: every
/// number here comes from comparing the sidecar's own stored ids/hashes
/// against `live_items`, so checking freshness never pays the model-load
/// cost `build`/`search_best_effort` do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectorsReport {
    pub model_id_stored: Option<String>,
    pub model_id_expected: String,
    pub stored_count: i64,
    pub live_count: usize,
    /// A live, non-Lookup item with no stored vector at all yet.
    pub missing: usize,
    /// A live item whose stored vector's content hash no longer matches its
    /// current text - it was revised after the last build.
    pub stale: usize,
    /// A stored vector whose id is no longer a live item at all (retracted,
    /// diverged, or simply gone since the last build).
    pub orphaned: usize,
}

impl VectorsReport {
    /// Whether these vectors could be trusted for scoring right now. The
    /// same guard `lookup::search_best_effort` applies at query time: a
    /// model-id mismatch means the stored numbers came from a different
    /// embedding space entirely, so comparing them to a fresh query vector
    /// would silently produce meaningless scores dressed up as real ones.
    pub fn model_id_matches(&self) -> bool {
        self.model_id_stored.as_deref() == Some(self.model_id_expected.as_str())
    }
}

pub fn report(store: &EventStore, vectors_path: &Path) -> Result<VectorsReport> {
    let vs = VectorStore::open(vectors_path)?;
    let live: Vec<_> = live_items(store).into_iter().filter(|li| li.item.kind != Kind::Lookup).collect();
    let stored: HashMap<String, String> = vs.all_ids_and_hashes()?.into_iter().collect();
    let live_ids: std::collections::HashSet<&str> = live.iter().map(|li| li.id.as_str()).collect();

    let mut missing = 0usize;
    let mut stale = 0usize;
    for li in &live {
        match stored.get(&li.id) {
            None => missing += 1,
            Some(h) if *h != content_hash(&li.item.text) => stale += 1,
            _ => {}
        }
    }
    let orphaned = stored.keys().filter(|id| !live_ids.contains(id.as_str())).count();

    Ok(VectorsReport {
        model_id_stored: vs.model_id(),
        model_id_expected: MODEL_ID.to_string(),
        stored_count: vs.count()?,
        live_count: live.len(),
        missing,
        stale,
        orphaned,
    })
}

#[cfg(test)]
mod split_tests;

#[cfg(test)]
mod tests;
