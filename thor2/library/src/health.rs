use super::*;

impl Library {
    // -------------------------------------------------------------- health

    /// What the librarian would say out loud. It reports; it never acts - a
    /// system that tidies itself is a system that loses things quietly.
    pub fn health(&self) -> Result<Vec<String>, String> {
        let shelves = self.shelves()?;
        let mut out = Vec::new();
        if shelves.len() >= MAX_SHELVES {
            out.push(format!("{} shelves, which is the ceiling: merge two before adding another", shelves.len()));
        }
        for s in &shelves {
            if s.entries == 0 {
                out.push(format!("shelf '{}' is empty - fold it into another one or say what belongs on it", s.name));
            } else if s.entries == 1 {
                out.push(format!("shelf '{}' holds one entry, which rarely earns a shelf of its own", s.name));
            } else if s.entries > FAT_SHELF {
                out.push(format!(
                    "shelf '{}' holds {} entries, past the {FAT_SHELF} a listing stays readable at - give its entries labels rather than splitting the shelf",
                    s.name, s.entries
                ));
            }
        }
        Ok(out)
    }
}
