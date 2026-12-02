use super::*;

/// An open point: a small, project-scoped `Report` tagged with this, naming
/// something that holds rules undecided. Never served at a gate (it is a
/// `Report`, archive-kind, exactly like an evaluation report itself), found by
/// `lookup` and handed to a session directly by the hook's SessionStart note
/// and the evaluation's start note.
///
/// THOR WRITES AND CLOSES THEM ITSELF (`write_machine_point`,
/// `retract_machine_point`): one per subject a machine blocker holds
/// (`Blocker`), on a reserved id (`machine_point_id`), by `eval-machine`. A
/// reader accepts a point as THOR's own only when `eval-machine` wrote it
/// (`OpenPoint::machine`). Every other open point is LEGACY - filed by an
/// agent before this build: it settles nothing and holds no filing, and
/// doctor lists it for the owner.
pub const OPEN_POINT_TAG: &str = "open-point";

/// Prefix of the tag naming what a machine open point is about: the project
/// for `Blocker::NoWorkingCopy`, the file for `Blocker::WorkingTreeDiffers`.
pub const OPEN_POINT_ABOUT_PREFIX: &str = "about:";

/// Prefix of the tag naming the blocker a machine open point holds rules by
/// (`Blocker::code`).
pub const OPEN_POINT_BLOCKER_PREFIX: &str = "blocker:";

/// Whether `tag` is one only THOR writes on an open point: the open-point tag
/// itself, or an `about:`/`blocker:` tag.
pub fn is_open_point_tag(tag: &str) -> bool {
    tag == OPEN_POINT_TAG || tag.starts_with(OPEN_POINT_ABOUT_PREFIX) || tag.starts_with(OPEN_POINT_BLOCKER_PREFIX)
}

/// What a write tool answers a caller who tries to file or tag an open point.
pub const OPEN_POINT_REFUSAL: &str =
    "REFUSED: open points are written and closed by THOR itself; settle the rule instead - the start note says how";

/// What a write tool answers a caller who tries to retract THOR's own point.
pub const MACHINE_POINT_REFUSAL: &str = "REFUSED: this open point is THOR's own; it closes itself when its subject settles";

pub(super) const MACHINE_POINT_PREFIXES: &[&str] = &["open-no-working-copy-", "open-working-tree-differs-", "open-anchor-full-"];

/// Whether `id` is shaped like one of THOR's own open points - an id only
/// `eval-machine` may write (`reserved_id_owner`).
pub fn is_machine_point_id(id: &str) -> bool {
    MACHINE_POINT_PREFIXES.iter().any(|prefix| id.starts_with(prefix))
}

/// Lower-case ASCII letters, digits and single hyphens - a plain, greppable
/// piece of an id. Empty input gives `fallback`.
pub(super) fn slug(text: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { fallback.to_string() } else { slug.to_string() }
}

/// The id of THOR's open point for `blocker` in `project`: one per subject.
/// `open-no-working-copy-<project>` for a project with no usable registered
/// working copy; `open-working-tree-differs-<project>-<file>` for a file whose
/// registered working tree lacks a literal the default branch still has; and
/// `GLOBAL_RULES_POINT_ID` - whatever `project` is evaluated - for the rules
/// with no project.
pub fn machine_point_id(project: &str, blocker: &Blocker) -> String {
    match blocker {
        Blocker::NoWorkingCopy { .. } if blocker.is_global_rules() => GLOBAL_RULES_POINT_ID.to_string(),
        Blocker::NoWorkingCopy { project } => format!("open-no-working-copy-{}", slug(project, "project")),
        Blocker::WorkingTreeDiffers { path } => {
            format!("open-working-tree-differs-{}-{}", slug(project, "project"), slug(path, "file"))
        }
        Blocker::AnchorFull { path } => format!("open-anchor-full-{}-{}", slug(project, "project"), slug(path, "file")),
    }
}

/// The tags THOR's open point for `blocker` carries: the open-point tag, what
/// it is about, and the blocker's code.
pub fn machine_point_tags(blocker: &Blocker) -> Vec<String> {
    vec![
        OPEN_POINT_TAG.to_string(),
        format!("{OPEN_POINT_ABOUT_PREFIX}{}", blocker.subject()),
        format!("{OPEN_POINT_BLOCKER_PREFIX}{}", blocker.code()),
    ]
}

/// Write THOR's open point for `blocker` in `project`, with `text`: created
/// when its id holds nothing yet, revised when its text changed, re-opened
/// when the machine closed it earlier and the blocker is back, and left alone
/// (`Ok(None)`) when it already says exactly this. One event at most, straight
/// onto the log - a machine point is THOR's own record, not a claim for the
/// write gate to judge. Only `eval-machine` writes one (`fence`).
///
/// RE-OPENING A CLOSED POINT writes on the same id, as a revise whose parent
/// is the tombstone. The store refuses that for every other writer (a
/// retraction is a decision, not a pause); for THOR's own point, open and
/// closed are the two states one record moves between, and its history then
/// shows every time the blocker held and lifted.
pub fn write_machine_point(
    store: &mut EventStore,
    actor: SystemActor,
    session: &str,
    project: &str,
    blocker: &Blocker,
    text: &str,
) -> Result<Option<Event>, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR {
        return Err(WriteError::Refused(Refusal {
            problem: format!("an open point is written by THOR's eval-machine only, not by '{}'", actor.name()),
            fix: "let the evaluation start write it (serve::eval_session::machine_pass)".to_string(),
        }));
    }
    let id = machine_point_id(project, blocker);
    let name = fence(store, actor.into(), &id)?;
    // The store-wide point of the rules with no project belongs to no
    // project: no project's owner budget counts it.
    let scope = (!blocker.is_global_rules()).then(|| project.to_string());
    let item = Item {
        id: id.clone(),
        kind: Kind::Report,
        text: text.to_string(),
        bindings: vec![],
        severity: None,
        project: scope,
        tags: machine_point_tags(blocker),
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    let body = canonical_body(&normalized(&item)).map_err(WriteError::Serialize)?;
    let events = store.get_events_by_entity(&id).map_err(|e| WriteError::Store(e.into()))?;
    if events.is_empty() {
        return store.append_created_unique(session, session, name, &id, &body, |_, _, _| false).map(Some).map_err(WriteError::Store);
    }
    let heads = thor_core::cas::compute_head_sets(&events);
    let head = heads
        .get(&id)
        .filter(|set| set.heads.len() == 1)
        .and_then(|set| set.heads.iter().next())
        .and_then(|hash| events.iter().find(|e| &e.this_hash == hash));
    let Some(head) = head else {
        return Err(WriteError::Store(anyhow::anyhow!("'{id}' has more than one head")));
    };
    if head.kind == EventKind::FactRetracted {
        return store
            .append_event(session, session, name, EventKind::FactRevised, &id, Some(&head.this_hash), &body)
            .map(Some)
            .map_err(WriteError::Store);
    }
    if head.body == body {
        return Ok(None);
    }
    store
        .append_mutate_checked(session, session, name, EventKind::FactRevised, &id, Some(&head.this_hash), &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// Close THOR's open point `id` with a derived `reason` - its subject settled.
/// Only `eval-machine` (`fence`); `Ok(None)` when the point is not live.
pub fn retract_machine_point(
    store: &mut EventStore,
    actor: SystemActor,
    session: &str,
    id: &str,
    reason: &str,
) -> Result<Option<Event>, WriteError> {
    if actor.name() != EVAL_MACHINE_ACTOR || !is_machine_point_id(id) {
        return Err(WriteError::Refused(Refusal {
            problem: format!("'{id}' is not an open point THOR's eval-machine may close as '{}'", actor.name()),
            fix: "let the evaluation start close it (serve::eval_session::machine_pass)".to_string(),
        }));
    }
    let name = fence(store, actor.into(), id)?;
    if show(store, id).is_err() {
        return Ok(None);
    }
    let body = serde_json::json!({ "retracted": id, "reason": reason }).to_string();
    store
        .append_mutate_checked(session, session, name, EventKind::FactRetracted, id, None, &body)
        .map(Some)
        .map_err(WriteError::Store)
}

/// Prefix for the tag naming the evaluation report an open point was raised
/// in, e.g. `from-report:eval-acme-2026-01-01`. Informational only - nothing
/// in this file matches on it - but it is what lets a reader trace an open
/// point back to the evaluation that found it.
pub const OPEN_POINT_SOURCE_PREFIX: &str = "from-report:";

/// Prefix for the tag recording how many times a LEGACY open point has been
/// carried forward, e.g. `carried:1`. `open_point_carried_count` below reads
/// it; `gate::revise`'s own GROUND 30 refuses ever writing a count above 1.
/// THOR's own points carry no such tag: their carry is counted from the log.
pub const OPEN_POINT_CARRIED_PREFIX: &str = "carried:";

/// The carried-forward count a set of tags records, `0` when none of them
/// match `OPEN_POINT_CARRIED_PREFIX` at all (never carried) or the tag's own
/// number does not parse (never written by this system, so never trusted as
/// a count either).
pub fn open_point_carried_count(tags: &[String]) -> u32 {
    tags.iter()
        .find_map(|t| t.strip_prefix(OPEN_POINT_CARRIED_PREFIX))
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0)
}

/// One live open point, as handed to a reader: its id, its text, and whether
/// it is THOR's own (`machine`, with its subject and blocker code) or a legacy
/// one an agent filed (with the carried count its tags record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPoint {
    pub id: String,
    pub text: String,
    /// A legacy point's `carried:<n>` tag; always 0 for THOR's own.
    pub carried: u32,
    /// Written by `eval-machine` on a reserved id: THOR's own point. Every
    /// other open point is legacy - it settles nothing and holds no filing.
    pub machine: bool,
    /// What a machine point is about (its `about:` tag).
    pub subject: Option<String>,
    /// The blocker a machine point holds rules by (its `blocker:` tag).
    pub blocker: Option<String>,
}

/// Whether the live head of `id` is one of THOR's own open points: a reserved
/// id whose current head was written by `eval-machine`. An item that merely
/// looks like one - the tags, or the id, written by anyone else before the
/// fence existed - is not.
pub fn is_machine_point(store: &EventStore, id: &str) -> bool {
    if !is_machine_point_id(id) {
        return false;
    }
    let Ok(events) = store.get_events_by_entity(id) else { return false };
    let heads = thor_core::cas::compute_head_sets(&events);
    let Some(set) = heads.get(id).filter(|set| set.heads.len() == 1) else { return false };
    set.heads
        .iter()
        .next()
        .and_then(|hash| events.iter().find(|e| &e.this_hash == hash))
        .is_some_and(|head| head.actor == EVAL_MACHINE_ACTOR && head.kind != EventKind::FactRetracted)
}

/// `EventStore::project_scope_counts` without THOR's own records: evaluation
/// start records and THOR's own open points (written by `eval-machine` only,
/// so no assistant can move them to another spelling). A project spelling
/// that only THOR's own records are filed under is not a scope an assistant
/// could join or keep, so neither doctor's two-spellings note nor the
/// spelling a new evaluation start is filed under may count it.
pub fn movable_scope_counts(store: &EventStore) -> Vec<(String, i64)> {
    let mut counts = store.project_scope_counts();
    let Ok(heads) = store.projected_head_events() else { return counts };
    let mut seen = std::collections::HashSet::new();
    for (event, _, _) in heads {
        let own = event.kind != EventKind::FactRetracted
            && event.actor == EVAL_MACHINE_ACTOR
            && (event.entity_id.starts_with(EVALUATION_START_PREFIX) || is_machine_point_id(&event.entity_id));
        if !own || !seen.insert(event.entity_id.clone()) {
            continue;
        }
        let project = serde_json::from_str::<serde_json::Value>(&event.body)
            .ok()
            .and_then(|body| body.get("project").and_then(|p| p.as_str()).map(str::to_string));
        if let Some(entry) = project.and_then(|p| counts.iter_mut().find(|(name, _)| *name == p)) {
            entry.1 -= 1;
        }
    }
    counts.retain(|(_, n)| *n > 0);
    counts
}

/// The scopes a project NAME is resolved or accepted against: the ones that
/// hold items an assistant can move (`movable_scope_counts`), plus a scope only
/// THOR's own records use when no other spelling of its name holds real items
/// (a project right after its first evaluation start is still a project). A
/// spelling only THOR's own records use, beside a spelling with real items, is
/// left out, so nothing new is ever filed under it. Nothing stored changes.
pub fn resolvable_scope_counts(store: &EventStore) -> Vec<(String, i64)> {
    let mut scopes = movable_scope_counts(store);
    let movable_keys: Vec<String> = scopes.iter().map(|(name, _)| crate::checkout::project_match_key(name)).collect();
    for (name, n) in store.project_scope_counts() {
        let named = scopes.iter().any(|(s, _)| *s == name);
        if !named && !movable_keys.contains(&crate::checkout::project_match_key(&name)) {
            scopes.push((name, n));
        }
    }
    scopes.sort();
    scopes
}

/// Every live open point scoped EXACTLY to `project` (an open point belongs
/// to the project it is about): THOR's own first, then the legacy ones, each
/// group oldest first (ascending creation seq; a failed seq lookup sorts an
/// item last rather than dropping it).
pub fn open_points(store: &EventStore, project: Option<&str>) -> Vec<OpenPoint> {
    let mut with_seq: Vec<(bool, i64, OpenPoint)> = all_live_items(store)
        .into_iter()
        .filter(|(_, item)| item.kind == Kind::Report)
        .filter(|(_, item)| item.project.as_deref() == project)
        .filter(|(_, item)| item.tags.iter().any(|t| t == OPEN_POINT_TAG))
        .map(|(id, item)| {
            let seq = store.get_events_by_entity(&id).ok().and_then(|e| e.first().map(|e| e.seq)).unwrap_or(i64::MAX);
            let machine = is_machine_point(store, &id);
            let tagged = |prefix: &str| item.tags.iter().find_map(|t| t.strip_prefix(prefix)).map(str::to_string);
            let point = OpenPoint {
                carried: if machine { 0 } else { open_point_carried_count(&item.tags) },
                subject: if machine { tagged(OPEN_POINT_ABOUT_PREFIX) } else { None },
                blocker: if machine { tagged(OPEN_POINT_BLOCKER_PREFIX) } else { None },
                machine,
                id,
                text: item.text,
            };
            (!machine, seq, point)
        })
        .collect();
    with_seq.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then_with(|| a.2.id.cmp(&b.2.id)));
    with_seq.into_iter().map(|(_, _, p)| p).collect()
}

/// The rules of `start`'s frozen batch and A4 list that `settlement` still
/// calls owed for this evaluation, each with its reason, in the order they
/// were frozen - what the filing gate holds that report to in teeth. Nothing
/// outside the frozen ids is read: a rule on a list that settles never pulls
/// the next owed rule in, and a rule the machine pass did not reach is not
/// this evaluation's.
pub fn evaluation_frozen_batch_owed(store: &EventStore, start: &EvaluationStart) -> Vec<(String, String)> {
    start
        .frozen
        .batch()
        .iter()
        .chain(start.frozen.a4_list())
        // Changed by another session's attested THOR call: settled
        // by that session and credited to it, never this evaluation's.
        .filter(|id| credited_to_other_session(store, start, id).is_none())
        .filter_map(|id| match settlement(store, id, Some(start)) {
            Settlement::Owed { why } => Some((id.clone(), why)),
            Settlement::Settled(_) => None,
        })
        .collect()
}
