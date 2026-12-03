use super::*;

pub fn canonicalize_body(body: &str) -> String {
    // Normalize CRLF and lone CR to LF so the same logical content always
    // canonicalizes (and therefore hashes) identically across platforms
    // and editors, then strip trailing whitespace.
    body.replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_end()
        .to_string()
}

pub fn hash_event(prev_hash: &str, canonical_repr: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prev_hash.as_bytes());
    hasher.update(b"\n");
    hasher.update(canonical_repr.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Frame one field as `<byte-len>:<bytes>`. Concatenating framed fields is an
/// INJECTIVE encoding: a decoder reads the decimal length, then exactly that
/// many bytes, so nothing a field contains ('|', ':', digits, newlines) can
/// shift a field boundary. A bare "a|b|c" join is NOT injective when the fields
/// are free text: (entity_id="x", body_ch="y||z") and (entity_id="x||y",
/// body_ch="z") both flatten to "...|x||y||z", so a stored row could be
/// rewritten to a different (entity_id, body) that hashes identically and slips
/// past fsck (and even past replica tip-comparison, since this_hash is
/// unchanged). Length-framing closes that: any change to a HASHED field (the
/// four below) alters the canonical and therefore the recomputed hash.
pub(crate) fn frame(field: &str) -> String {
    format!("{}:{}", field.len(), field)
}

/// The single canonical representation of an event that is hashed into
/// this_hash. The writer (append) and the auditor (fsck) MUST both go through
/// this function so their notions of "the hashed content" can never drift.
///
/// This is `canonical(event)` from the spec formula
/// `this_hash = sha256(prev_hash || canonical(event))` (design section 4):
/// `canonical(event) = frame(kind). frame(entity_id). frame(parent_rev).
/// frame(body_ch)`. It covers exactly the FACT-CONTENT QUAD, no more. Two kinds
/// of fields are deliberately OUTSIDE the hash:
///
/// - the storage `seq`: a hub-assigned counter, not part of the event's
///   meaning; its integrity is enforced structurally by fsck (seq must be
///   contiguous from 1, and the prev_hash chain binds every event to its exact
///   position - rewriting a position forces rewriting the whole suffix, true
///   with or without seq in the hash, since the log carries no external signature);
/// - the provenance fields `actor`, `session_id`, `lineage_id`: per the schema
///   these are display/provenance-only and never decision input, so they are
///   NOT tamper-evident. A rewrite of actor/session/lineage on a row passes
///   fsck; that is an accepted stance, not a covered field. (If provenance
///   ever needs tamper-evidence, it has to be added to the canonical form.)
///
/// An empty-string parent_rev is normalized to "no parent" before hashing (see
/// insert_event), so `None` and `Some("")` can never denote distinct events.
pub fn canonical_repr_parts(
    kind: EventKind,
    entity_id: &str,
    parent_rev: Option<&str>,
    body_ch: &str,
) -> String {
    format!(
        "{}{}{}{}",
        frame(kind.as_str()),
        frame(entity_id),
        frame(parent_rev.unwrap_or("")),
        frame(body_ch)
    )
}

pub fn canonical_repr(event: &Event) -> String {
    canonical_repr_parts(
        event.kind,
        &event.entity_id,
        event.parent_rev.as_deref(),
        &event.body_ch,
    )
}
