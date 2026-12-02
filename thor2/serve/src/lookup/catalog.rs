use super::*;

/// One named collection: a `Lookup` item, whole and never ranked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub key: String,
    pub id: String,
    /// Non-blank lines. A register's whole point is that this number is exact.
    pub rows: usize,
    /// First and last `YYYY-MM-DD` seen at the start of a line, if any. String
    /// order is date order, so no date type is needed to say "when did this
    /// last grow".
    pub first_date: Option<String>,
    pub last_date: Option<String>,
}

/// What lives under one scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeEntry {
    pub scope: String,
    pub registers: Vec<Register>,
    /// Live `Report` items carrying this scope. Counted, never listed here:
    /// the list is derived on request, so there is no second truth to drift.
    pub documents: usize,
    /// Live items carrying this scope that can still FIRE - rules and
    /// orientations, the code lane rather than the library.
    ///
    /// Counted separately but never left out of the total, because the
    /// catalogue and `in_scope` have to agree about how big a scope is.
    /// before this field existed:
    /// the catalogue announced 42 for a scope that opened to 54 items, and a
    /// count that disagrees with the thing it counts is worse than no count.
    pub fireable: usize,
}

/// Every address the memory can be asked for by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub scopes: Vec<ScopeEntry>,
    /// Live items carrying no scope at all. THE LEAK COUNTER: if this climbs
    /// while the scoped counts stand still, the writing side is leaking, and
    /// nothing else in this system would say so.
    pub unscoped: usize,
}

/// THE DOOR THAT WAS MISSING. 2
/// `Lookup` items out of 3523, and neither had ever been served. Not because
/// they were wrong - because `search` filters `Lookup` out by design (it
/// answers only to its own exact key) and nothing could ask which keys exist.
/// A holder nobody can discover is a write-only holder.
///
/// Read-only, and complete by construction: one pass over the live items, the
/// same pass `search` already makes, with no ranking, no floor and no cap. Its
/// size is bounded by the number of registers, never by the number of rows.
pub fn catalog(store: &EventStore) -> Catalog {
    let mut by_scope: std::collections::BTreeMap<String, ScopeEntry> = Default::default();
    let mut unscoped = 0usize;

    for li in live_items(store) {
        match li.item.kind {
            // A register announces its own scope: the first word of its key.
            // That is what makes the lane self-declaring - the thing that
            // opens a scope is the thing that carries it, so there is no table
            // to keep in step and nothing that can fall behind.
            Kind::Lookup => {
                let Some(key) = li.item.key.clone().filter(|k| !k.trim().is_empty()) else { continue };
                let scope = key.split_whitespace().next().unwrap_or(&key).to_string();
                let rows: Vec<&str> = li.item.text.lines().filter(|l| !l.trim().is_empty()).collect();
                let dates: Vec<String> = rows.iter().filter_map(|l| leading_date(l)).collect();
                by_scope.entry(scope.clone()).or_insert_with(|| ScopeEntry {
                    scope,
                    registers: Vec::new(),
                    documents: 0,
                    fireable: 0,
                });
                let entry = by_scope.get_mut(key.split_whitespace().next().unwrap_or(&key)).expect("just inserted");
                entry.registers.push(Register {
                    key,
                    id: li.id.clone(),
                    rows: rows.len(),
                    first_date: dates.first().cloned(),
                    last_date: dates.last().cloned(),
                });
            }
            Kind::Report | Kind::Chunk => match li.item.project.as_deref() {
                Some(p) if !p.trim().is_empty() => {
                    by_scope
                        .entry(p.to_string())
                        .or_insert_with(|| ScopeEntry {
                            scope: p.to_string(),
                            registers: Vec::new(),
                            documents: 0,
                            fireable: 0,
                        })
                        .documents += 1;
                }
                _ => unscoped += 1,
            },
            // Rules and orientations: the code lane. They still belong to
            // their scope's total - `in_scope` returns them - so a scope that
            // holds them must say so rather than quietly leave them out.
            _ => match li.item.project.as_deref() {
                Some(p) if !p.trim().is_empty() => {
                    by_scope
                        .entry(p.to_string())
                        .or_insert_with(|| ScopeEntry {
                            scope: p.to_string(),
                            registers: Vec::new(),
                            documents: 0,
                            fireable: 0,
                        })
                        .fireable += 1;
                }
                _ => unscoped += 1,
            },
        }
    }

    let mut scopes: Vec<ScopeEntry> = by_scope.into_values().collect();
    for s in &mut scopes {
        s.registers.sort_by(|a, b| a.key.cmp(&b.key));
    }
    Catalog { scopes, unscoped }
}

/// The `YYYY-MM-DD` a register row starts with, if it starts with one. Kept
/// deliberately dumb: ten characters, four-two-two with hyphens, all digits.
/// A row without one is not an error, it simply carries no date.
pub(crate) fn leading_date(line: &str) -> Option<String> {
    let s: String = line.trim_start().chars().take(10).collect();
    let b = s.as_bytes();
    if b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        Some(s)
    } else {
        None
    }
}

/// The catalogue as a person reads it. One place, so both doors say the same.
pub fn render_catalog(cat: &Catalog) -> String {
    if cat.scopes.is_empty() && cat.unscoped == 0 {
        return "this memory holds nothing yet".to_string();
    }
    let mut out = String::new();
    for s in &cat.scopes {
        // The total comes FIRST and is the sum of the three, so this number
        // and the one `in_scope` reports can never drift apart.
        out.push_str(&format!(
            "scope {:<20} {:>4} item(s) = {} register(s), {} document(s), {} rule(s)\n",
            s.scope,
            s.registers.len() + s.documents + s.fireable,
            s.registers.len(),
            s.documents,
            s.fireable
        ));
        for r in &s.registers {
            let span = match (&r.first_date, &r.last_date) {
                (Some(a), Some(b)) => format!("   {a} .. {b}"),
                _ => String::new(),
            };
            out.push_str(&format!("  {:<26} id={:<22} {:>4} rows{}\n", r.key, r.id, r.rows, span));
        }
    }
    if cat.unscoped > 0 {
        out.push_str(&format!("({} live item(s) carry no scope at all.)\n", cat.unscoped));
    }
    out.push_str(
        "Open a scope by name to see what it holds, one line per item. Ask for a register by key \
         to get it whole - never ranked, never capped, never expiring.\n",
    );
    out
}

/// The scopes that exist, as one line to choose from - names and sizes only,
/// never contents.
///
/// FOR A REFUSAL, which is why it is this small. A write that names no scope
/// is refused by the gate, and the gate can only name the rule: it is handed
/// an item and never the store. Appending this turns "look up which scopes
/// exist, then write again" into "write again", which is the difference
/// between three calls and two. Sorted by size, biggest first: the scope an
/// everyday fact belongs to is almost never the emptiest one.
pub fn scope_menu(store: &EventStore) -> String {
    let cat = catalog(store);
    let mut sized: Vec<(usize, String)> = cat
        .scopes
        .iter()
        .map(|s| (s.registers.len() + s.documents + s.fireable, s.scope.clone()))
        .collect();
    sized.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if sized.is_empty() {
        return "there are no scopes yet, so this one would be the first - ask the owner what to call it".to_string();
    }
    // Bounded on purpose: a refusal that grows with the store stops being
    // readable exactly when the store is worth reading.
    const MAX_SHOWN: usize = 25;
    let shown: Vec<String> = sized.iter().take(MAX_SHOWN).map(|(n, s)| format!("{s} ({n})")).collect();
    let tail = if sized.len() > MAX_SHOWN {
        format!(", and {} more - call lookup with no arguments for all of them", sized.len() - MAX_SHOWN)
    } else {
        String::new()
    };
    format!("scopes that already exist: {}{tail}", shown.join(", "))
}

// ------------------------------------------------------ surface 4: one scope

/// A folder listing shows this many items before it says how many it did not.
pub const MAX_SCOPE_ROWS: usize = 200;

/// Everything filed under one scope, as a list of one-line headings.
///
/// A growing collection must not have to live inside
/// ONE `Lookup` item - every book on its own line of a single page - because
/// that was the only holder whose answer could not be ranked away or capped.
/// That page is unreadable at a hundred rows, cannot be filtered, has no room
/// for a book's own notes, and grows only by appending to a blob of text.
///
/// Here a collection is simply the items carrying the same scope: each one an
/// ordinary item, written the ordinary way, added by writing another one. The
/// collection is what you get by naming the scope, and this listing is the
/// index into it. Complete by construction - one pass over the live items, no
/// ranking, no similarity floor, no expiry filter - so the count at the top is
/// the true size even when the rendering below it is cut.
pub fn in_scope(store: &EventStore, scope: &str) -> Vec<LookupHit> {
    let want = scope.trim().to_lowercase();
    let mut hits: Vec<LookupHit> = live_items(store)
        .into_iter()
        .filter(|li| match li.item.kind {
            // A register announces its own scope through the first word of its
            // key, exactly as `catalog` reads it, so a scope holds its own
            // registers too and the two doors can never disagree about where
            // something lives.
            Kind::Lookup => li
                .item
                .key
                .as_deref()
                .and_then(|k| k.split_whitespace().next())
                .is_some_and(|first| first.to_lowercase() == want),
            _ => li
                .item
                .project
                .as_deref()
                .is_some_and(|p| p.trim().to_lowercase() == want),
        })
        .map(|li| LookupHit { id: li.id, item: li.item })
        .collect();

    // Dated entries in date order, undated after them by id. A reading list, a
    // diary and a ledger are all written in time order, and a listing that
    // ignores that is a bag of rows rather than a record. Undated items are not
    // an error - they simply have no place on the timeline, so they follow it.
    hits.sort_by(|a, b| match (opening_date(&a.item.text), opening_date(&b.item.text)) {
        (Some(x), Some(y)) => x.cmp(&y).then_with(|| a.id.cmp(&b.id)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.id.cmp(&b.id),
    });
    hits
}

/// Keep only the hits filed under `scope`. Applied AFTER a search, so the order
/// a query earned is untouched: this narrows, it never reorders.
pub fn only_scope(hits: Vec<LookupHit>, scope: &str) -> Vec<LookupHit> {
    let want = scope.trim().to_lowercase();
    hits.into_iter()
        .filter(|h| h.item.project.as_deref().is_some_and(|p| p.trim().to_lowercase() == want))
        .collect()
}

/// Keep only the hits whose kind is `kind`. Applied AFTER a FINISHED ranking,
/// so a kind-filtered search returns exactly the hits an unfiltered one would
/// have returned, in the same order, minus the ones of another kind: this
/// narrows, it never reorders, exactly like `only_scope` above.
pub fn only_kind(hits: Vec<LookupHit>, kind: Kind) -> Vec<LookupHit> {
    only_kinds(hits, &[kind])
}

/// `only_kind` for a SET of kinds, which is what a caller usually needs.
///
/// WHY A SET, LEARNED IN USE. The first version took exactly one
/// kind, and the first real consumer - a program steering a local model -
/// broke two of its own checks on it: the fact that mattered there was an
/// Orientation, not a Rule, so asking for rules hid it. They worked around it
/// with two searches. That workaround is this filter's fault, not theirs: the
/// distinction that matters is "everything that can fire at a moment" (Rule
/// and Orientation) against the archive (Report and Chunk), and asking for
/// that took two calls. An empty set keeps everything, so a caller can pass
/// what it has without a branch.
pub fn only_kinds(hits: Vec<LookupHit>, kinds: &[Kind]) -> Vec<LookupHit> {
    if kinds.is_empty() {
        return hits;
    }
    hits.into_iter().filter(|h| kinds.contains(&h.item.kind)).collect()
}

/// The date a row belongs on: the `YYYY-MM-DD` its first non-blank line starts
/// with, if it starts with one.
pub(crate) fn opening_date(text: &str) -> Option<String> {
    text.lines().find(|l| !l.trim().is_empty()).and_then(leading_date)
}

/// The first non-blank line, shortened to something a list can hold.
pub(crate) fn headline(text: &str) -> String {
    const MAX: usize = 100;
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.chars().count() <= MAX {
        return line.to_string();
    }
    let cut: String = line.chars().take(MAX).collect();
    match cut.rfind(char::is_whitespace).filter(|i| *i > MAX / 2) {
        Some(i) => format!("{}...", &cut[..i]),
        None => format!("{cut}..."),
    }
}

/// One scope as a person reads it: how many, then one line each.
pub fn render_scope(scope: &str, hits: &[LookupHit]) -> String {
    if hits.is_empty() {
        return format!(
            "scope '{scope}' holds nothing. Call lookup with no arguments for the scopes that do exist.\n"
        );
    }
    let mut out = format!("scope {scope}: {} item(s)\n", hits.len());
    for hit in hits.iter().take(MAX_SCOPE_ROWS) {
        out.push_str(&format!("  {:<22} {}\n", hit.id, headline(&hit.item.text)));
    }
    // A CAP, AND IT SAYS SO - the same rule the query door follows. The count
    // on the first line is the whole truth about the size either way.
    if hits.len() > MAX_SCOPE_ROWS {
        out.push_str(&format!(
            "({} more not shown. Add 'query' to search inside this scope.)\n",
            hits.len() - MAX_SCOPE_ROWS
        ));
    }
    out.push_str(
        "One line per item, not its whole text: ask for one by id with get, or add 'query' to \
         search inside this scope. To add to this scope, remember a new item carrying it - never \
         append to an existing one.\n",
    );
    out
}
