use super::*;

#[tool_router(router = declare_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Code lane: declares a NEW item (Rule, Orientation, Report, Lookup or Chunk) through the write gate. Call lookup first so this corrects an existing item instead of storing a near-duplicate; for anything about the owner's own life use shelve, never this. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refuses, with the exact reason and the fix, when a Rule/Orientation has no binding (or, if costly or irreversible, only a project name, which reaches no tool call), no falsifier, or exceeds 300 characters, when a Report/Chunk names no project scope, or when the note or any argument of the call carries a real secret token (never echoed back; store where it lives, never the value; no override); nothing is written on a refusal. check_kind/check_path/check_literal(s) optionally attach a machine-runnable proof alongside the falsifier - see server instructions for the six check kinds. Every Rule/Orientation is TRIED as it is written: a check that bites is stored on the rule track, a rule with no working tooth is stored as a note (no check), and a tooth THOR builds from the rule's own words that bites refuses the write, naming the exact check to hang - the reply's 'teeth:' note says which. Replies with the stored id, kind and event sequence, or the refusal text.", annotations(title = "Remember a fact", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn remember(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<RememberArgs>) -> String {
        refuse_a_secret!(raw);
        if self.inbox.is_some() {
            let judged = {
                let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
                replica_refusal_for_remember(&store, &args)
            };
            if let Err(refused) = judged {
                return refused;
            }
        }
        if let Some(queued) = self.capture("remember", &args) {
            let weekly_check = Kind::from_str(&args.kind).is_ok_and(|k| k == Kind::Report)
                && args.tags.iter().any(|t| t == model::store::EVALUATION_REPORT_TAG);
            return match weekly_check && queued.starts_with("queued") {
                true => format!("{queued}{REPLICA_EVALUATION_HINT}"),
                false => queued,
            };
        }
        let stamp = self.stamp("remember", meta, raw);
        let root = self.root.clone();
        let library = self.library.clone();
        let worktree = self.worktree.clone();
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            // Checked first, against the CALLER'S OWN tags: see
            // `refuse_a_forged_teeth_tag`'s own doc comment.
            refuse_a_forged_teeth_tag(&args.id, &args.tags)?;
            refuse_an_open_point_tag(&args.tags, None)?;
            refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
            let mut item = remembered_item(&args)?;
            settle_pin_exceptions(s, None, &mut item, args.because.as_deref(), session.session_id.as_deref())?;
            refuse_a_filing_the_checker_would_not_count(&item, installed_checker_version)?;
            refuse_a_worktree_only_check(
                item.check.as_ref(),
                root.as_deref().map(|p| p.as_path()),
                worktree.as_deref().map(|p| p.as_path()),
            )?;
            refuse_a_new_collection(
                &item,
                s,
                library.as_deref().map(|p| p.as_path()),
                root.as_deref().map(|p| p.as_path()),
                args.new_collection_named_by_owner.as_deref(),
            )?;
            // The gate's own grounds before the trial, so a write the gate
            // refuses anyway is never tried, and never recorded as a refused
            // trial.
            let project_root = model::store::project_root_for(s, item.project.as_deref());
            model::gate::with_project_root(project_root, || model::gate::declare(&normalized_item(&item))).map_err(|r| gate_refusal(r, s))?;
            // What the store would refuse anyway, and cheaply, is said before the trial: an
            // id already in use, a rule that says what a live one already says.
            if item.kind.can_fire() {
                model::store::refusal_before_trial(s, &item).map_err(|e| with_scope_menu(format!("REFUSED: {e}"), s))?;
            }
            // THOR'S TRIAL: every Rule/Orientation, whatever its
            // severity. It decides the check it is stored with and its label,
            // or refuses it naming the one fix (recorded, never written on the
            // item).
            let disputes = disputes_of(&args.legitimate_calls, &args.may_change, &args.accept_refusing);
            let (item, record, notes) = match run_trial(s, &corpus, &session, &item, None, None, &disputes, false) {
                serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
                serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt),
                serve::teeth::WriteTrial::Tried { item, record, receipt, .. } => (item, Some(*record), receipt),
            };
            let att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &item.id, &att)?;
            let ctx = filing_context(s, &item, None, &stamp, &att)?;
            match model::store::declare_in_scoped_because(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &item,
                root.as_deref().map(|p| p.as_path()),
                ctx.as_ref(),
                record.as_ref(),
                Some(&att),
                args.because.as_deref(),
            ) {
                Ok(event) => {
                    let files = registered_root(s, &item);
                    let reply = with_warnings(
                        format!(
                            "stored '{}' ({:?}, event seq {}){}",
                            item.id,
                            item.kind,
                            event.seq,
                            evaluation_receipt(s, &item, ctx.as_ref(), event.seq)
                        ),
                        &item,
                        None,
                        files.as_deref(),
                        Some(s),
                        notes,
                        &corpus,
                    );
                    Ok(with_report_proposal(reply, s, session.session_id.as_deref(), &item, None))
                }
                Err(e) => Err(with_scope_menu(format!("REFUSED: {e}"), s)),
            }
        })
        .await
    }

    #[tool(description = "Code lane: corrects an EXISTING item by id through the same write gate as remember; the body changes in exactly ONE way per call - text (the whole new body), append (words added to the end) or replace_from with replace_to (one phrase swapped), never two of them together (refused, nothing changed: make two calls instead); a field left unmentioned keeps its current value, and none may silently vanish - clear one with clear_severity/clear_project/clear_expires/clear_key/clear_falsifier/clear_check; an empty string on the field is the harness-only equivalent, and a flag plus a real value for that field is refused. A revise that gives moments or targets without `always` KEEPS the pin; only `always: false` (or the unpin tool) takes it off, and both pass the owner's unpin rule. Weakening a checked rule (its check, severity, a binding, or scope) needs because: one sentence, kept in history. On a replica this queues instead of writing ('queued for the main machine' is not an error). Prefer this over remember for an existing item that merely changed; retract, with its own reason, is for one that is simply wrong. Refuses, with the exact reason, on remember's grounds (a secret token newly written into the note or given in any argument included), plus a dropped field or an unexplained weakening. A revise that changes its text, anchors, check, project or severity is tried again (a revise naming only the id tries a rule no trial has decided yet); one that changes only tags, falsifier, expires or key keeps its verdict. Replies with the revised id and event sequence, or the refusal text.", annotations(title = "Revise an item", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn revise(&self, meta: Meta, raw: RawArgs, Parameters(args): Parameters<ReviseArgs>) -> String {
        refuse_a_secret!(raw);
        if self.inbox.is_some() {
            let judged = {
                let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
                replica_refusal_for_revise(&store, &args)
            };
            if let Err(refused) = judged {
                return refused;
            }
        }
        let replica_takedown = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| {
                serve::unpin_gate::is_pinned(&existing.bindings)
                    && plan_revise(&existing, &args).is_ok_and(|plan| !serve::unpin_gate::is_pinned(&plan.updated.bindings))
            })
        };
        let replica_loosen = self.inbox.is_some() && {
            let store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            model::store::show(&store, &args.id).ok().is_some_and(|existing| {
                plan_revise(&existing, &args).is_ok_and(|plan| {
                    !model::gate::owner_rule_loosened(&normalized_item(&existing), &normalized_item(&plan.updated)).is_empty()
                })
            })
        };
        if let Some(queued) = self.capture("revise", &args) {
            return if replica_takedown {
                format!("{queued} {REPLICA_TAKEDOWN_NOTE}")
            } else if replica_loosen {
                format!("{queued} {REPLICA_LOOSEN_NOTE}")
            } else {
                queued
            };
        }
        let stamp = self.stamp("revise", meta, raw);
        // The checkout this server was started in, for the worktree check and
        // a new collection's own marker. Cloned out here because the closure
        // below cannot borrow self.
        let revise_root = self.root.clone();
        let revise_library = self.library.clone();
        let revise_worktree = self.worktree.clone();
        let corpus = self.corpus.clone();
        let session = self.session.clone();
        self.blocking(move |s| {
            // Checked first: the id (THOR's own start records are never a
            // writer's to change), and only a NEW tags list the caller
            // actually supplies (an omitted `tags` carries `existing.tags`
            // forward, which may carry THOR's own label - that is not a
            // forgery, it is the label surviving a revise that never
            // mentioned tags at all).
            refuse_a_forged_teeth_tag(&args.id, args.tags.as_deref().unwrap_or(&[]))?;
            refuse_a_dispute_without_reason(args.because.as_deref(), &args.legitimate_calls, &args.may_change, &args.accept_refusing)?;
            let existing = model::store::show(s, &args.id).map_err(|e| format!("cannot revise: {e}"))?;
            refuse_a_short_confirmation(s, &args)?;
            // An open-point tag this call would ADD: refused, with
            // the way on. One the item already carries is left alone.
            refuse_an_open_point_tag(args.tags.as_deref().unwrap_or(&[]), Some(&existing))?;
            // A side-door call on an item an open evaluation froze: refused
            // before anything is tried or written.
            let mut att = stamp.att();
            refuse_a_side_door_on_a_frozen_item(s, &args.id, &att)?;
            let RevisePlan { mut updated, mut gate_existing, tags_cleared, dropped_reasons, bare } = plan_revise(&existing, &args)?;
            settle_pin_exceptions(s, Some(&existing), &mut updated, args.because.as_deref(), session.session_id.as_deref())?;
            // A rule that needs the owner's go is loosened only on his own
            // words (`serve::unpin_gate::owner_rule_go`).
            let loosened = model::gate::owner_rule_loosened(&normalized_item(&existing), &normalized_item(&updated));
            if !loosened.is_empty() {
                serve::unpin_gate::owner_rule_go(
                    s,
                    &args.id,
                    args.because.as_deref(),
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    &loosened,
                    "because",
                )?;
            }
            // A revise that removes the pin takes the note down like the unpin tool does, and
            // passes the very same gate (`serve::unpin_gate`).
            if serve::unpin_gate::is_pinned(&existing.bindings) && !serve::unpin_gate::is_pinned(&updated.bindings) {
                let root = revise_root.as_deref().cloned().or_else(|| std::env::current_dir().ok()).unwrap_or_default();
                let (_, stamped) = serve::unpin_gate::judge(
                    s,
                    &existing,
                    args.because.as_deref(),
                    &root,
                    session.session_id.as_deref(),
                    serve::time::now_unix(),
                    serve::unpin_gate::Takedown::Revise,
                )?;
                att.unpin = Some(stamped);
            }
            // A filed evaluation report keeps THOR's machine section (step
            // 15): a `text` that carries no section header is the writer's
            // own new TLDR and remarks, stored below the section as it
            // stands. A text that touches the section is refused by the gate.
            if args.text.is_some() && model::gate::is_evaluation_report(&existing) {
                if let Some(block) = model::gate::machine_block(&existing.text) {
                    if !model::gate::names_a_section_header(&updated.text) {
                        updated.text = format!("{block}{}", updated.text);
                    }
                }
            }
            // THOR's own `teeth:` label is never the writer's: an omitted
            // `tags` carries the head's label forward, and the trial replaces
            // it (or keeps the head's when it runs none) - so the write is
            // judged without it. Otherwise a note's label beside the check
            // this revise hangs would read as the note track carrying a check.
            updated.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            gate_existing.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            // Only a check this call attaches or changes: a revise that leaves
            // an existing check alone is not attaching anything.
            if updated.check != existing.check {
                refuse_a_worktree_only_check(
                    updated.check.as_ref(),
                    revise_root.as_deref().map(|p| p.as_path()),
                    revise_worktree.as_deref().map(|p| p.as_path()),
                )?;
            }
            // And the same door as remember on where this gets FILED: moving an
            // item into a collection nobody has named is opening one, whichever
            // tool does it.
            refuse_a_new_collection(
                &updated,
                s,
                revise_library.as_deref().map(|p| p.as_path()),
                revise_root.as_deref().map(|p| p.as_path()),
                args.new_collection_named_by_owner.as_deref(),
            )?;
            // The gate's own grounds, then the weakening ground, before the
            // trial: a write refused on those is never tried. Judged against
            // the TRUE `existing` for the weakenings (never `gate_existing`):
            // a check or severity `ClearedFields` blanked for a legitimate
            // clear must still read as the change it is.
            // ALL of them in one answer: the length, the weakening
            // and, once something else refuses, A4 too.
            // The same project-root test `remember` makes (a file at the top of
            // the project's folder is a precise anchor, not a bare role name).
            let revise_root = model::store::project_root_for(s, updated.project.as_deref());
            model::gate::with_project_root(revise_root, || {
                model::gate::revise_refusals(
                    &normalized_item(&gate_existing),
                    &normalized_item(&existing),
                    &normalized_item(&updated),
                    args.because.as_deref(),
                    false,
                )
            })
            .map_err(|r| gate_refusal(r, s))?;
            let mut disputes = disputes_of(&args.legitimate_calls, &args.may_change, &args.accept_refusing);
            // A reason of its own on a revise that names no dispute confirms
            // the one the rule stands on: it is tried again with it.
            let gives_reason = args.because.as_deref().is_some_and(|b| b.trim().chars().count() >= model::store::DISPUTE_REASON_MIN_CHARS);
            if gives_reason && disputes.is_empty() {
                disputes = serve::teeth::standing_disputes(s, &existing);
            }
            let trial = run_trial(s, &corpus, &session, &updated, Some(&existing), args.because.as_deref(), &disputes, bare);
            let (written, record, notes, unchanged, trial_because) = match trial {
                serve::teeth::WriteTrial::Refused { message, receipt, .. } => return Err(trial_refusal(&message, &receipt)),
                serve::teeth::WriteTrial::Unchanged { item, receipt } => (item, None, receipt, true, None),
                serve::teeth::WriteTrial::Tried { item, record, receipt, because, .. } => {
                    (item, Some(*record), receipt, false, because)
                }
            };
            // A trial that put the rule on the note track cleared the check
            // it carried: the baseline says so, or the field-preservation
            // ground would read the missing check as a silent loss. The
            // `teeth:` label is the trial's to set or drop, never the
            // writer's, so it is never a field this write can lose either.
            if written.check.is_none() {
                gate_existing.check = None;
            }
            gate_existing.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
            let because = args.because.clone().or(trial_because);
            let weakenings = model::gate::weakenings_widened(&normalized_item(&existing), &normalized_item(&written));
            let ctx = filing_context(s, &written, Some(&existing), &stamp, &att)?;
            match model::store::revise_tried_scoped(
                s,
                stamp.column(),
                LINEAGE_ID,
                ACTOR,
                &gate_existing,
                &written,
                &existing,
                because.as_deref(),
                ctx.as_ref(),
                record.as_ref(),
                None,
                Some(&att),
            ) {
                Ok(event) => {
                    // A deliberate clear is the one revise outcome that is
                    // easy to mistake for a no-op reply - "revised" alone
                    // does not say whether the tags actually went away.
                    let mut success = if tags_cleared {
                        format!("revised '{}' (event seq {}, tags cleared)", written.id, event.seq)
                    } else {
                        format!("revised '{}' (event seq {})", written.id, event.seq)
                    };
                    for reason in &dropped_reasons {
                        success.push_str(&format!(
                            " - dropped the tag '{reason}': the check you hung says the opposite, and the two cannot stand together"
                        ));
                    }
                    // A revise that gave moments, targets or always replaces the whole
                    // binding list ([] too): say what it removed and what it kept.
                    if let Some(note) = bindings_change_note(&existing.bindings, &written.bindings, args.moments.is_some() || args.targets.is_some() || args.always.is_some()) {
                        success.push_str(&note);
                    }
                    // No trial ran: the one line that says so, and why the
                    // verdict it had still stands (or that it has none).
                    let mut notes = notes;
                    if unchanged && !notes.is_empty() {
                        success.push_str(&format!(" - {}", notes.remove(0)));
                    }
                    // Named here too: "revised" alone does not say a rule just
                    // lost its teeth, and the caller should not have to
                    // `history` the item back to learn that this call did it.
                    if !weakenings.is_empty() {
                        let labels: Vec<&str> = weakenings.iter().map(|w| w.label).collect();
                        success.push_str(&format!(" - weakened: {}", labels.join(", ")));
                        if let Some(reason) = because.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                            success.push_str(&format!("; because: {reason}"));
                        }
                    }
                    // A verdict this session gave BEFORE a revise that changed
                    // what the rule says judged the old version: say so now,
                    // not when the filing is refused.
                    if let Some(note) = verdict_set_aside_by_revise(s, stamp.column(), &existing, &written, event.seq) {
                        success.push_str(&note);
                    }
                    // A revise that FILED an evaluation report: the same
                    // receipt a remember gives.
                    success.push_str(&evaluation_receipt(s, &written, ctx.as_ref(), event.seq));
                    let files = registered_root(s, &written);
                    let reply = with_warnings(success, &written, Some(&existing), files.as_deref(), Some(s), notes, &corpus);
                    Ok(with_report_proposal(reply, s, session.session_id.as_deref(), &written, Some(&existing)))
                }
                Err(e) => Err(with_scope_menu(format!("REFUSED: {e}"), s)),
            }
        })
        .await
    }
}
