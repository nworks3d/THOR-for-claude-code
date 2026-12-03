use super::*;

/// One binding, in the words a refusal can use.
pub(super) fn describe(binding: &Binding) -> String {
    match binding {
        Binding::Always => "the pinned layer".to_string(),
        Binding::Moment(a) => format!("the moment '{}'", a.as_str()),
        Binding::Target { kind, value } => format!("the target {kind:?}:{value}"),
    }
}

/// Refuses a write that would put `item` on a Path, Dir or Command binding
/// already holding `item::MAX_ITEMS` live rivals, counting every rival AT ANY
/// WEIGHT rather than only the equal-or-heavier ones `capacity`'s own
/// hopeless/crowded pass below counts.
///
/// WHY A SEPARATE, UNWEIGHTED COUNT. The pass below only ever compares a
/// candidate against rivals ranked at least as heavy as itself, because that
/// is the comparison a REFUSAL can prove (a lighter newcomer cannot outrank
/// heavier sitting rivals) or a WARNING has to hedge (an equal-weight rival
/// might still lose on closeness at some future moment). Neither one ever
/// looks at a rival LIGHTER than the newcomer, so a heavier arrival landing
/// on a place already sitting at capacity with lighter facts sailed through
/// both checks and silently bumped the lightest one - the gap a real session's
/// hygiene pass fell into, leaving a displaced fact behind with no refusal and
/// no note. Counting every rival regardless of weight closes it: a place at
/// capacity is refused whether the arrival outranks its neighbours or not,
/// and which sitting fact would give way is left to the agent to decide, not
/// guessed at here.
///
/// WHY Path/Dir/Command AND NOTHING ELSE. Those are the bindings whose
/// sitting rivals `pool_rivals` enumerates completely: `rank::select` mixes a
/// Moment's pool INTO a Target's at real delivery (a file touch fires both
/// what is anchored there and what a matching Moment reaches), never the
/// other way, so the count below is a true lower bound on what will compete
/// at that exact anchor regardless of what else the store holds - refusing on
/// it can never be an over-refusal. A Moment binding has no such floor: the
/// facts that would actually collide with it live at whatever file or
/// command the moment next fires on, a set that is not enumerable before it
/// happens, so it keeps the existing note rather than gaining a refusal (see
/// `capacity`'s own doc comment). Symbol, Project, Route and Host stay on
/// that same note: Symbol reaches through `serve::prompt`'s own
/// pool-free surface rather than a place this count can see, and Project and
/// Route carry no live delivery path this workspace has measured the way
/// Path/Dir/Command's has been - widening the refusal to them without that
/// measurement would be exactly the shaky enforcement this doctrine refuses
/// to ship.
///
/// NEVER REFUSES A BINDING THE ITEM ALREADY STOOD ON. `candidates` still
/// carries this item's own previous live version on a `revise`, so a fold
/// that revises the survivor to carry a retracted item's point BEFORE
/// retracting it - the order this function's own refusal recommends - must
/// not itself be refused for standing exactly where it already stood; only a
/// binding new to this write is judged.
pub(super) fn full_reliable_anchor(candidates: &[(String, Item)], item: &Item, bindings: &[&Binding]) -> Option<Refusal> {
    let previously_bound: &[Binding] = candidates
        .iter()
        .find(|(id, _)| *id == item.id)
        .map(|(_, prev)| prev.bindings.as_slice())
        .unwrap_or(&[]);

    for binding in bindings {
        let Binding::Target { kind, .. } = binding else { continue };
        if !matches!(
            kind,
            crate::item::TargetKind::Path | crate::item::TargetKind::Dir | crate::item::TargetKind::Command
        ) {
            continue;
        }
        if previously_bound.contains(binding) {
            continue;
        }
        let mut rivals = pool_rivals(candidates, item, binding);
        let busiest = busiest_narrower_call(candidates, item, binding);
        if busiest.len() > rivals.len() {
            rivals = busiest;
        }
        if rivals.len() < crate::item::MAX_ITEMS {
            continue;
        }
        let named = rivals
            .iter()
            // Each occupant's severity AND whether it carries a check: a description
            // gives way before a guard.
            .map(|(id, other)| format!("'{id}' ({}, {}): {}", severity_word(other.severity), check_word(other.check.as_ref()), other.text))
            .collect::<Vec<_>>()
            .join("; ");
        return Some(Refusal {
            kind: Default::default(),
            problem: format!(
                "{} already holds {} live fact(s) for the {} place(s) a block ever has, so this \
                 write guarantees a displacement - its own, or one of theirs: {named}",
                describe(binding),
                rivals.len(),
                crate::item::MAX_ITEMS
            ),
            fix: "no crowding, no loose ends: fold, move or archive one of them first, then this \
                  write goes through untouched. Fold means revise one of them to carry this point \
                  too and retract the rest; move means re-anchor the sitting fact to the narrower \
                  file, directory or command it is really about; archive means retract whichever \
                  one is dated or its subject is gone. A full place is not fixed by adding another \
                  claimant. Do NOT store the fact as an unbound Report to get past this: A Report \
                  never fires, so the fact would be saved and never come back."
                .to_string(),
        });
    }
    None
}

/// Whether an occupant of a place carries a check, in words: "check:
/// <the check>" or "no check".
pub(super) fn check_word(check: Option<&Check>) -> String {
    match check {
        Some(check) => format!("check: {}", check_named(check)),
        None => "no check".to_string(),
    }
}

/// A severity, in the same words `Severity::from_str` accepts back - so a
/// refusal never invents a vocabulary the writer cannot also type.
pub(super) fn severity_word(severity: Option<crate::item::Severity>) -> &'static str {
    match severity {
        Some(crate::item::Severity::Irreversible) => "irreversible",
        Some(crate::item::Severity::Costly) => "costly",
        Some(crate::item::Severity::HouseStyle) => "house_style",
        None => "no severity",
    }
}

/// The live facts sitting on `binding` for `item`, when that place is already
/// full - `item::MAX_ITEMS` or more of them, the count `capacity` refuses a new
/// claimant by (`full_reliable_anchor`) - as (id, text); `None` while it has
/// room. An unreadable log is an error: `None` would read as "room". A Path, Dir or Command
/// target only: the places a write is refused for.
pub fn full_place_occupants(store: &EventStore, item: &Item, binding: &Binding) -> anyhow::Result<Option<Vec<(String, String)>>> {
    if !matches!(
        binding,
        Binding::Target { kind: crate::item::TargetKind::Path | crate::item::TargetKind::Dir | crate::item::TargetKind::Command, .. }
    ) {
        return Ok(None);
    }
    let candidates = all_live_items(store)?;
    let _root = crate::normalize::scoped_match_root(project_root_for(store, item.project.as_deref()));
    let rivals = pool_rivals(&candidates, item, binding);
    Ok((rivals.len() >= crate::item::MAX_ITEMS).then(|| rivals.into_iter().map(|(id, other)| (id.clone(), other.text.clone())).collect()))
}

/// The live facts sitting on a full `binding` for `item`, as whole items -
/// `full_place_occupants` with everything a reader needs to choose which one
/// gives way.
pub fn full_place_items(store: &EventStore, item: &Item, binding: &Binding) -> anyhow::Result<Option<Vec<(String, Item)>>> {
    if !matches!(
        binding,
        Binding::Target { kind: crate::item::TargetKind::Path | crate::item::TargetKind::Dir | crate::item::TargetKind::Command, .. }
    ) {
        return Ok(None);
    }
    let candidates = all_live_items(store)?;
    let _root = crate::normalize::scoped_match_root(project_root_for(store, item.project.as_deref()));
    let rivals = pool_rivals(&candidates, item, binding);
    Ok((rivals.len() >= crate::item::MAX_ITEMS).then(|| rivals.into_iter().map(|(id, other)| (id.clone(), other.clone())).collect()))
}

/// An informing note for a GLOBAL Rule/Orientation written onto a place that is
/// already full in one or more registered projects; `None` otherwise.
///
/// WHY A NOTE AND NOT A REFUSAL. `shares_a_pool_with` compares a global write
/// only with other globals, on purpose: refusing on a guess about the projects
/// a global item will land in would refuse honest writes. That trade-off stays.
/// But it left the writer blind to a measured case: a rule was
/// revised to global at an ssh command anchor, the gate accepted it, and in the
/// one project of the incident the anchor already held four heavier facts, so
/// the rule was outranked there and nothing said so. This asks the question per
/// registered project (a project with a registered working copy) with the item
/// standing in that project's pool, counted exactly as the gate counts a place
/// (`pool_rivals` and `busiest_narrower_call`, full at `item::MAX_ITEMS`).
///
/// Only a binding the previous version did not already carry as a global item
/// is asked about, as `full_reliable_anchor` does; a Moment or an Always binding
/// is never a countable place.
pub fn global_write_crowded_in_projects(store: &EventStore, item: &Item, previous: Option<&Item>) -> anyhow::Result<Option<String>> {
    if item.project.is_some() || !item.kind.can_fire() {
        return Ok(None);
    }
    let previously_global: &[Binding] = match previous {
        Some(prev) if prev.project.is_none() => prev.bindings.as_slice(),
        _ => &[],
    };
    let bindings: Vec<&Binding> = item
        .bindings
        .iter()
        .filter(|b| {
            matches!(
                b,
                Binding::Target { kind: crate::item::TargetKind::Path | crate::item::TargetKind::Dir | crate::item::TargetKind::Command, .. }
            ) && !previously_global.contains(b)
        })
        .collect();
    if bindings.is_empty() {
        return Ok(None);
    }
    let candidates = all_live_items(store)?;
    let projects: std::collections::BTreeSet<&str> = candidates
        .iter()
        .filter_map(|(_, other)| other.project.as_deref())
        .filter(|project| registered_root_raw(store, project).is_some())
        .collect();
    let mut lines: Vec<String> = Vec::new();
    for project in projects {
        let mut as_project = item.clone();
        as_project.project = Some(project.to_string());
        let _root = crate::normalize::scoped_match_root(project_root_for(store, Some(project)));
        for binding in &bindings {
            let mut rivals = pool_rivals(&candidates, &as_project, binding);
            let busiest = busiest_narrower_call(&candidates, &as_project, binding);
            if busiest.len() > rivals.len() {
                rivals = busiest;
            }
            if rivals.len() >= crate::item::MAX_ITEMS {
                lines.push(format!("{} in project '{project}' ({} occupant(s))", describe(binding), rivals.len()));
            }
        }
    }
    if lines.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "this is a GLOBAL item, and the write gate compares a global write only with other globals. \
         Counted per registered project, it lands on a place that is already full: {}. A block shows {} \
         at most, so there it may be outranked and not shown. Nothing was refused. To make room, fold \
         it into an occupant that already carries the same ground, move one occupant to the narrower \
         file or command it is really about, or retract one that is stale, with a reason. \
         `serve why --command <anchor>` or `--file <anchor>` from inside that project shows the real block.",
        lines.join("; "),
        crate::item::MAX_ITEMS
    )))
}

/// One fact on a full place, as the agent needs it to choose which gives way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occupant {
    pub id: String,
    pub text: String,
    pub severity: Option<crate::item::Severity>,
    pub check: Option<Check>,
    /// On the rule track: its check can refuse a wrong change.
    pub refusing: bool,
}

impl Occupant {
    /// "'id' (costly, a check that can refuse: contains 'x' in f): first words".
    pub fn line(&self) -> String {
        let check = match (&self.check, self.refusing) {
            (None, _) => "no check".to_string(),
            (Some(check), true) => format!("a check that can refuse: {}", check_named(check)),
            (Some(check), false) => format!("a check not on the rule track: {}", check_named(check)),
        };
        let one_line = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let one_line = one_line.trim_end_matches('.');
        let head: String = one_line.chars().take(70).collect();
        let head = if one_line.chars().count() > 70 { format!("{head}...") } else { head };
        format!("'{}' ({}, {check}): {}", self.id, severity_word(self.severity), plain(&head))
    }
}

/// A full place a rule's check needs as its anchor: every fact on
/// it, and whether THOR sees an honest exit - a fact there that is not
/// heavier than the rule, or carries no check that can refuse. With no such
/// fact, nothing honestly gives way and the place stays THOR's own point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullPlace {
    pub path: String,
    pub occupants: Vec<Occupant>,
    pub honest_exit: bool,
}

impl FullPlace {
    /// The place `binding` names for `item`, when it is full - `None` while it
    /// has room.
    pub fn of(store: &EventStore, item: &Item, path: &str) -> anyhow::Result<Option<FullPlace>> {
        let anchor = Binding::Target { kind: crate::item::TargetKind::Path, value: path.to_string() };
        let rank = crate::item::severity_rank(item.severity);
        let Some(items) = full_place_items(store, item, &anchor)? else { return Ok(None) };
        let occupants: Vec<Occupant> = items
            .into_iter()
            .map(|(id, other)| {
                // The trial's own verdict, never `settlement`: settlement reads
                // the full-place blocker, which reads this - a loop.
                let refusing = check_can_refuse(store, &id);
                Occupant { text: other.text.clone(), severity: other.severity, check: other.check.clone(), refusing, id }
            })
            .collect();
        let honest_exit = occupants.iter().any(|o| !o.refusing || crate::item::severity_rank(o.severity) >= rank);
        Ok(Some(FullPlace { path: path.to_string(), occupants, honest_exit }))
    }

    /// The agent's line for rule `rule_id`: every occupant, the three honest
    /// exits, and the binding to add once there is room.
    pub fn agent_line(&self, rule_id: &str) -> String {
        let path = &self.path;
        format!(
            "{path} is already full ({} live facts, the most a place ever shows), so this rule cannot be anchored there \
             yet. Making room is yours, by THOR's rules - never the owner's. On it now: {}. The honest exits: (1) FOLD - two \
             that say almost the same: revise one to carry the other's point, then retract the other with a reason naming \
             the survivor; (2) MOVE - one that is really about a narrower file or command: revise its bindings to that \
             place; (3) RETRACT - one that is stale: retract it with a reason saying what changed. A fact with no check gives \
             way before a rule whose check can refuse; never clear this rule's own true check to get past this. Then bind \
             this rule there: mcp__thor__revise(id: \"{rule_id}\", targets: [<every target it has now>, {{\"kind\": \
             \"path\", \"value\": \"{path}\"}}]) - the targets you give replace its targets, its moments stay",
            self.occupants.len(),
            self.occupants.iter().map(Occupant::line).collect::<Vec<_>>().join("; ")
        )
    }
}

/// A CROWDED PLACE of one project (`outranked_places`): a Path, Dir or Command
/// anchor where more live facts apply than one block ever shows, so the lowest
/// ranked of them can be outranked and never reach the reader at the very
/// moment they were written for. Frozen in an evaluation's start record
/// (`Frozen::outranked`) with the occupants it had then.
///
/// WHY IT IS AN EVALUATION'S JOB. The write gate refuses a NEW claimant on a
/// full place (`full_reliable_anchor`), but it cannot see what was already
/// there: an evaluation report named a phone rule "never
/// shown at its commit moment (outranked)", and global rules counted per
/// project landed on places with six occupants. Doctor printed `outranked:`
/// lines for weeks and nothing ever settled them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutrankedPlace {
    pub kind: crate::item::TargetKind,
    pub value: String,
    /// The ids of the facts on it at the start: refusing rules first, then by
    /// weight, then by id.
    pub occupants: Vec<String>,
    /// The ALWAYS place: the pinned facts of the session start block, which
    /// holds what fits in `HOOK_OUTPUT_LIMIT_BYTES`. Then `kind` and `value` are
    /// only a label and `occupants` are the pinned facts that do not fit now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always: bool,
}

impl OutrankedPlace {
    /// "src/a.rs" or "npm run deploy (command)".
    pub fn label(&self) -> String {
        if self.always {
            return STANDING_PLACE_LABEL.to_string();
        }
        match self.kind {
            crate::item::TargetKind::Command => format!("{} (command)", self.value),
            _ => self.value.clone(),
        }
    }
}

/// The live facts of `candidates` that compete at the place `kind`/`value` for
/// `project`: the gate's own count (`pool_rivals`), seen from a probe that
/// belongs to the project, so its own facts and the global tier both count.
pub(super) fn place_occupants<'a>(
    candidates: &'a [(String, Item)],
    project: &str,
    kind: crate::item::TargetKind,
    value: &str,
) -> Vec<&'a (String, Item)> {
    let probe = Item {
        id: String::new(),
        kind: Kind::Rule,
        text: String::new(),
        bindings: Vec::new(),
        severity: None,
        project: Some(project.to_string()),
        tags: Vec::new(),
        expires: None,
        key: None,
        falsifier: None,
        check: None,
    };
    pool_rivals(candidates, &probe, &Binding::Target { kind, value: value.to_string() })
}

/// Whether the rule `id` has a check that can refuse a wrong change: the trial's own verdict
/// (a rule, wired or proven), never `settlement`, which reads the full-place blocker that reads
/// this.
pub(super) fn check_can_refuse(store: &EventStore, id: &str) -> bool {
    matches!(current_verdict(store, id), CurrentVerdict::RuleProven | CurrentVerdict::RuleWired)
}

/// Whether a rule holds its place against any tidying: its check can refuse
/// (the trial's own verdict, as `FullPlace::of` reads it) and it is at least
/// costly - heavier than the informing text around it.
pub(super) fn holds_its_place(store: &EventStore, id: &str, item: &Item) -> bool {
    check_can_refuse(store, id)
        && crate::item::severity_rank(item.severity) <= crate::item::severity_rank(Some(crate::item::Severity::Costly))
}

/// Whether a crowded place can be brought back to `item::MAX_ITEMS` by
/// honest work: at most that many of its occupants are rules that hold their
/// place. A place where EVERY occupant is a heavier refusing rule (more than a
/// block holds, all of them protected) has no fold, move or retract that is
/// honest, so it is never listed and never owed.
pub(super) fn place_has_an_honest_exit(store: &EventStore, occupants: &[&(String, Item)]) -> bool {
    occupants.iter().filter(|(id, item)| holds_its_place(store, id, item)).count() <= crate::item::MAX_ITEMS
}

/// The crowded places of `project` at this moment, at most
/// `EVALUATION_OUTRANKED_LIST`, the most crowded first. A place is crowded when
/// more than `item::MAX_ITEMS` live firing facts of the project or of the
/// global tier are bound to it (counted exactly as the write gate counts a
/// place, `pool_rivals`), and it is listed only when honest work can settle it
/// (`place_has_an_honest_exit`). Two anchors with the same occupants are one
/// place. Pure: reads the log, writes nothing.
pub fn outranked_places(store: &EventStore, project: &str) -> anyhow::Result<Vec<OutrankedPlace>> {
    let _root = crate::normalize::scoped_match_root(project_root_for(store, Some(project)));
    let candidates = all_live_items(store)?;
    let mut anchors: Vec<(crate::item::TargetKind, String)> = Vec::new();
    for (_, item) in candidates.iter().filter(|(_, i)| i.kind.can_fire() && project_applies_to(i.project.as_deref(), Some(project))) {
        for binding in &item.bindings {
            let Binding::Target { kind, value } = binding else { continue };
            // A HOST crowds like a file does (three hosts held
            // five live facts each and a block shows four), so it is listed. The
            // write gate (`full_reliable_anchor`) still counts only Path, Dir and
            // Command: refusing a fifth fact on a host is a separate decision.
            if !matches!(
                kind,
                crate::item::TargetKind::Path
                    | crate::item::TargetKind::Dir
                    | crate::item::TargetKind::Command
                    | crate::item::TargetKind::Host
            ) {
                continue;
            }
            if !anchors.iter().any(|(k, v)| k == kind && v == value) {
                anchors.push((*kind, value.clone()));
            }
        }
    }
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let mut places: Vec<OutrankedPlace> = Vec::new();
    for (kind, value) in anchors {
        let rivals = place_occupants(&candidates, project, kind, &value);
        if rivals.len() <= crate::item::MAX_ITEMS {
            continue;
        }
        let mut by_id: Vec<String> = rivals.iter().map(|(id, _)| id.clone()).collect();
        by_id.sort();
        if !seen.insert(by_id) {
            continue;
        }
        if !place_has_an_honest_exit(store, &rivals) {
            continue;
        }
        let mut ordered: Vec<(bool, u8, &str)> = rivals
            .iter()
            .map(|(id, item)| {
                let refusing = check_can_refuse(store, id);
                (!refusing, crate::item::severity_rank(item.severity), id.as_str())
            })
            .collect();
        ordered.sort();
        places.push(OutrankedPlace {
            kind,
            value,
            occupants: ordered.into_iter().map(|(_, _, id)| id.to_string()).collect(),
            always: false,
        });
    }
    places.sort_by(|a, b| b.occupants.len().cmp(&a.occupants.len()).then_with(|| a.value.cmp(&b.value)));
    // An overflowing session start block is listed first, whatever its count:
    // it is the one place where standing rules are cut, and it must never fall
    // off the end of the list.
    if let Some(standing) = standing_overflow_place(&candidates, project) {
        places.insert(0, standing);
    }
    places.truncate(EVALUATION_OUTRANKED_LIST);
    Ok(places)
}

/// The crowded places of `start`'s frozen list that are STILL crowded, each as
/// (its label, the ids on it now) - what the filing gate holds that report to.
/// A place settles only by work on the occupants (a fold, a move, a retract:
/// the count drops to what a block shows); a place that lost its honest exit
/// since the start is no longer owed. Writes to the frozen occupants are
/// judged by the same door check as every frozen item (`frozen_ids`). An unreadable log is an
/// error, never "settled".
pub fn evaluation_outranked_owed(store: &EventStore, start: &EvaluationStart) -> anyhow::Result<Vec<(String, Vec<String>)>> {
    if start.frozen.outranked.is_empty() {
        return Ok(Vec::new());
    }
    let candidates = all_live_items(store)?;
    let project = start.frozen.project.as_str();
    let _root = crate::normalize::scoped_match_root(project_root_for(store, Some(project)));
    Ok(start
        .frozen
        .outranked
        .iter()
        .filter_map(|place| {
            if place.always {
                // Settled when the block fits again; owed with the facts that
                // are left out now.
                return standing_overflow_place(&candidates, project).map(|now| (place.label(), now.occupants));
            }
            let rivals = place_occupants(&candidates, project, place.kind, &place.value);
            (rivals.len() > crate::item::MAX_ITEMS && place_has_an_honest_exit(store, &rivals))
                .then(|| (place.label(), rivals.iter().map(|(id, _)| id.clone()).collect()))
        })
        .collect())
}
