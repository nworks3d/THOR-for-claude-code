use super::*;

pub struct LookupHit {
    pub id: String,
    pub item: Item,
}

/// Every live item whose kind is NOT `Lookup`, from any project, whose text
/// or tags contain `query` (case-insensitive substring) - archive kinds
/// (`Report`, `Chunk`) included on purpose. Sorted by id for a stable,
/// diffable result, same convention as `audit::audit_rows`.
pub fn search(store: &EventStore, query: &str) -> Vec<LookupHit> {
    search_with_expired(store, query).0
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

/// `search`, plus how many matches its own expiry rule held back.
///
/// Why: found by auditing the migration.
/// `expires` was written, validated at the write gate, and read by NOTHING on
/// any read path - the same stored-and-ignored shape as the project field.
/// The live store holds 169 items carrying an expiry, 77 of them already
/// past it, so a search returned settled and superseded answers ranked
/// exactly like current ones. "Old facts coming back" is one of the two
/// complaints this whole rebuild exists to answer, and the field meant to
/// prevent it was inert.
///
/// Held back, never deleted and never hidden: `get` still shows an expired
/// item whole, `history` still walks it, and the count comes back with every
/// search so a caller can say how many were withheld. An expiry that removed
/// things silently would only be a different silent failure.
pub fn search_with_expired(store: &EventStore, query: &str) -> (Vec<LookupHit>, usize) {
    let leg = literal_leg(store, query);
    let withheld = leg.withheld;
    (leg.into_hits(), withheld)
}
