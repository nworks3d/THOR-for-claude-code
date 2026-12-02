//! TEST SUPPORT, shared by every crate whose fixtures need a rule that is
//! already decided - a rule with no verdict is owed by the Stop
//! hook and the filing gate whatever its weight, so a fixture about anything
//! else settles its rules first. Runs exactly what `serve retest --id <id>
//! --apply` runs.

use super::*;

/// THOR's trial of `id` as it stands, and the rule or note it decides
/// written as the `retest` actor. Panics when the trial reaches no
/// verdict it can write (blocked, or needing the agent).
pub fn decide(store: &mut EventStore, id: &str) -> Maintenance {
    let corpus = Corpus::load(store);
    let db = store.path();
    let tried = retest(store, db.as_deref(), id, &corpus).unwrap_or_else(|e| panic!("{id} cannot be tried: {e}"));
    apply_as_retest(store, &tried).unwrap_or_else(|e| panic!("{id}: {e} ({:?})", tried.outcome));
    tried.outcome
}
