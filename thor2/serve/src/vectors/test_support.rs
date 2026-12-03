//! Test-only helpers of the vector sidecar: small inserts and reads that production never needs.

use super::*;

impl VectorStore {
    /// Insert/replace a batch of `(id, content_hash, vector)` rows as part 0 of each id.
    pub(crate) fn upsert_batch(&mut self, rows: &[(String, String, Vec<f32>)]) -> Result<()> {
        let parts: Vec<EmbeddedPart> = rows.iter().map(|(id, h, v)| (id.clone(), 0usize, h.clone(), v.clone())).collect();
        self.upsert_parts(&parts)
    }

    /// Drop every stored vector.
    pub(crate) fn clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM vec", [])?;
        Ok(())
    }

    /// Part 0 of each id that has one.
    pub(crate) fn get_many(&self, ids: &[String]) -> Result<HashMap<String, Vec<f32>>> {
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
