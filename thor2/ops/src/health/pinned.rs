use super::*;

/// What the only maintenance loop in this system almost never looks at.
///
/// Why this line exists: a pinned item is excluded from decay (pinning is a PLACEMENT decision,
/// "this fires at every session start", and decay checks anchors and proofs, which most pins
/// never carry). `judgement_debt` (`bin/serve/hook_stop.rs`) gives each never-judged pin exactly
/// ONE verdict, the same `mark` call any other item gets, after which it is treated like
/// everything else (asked again only after `JUDGEMENT_DEBT_AFTER` more firings since that
/// verdict). A pin is served in full at every session start, so it takes a large share of all
/// servings, and its first verdict takes as many sessions to arrive as any other item's does.
/// This line counts that share and how many pins nothing has ever examined, so the part of the
/// memory that nothing routinely re-reads stays visible.
pub fn pinned_line(db: &Path) -> String {
    let Ok(store) = open_store(db) else {
        return "pinned: store unreadable, not checked".to_string();
    };
    let Ok(folded) = served_and_judged_of(&store, db) else {
        return "pinned: log unreadable, not checked".to_string();
    };
    let (served, judged) = &*folded;
    let Ok(live) = live_items_of(&store, db) else {
        return "pinned: log unreadable, not checked".to_string();
    };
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
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("pinned block", &why)],
    };
    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return vec![not_checked("pinned block", &why)],
    };
    let mut projects: Vec<String> = live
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
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return vec![not_checked("pin exceptions", &why)],
    };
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

