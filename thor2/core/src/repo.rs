//! The two repository-level definitions the storage layer needs:
//! - `FactType`, the return type of footer::fact_type (used by
//!   event_store's tests via crate::repo::FactType::Gotcha);
//! - `owner_project`, the birth-project derivation folded by
//!   cas::compute_projects and mirrored by event_store::apply_projection_delta.

/// The constraint class of a hand-written fact, so the courier / guard / brief
/// can label (and later prioritize) the facts that prevent drift. Only these
/// three classes get a tag; anything else (note, insight, plain text) is None.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactType {
    Gotcha,
    Decision,
    Preference,
}

impl FactType {
    pub fn as_str(&self) -> &'static str {
        match self {
            FactType::Gotcha => "gotcha",
            FactType::Decision => "decision",
            FactType::Preference => "preference",
        }
    }
}

/// The project that owns an entity: the id prefix before the first `:` for repo
/// chunks; `None` for unprefixed (global) facts, which are never scoped out.
pub fn owner_project(entity_id: &str) -> Option<&str> {
    entity_id.split_once(':').map(|(p, _)| p)
}
