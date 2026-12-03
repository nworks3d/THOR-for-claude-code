use super::*;

impl Library {
    // -------------------------------------------------------------- search

    /// Four steps, each running only when the one before it found nothing, so
    /// a good match is never widened into a worse one. The last step is not a
    /// match at all - it is a list to read, which is the whole point: the
    /// words a person asks with are not the words they wrote.
    pub fn search(&self, query: &str, shelf: Option<&str>) -> Result<Found, String> {
        let pool: Vec<Entry> = match shelf.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => self.entries(s, None)?,
            None => self.rows(
                "SELECT id, shelf, title, body, labels, added, updated, retired FROM entry WHERE retired = '' ORDER BY shelf, added, id",
                [],
            )?,
        };
        let q = query.trim().to_lowercase();
        let words: Vec<&str> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();

        if !q.is_empty() && !words.is_empty() {
            // Each entry's searchable text and tokens are built once, not once
            // per word per step.
            let docs: Vec<Searchable> = pool
                .iter()
                .map(|e| {
                    let text = haystack(e);
                    let tokens = tokens(&text);
                    Searchable { text, tokens }
                })
                .collect();
            let pick = |keep: &dyn Fn(&Searchable) -> bool| -> Vec<Entry> {
                pool.iter().zip(&docs).filter(|(_, d)| keep(d)).map(|(e, _)| e.clone()).collect()
            };
            let phrase = pick(&|d| d.text.contains(&q));
            if !phrase.is_empty() {
                return Ok(Found::Hits { reached: Reached::Phrase, entries: phrase });
            }
            let every = pick(&|d| words.iter().all(|w| d.text.contains(w)));
            if !every.is_empty() {
                return Ok(Found::Hits { reached: Reached::EveryWord, entries: every });
            }
            // Whole-word matching misses a diminutive ("ribbetjes" never
            // finds "ribben"). Comparing the first few letters of each side
            // reaches both without a stemmer or a dictionary.
            let prefixed = pick(&|d| {
                words.iter().all(|w| {
                    let want = prefix(w);
                    want.len() >= PREFIX_LEN && d.tokens.iter().any(|t| t.starts_with(&want))
                })
            });
            if !prefixed.is_empty() {
                return Ok(Found::Hits { reached: Reached::Prefix, entries: prefixed });
            }

            // Everything above demands every word; this step counts how many
            // were found and hands back the best entries, saying how weak the
            // claim is. Only when no word lands does the list come back, and
            // then it is the right answer: nothing in the library touches
            // what was asked.
            let mut best = 0usize;
            let mut scored: Vec<(usize, Entry)> = Vec::new();
            for (e, d) in pool.iter().zip(&docs) {
                // Whole word or a prefix of at least four, exactly as the
                // steps above match. A raw substring would let "op" or "de"
                // score against almost every entry and drown the real hit.
                let hits = words
                    .iter()
                    .filter(|w| {
                        let want = prefix(w);
                        d.tokens.iter().any(|t| t == *w)
                            || (want.len() >= PREFIX_LEN && d.tokens.iter().any(|t| t.starts_with(&want)))
                    })
                    .count();
                if hits > 0 {
                    best = best.max(hits);
                    scored.push((hits, e.clone()));
                }
            }
            if best > 0 {
                let entries: Vec<Entry> =
                    scored.into_iter().filter(|(n, _)| *n == best).map(|(_, e)| e).collect();
                return Ok(Found::Hits {
                    reached: Reached::SomeWords { matched: best, of: words.len() },
                    entries,
                });
            }
        }

        match shelf.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Ok(Found::ShelfInstead { shelf: s.to_string(), entries: pool }),
            None => Ok(Found::ShelvesInstead { shelves: self.shelves()? }),
        }
    }
}

// ------------------------------------------------------------------ helpers

/// An entry's lower-cased text and its words, built once per search.
struct Searchable {
    text: String,
    tokens: Vec<String>,
}

fn haystack(e: &Entry) -> String {
    format!("{} {} {}", e.title, e.body, e.labels.join(" ")).to_lowercase()
}

pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// The comparable head of a word: its first `PREFIX_LEN` characters, or the
/// whole word when it is shorter.
pub(crate) fn prefix(word: &str) -> String {
    word.chars().take(PREFIX_LEN).collect()
}

/// The comma is the separator this column stores labels with, so a label that
/// contains one is split rather than dropped: dropping it would file the entry
/// with fewer labels than the caller asked for, unnoticed until a filter on
/// the missing label finds nothing.
pub(crate) fn normalize_labels(labels: &[String]) -> String {
    let mut clean: Vec<String> = labels
        .iter()
        .flat_map(|l| l.split(','))
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect();
    clean.sort();
    clean.dedup();
    clean.join(",")
}

pub(crate) fn shelf_names(shelves: &[Shelf]) -> String {
    if shelves.is_empty() {
        return "there are none yet, so this would be the first - ask the owner what to call it".to_string();
    }
    shelves.iter().map(|s| format!("{} ({})", s.name, s.entries)).collect::<Vec<_>>().join(", ")
}

/// How alike two token sets are, 0.0 to 1.0. Order and punctuation do not
/// matter, so "Pizzadeeg voor de Kamado" and "pizzadeeg, kamado" count as the
/// same thing - which is what a person would say too.
pub(crate) fn overlap(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let sa: std::collections::BTreeSet<&String> = a.iter().collect();
    let sb: std::collections::BTreeSet<&String> = b.iter().collect();
    let shared = sa.intersection(&sb).count() as f32;
    let total = sa.union(&sb).count() as f32;
    shared / total
}
