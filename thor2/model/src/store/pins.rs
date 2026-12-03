use super::*;

/// Set on a pin bound to a place (a target) when the writer gave a reason of at least 20 characters
/// why it must hold in EVERY conversation. The tool server adds it after it checked the reason;
/// a tag a caller supplies is dropped there. Doctor lists every pin that carries it.
pub const PIN_PLACE_REASON_TAG: &str = "pin-kept-for-every-conversation";

/// Set on a pin that is NOT in the session start block because the block was full and the owner
/// said yes to it in his own words. It is delivered whole at the first prompt of each context
/// instead (`serve`'s UserPromptSubmit hook), within a budget of its own.
pub const OVERFLOW_PIN_TAG: &str = "overflow-pin";

/// Whether `item` is an overflow pin (see `OVERFLOW_PIN_TAG`).
pub fn is_overflow_pin(item: &Item) -> bool {
    item.tags.iter().any(|t| t == OVERFLOW_PIN_TAG)
}

/// Whether `item` is a pin kept for every conversation although it names a place.
pub fn is_place_reason_pin(item: &Item) -> bool {
    item.tags.iter().any(|t| t == PIN_PLACE_REASON_TAG)
}

/// Does the item name one specific place (a path, dir, command, symbol, route or host)?
pub(super) fn names_a_place(item: &Item) -> bool {
    item.bindings.iter().any(|b| matches!(b, Binding::Target { kind, .. } if *kind != crate::item::TargetKind::Project))
}

/// The overflow pins of `project`'s first prompt (its own and the global ones), with `replacing`
/// standing in for its own earlier version or added when new.
pub(super) fn overflow_in_block<'a>(candidates: &'a [(String, Item)], project: Option<&str>, replacing: Option<&'a Item>) -> Vec<(&'a str, &'a Item)> {
    let mut block: Vec<(&str, &Item)> = candidates
        .iter()
        .filter(|(_, other)| is_standing(other) && is_overflow_pin(other) && project_applies_to(other.project.as_deref(), project))
        .filter(|(id, _)| replacing.is_none_or(|r| r.id != *id))
        .map(|(id, other)| (id.as_str(), other))
        .collect();
    if let Some(new) = replacing {
        if is_standing(new) && is_overflow_pin(new) && project_applies_to(new.project.as_deref(), project) {
            block.push((new.id.as_str(), new));
        }
    }
    block
}

/// Why a pin is not allowed as it stands, and what kind of exception could let it through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinBlock {
    /// A pin that would ADD `Always` to a rule bound to a place. Way out: a reason in `because`.
    PlaceBound(Refusal),
    /// The session start block would be over its limit, or the overflow budget is full.
    /// Way out for the first: the owner's go (an overflow pin). `overflow` says which of the two.
    Full { refusal: Refusal, overflow: bool },
}

/// THE TWO PIN RULES, asked of `item` (as it would be written) against the live log, honouring
/// the exception tags it carries: `Ok(None)` when the write may go on, an error when the log
/// cannot be read (the write must not go on then). Used by the tool server to
/// decide which exception to ask for, and by `capacity` as the gate itself.
pub fn pin_block(store: &EventStore, item: &Item) -> anyhow::Result<Option<PinBlock>> {
    let candidates = all_live_items(store)?;
    if let Some(refusal) = place_bound_pin_refusal(&candidates, item) {
        return Ok(Some(PinBlock::PlaceBound(refusal)));
    }
    Ok(standing_overflow_refusal(&candidates, item).map(|refusal| PinBlock::Full { refusal, overflow: is_overflow_pin(item) }))
}

/// Pins as (id, project).
pub type PinList = Vec<(String, Option<String>)>;

/// The pins kept as exceptions, for doctor: (kept for every conversation although bound to a place,
/// overflow pins), each as (id, project).
pub fn pin_exceptions(store: &EventStore) -> anyhow::Result<(PinList, PinList)> {
    let mut place = Vec::new();
    let mut overflow = Vec::new();
    for (id, item) in all_live_items(store)?.into_iter().filter(|(_, i)| is_standing(i)) {
        if is_place_reason_pin(&item) {
            place.push((id.clone(), item.project.clone()));
        }
        if is_overflow_pin(&item) {
            overflow.push((id, item.project.clone()));
        }
    }
    Ok((place, overflow))
}

/// THE OWNER'S DECISION: the session start block is for rules that hold in EVERY
/// conversation. A write that ADDS `Always` to a Rule/Orientation that also names a place is
/// refused, unless it carries `PIN_PLACE_REASON_TAG` (a reason was given). A pin that already
/// stands is never touched.
pub(super) fn place_bound_pin_refusal(candidates: &[(String, Item)], item: &Item) -> Option<Refusal> {
    if !is_standing(item) || !names_a_place(item) || is_place_reason_pin(item) {
        return None;
    }
    if candidates.iter().any(|(id, prev)| *id == item.id && is_standing(prev)) {
        return None;
    }
    Some(Refusal {
        kind: Default::default(),
        problem: format!(
            "'{}' is about one place (it is bound to a file, directory, command, symbol, route or host) and this write would also pin it. \
             A rule about one place binds to that place and arrives when it is needed; the session start block is for rules that hold \
             in every conversation (for example how long answers are, or how sessions and helpers work together).",
            item.id
        ),
        fix: "keep the place binding and leave out Always (the rule then arrives at the place it is about). If this rule really must \
              hold in every conversation, repeat the write with `because`: one sentence of at least 20 characters saying why. The pin \
              is then written, the reason is kept in the note's history, and doctor lists every pin kept this way."
            .to_string(),
    })
}

/// The bytes a block of `items` takes, the way `serve::session_start` lays it out.
pub(super) fn standing_block_bytes(items: &[(&str, &Item)]) -> usize {
    crate::item::standing_head_bytes()
        + items.iter().map(|(id, item)| crate::item::standing_line(id, &item.text).len() + 1).sum::<usize>()
}

/// The blocks a write of `item` is judged in: its own project's, and for a global item also the
/// block of every project that has a pin (a global write lands in all of them).
fn blocks_judged_for<'a>(candidates: &'a [(String, Item)], item: &'a Item) -> Vec<Option<&'a str>> {
    let mut projects: Vec<Option<&str>> = vec![item.project.as_deref()];
    if item.project.is_none() {
        let mut named: Vec<&str> = candidates.iter().filter(|(_, o)| is_standing(o)).filter_map(|(_, o)| o.project.as_deref()).collect();
        named.sort();
        named.dedup();
        projects.extend(named.into_iter().map(Some));
    }
    projects
}

/// Refuses a write that would make a session start block overflow
/// `HOOK_OUTPUT_LIMIT_BYTES`: it adds `Always` to an item, or makes a pinned
/// item's text longer, in a block that would then no longer fit. The block of a
/// project is its own pinned items plus the global ones; a global write is
/// judged in every project that has a pin and in the global-only block.
///
/// WHY A REFUSAL: a block that does not fit cuts the rest and only NAMES it
/// (`serve::session_start::not_fit_note`), so a standing rule is silent for the
/// whole session. Measured on the owner's store: 24 pinned notes did not fit.
/// A write that leaves a block as it was or smaller (an unpin, a shorter text, a
/// change to some other field) is never refused, so the exits below stay open
/// even in a store that already overflows.
pub(super) fn standing_overflow_refusal(candidates: &[(String, Item)], item: &Item) -> Option<Refusal> {
    if !is_standing(item) {
        return None;
    }
    if is_overflow_pin(item) {
        return overflow_budget_refusal(candidates, item);
    }
    let was_standing = candidates.iter().find(|(id, _)| *id == item.id).is_some_and(|(_, prev)| is_standing(prev));
    let projects = blocks_judged_for(candidates, item);
    let mut worst: Option<(usize, Option<&str>)> = None;
    for project in projects {
        let before = standing_block_bytes(&standing_in_block(candidates, project, None));
        let after = standing_block_bytes(&standing_in_block(candidates, project, Some(item)));
        if after <= crate::item::standing_limit_for(project) || (was_standing && after <= before) {
            continue;
        }
        if worst.is_none_or(|(bytes, _)| after > bytes) {
            worst = Some((after, project));
        }
    }
    let (after, project) = worst?;
    let block = standing_in_block(candidates, project, Some(item));
    let mut biggest: Vec<(&str, usize)> =
        block.iter().map(|(id, o)| (*id, crate::item::standing_line(id, &o.text).len() + 1)).collect();
    biggest.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let named = biggest.iter().take(5).map(|(id, bytes)| format!("'{id}' ({bytes} bytes)")).collect::<Vec<_>>().join(", ");
    let whose = match project {
        Some(p) => format!("the session start block of project '{p}' (its own pinned facts and the global ones)"),
        None => "the session start block (the global pinned facts)".to_string(),
    };
    Some(Refusal {
        kind: Default::default(),
        problem: format!(
            "{whose} would be {after} bytes with this write, over the {} bytes the standing rules may take in a session start (the rest is kept for two lines that must always \
             be shown), so a standing rule would be cut from it and only named. {} pinned fact(s) stand in it, this one included; \
             the largest: {named}",
            crate::item::standing_limit_for(project),
            block.len()
        ),
        fix: FULL_BLOCK_FIX.to_string(),
    })
}

/// What to do about a pin that does not fit, in this order.
pub(super) const FULL_BLOCK_FIX: &str = "make room first, in this order, then this write goes through untouched. (1) FOLD pinned notes that say the same: \
rewrite an OLD pinned fact (created over 24 hours ago) so it carries another's point, then within the hour retract the other with a reason \
naming the survivor's id as a whole word (a fold is not a loss). (2) UNPIN OR RETRACT pinned notes that no longer carry anything (the largest \
are named above): only when a note is proven out of date and unused; shortening the text of a pinned fact always works too. (3) If none can go, \
ASK THE OWNER. When he says yes, repeat this write with `because` holding his whole message between double quotes (the note's id must stand in \
that message or in your message right before it; THOR checks it against what he typed in his last two messages). The note is then written as an overflow \
pin: not in the session start block, but delivered whole at the first prompt of each conversation, within a budget of its own. Do NOT store the \
fact as an unbound Report to get past this: a Report never fires, so it would be saved and never come back.";

/// The overflow pins' own budget: what the first prompt of a context may carry, the same size as
/// the session start block. A pin that would not fit there either is refused with the same text.
pub(super) fn overflow_budget_refusal(candidates: &[(String, Item)], item: &Item) -> Option<Refusal> {
    if candidates.iter().any(|(id, prev)| *id == item.id && is_standing(prev) && is_overflow_pin(prev)) {
        return None;
    }
    let projects = blocks_judged_for(candidates, item);
    let limit = crate::item::HOOK_OUTPUT_LIMIT_BYTES;
    let (after, project) = projects
        .into_iter()
        .map(|p| (standing_block_bytes(&overflow_in_block(candidates, p, Some(item))), p))
        .filter(|(bytes, _)| *bytes > limit)
        .max_by_key(|(bytes, _)| *bytes)?;
    let block = overflow_in_block(candidates, project, Some(item));
    let whose = match project {
        Some(p) => format!("the overflow pins of project '{p}' (its own and the global ones)"),
        None => "the global overflow pins".to_string(),
    };
    Some(Refusal {
        kind: Default::default(),
        problem: format!(
            "{whose} would be {after} bytes with this write, over the {limit} bytes the first prompt of a conversation may carry, so \
             an overflow pin would be cut. {} overflow pin(s) stand there, this one included.",
            block.len()
        ),
        fix: FULL_BLOCK_FIX.to_string(),
    })
}

/// What the pinned (standing) notes take of one session start block: the overview a session
/// needs before it pins another owner rule. Shows only; no write decision hangs on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingBlockUse {
    /// The project of the block; `None` is the block with the global pinned notes only.
    pub project: Option<String>,
    /// Bytes the pinned notes take, head lines included (as the write gate counts them).
    pub used: usize,
    /// Bytes the standing rules of this block may take.
    pub limit: usize,
    /// How many pinned notes stand in the block.
    pub count: usize,
    /// The largest pinned notes of the block, biggest first (id, bytes), at most `largest`.
    pub largest: Vec<(String, usize)>,
    /// The overflow pins that arrive at the first prompt instead (id, bytes), biggest first.
    pub overflow: Vec<(String, usize)>,
}

/// The pinned-block use of each project in `projects` (and, when `with_global`, of the
/// global-only block), from the live log; a block with no pinned note is left out.
pub fn standing_block_use(store: &EventStore, projects: &[String], with_global: bool, largest: usize) -> anyhow::Result<Vec<StandingBlockUse>> {
    let candidates = all_live_items(store)?;
    let mut blocks: Vec<Option<&str>> = projects.iter().map(|p| Some(p.as_str())).collect();
    if with_global {
        blocks.push(None);
    }
    Ok(blocks
        .into_iter()
        .filter_map(|project| {
            let block = standing_in_block(&candidates, project, None);
            let mut overflow: Vec<(String, usize)> = overflow_in_block(&candidates, project, None)
                .iter()
                .map(|(id, item)| (id.to_string(), crate::item::standing_line(id, &item.text).len() + 1))
                .collect();
            overflow.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            if block.is_empty() && overflow.is_empty() {
                return None;
            }
            let mut sizes: Vec<(String, usize)> =
                block.iter().map(|(id, item)| (id.to_string(), crate::item::standing_line(id, &item.text).len() + 1)).collect();
            sizes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            sizes.truncate(largest);
            Some(StandingBlockUse {
                project: project.map(str::to_string),
                used: standing_block_bytes(&block),
                limit: crate::item::standing_limit_for(project),
                count: block.len(),
                largest: sizes,
                overflow,
            })
        })
        .collect())
}

/// The pinned facts of `project`'s block that do NOT fit `HOOK_OUTPUT_LIMIT_BYTES`
/// right now, as a crowded place; `None` while the block fits. Order and fitting
/// follow `serve::session_start::render_within_ranked` without its recency
/// ranking (not known here): this project's facts first, then global heavy,
/// house style and unweighted; a line that does not fit is skipped and the next
/// may still fit. The occupants are the ones left out, in that order.
pub(super) fn standing_overflow_place(candidates: &[(String, Item)], project: &str) -> Option<OutrankedPlace> {
    let mut block = standing_in_block(candidates, Some(project), None);
    if standing_block_bytes(&block) <= crate::item::STANDING_BLOCK_LIMIT_BYTES {
        return None;
    }
    let place = |item: &Item| -> u8 {
        match (item.project.is_some(), crate::item::severity_rank(item.severity)) {
            (true, _) => 0,
            (false, rank) if rank <= crate::item::severity_rank(Some(crate::item::Severity::Costly)) => 1,
            (false, rank) if rank <= crate::item::severity_rank(Some(crate::item::Severity::HouseStyle)) => 2,
            (false, _) => 3,
        }
    };
    block.sort_by_key(|(_, item)| (place(item), crate::item::severity_rank(item.severity)));
    let mut used = crate::item::standing_head_bytes();
    let mut left_out: Vec<String> = Vec::new();
    for (id, item) in &block {
        let line = crate::item::standing_line(id, &item.text).len() + 1;
        if used + line > crate::item::STANDING_BLOCK_LIMIT_BYTES {
            left_out.push(id.to_string());
        } else {
            used += line;
        }
    }
    (!left_out.is_empty()).then(|| OutrankedPlace {
        kind: crate::item::TargetKind::Path,
        value: STANDING_PLACE_LABEL.to_string(),
        occupants: left_out,
        always: true,
    })
}

/// How an evaluation names the always place.
pub const STANDING_PLACE_LABEL: &str = "the pinned standing rules (session start block)";
