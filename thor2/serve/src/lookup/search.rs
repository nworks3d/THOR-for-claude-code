use super::*;

#[derive(Clone)]
pub struct LookupHit {
    pub id: String,
    pub item: Item,
}

/// Every live item whose kind is NOT `Lookup`, from any project, whose text
/// or tags contain `query` (case-insensitive substring) - archive kinds
/// (`Report`, `Chunk`) included on purpose. Sorted by id for a stable,
/// diffable result, same convention as `audit::audit_rows`.
pub fn search(store: &EventStore, query: &str) -> anyhow::Result<Vec<LookupHit>> {
    Ok(search_with_expired(store, query)?.0)
}

/// Today, as the `YYYY-MM-DD` an `expires` value is compared against.
pub(crate) fn today() -> String {
    crate::time::now_iso8601().chars().take(10).collect()
}

/// Has this item's own declared expiry passed? A malformed date expires
/// nothing - guessing what a bad date meant is worse than ignoring it.
pub(crate) fn is_expired(item: &Item, today: &str) -> bool {
    match item.expires.as_deref() {
        Some(date) if date.len() == 10 => date < today,
        _ => false,
    }
}

/// `search`, plus how many matches its own expiry rule held back: an item whose `expires` date has
/// passed is a settled or superseded answer, and ranking it like a current one would bring old facts
/// back.
///
/// Held back, never deleted and never hidden: `get` still shows an expired
/// item whole, `history` still walks it, and the count comes back with every
/// search so a caller can say how many were withheld. An expiry that removed
/// things silently would only be a different silent failure.
pub fn search_with_expired(store: &EventStore, query: &str) -> anyhow::Result<(Vec<LookupHit>, usize)> {
    let leg = literal_leg(&live_items(store)?, query);
    let withheld = leg.withheld;
    Ok((leg.into_hits(), withheld))
}
