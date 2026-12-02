use super::*;

// ------------------------------------------------------------------ render
//
// One definition per answer, so the terminal door and the agent door can never
// drift into saying different things about the same library.

pub fn render_shelves(shelves: &[Shelf]) -> String {
    if shelves.is_empty() {
        return "the library has no shelves yet. Ask the owner what the first one should be called.\n".to_string();
    }
    let mut out = String::new();
    for s in shelves {
        let note = if s.note.is_empty() { String::new() } else { format!("  {}", s.note) };
        out.push_str(&format!("{:<20} {:>4} entr{}{note}\n", s.name, s.entries, if s.entries == 1 { "y" } else { "ies" }));
    }
    out.push_str("Open a shelf by name to read its index, one line per entry.\n");
    out
}

/// A shelf as an index: one line per entry, never the whole text. The count on
/// the first line is the true size even when the listing below it is cut.
pub fn render_shelf(shelf: &str, entries: &[Entry], shown: usize, total: usize) -> String {
    if entries.is_empty() {
        return format!("shelf '{shelf}' is empty.\n");
    }
    // `total` is a separate number because a listing narrowed by a label must
    // not print its own length as the size of the shelf: a reader who believes
    // "shelf eten: 12 entries" stops looking for the others.
    let mut out = if total > entries.len() {
        format!("shelf {shelf}: {} of {total} entries, narrowed by your label\n", entries.len())
    } else {
        format!("shelf {shelf}: {} entr{}\n", entries.len(), if entries.len() == 1 { "y" } else { "ies" })
    };
    for e in entries.iter().take(shown) {
        let labels = if e.labels.is_empty() { String::new() } else { format!("   [{}]", e.labels.join(" ")) };
        out.push_str(&format!("  {:>5}  {}  {}{labels}\n", e.id, e.added, e.title));
    }
    if entries.len() > shown {
        out.push_str(&format!(
            "({} more not shown. Narrow with a label, or search inside this shelf.)\n",
            entries.len() - shown
        ));
    }
    out.push_str("Ask for one by number to read it whole.\n");
    out
}

pub fn render_entry(e: &Entry) -> String {
    let labels = if e.labels.is_empty() { String::new() } else { format!("\nlabels: {}", e.labels.join(", ")) };
    let retired = if e.retired { "\n(retired)" } else { "" };
    format!("{} - {} (shelf {}, added {}){labels}{retired}\n\n{}\n", e.id, e.title, e.shelf, e.added, e.body)
}

pub fn render_found(found: &Found, shown: usize) -> String {
    match found {
        Found::Hits { reached, entries } => {
            let how = match reached {
                Reached::SomeWords { matched, of } => {
                    format!("on {matched} of the {of} words you used - the rest is not in here")
                }
                Reached::Phrase => "on the exact phrase".to_string(),
                Reached::EveryWord => "on every word you used".to_string(),
                Reached::Prefix => "on the start of your words, so these are near misses on wording".to_string(),
            };
            let mut out = format!("{} match(es), {how}\n", entries.len());
            for e in entries.iter().take(shown) {
                out.push_str(&format!("  {:>5}  {:<12} {}\n", e.id, e.shelf, e.title));
            }
            if entries.len() > shown {
                out.push_str(&format!("({} more not shown.)\n", entries.len() - shown));
            }
            out.push_str("Ask for one by number to read it whole.\n");
            out
        }
        // NEVER "no results". The thing being asked for is very often on the
        // shelf under a word the asker did not use.
        Found::ShelfInstead { shelf, entries } => {
            format!("Nothing matched those words, so here is the whole shelf to read instead.\n{}", render_shelf(shelf, entries, shown, entries.len()))
        }
        Found::ShelvesInstead { shelves } => {
            format!("Nothing matched those words. Here is what the library holds - open the shelf it would be on.\n{}", render_shelves(shelves))
        }
    }
}
