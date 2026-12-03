use super::*;

/// Turn a fireable item into archive material: same id, same text, same
/// history, still fully findable by `lookup` - but it stops claiming to fire.
///
/// WHY THIS IS NOT A `revise`. A Report may carry no bindings (gate ground 6)
/// and `gate::revise` refuses dropping bindings unconditionally, on purpose.
/// Those two rules are both right and they meet head on here, which is the
/// signal that archiving is not a correction at all. A correction says the
/// fact was wrong. This says the fact is still true and no longer has a place
/// to fire - a different act, so it gets its own door, the same way `retract`
/// does.
///
/// Why: a store fills up with items anchored to things
/// that stopped existing: the one-off script that produced a measurement, the
/// experiment directory, the log file. The knowledge in them is often still
/// true and worth finding. But they are counted as live rules, they answer
/// "how many rules do you have" with a yes, and every one of them fires
/// nowhere while nothing says so. Retracting would take the knowledge out of
/// `lookup` as well, which is too blunt. This keeps the words and drops only
/// the claim that they fire.
///
/// A rule carrying a runnable check is REFUSED. That is exactly the kind that
/// can still block a wrong write, so archiving one would be throwing away the
/// only enforcement this memory has. Settle or remove the check first if that
/// is really what you mean.
/// `root` is the checkout a check's own path is resolved against, and it is
/// what lets this tell live protection from dead weight.
///
/// Why: a check that inspects a file which no longer exists cannot block
/// anything, so refusing to archive its item protects nothing and leaves the
/// item live, firing nowhere and counted as decay forever.
///
/// So the refusal asks whether the check still has something to look AT.
/// A `Forbidden` check names no file and reaches every write, so it is always
/// live protection and always refused. Any other check whose own path still
/// resolves inside `root` is refused exactly as before. Only a check pointing
/// at something that is not there gives way - and `root: None` (nowhere to
/// look) keeps the old, strict refusal, because a check that cannot be judged
/// must never be assumed dead.
pub fn archive<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    reason: &str,
    root: Option<&Path>,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), entity_id)?;
    guard_order_note(store, actor, entity_id)?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: "an archive with no reason".to_string(),
            fix: "say why this item can no longer fire - six weeks later nobody can tell a \
                  deliberate archive from an accident without it"
                .to_string(),
        }));
    }
    if reason.chars().count() > ARCHIVE_REASON_LIMIT {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("the reason is {} characters", reason.chars().count()),
            fix: format!("keep it under {ARCHIVE_REASON_LIMIT}: it becomes a tag, and search matches on tags"),
        }));
    }
    if reason.contains(',') || reason.contains('\n') || reason.contains('\r') {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: "the reason contains a comma or a line break".to_string(),
            fix: "write it as one plain phrase - it becomes a single tag".to_string(),
        }));
    }

    let existing = show(store, entity_id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    if !existing.kind.can_fire() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{entity_id}' is already archive material ({:?})", existing.kind),
            fix: "nothing to do - it does not claim to fire".to_string(),
        }));
    }
    if let Some(check) = existing.check.as_ref() {
        // Still something to look at? See this function's own doc comment for
        // the three cases and why only the third one gives way.
        let still_live = match (crate::check::named_path(check), root) {
            (None, _) => true,
            (Some(_), None) => true,
            (Some(named), Some(root)) => root.join(named.replace('\\', "/")).exists(),
        };
        if still_live {
            return Err(WriteError::Refused(Refusal {
                kind: Default::default(),
                problem: format!("'{entity_id}' carries a runnable check"),
                fix: "a rule that can prove itself is the only kind that can ever block a wrong \
                      write; settle or clear the check first if archiving it is really the intent"
                    .to_string(),
            }));
        }
    }
    if existing.tags.iter().any(|t| t == DELIBERATE_ANCHOR_TAG) {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{entity_id}' anchors at something deliberately absent"),
            fix: "its anchor is not decay - it is there so the rule fires the moment that file \
                  appears or is touched; drop the deliberate-anchor tag first if that has really \
                  stopped being true"
                .to_string(),
        }));
    }

    let mut updated = existing.clone();
    updated.kind = Kind::Report;
    updated.bindings = Vec::new(); // a Report may carry none, and must not
    updated.severity = None; // meaningless once it cannot fire
    // A Report may carry no check (the gate refuses one), and the only checks
    // that ever reach this line are the ones the refusal above already found
    // dead - they inspect a file that is not there, so nothing is lost by
    // dropping them here. The `archived:` tag says where they went.
    updated.check = None;
    updated.tags.push(format!("archived:{reason}"));

    gate::declare_carried(&updated).map_err(WriteError::Refused)?;
    let body = canonical_body(&updated).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked(session_id, lineage_id, actor, EventKind::FactRevised, &updated.id, None, &body)
        .map_err(WriteError::Store)
}

/// Bring an item back out of the archive: restore the kind and the anchor it
/// had, and mark that anchor deliberate so no later sweep takes it again.
///
/// The counterpart to `archive`, and it exists because that operation was
/// used wrongly once. It is deliberately narrow - it takes the kind and the
/// one anchor explicitly rather than digging them out of history - because
/// undoing a mistake should be an act someone states in full, not a magic
/// rewind that might restore something nobody looked at.
pub fn restore_deliberate_anchor<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    kind: Kind,
    anchor: &str,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), entity_id)?;
    let existing = show(store, entity_id).map_err(|e| WriteError::Store(anyhow::anyhow!("{e}")))?;
    if existing.kind.can_fire() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("'{entity_id}' is not archived ({:?})", existing.kind),
            fix: "nothing to restore - it already fires".to_string(),
        }));
    }
    if !kind.can_fire() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: format!("{kind:?} is not a kind that fires"),
            fix: "restore it as a Rule or an Orientation, or leave it archived".to_string(),
        }));
    }

    let mut updated = existing.clone();
    updated.kind = kind;
    updated.bindings =
        vec![Binding::Target { kind: crate::item::TargetKind::Path, value: anchor.to_string() }];
    updated.tags.retain(|t| !t.starts_with("archived:"));
    if !updated.tags.iter().any(|t| t == DELIBERATE_ANCHOR_TAG) {
        updated.tags.push(DELIBERATE_ANCHOR_TAG.to_string());
    }

    gate::declare_carried(&updated).map_err(WriteError::Refused)?;
    let body = canonical_body(&updated).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked(session_id, lineage_id, actor, EventKind::FactRevised, &updated.id, None, &body)
        .map_err(WriteError::Store)
}

/// Read the current item stored under `entity_id`. Refuses (well, errors -
/// this is the read side, so per R5 a caller may choose to treat this as
/// "nothing to show" rather than a hard failure) when the entity does not
/// exist, is diverged, or its head body is not valid canonical JSON.
pub fn show(store: &EventStore, entity_id: &str) -> Result<Item, ReadError> {
    let events = store.get_events_by_entity(entity_id).map_err(|e| ReadError::Store(e.into()))?;
    if events.is_empty() {
        return Err(ReadError::NotFound(entity_id.to_string()));
    }
    let heads = thor_core::cas::compute_head_sets(&events);
    let head_set = heads.get(entity_id).ok_or_else(|| ReadError::NotFound(entity_id.to_string()))?;
    if head_set.heads.len() != 1 {
        return Err(ReadError::Diverged(head_set.heads.len()));
    }
    let head_hash = head_set.heads.iter().next().expect("checked len == 1 above");
    let head_event = events
        .iter()
        .rev()
        .find(|e| &e.this_hash == head_hash)
        .ok_or_else(|| ReadError::NotFound(entity_id.to_string()))?;
    if head_event.kind == EventKind::FactRetracted {
        return Err(ReadError::Retracted(tombstone_reason(&head_event.body)));
    }
    parse_body(&head_event.body).map_err(ReadError::Parse)
}

/// The reason out of a tombstone body, or a plain stand-in when the body is not
/// one this version wrote. Never fails: a caller asking "why is this gone" must
/// get an answer, not a second error on top of the first.
pub(super) fn tombstone_reason(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_string))
        .unwrap_or_else(|| "no reason recorded".to_string())
}

/// Retract an item: append a tombstone so it stops being live everywhere that
/// reads through `live_items` or `show`. Nothing is deleted - the log keeps the
/// whole chain and `history` still walks it, which is the point: a memory that
/// can quietly lose a fact is not a memory.
///
/// `reason` is required and not allowed to be blank. A retraction with no
/// reason is the same silent-decision problem the whole contract is against:
/// six weeks later nobody can tell a deliberate removal from a mistake.
///
/// One id carries a second condition on top of that: `SETUP_NOTE_ID` (the
/// seeded first-session note) is refused until `OWNER_SETUP_ANSWERS_ID`
/// exists as a live item - see `gate::retract`'s own doc comment for why.
/// Every other id is retracted exactly as before.
///
/// `att` is the tool server's stamp of the call that makes the retraction
/// Spliced onto the tombstone body as `"att"`; `None` (the command
/// line, a repair tool, a test) writes no key.
pub fn retract<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    reason: &str,
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    retract_gated(store, session_id, lineage_id, actor, entity_id, reason, att, false)
}

/// `retract` for a rule that needs the owner's go, taken down on his own quoted
/// words (the caller has already checked them: `serve::unpin_gate::owner_rule_go`).
/// His word is the decision, so the check that bites is not asked for a survivor:
/// one call is enough.
pub fn retract_on_owner_words<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    reason: &str,
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    retract_gated(store, session_id, lineage_id, actor, entity_id, reason, att, true)
}

// Each argument is a different input of one operation, passed as they are by its one call site; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(super) fn retract_gated<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    reason: &str,
    att: Option<&Att>,
    owner_words: bool,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), entity_id)?;
    guard_order_note(store, actor, entity_id)?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(WriteError::Refused(Refusal {
            kind: Default::default(),
            problem: "a retraction with no reason".to_string(),
            fix: "say why this item is wrong or no longer applies - a future reader cannot tell \
                  a deliberate removal from an accident without it"
                .to_string(),
        }));
    }
    // Reading first turns "no such id" and "already retracted" into their own
    // honest errors instead of a CAS conflict that says neither.
    match show(store, entity_id) {
        Ok(item) => {
            // A HEAVY RULE IS NOT RETRACTED ON A REASON THAT FITS ANY RULE
            // Measured on a copy of a real store: a rule marked
            // costly went out on "no longer relevant for this project". That
            // is the one exit left once weakening needs a reason, and it has
            // to cost the same honesty: say what changed about THIS rule -
            // name its command, file or moment, or quote what replaced it or
            // what is gone. The same test a teeth reason is held to.
            let heavy = item.kind.can_fire()
                && matches!(item.severity, Some(Severity::Irreversible) | Some(Severity::Costly));
            if heavy && !gate::reason_names_its_subject(reason, &item) {
                let triggers = gate::teeth_triggers(&item);
                let words = if triggers.is_empty() {
                    String::new()
                } else {
                    format!(
                        " - for this rule that means naming one of: {}",
                        triggers.iter().take(8).map(|t| format!("'{t}'")).collect::<Vec<_>>().join(" ")
                    )
                };
                return Err(WriteError::Refused(Refusal {
                    kind: Default::default(),
                    problem: format!(
                        "'{entity_id}' is marked {} and the reason '{reason}' says nothing about this rule - it would \
                         fit any rule in the store",
                        severity_word(item.severity)
                    ),
                    fix: format!(
                        "say what changed about THIS rule: name what it is about, or quote (between quotes) the item \
                         that replaces it or the thing that is gone{words}. If the rule is still true, keep it and \
                         give it teeth or a reason instead"
                    ),
                }));
            }
        }
        Err(ReadError::Parse(_)) => {} // unreadable body, still retractable
        Err(e) => return Err(WriteError::Store(anyhow::anyhow!("{e}"))),
    }
    // A CHECK THAT BITES IS NOT RETRACTED WITHOUT A SURVIVOR THAT KEEPS IT.
    // Folding a crowded place meant "revise one to carry the point,
    // retract the rest", and the check went out with the retracted rule:
    // measured, three refusing checks and a contains check were lost that way.
    // Only a check that runs now and holds can block this; a rule with no
    // check, a note, or a check whose file is gone retracts as before.
    if let Some(item) = show(store, entity_id).ok().filter(|_| !owner_words) {
        if let Some(refusal) = retract_would_lose_a_check(store, entity_id, &item, reason) {
            return Err(WriteError::Refused(refusal));
        }
    }
    // The one ground `retract` itself enforces (see `gate::retract`'s own
    // doc comment). The `entity_id == SETUP_NOTE_ID` guard means the extra
    // read on the right only ever runs for the one id this could possibly
    // refuse - every other id costs nothing beyond the comparison.
    let answers_recorded = entity_id == SETUP_NOTE_ID && show(store, OWNER_SETUP_ANSWERS_ID).is_ok();
    gate::retract(entity_id, answers_recorded).map_err(WriteError::Refused)?;
    let body = serde_json::json!({ "retracted": entity_id, "reason": reason }).to_string();
    let body = with_att(body, att).map_err(WriteError::Serialize)?;
    store
        .append_mutate_checked(
            session_id,
            lineage_id,
            actor,
            EventKind::FactRetracted,
            entity_id,
            None,
            &body,
        )
        .map_err(WriteError::Store)
}

/// Whether the check of `item` (live as `id`) bites right now: the trial
/// decided it is a rule, and the check runs here and holds. A file check
/// needs a working copy to run in (or an absolute path on a rule with no
/// project); with none it cannot run now, so it never blocks anything.
pub(super) fn check_bites_now(store: &EventStore, id: &str, item: &Item) -> bool {
    let Some(check) = item.check.as_ref() else { return false };
    if !item.kind.can_fire() || !check_can_refuse(store, id) {
        return false;
    }
    if !crate::checkout::is_file_check(check) {
        return true;
    }
    if crate::checkout::absolute_path_check_without_project(item).is_some() {
        return crate::check::run_absolute(check) == crate::check::Outcome::Holds;
    }
    match crate::checkout::check_root(store, item) {
        Ok(root) => crate::check::run(check, &root) == crate::check::Outcome::Holds,
        Err(_) => false,
    }
}

/// Whether `successor`'s check keeps everything `lost` checks: the same file
/// and literal, a superset of the literals, or the same trigger and answers.
/// A forbidden check also needs a command anchor on the survivor that reaches
/// each command anchor of the retracted rule.
pub(super) fn check_covers(successor: &Item, lost: &Item) -> bool {
    let (Some(got), Some(was)) = (successor.check.as_ref(), lost.check.as_ref()) else { return false };
    let superset = |have: &[String], need: &[String]| need.iter().all(|n| have.iter().any(|h| h == n));
    let commands = |item: &Item| -> Vec<String> {
        item.bindings
            .iter()
            .filter_map(|b| match b {
                Binding::Target { kind: crate::item::TargetKind::Command, value } => Some(value.clone()),
                _ => None,
            })
            .collect()
    };
    let reaches = || {
        let have = commands(successor);
        commands(lost).iter().all(|c| have.iter().any(|h| h == c || command_covers(h, c)))
    };
    match (got, was) {
        (Check::Forbidden { literals: have }, Check::Forbidden { literals: need }) => superset(have, need) && reaches(),
        (Check::Contains { path: a, literal: x }, Check::Contains { path: b, literal: y }) => a == b && x == y,
        (Check::Absent { path: a, literal: x }, Check::Absent { path: b, literal: y }) => a == b && x == y,
        (Check::AbsentAll { path: a, literals: have }, Check::AbsentAll { path: b, literals: need }) => a == b && superset(have, need),
        (Check::AbsentAll { path: a, literals: have }, Check::Absent { path: b, literal }) => a == b && have.iter().any(|h| h == literal),
        (Check::PathExists { path: a }, Check::PathExists { path: b }) => a == b,
        (Check::Requires { when: wa, required: have, exempt: ea }, Check::Requires { when: wb, required: need, exempt: eb }) => {
            wa == wb && superset(have, need) && superset(eb, ea)
        }
        _ => false,
    }
}

/// The refusal for a retract that would lose a check that bites, or `None`
/// when the retract may go ahead: the item's check does not bite now, or the
/// reason names (by id) a live item whose check covers it.
pub(super) fn retract_would_lose_a_check(store: &EventStore, id: &str, item: &Item, reason: &str) -> Option<Refusal> {
    if !check_bites_now(store, id, item) {
        return None;
    }
    let check = item.check.as_ref()?;
    let named_survivor = reason
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')))
        .filter(|word| !word.is_empty() && *word != id)
        .filter_map(|word| show(store, word).ok().map(|survivor| (word, survivor)))
        .any(|(_, survivor)| survivor.kind.can_fire() && check_covers(&survivor, item));
    if named_survivor {
        return None;
    }
    Some(Refusal {
        kind: Default::default(),
        problem: format!(
            "'{id}' carries a check that bites ({}), and retracting it would lose that check: the reason names no \
             live item whose check covers it",
            check_in_words(check)
        ),
        fix: format!(
            "carry the check onto the item that survives, then retract naming that item's id in the reason: \
             mcp__thor__revise(id: \"<the survivor's id>\", {}, because: \"<it now carries the check of '{id}', at least 20 \
             characters>\"), then retract '{id}' with a reason that quotes the survivor's id. If the rule is simply \
             wrong, clear its check first with a revise that says why. If it is a rule that needs the owner's go and he \
             has said to take it down, one retract is enough: put his whole message between double quotes in the reason",
            check_arguments(check)
        ),
    })
}

/// Settle a diverged entity by naming which head survives. Every current head
/// must be accounted for - `keep` plus `discard` has to be the whole set - and
/// `core` recomputes that set under the write lock, so a head that appeared
/// while the caller was deciding makes this fail instead of silently dropping
/// someone else's revision.
///
/// `att` is the tool server's stamp of the call that makes the resolve (step
/// 12), spliced onto the body as `"att"`; `None` writes no key.
// Each argument is a different input of one operation, passed as they are by about 55 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn resolve<'a>(
    store: &mut EventStore,
    session_id: &str,
    lineage_id: &str,
    actor: impl Into<WriteActor<'a>>,
    entity_id: &str,
    keep: &str,
    discard: &[String],
    att: Option<&Att>,
) -> Result<Event, WriteError> {
    let actor = fence(store, actor.into(), entity_id)?;
    let att = att.map(serde_json::to_string).transpose().map_err(WriteError::Serialize)?;
    store
        .append_resolve_stamped(session_id, lineage_id, actor, entity_id, keep, discard, att.as_deref())
        .map_err(WriteError::Store)
}

/// One step in an item's life, oldest first.
/// There is no wall-clock field here because the event log has none: order is
/// `seq`, and `seq` is what the chain actually guarantees. Inventing a
/// timestamp from the row's insertion time would read as recorded fact.
pub struct Revision {
    pub seq: i64,
    pub kind: String,
    pub rev_hash: String,
    pub actor: String,
    /// The item as it stood after this step, when the body still parses as one.
    /// A tombstone or an unreadable body leaves this `None` rather than
    /// dropping the row: the step happened either way.
    pub item: Option<Item>,
    /// Why, for a revision `gate::revise_weakening` judged a weakening -
    /// `None` for every other step, an ordinary revise, a declare or a
    /// retraction (see `tombstone_reason` for that one's own reason) alike.
    /// See `because_reason`, the one place that reads it out of the body.
    pub because: Option<String>,
    /// THOR's old-stock mark, when this step's trial record carries
    /// one: the fragment an old contains check guards although the rule's
    /// text does not name it - shown on the step's own line.
    pub a4_old_stock: Option<OldContainsStock>,
    /// For a `gate_refused` step: the call the hook refused, as the log kept
    /// it (redacted when it was written) and cut short - `refused_call_excerpt`.
    pub refused_call: Option<String>,
    /// For an `item_served` step: when it was handed out (`ItemServed::served_at`),
    /// so a run of them can be shown as a date range. `None` for every other step.
    pub served_at: Option<String>,
}

/// The whole revision log for one id, oldest first, including retractions.
/// A read path: an entity with nothing in it comes back as an empty list, not
/// an error.
pub fn history(store: &EventStore, entity_id: &str) -> Result<Vec<Revision>, ReadError> {
    let events = store.get_events_by_entity(entity_id).map_err(|e| ReadError::Store(e.into()))?;
    Ok(events
        .into_iter()
        .map(|e| Revision {
            seq: e.seq,
            kind: e.kind.as_str().to_string(),
            rev_hash: e.this_hash.clone(),
            actor: e.actor.clone(),
            item: parse_body(&e.body).ok(),
            because: because_reason(&e.body),
            a4_old_stock: trial_of(&e).ok().flatten().and_then(|r| r.fields().a4_old_stock.clone()),
            refused_call: if e.kind == EventKind::GateRefused { refused_call_excerpt(&e) } else { None },
            served_at: if e.kind == EventKind::ItemServed {
                serde_json::from_str::<crate::served::ItemServed>(&e.body).ok().map(|s| s.served_at)
            } else {
                None
            },
        })
        .collect())
}
