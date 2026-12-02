use super::*;

/// What the only maintenance loop in this system almost never looks at.
///
/// WHY THIS LINE EXISTS. A pinned item is excluded from decay (pinning is a
/// PLACEMENT decision - "this fires at every session start" - and decay
/// checks anchors/proofs, which most pins never carry at all). Until
/// It was ALSO excluded from the judgement debt outright, on the
/// reasoning that pinning is itself a verdict, so "did it belong where it
/// fired" has no honest answer - measured never to let go again: 44 of 48
/// pinned items had never been examined by anything, a permanent blind spot,
/// not a temporary one. `judgement_debt` (`bin/serve/hook_stop.rs`) now gives each
/// never-judged pin exactly ONE verdict - the same `mark` call any other
/// item gets - after which it is treated identically to everything else
/// (asked again only if it fires `JUDGEMENT_DEBT_AFTER` more times since
/// that verdict). This line's own count still MEASURES the same blind spot
/// (a pin is also served IN FULL at every session start, uncapped, so it is
/// never crowded out of a share of servings), because a pin's first verdict
/// takes as many sessions to arrive as any other item's does - the exclusion
/// this line was built to expose is narrower now, not gone: measured
/// 31 pinned items were 48.9% of every serving this store had
/// ever made, and 23 of them had never been examined by anything.
///
/// No mechanism beyond that one verdict is proposed here. The number is
/// still the point: a large share of what this memory says comes from the
/// part of it nothing routinely re-reads.
pub fn pinned_line(db: &Path) -> String {
    let Ok(store) = EventStore::open_existing(db) else {
        return "pinned: store unreadable, not checked".to_string();
    };
    let Ok(events) = store.event_kinds() else {
        return "pinned: log unreadable, not checked".to_string();
    };
    let mut served: std::collections::HashMap<String, usize> = Default::default();
    let mut judged: std::collections::HashSet<String> = Default::default();
    for (kind, id) in events {
        match kind {
            thor_core::event_store::EventKind::ItemServed => *served.entry(id).or_default() += 1,
            thor_core::event_store::EventKind::ItemMarkedUseful
            | thor_core::event_store::EventKind::ItemMarkedNoise => {
                judged.insert(id);
            }
            _ => {}
        }
    }
    let live = serve::live::live_items(&store);
    let pinned: Vec<_> = live
        .iter()
        .filter(|li| li.item.kind.can_fire())
        .filter(|li| li.item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)))
        .collect();
    if pinned.is_empty() {
        return "pinned: nothing is pinned".to_string();
    }
    let never_judged = pinned.iter().filter(|li| !judged.contains(&li.id)).count();
    // A share of nothing is not a share. On a fresh store this line said "0% of
    // every serving" beside "4 never examined", which reads as an alarm about a
    // memory that has simply not been used yet - the first thing a new user
    // sees, and wrong.
    if served.values().sum::<usize>() == 0 {
        return format!(
            "pinned: {} item(s), served at every session start - nothing has been served yet, so there is nothing to weigh them against",
            pinned.len()
        );
    }
    let their_servings: usize = pinned.iter().map(|li| served.get(&li.id).copied().unwrap_or(0)).sum();
    let all: usize = served.values().sum();
    format!(
        "pinned: {} item(s), {never_judged} never examined by anything, together {:.0}% of every serving this store has made - decay skips them on purpose and the judgement debt only asks once per verdict, so this share is the part of your memory almost nothing routinely re-reads",
        pinned.len(),
        100.0 * their_servings as f64 / all.max(1) as f64
    )
}

/// How many of the largest pinned notes `pinned_block_lines` names per project.
pub(crate) const PINNED_BLOCK_LARGEST: usize = 3;

/// THE PINNED START BLOCK PER PROJECT: how many bytes the pinned notes take of the room a
/// session start gives them (`model::item::standing_limit_for`), and the largest three, so a
/// session that wants to pin an owner rule can see what takes the room before the write gate
/// refuses it. One line per project that owns a pinned note, plus one for the block of the
/// global pinned notes alone. Shows only; silent when nothing is pinned.
pub fn pinned_block_lines(db: &Path) -> Vec<String> {
    let Ok(store) = EventStore::open_existing(db) else { return Vec::new() };
    let mut projects: Vec<String> = serve::live::live_items(&store)
        .iter()
        .filter(|li| li.item.kind.can_fire() && li.item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always)))
        .filter_map(|li| li.item.project.clone())
        .collect();
    projects.sort();
    projects.dedup();
    let blocks = match model::store::standing_block_use(&store, &projects, true, PINNED_BLOCK_LARGEST) {
        Ok(blocks) => blocks,
        Err(error) => return vec![format!("pinned: the start blocks could not be checked: {error}")],
    };
    blocks
        .into_iter()
        .map(|block| {
            let whose = block.project.as_deref().map_or("global notes only".to_string(), |p| format!("project '{p}'"));
            let largest = block.largest.iter().map(|(id, bytes)| format!("{id} ({bytes} bytes)")).collect::<Vec<_>>().join(", ");
            let state = if block.used > block.limit { "OVER the limit - a session start cuts the rest" } else { "fits" };
            let overflow = if block.overflow.is_empty() {
                String::new()
            } else {
                let named = block.overflow.iter().map(|(id, bytes)| format!("{id} ({bytes} bytes)")).collect::<Vec<_>>().join(", ");
                format!("; overflow pins (not in the block, delivered whole at the first prompt): {named}")
            };
            format!(
                "pinned: start block of {whose}: {} of {} bytes used by {} pinned note(s), {state}; largest: {largest}{overflow}",
                block.used, block.limit, block.count
            )
        })
        .collect()
}

/// THE PINS KEPT AS EXCEPTIONS: every pin bound to a place that was
/// kept with a reason ("must hold in every conversation"), and every overflow pin (written on the
/// owner's own go). The reasons are in each note's history. Silent when there are none.
pub fn pin_exception_lines(db: &Path) -> Vec<String> {
    let Ok(store) = EventStore::open_existing(db) else { return Vec::new() };
    let (place, overflow) = match model::store::pin_exceptions(&store) {
        Ok(lists) => lists,
        Err(error) => return vec![format!("pinned exceptions: could not be checked: {error}")],
    };
    let named = |list: &[(String, Option<String>)]| {
        list.iter().map(|(id, project)| format!("{id} [{}]", project.as_deref().unwrap_or("global"))).collect::<Vec<_>>().join(", ")
    };
    let mut lines = Vec::new();
    if !place.is_empty() {
        lines.push(format!(
            "pinned exceptions: {} pin(s) bound to a place were kept with a reason that they must hold in every conversation (the reason is in each note's history): {}",
            place.len(),
            named(&place)
        ));
    }
    if !overflow.is_empty() {
        lines.push(format!(
            "pinned exceptions: {} overflow pin(s) written on the owner's own go, delivered whole at the first prompt of each conversation instead of the session start block: {}",
            overflow.len(),
            named(&overflow)
        ));
    }
    lines
}

/// The one definition of "this check can refuse something", shared by
/// `proof_line` and `teeth_line` so the two can never disagree about it.
pub(crate) fn can_refuse(item: &model::item::Item) -> bool {
    let always = item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always));
    let command = item
        .bindings
        .iter()
        .any(|b| matches!(b, model::item::Binding::Target { kind: model::item::TargetKind::Command, .. }));
    match &item.check {
        Some(model::item::Check::Absent { .. }) | Some(model::item::Check::AbsentAll { .. }) => true,
        Some(model::item::Check::Forbidden { .. }) => always || command,
        // A `requires` check reaches wherever its Command target says (see
        // `absent_guard::find_requires_violation`) - never through Always,
        // which the gate refuses outright for this check kind (ground 23):
        // there is no content match left to narrow it with, so an
        // Always-bound one would either never fire or fire on everything,
        // and neither is a shape the store can hold any more. `command`
        // alone decides it here.
        Some(model::item::Check::Requires { .. }) => command,
        _ => false,
    }
}
