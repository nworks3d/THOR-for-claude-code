use super::*;

/// Where the rules stand, read through the one reader
/// (`model::store::settlement`), and what the log holds as field evidence
/// (`serve::attest::is_field_refusal`). Line by line:
/// - the SHAPE claim (kept): how many heavy rules carry a check shaped to
///   refuse at all, the rest named as `toothless`;
/// - ROT: every live rule and orientation, whatever its weight, with no
///   current verdict and no machine blocker holding - with its heavy subset
///   beside the plan's starting line, and the share owing only the A4 naming
///   fix with its drain estimate; each named as `undecided`, with the reason;
/// - the VERDICTS: proven, wired, notes (by dispute, with a pending check),
///   rules kept by `accept_refusing`, wired forbidden rules whose literal no
///   real call ever carried and that no real session was ever refused by (a
///   requires check has no literal to carry, so it is never counted), and the
///   blocked ones per project and blocker;
/// - FIELD EVIDENCE: rules holding a field refusal, beside the ones passing
///   only its structural part, and every refusal that does not count, sorted
///   by why (not a Claude Code session, no matching tool call, no tool call
///   id at all, not verified yet, and the THOR actors counted apart);
/// - rules TAKEN OFF the rule track in the last 30 days, with reason and door,
///   and the REWORD line: refused for a tooth, then stored as a note that no
///   longer names it - information, never a verdict on the writer.
///
/// Tags are never read here: a label is only a readable copy of a record.
pub fn teeth_line(db: &Path, full: bool) -> String {
    let Ok(store) = open_store(db) else {
        return "teeth: store unreadable, not checked".to_string();
    };
    // Every refusal below asks the log about its session; one pass, not one per refusal.
    store.cache_session_reads();
    let Ok(events) = all_events(&store, db) else {
        return "teeth: log unreadable, not checked".to_string();
    };
    let Ok(live) = live_items_of(&store, db) else {
        return "teeth: log unreadable, not checked".to_string();
    };
    // How often each item has fired since its own last verdict - the fold
    // `judgement_debt_line` reads too, so "fires often" means one thing.
    let Ok(fired) = serve::usefulness::served_since_last_verdict(&store) else {
        return "teeth: log unreadable, not checked".to_string();
    };
    let project_of = |item: &model::item::Item| item.project.clone().unwrap_or_else(|| "global".to_string());

    // THE SHAPE CLAIM (kept): which heavy rules carry a check shaped to
    // refuse at all, and the ones that can only inform, heaviest first then
    // the busiest.
    let (mut heavy, mut heavy_with_teeth) = (0usize, 0usize);
    let mut toothless: Vec<(u8, usize, Rot)> = Vec::new();

    // THE ONE READER: every live rule and orientation, whatever its
    // weight, through `model::store::settlement` - the answer the filing gate
    // and the Stop hook read too.
    let (mut proven_n, mut wired_n, mut notes_n) = (0usize, 0usize, 0usize);
    let mut rot: Vec<(u8, usize, Rot)> = Vec::new();
    let (mut rot_heavy, mut a4_only) = (0usize, 0usize);
    let mut blocked: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    let mut pending: std::collections::BTreeMap<&'static str, Vec<String>> = Default::default();
    let mut by_dispute: Vec<Rot> = Vec::new();
    let mut accepted: Vec<Rot> = Vec::new();
    let mut unseen: Vec<Rot> = Vec::new();
    // Old contains checks counted as teeth although their text does not name
    // the literal, each with the fragment it guards.
    let mut old_stock: Vec<Rot> = Vec::new();

    // FIELD EVIDENCE: a rule counts as having really refused something
    // only through `serve::attest::is_field_refusal`, from the recorded
    // attester verdicts; the structural part alone is shown beside it.
    let mut field_rules = 0usize;
    let mut structural_rules = 0usize;
    // Only an item some refusal names can hold one: read those logs only.
    let refused_ids: std::collections::HashSet<&str> = events
        .iter()
        .filter(|e| e.kind == thor_core::event_store::EventKind::GateRefused)
        .map(|e| e.entity_id.as_str())
        .collect();
    // The sessions that served anything - what `served_ids_in_session` asks,
    // answered once from the events already in hand, not per session.
    let active = sessions_with_activity(&events);
    let session_active = |session: &str| active.contains(session);
    // The live set folded once, for the rules whose check reads a command - not
    // once per refusal.
    let projects = std::cell::OnceCell::new();
    let known = || projects.get_or_init(|| serve::teeth::known_projects(&store)).clone();

    for li in live.iter().filter(|li| li.item.kind.can_fire()) {
        let is_heavy = matches!(
            li.item.severity,
            Some(model::item::Severity::Irreversible) | Some(model::item::Severity::Costly)
        );
        let count = fired.get(&li.id).copied().unwrap_or(0);
        let rank = model::item::severity_rank(li.item.severity);
        let project = project_of(&li.item);
        let check_desc = match &li.item.check {
            None => "no check".to_string(),
            Some(c) => format!("check: {c:?}"),
        };
        if is_heavy {
            heavy += 1;
            if can_refuse(&li.item) {
                heavy_with_teeth += 1;
            } else {
                toothless.push((
                    rank,
                    count,
                    Rot {
                        id: li.id.clone(),
                        project: project.clone(),
                        what: format!("{:?}, {check_desc}, fired {count}x since its last verdict", li.item.severity),
                    },
                ));
            }
        }
        // A real session's hook refused a call under this check (the
        // structural part of field evidence): the rule bites, whatever the
        // call corpus holds.
        let mut really_refused = false;
        if li.item.check.is_some() && refused_ids.contains(li.id.as_str()) {
            if !serve::attest::field_refusals_known(&store, &li.id, &li.item, &known).is_empty() {
                field_rules += 1;
            }
            if let Ok(own) = store.get_events_by_entity(&li.id) {
                let since = serve::attest::check_since(&own, li.item.check.as_ref());
                let structural = own.iter().any(|e| {
                    e.kind == thor_core::event_store::EventKind::GateRefused
                        && e.actor == model::store::ASSISTANT_DELIVERY_ACTOR
                        && since != i64::MAX
                        && e.seq > since
                        && serve::attest::is_uuid_shaped(&e.session_id)
                        && session_active(&e.session_id)
                });
                if structural {
                    structural_rules += 1;
                    really_refused = true;
                }
            }
        }
        match model::store::settlement(&store, &li.id, None) {
            model::store::Settlement::Owed { why } => {
                if is_heavy {
                    rot_heavy += 1;
                }
                // Owes the A4 naming fix: its check names a literal its text
                // does not - words only the agent can choose.
                if why.starts_with("A4:") || !model::gate::unnamed_literals(&li.item).is_empty() {
                    a4_only += 1;
                }
                rot.push((rank, count, Rot { id: li.id.clone(), project: project.clone(), what: why }));
            }
            model::store::Settlement::Settled(model::store::Settled::Blocked(blocker)) => {
                blocked.entry(blocker.to_string()).or_default().push(li.id.clone());
            }
            model::store::Settlement::Settled(model::store::Settled::Rule { proven }) => {
                // The trial's label is written with the rule: a real refusal since then proves it.
                if proven || (refused_ids.contains(li.id.as_str()) && serve::prove::proven_by_refusals_since(&store, &li.id, &li.item)) {
                    proven_n += 1;
                } else {
                    wired_n += 1;
                }
                let record = model::store::current_record(&store, &li.id);
                let fields = record.as_ref().map(model::store::TrialRecord::fields);
                if let Some(f) = fields.filter(|f| !f.accept_refusing.is_empty()) {
                    let calls = f.accept_refusing.iter().map(|c| format!("'{c}'")).collect::<Vec<_>>().join(", ");
                    let because = dispute_reason_in_words(&store, &li.id);
                    accepted.push(Rot {
                        id: li.id.clone(),
                        project: project.clone(),
                        what: format!("accepts refusing {calls} - because: {because}"),
                    });
                }
                if let Some(mark) = fields.and_then(|f| f.a4_old_stock.as_ref()) {
                    old_stock.push(Rot { id: li.id.clone(), project: project.clone(), what: mark.describe() });
                }
                // Only a forbidden check has a literal to carry: a requires
                // check's trial never counts one (`whole_hits` is 0 by
                // construction), and a rule a real session was refused by is
                // not one nothing ever carried - the call corpus drops the
                // calls that were refused.
                let forbidden_check = matches!(li.item.check, Some(model::item::Check::Forbidden { .. }));
                if !proven && forbidden_check && !really_refused && fields.is_some_and(|f| f.corpus.whole_hits == 0) {
                    unseen.push(Rot { id: li.id.clone(), project: project.clone(), what: check_desc.clone() });
                }
            }
            model::store::Settlement::Settled(model::store::Settled::Note { pending: why, by_dispute: dispute }) => {
                notes_n += 1;
                if let Some(why) = why {
                    let label = match why {
                        model::store::PendingWhy::NoWorkingCopy => "no registered working copy",
                        model::store::PendingWhy::NotTrueInRegisteredCheckout => "not true in the registered checkout",
                    };
                    pending.entry(label).or_default().push(li.id.clone());
                }
                if dispute {
                    let record = model::store::current_record(&store, &li.id);
                    let what = record.as_ref().map_or_else(String::new, |r| {
                        let d = &r.fields().disputes;
                        let list = |ls: &[String]| ls.iter().map(|c| format!("'{c}'")).collect::<Vec<_>>().join(", ");
                        let because = dispute_reason_in_words(&store, &li.id);
                        format!(
                            "legitimate_calls [{}], may_change [{}] - because: {because}",
                            list(&d.legitimate_calls),
                            list(&d.may_change)
                        )
                    });
                    by_dispute.push(Rot { id: li.id.clone(), project: project.clone(), what });
                }
            }
            model::store::Settlement::Settled(_) => {}
        }
    }

    let refusals = refusals_apart(&store, &active, &events);
    let taken_off = taken_off_the_rule_track(&events);
    let reworded = reworded_after_a_refusal(&store, &events);

    let mut out = Vec::new();
    if heavy == 0 {
        out.push(format!(
            "teeth: no rule is marked irreversible or costly yet; {field_rules} rule(s) of any weight hold a field \
             refusal, the only count here that is proven rather than claimed"
        ));
    } else {
        out.push(format!(
            "teeth: {heavy_with_teeth} of {heavy} rule(s) marked irreversible or costly carry a check shaped to refuse - a claim about shape only, which an invented literal satisfies as well as a real one (the lines below judge them) - the other {} can only inform, and they are the ones where being wrong was already called expensive; {field_rules} rule(s) of any weight hold a field refusal, the only count here that is proven rather than claimed",
            heavy - heavy_with_teeth
        ));
    }
    let evaluations = a4_only.div_ceil(A4_PER_EVALUATION);
    out.push(format!(
        "teeth rot: {} live rule(s) and orientation(s) have no current verdict from THOR's trial, whatever their \
         weight - {rot_heavy} of them heavy; {a4_only} of \
         them owe only the A4 naming fix (at {A4_PER_EVALUATION} per evaluation: {evaluations} evaluation(s)). The \
         finish line is 0; each one is decided by `serve retest --id <id>`",
        rot.len()
    ));
    let pending_n: usize = pending.values().map(Vec::len).sum();
    let blocked_n: usize = blocked.values().map(Vec::len).sum();
    out.push(format!(
        "teeth verdicts: {proven_n} proven and {wired_n} wired on the rule track; {notes_n} note(s), {} of them by \
         dispute and {pending_n} with a pending check; {} rule(s) kept by accept_refusing; {} wired forbidden rule(s) \
         whose literal no real call on record ever carried and that never refused one; {blocked_n} blocked, held until their blocker lifts",
        by_dispute.len(),
        accepted.len(),
        unseen.len()
    ));
    // Said only where it can matter: an old contains check counted, a cutoff
    // recorded, or rules still owing the A4 naming fix.
    let recorded_cutoff = model::store::a4_cutoff(&store);
    if !old_stock.is_empty() || recorded_cutoff.is_some() || a4_only > 0 {
        let cutoff = match recorded_cutoff {
            Some(seq) => format!("the A4 cutoff is log seq {seq}, recorded once and never moved"),
            None => "no A4 cutoff is recorded yet - the first `serve retest --apply` that counts one records it"
                .to_string(),
        };
        out.push(format!(
            "teeth old contains: {} rule(s) on the rule track are old contains checks whose text does not name \
             the literal - counted as teeth because the check bites in the registered working copy, which proves the \
             literal real; each is named below with the fragment it guards, for the owner to judge whether it guards \
             the rule's subject; {cutoff}",
            old_stock.len()
        ));
    }
    out.push(format!(
        "teeth against reality: {field_rules} rule(s) hold a field refusal - the hook refused a call in a Claude \
         Code session whose transcript holds that tool call and the hook's block of it, under the check the rule \
         carries now; {structural_rules} rule(s) pass the structural part alone (the hook, a Claude Code session \
         with other activity, after the check was set), which never counts on its own"
    ));
    out.push(format!(
        "teeth refusals: {} of {} refusal(s) on the log count as field evidence; the other {} never count as proof",
        refusals.counted,
        refusals.total,
        refusals.total - refusals.counted
    ));
    out.extend(refusals.lines());
    for (blocker, ids) in &blocked {
        out.push(format!("  blocked: {blocker}: {}", ids.join(", ")));
    }
    for (why, ids) in &pending {
        out.push(format!("  note with a pending check ({why}): {}", ids.join(", ")));
    }
    out.extend(name_rot("note by dispute", &by_dispute, full));
    out.extend(name_rot("kept by accept_refusing", &accepted, full));
    out.extend(name_rot("wired, literal never seen", &unseen, full));
    out.extend(name_rot("old contains, text does not name it", &old_stock, full));
    let cap = name_cap(full);
    for (label, line) in taken_off.iter().take(cap) {
        out.push(format!("  {label}: {line}"));
    }
    if taken_off.len() > cap {
        out.push(format!(
            "  taken off the rule track or check weakened: and {} more, not named here (use --full)",
            taken_off.len() - cap
        ));
    }
    for line in &reworded {
        out.push(format!("  reworded: {line}"));
    }
    rot.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.id.cmp(&b.2.id)));
    let rot: Vec<Rot> = rot.into_iter().map(|(_, _, r)| r).collect();
    out.extend(name_rot("undecided", &rot, full));
    toothless.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.id.cmp(&b.2.id)));
    let toothless: Vec<Rot> = toothless.into_iter().map(|(_, _, r)| r).collect();
    out.extend(name_rot("toothless", &toothless, full));
    out.join("\n")
}

/// How many rules owing only the A4 naming fix one evaluation takes on - what the drain
/// estimate on the rot line divides by.
pub(crate) const A4_PER_EVALUATION: usize = 16;

/// Every refusal on the log, split by why it does or does not count.
#[derive(Default)]
pub(crate) struct RefusalsApart {
    pub(crate) total: usize,
    /// Verified field evidence: a recorded attester verdict says field.
    pub(crate) counted: usize,
    /// Stamped by the hook in a session that is not a Claude Code session.
    pub(crate) not_claude_code: Vec<String>,
    /// Verified and recorded as NOT field evidence (no matching tool call, no
    /// block in the transcript, no other activity).
    pub(crate) no_matching_call: usize,
    /// Old: no tool call id, so never checkable.
    pub(crate) no_tool_call_id: usize,
    /// Not verified yet: no attester verdict recorded.
    pub(crate) unverified: usize,
    pub(crate) teeth_probe: usize,
    pub(crate) teeth_eval: usize,
    pub(crate) teeth_write: usize,
    /// Under any other actor: a hand-fed payload with `--actor`.
    pub(crate) other_actor: usize,
    /// A real refusal met by a session during its own evaluation (
    /// NEW-2, `serve::attest::self_proof`): never proof.
    pub(crate) own_evaluation: usize,
    /// A real refusal met by the session that wrote the rule's check: never
    /// proof.
    pub(crate) own_check: usize,
}

impl RefusalsApart {
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self.not_claude_code.len() {
            0 => {}
            1 => out.push(format!(
                "  1 refusal from a session that is not a Claude Code session ({}) - not counted",
                self.not_claude_code[0]
            )),
            n => {
                let mut sessions = self.not_claude_code.clone();
                sessions.sort();
                sessions.dedup();
                let shown: Vec<&str> = sessions.iter().take(SESSIONS_NAMED).map(String::as_str).collect();
                out.push(format!(
                    "  {n} refusals from sessions that are not Claude Code sessions ({}{}) - not counted",
                    shown.join(", "),
                    if sessions.len() > SESSIONS_NAMED { ", ..." } else { "" }
                ));
            }
        }
        if self.no_matching_call > 0 {
            out.push(format!(
                "  {} refusal(s) from Claude Code sessions with no matching tool call in the transcript - never counted \
                 as proof",
                self.no_matching_call
            ));
        }
        if self.own_evaluation > 0 {
            out.push(format!(
                "  {} refusal(s) refused during the session's own evaluation - not proof (the evaluating session made \
                 those calls itself, while judging the rules that refused them)",
                self.own_evaluation
            ));
        }
        if self.own_check > 0 {
            out.push(format!(
                "  {} refusal(s) refused in the session that wrote the rule's check - not proof",
                self.own_check
            ));
        }
        if self.no_tool_call_id > 0 {
            out.push(format!(
                "  {} old refusal(s) carry no tool call id and can never be checked",
                self.no_tool_call_id
            ));
        }
        if self.unverified > 0 {
            out.push(format!(
                "  {} refusal(s) not verified yet - their session's transcript is read at its next Stop; not counted \
                 until then",
                self.unverified
            ));
        }
        // One count for every refusal nobody's real tool call stands behind:
        // a probe, a payload fed to the hook by hand, a session that
        // is not a Claude Code session, a call the transcript does not hold.
        let never_proof = self.teeth_probe + self.other_actor + self.not_claude_code.len() + self.no_matching_call;
        if never_proof > 0 {
            out.push(format!(
                "  probe or hand-fed refusals (never proof): {never_proof} - {} by teeth-probe, {} hand-fed under another \
                 actor, {} from a session that is not a Claude Code session, {} with no matching tool call in the \
                 session's transcript",
                self.teeth_probe,
                self.other_actor,
                self.not_claude_code.len(),
                self.no_matching_call
            ));
        }
        let apart = self.teeth_probe + self.teeth_eval + self.teeth_write + self.other_actor;
        if apart > 0 {
            out.push(format!(
                "  counted apart, never evidence: {} by teeth-probe, {} by teeth-eval, {} by teeth-write (writes THOR's \
                 trial refused), {} hand-fed under another actor",
                self.teeth_probe, self.teeth_eval, self.teeth_write, self.other_actor
            ));
        }
        out
    }
}

/// Every session that served anything on the log.
pub(crate) fn sessions_with_activity(events: &[Event]) -> std::collections::HashSet<&str> {
    events
        .iter()
        .filter(|e| e.kind == thor_core::event_store::EventKind::ItemServed)
        .map(|e| e.session_id.as_str())
        .collect()
}

/// Every `gate_refused` on the log, sorted into `RefusalsApart`. `active`:
/// the sessions that served anything (`sessions_with_activity`).
pub(crate) fn refusals_apart(store: &EventStore, active: &std::collections::HashSet<&str>, events: &[Event]) -> RefusalsApart {
    use thor_core::event_store::EventKind;
    let verdicts = model::store::recorded_refusal_verdicts(events);
    let mut out = RefusalsApart::default();
    for e in events.iter().filter(|e| e.kind == EventKind::GateRefused) {
        out.total += 1;
        match e.actor.as_str() {
            model::store::TEETH_PROBE_ACTOR => out.teeth_probe += 1,
            "teeth-eval" => out.teeth_eval += 1,
            model::store::TEETH_WRITE_ACTOR => out.teeth_write += 1,
            model::store::ASSISTANT_DELIVERY_ACTOR => {
                let body = serde_json::from_str::<serde_json::Value>(&e.body).unwrap_or(serde_json::Value::Null);
                let has_id = body.get("tool_use_id").and_then(|t| t.as_str()).is_some_and(|t| !t.is_empty());
                let session_active = active.contains(e.session_id.as_str());
                if !serve::attest::is_uuid_shaped(&e.session_id) {
                    out.not_claude_code.push(e.session_id.clone());
                } else if !has_id {
                    out.no_tool_call_id += 1;
                } else {
                    // A self-proof is shown apart, whether its verdict was
                    // recorded as one or recorded field before.
                    let self_why = |why: &str| {
                        if why.starts_with(serve::attest::OWN_EVALUATION_WHY) {
                            Some(true)
                        } else if why.starts_with(serve::attest::OWN_CHECK_WHY) {
                            Some(false)
                        } else {
                            None
                        }
                    };
                    let apart = match verdicts.get(&e.seq) {
                        Some((false, why)) => self_why(why),
                        Some((true, _)) if session_active => serve::attest::self_proof(store, e).and_then(|why| self_why(&why)),
                        _ => None,
                    };
                    match (apart, verdicts.get(&e.seq)) {
                        (Some(true), _) => out.own_evaluation += 1,
                        (Some(false), _) => out.own_check += 1,
                        (None, Some((true, _))) if session_active => out.counted += 1,
                        (None, Some(_)) => out.no_matching_call += 1,
                        (None, None) => out.unverified += 1,
                    }
                }
            }
            _ => out.other_actor += 1,
        }
    }
    out
}

/// How many days back "taken off the rule track" looks.
pub(crate) const TAKEN_OFF_DAYS: i64 = 30;

/// How many sessions a count of refusals from outside Claude Code names before it stops.
const SESSIONS_NAMED: usize = 5;

/// Every Rule or Orientation taken off the rule track in the last
/// `TAKEN_OFF_DAYS` days - retracted, archived, or revised to a kind that
/// never fires - and every rule whose check was cleared, moved to another
/// file or changed by a write that is not THOR's own (a clear_check
/// with a because is a weakening the owner must be able to see) - newest
/// first, each with its reason and the door (the actor that wrote it), under
/// the label it is listed by. An event carries no time of its own, so each one
/// is dated by the newest served or refused event before it that records one;
/// one with none before it is listed rather than dropped.
pub(crate) fn taken_off_the_rule_track(events: &[Event]) -> Vec<(&'static str, String)> {
    use thor_core::event_store::EventKind;
    let now = serve::time::now_unix();
    let mut last_at: Option<i64> = None;
    let mut last_kind: std::collections::HashMap<&str, model::item::Kind> = Default::default();
    let mut last_check: std::collections::HashMap<&str, Option<model::item::Check>> = Default::default();
    let mut out: Vec<(i64, &'static str, String)> = Vec::new();
    for e in events {
        match e.kind {
            EventKind::ItemServed | EventKind::GateRefused | EventKind::GateStoodAside => {
                let body = serde_json::from_str::<serde_json::Value>(&e.body).unwrap_or(serde_json::Value::Null);
                let at = body.get("served_at").or_else(|| body.get("at")).and_then(|v| v.as_str());
                if let Some(t) = at.and_then(serve::time::unix_from_iso8601) {
                    last_at = Some(t);
                }
            }
            EventKind::FactCreated | EventKind::FactRevised | EventKind::FactResolved => {
                let Ok(item) = model::store::parse_body(&e.body) else { continue };
                let before = last_kind.insert(e.entity_id.as_str(), item.kind);
                let before_check = last_check.insert(e.entity_id.as_str(), item.check.clone()).flatten();
                let was_rule = before.is_some_and(|k| k.can_fire());
                if e.kind == EventKind::FactRevised && was_rule && !item.kind.can_fire() {
                    let reason = item
                        .tags
                        .iter()
                        .find_map(|t| t.strip_prefix("archived:"))
                        .map(|r| format!("archived: {r}"))
                        .or_else(|| {
                            serde_json::from_str::<serde_json::Value>(&e.body)
                                .ok()
                                .and_then(|v| v.get("because").and_then(|b| b.as_str()).map(|b| format!("because: {b}")))
                        })
                        .unwrap_or_else(|| "no reason recorded".to_string());
                    out.push((
                        e.seq,
                        "taken off the rule track",
                        format!("{} - kind changed to a report at log seq {} ({reason}; door: {})", e.entity_id, e.seq, e.actor),
                    ));
                } else if e.kind == EventKind::FactRevised && was_rule && item.kind.can_fire() && !model::store::RESERVED_ACTORS.contains(&e.actor.as_str()) {
                    if let Some(old) = before_check.filter(|old| item.check.as_ref() != Some(old)) {
                        let what = match &item.check {
                            None => format!("check cleared ({})", model::store::check_in_words(&old)),
                            Some(new) if model::store::check_file_of(&old) != model::store::check_file_of(new) => format!(
                                "check moved from {} to {}",
                                model::store::check_in_words(&old),
                                model::store::check_in_words(new)
                            ),
                            // The literals are named: kind and file alone read as
                            // no change when only the literal moved.
                            Some(new) => format!(
                                "check changed from {} to {}",
                                model::store::check_named(&old),
                                model::store::check_named(new)
                            ),
                        };
                        let because = serde_json::from_str::<serde_json::Value>(&e.body)
                            .ok()
                            .and_then(|v| v.get("because").and_then(|b| b.as_str()).map(str::to_string))
                            .unwrap_or_else(|| "no reason recorded".to_string());
                        out.push((
                            e.seq,
                            "check weakened",
                            format!("{} - {what} at log seq {} (because: {because}; door: {})", e.entity_id, e.seq, e.actor),
                        ));
                    }
                }
            }
            EventKind::FactRetracted => {
                let was_rule = last_kind.remove(e.entity_id.as_str()).is_some_and(|k| k.can_fire());
                if was_rule {
                    let reason = serde_json::from_str::<serde_json::Value>(&e.body)
                        .ok()
                        .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_string))
                        .unwrap_or_else(|| "no reason recorded".to_string());
                    out.push((
                        e.seq,
                        "taken off the rule track",
                        format!("{} - retracted at log seq {} (reason: {reason}; door: {})", e.entity_id, e.seq, e.actor),
                    ));
                }
            }
            _ => continue,
        }
        if matches!(e.kind, EventKind::FactRevised | EventKind::FactRetracted) {
            if let (Some((seq, _, _)), Some(at)) = (out.last(), last_at) {
                if *seq == e.seq && now - at > TAKEN_OFF_DAYS * 86_400 {
                    out.pop();
                }
            }
        }
    }
    out.reverse();
    out.into_iter().map(|(_, label, line)| (label, line)).collect()
}

/// A write THOR's trial refused because a tooth it built from the text
/// bites (a `teeth-write` refusal with code `forcing`), after which the same
/// id was stored as a note whose text no longer names that tooth's literal -
/// "<id>: refused with <tooth> at log seq N, then stored as a note that no
/// longer names it". Information for the reader, never a verdict on the
/// writer. One line per id, from its latest such refusal.
pub(crate) fn reworded_after_a_refusal(store: &EventStore, events: &[Event]) -> Vec<String> {
    use thor_core::event_store::EventKind;
    let mut latest: std::collections::BTreeMap<&str, (i64, String)> = Default::default();
    for e in events.iter().filter(|e| e.kind == EventKind::GateRefused && e.actor == model::store::TEETH_WRITE_ACTOR) {
        let Ok(body) = serde_json::from_str::<serde_json::Value>(&e.body) else { continue };
        if body.get("code").and_then(|c| c.as_str()) != Some("forcing") {
            continue;
        }
        let Some(tooth) = body.get("forcing").and_then(|f| f.as_array()).and_then(|f| f.first()).and_then(|t| t.as_str()) else {
            continue;
        };
        latest.insert(e.entity_id.as_str(), (e.seq, tooth.to_string()));
    }
    let mut out = Vec::new();
    for (id, (seq, tooth)) in latest {
        let Ok(item) = model::store::show(store, id) else { continue };
        if model::store::current_verdict(store, id) != model::store::CurrentVerdict::Note {
            continue;
        }
        // "forbidden '--force' on 'git push' refuses..." -> the tooth, and
        // its literal (the first quoted span).
        let named = tooth.split(" refuses ").next().unwrap_or(&tooth).to_string();
        let Some(literal) = named.split('\'').nth(1) else { continue };
        if model::gate::literal_is_named(&item.text, literal) {
            continue;
        }
        out.push(format!("{id}: refused with {named} at log seq {seq}, then stored as a note that no longer names it"));
    }
    out
}
