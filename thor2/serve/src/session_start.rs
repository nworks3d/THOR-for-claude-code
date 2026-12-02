//! Surface 1: SESSION START. Serves exactly the items bound `Always`, scoped
//! to global (no project) plus the current project - full, never capped,
//! never ranked: CONTRACT.md's promise here is "the standing rules, complete,
//! or nothing", not "the four most relevant ones".
//!
//! `Always` reaches an injection surface through exactly this door.
//! `rank::binding_matches` refuses `Always` outright (see its own doc
//! comment) precisely so the moment/prompt surfaces can never also serve it -
//! the five surfaces never take each other's places (CONTRACT.md).

use crate::live::LiveItem;
use crate::rank::RankedItem;
use model::item::Binding;

mod render;
mod extras;
mod headless;
pub use render::*;
pub use extras::*;
pub use headless::*;

/// Every live item whose kind can fire, is bound `Always`, and whose own
/// project is either unset (global) or exactly `project` - in the same
/// deterministic id order `live::live_items` already provides (this is a
/// pure filter over that order, so no further sort is applied: "no ranking,
/// no threshold" is not just a policy here, it is the absence of a sort
/// call). A different project's `Always` item is excluded, never shown and
/// never counted.
pub fn select(candidates: &[LiveItem], project: Option<&str>) -> Vec<RankedItem> {
    candidates
        .iter()
        .filter(|c| c.item.kind.can_fire())
        .filter(|c| c.item.bindings.iter().any(|b| matches!(b, Binding::Always)))
        // An overflow pin is not in this block: the first prompt delivers it (`select_overflow`).
        .filter(|c| !model::store::is_overflow_pin(&c.item))
        .filter(|c| crate::project::applies_to(c.item.project.as_deref(), project))
        .map(|c| RankedItem { id: c.id.clone(), item: c.item.clone(), via: None })
        .collect()
}

/// The overflow pins that apply in `project` (its own and the global ones): pinned notes written on
/// the owner's own go because the session start block was full. Delivered whole at the first
/// prompt of each context, within `model::item::HOOK_OUTPUT_LIMIT_BYTES`.
pub fn select_overflow(candidates: &[LiveItem], project: Option<&str>) -> Vec<RankedItem> {
    candidates
        .iter()
        .filter(|c| c.item.kind.can_fire())
        .filter(|c| c.item.bindings.iter().any(|b| matches!(b, Binding::Always)))
        .filter(|c| model::store::is_overflow_pin(&c.item))
        .filter(|c| crate::project::applies_to(c.item.project.as_deref(), project))
        .map(|c| RankedItem { id: c.id.clone(), item: c.item.clone(), via: None })
        .collect()
}

#[cfg(test)]
mod tests;
