//! The trial steps that try every derived and historical tooth and word the refusal for the forcing ones.

use super::*;

impl<'a> Work<'a> {
    /// Try every derived and historical tooth; the ones that force, after the
    /// writer's disputes. `command_only`: only teeth that need no working
    /// copy (K20).
    pub(crate) fn forcing(&mut self, base: &Item, root: Option<&Path>, command_only: bool) -> Result<Vec<DerivedTrial>, Decision> {
        let text_root = if command_only { None } else { root };
        let mut teeth = derive(base, text_root);
        // A contains tooth built from the text whose literal sits only in
        // comments is not built: hanging it would be forced on the writer and
        // then guard nothing (see `comment_only_contains`). A retest of a rule
        // that carries no check follows the write gate, or it would list a
        // tooth the write gate then refuses; a rule already
        // on the rule track is never demoted by it.
        let filter_comments = match self.mode {
            Mode::Write => true,
            Mode::Retest => base.check.is_none(),
        };
        if let (true, Some(root)) = (filter_comments, text_root) {
            let mut kept = Vec::new();
            for d in teeth {
                match comment_only_contains(&d.check, root).filter(|_| matches!(d.origin, Origin::Text(_))) {
                    Some(why) => {
                        let line = format!("{} was not built as a tooth: {why}", describe(&d.check, &base.bindings));
                        if !self.receipt.contains(&line) {
                            self.receipt.push(line);
                        }
                    }
                    None => kept.push(d),
                }
            }
            teeth = kept;
        }
        for h in self.history {
            if command_only && is_file_check(&h.check) {
                continue;
            }
            let named = gate::unnamed_literals(&Item { check: Some(h.check.clone()), ..base.clone() }).is_empty();
            let may_force = h.removed_with_because.is_none() && named;
            if !may_force {
                let why = match &h.removed_with_because {
                    Some(b) => format!("because: '{b}'"),
                    None => "and the text no longer names its literal".to_string(),
                };
                self.receipt.push(format!(
                    "{} dropped at seq {}, {why} - listed, it forces nothing",
                    describe(&h.check, &base.bindings),
                    h.seq
                ));
            }
            let d = Derived { check: h.check.clone(), proposed: None, origin: Origin::History { seq: h.seq, may_force } };
            if !teeth.iter().any(|t| t.check == d.check && t.proposed.is_none()) {
                teeth.push(d);
            }
        }
        // The teeth of every earlier text: tried and recorded, forcing
        // nothing (D7).
        let mut from_texts = 0;
        for (seq, earlier) in earlier_texts(self.env.store, &base.id, base) {
            for mut d in derive(&earlier, text_root) {
                if !teeth.iter().any(|t| t.check == d.check && t.proposed == d.proposed) {
                    d.origin = Origin::EarlierText { seq };
                    teeth.push(d);
                    from_texts += 1;
                }
            }
        }
        if from_texts > 0 {
            self.receipt.push(format!(
                "{from_texts} tooth/teeth built from the rule's earlier texts were tried and recorded - the current text no \
                 longer composes them, so they force nothing"
            ));
        }
        let from_history = teeth.iter().filter(|t| matches!(t.origin, Origin::History { .. } | Origin::EarlierText { .. })).count();
        self.attempts.push(TrialAttempt {
            form: format!(
                "derive: {} tooth/teeth built from the text and anchors, {from_history} from the rule's own history \
                 (earlier checks and texts)",
                teeth.len() - from_history
            ),
            via: "derive".to_string(),
            outcome: AttemptOutcome::LetThrough,
        });
        let cmd_root = command_root(self.env.store, base.project.as_deref());
        let writer = self.session.session_id.clone();
        let first_refusal = first_refused_write(self.env.store, &base.id);
        let mut trials: Vec<DerivedTrial> = Vec::new();
        for d in teeth {
            let mut with = base.clone();
            with.check = Some(d.check.clone());
            with.bindings = proposed_first(&base.bindings, d.proposed.as_ref());
            let file = is_file_check(&d.check);
            let try_root = if file { root.map(Path::to_path_buf) } else { Some(cmd_root.clone()) };
            let Some(try_root) = try_root else { continue };
            let tried = try_check(&with, &try_root, &self.known);
            let what = format!("derived {}", describe(&d.check, &with.bindings));
            self.attempts.extend(attempts_of(&tried, &what));
            let mut dt = DerivedTrial { d, tried, stopped: vec![], not_counting: vec![], blocked: None, replay: None };
            let never_forces = matches!(dt.d.origin, Origin::EarlierText { .. });
            if dt.tried.bites() && !file && !never_forces {
                if let Some(r) = replay(&with, self.corpus, &try_root, &self.known) {
                    for call in &r.refused {
                        match call.counts_against_forcing(writer.as_deref(), first_refusal) {
                            Some((session, seq)) => {
                                dt.stopped.push(StoppedForcing { call: call.text.clone(), session: session.to_string(), seq })
                            }
                            None => {
                                let (session, seq) = call.first();
                                let why = if writer.as_deref() == Some(session) && call.sessions.len() == 1 {
                                    "was made by the writing session and does not count".to_string()
                                } else {
                                    "was made after THOR first refused this rule and does not count".to_string()
                                };
                                dt.not_counting.push(format!("the real call '{}' (session {session}, log seq {seq}) {why}", call.text));
                            }
                        }
                    }
                    dt.replay = Some(r);
                }
            }
            if dt.tried.bites() && dt.stopped.is_empty() && !never_forces {
                // Judged without the labels a writer's refusal tells them to
                // drop or that THOR itself replaces - a `teeth:` label and a
                // `no-literal:` reason - so neither can keep a tooth from
                // forcing: a reason tag on the rule, or the note label of the
                // head it revises, would otherwise make the gate refuse the
                // rule WITH the tooth, and the tooth would never force.
                let judged = without_answer_labels(&with);
                let gate_result = match self.write.before {
                    Some(before) => gate::revise(&without_answer_labels(before), &judged),
                    None => gate::declare(&judged),
                };
                if let Err(refusal) = gate_result {
                    dt.blocked = Some(refusal.problem);
                } else {
                    match model::store::capacity(self.env.store, &with) {
                        Ok(model::store::Capacity::DeadOnArrival(r)) | Ok(model::store::Capacity::Full(r)) => dt.blocked = Some(r.problem),
                        Err(e) => dt.blocked = Some(e.to_string()),
                        Ok(_) => {}
                    }
                }
            }
            for s in &dt.stopped {
                self.corpus_summary.stopped_forcing.push(s.clone());
            }
            trials.push(dt);
        }
        let mut not_counting_named = 0usize;
        for dt in &trials {
            // One line per tooth, never one per call: measured on a copy of a
            // real store, a rule about `git push` got 58 such lines, one per
            // ordinary push in the log. The record keeps every call.
            if let Some(s) = dt.stopped.first() {
                let more = dt.stopped.len() - 1;
                let tail = if more > 0 { format!(", and {more} more real call(s) like it") } else { String::new() };
                self.receipt.push(format!(
                    "{} does not force: it would refuse the real call '{}' (session {}, log seq {}){tail}",
                    describe(&dt.d.check, &dt.bindings(base)),
                    s.call,
                    s.session,
                    s.seq
                ));
            }
            // At most three of the calls that do not count are named, over all the teeth; a reply
            // once listed dozens of them.
            for n in &dt.not_counting {
                if not_counting_named < MAX_NOT_COUNTING_NAMED {
                    self.receipt.push(n.clone());
                }
                not_counting_named += 1;
            }
            if let (true, Some(why)) = (dt.tried.bites(), &dt.blocked) {
                self.receipt.push(format!("{} does not force: {why}", describe(&dt.d.check, &dt.bindings(base))));
            }
        }
        if not_counting_named > MAX_NOT_COUNTING_NAMED {
            self.receipt.push(format!(
                "and {} more real call(s) that do not count either",
                not_counting_named - MAX_NOT_COUNTING_NAMED
            ));
        }
        let mut forcing: Vec<DerivedTrial> = trials.into_iter().filter(DerivedTrial::forces).collect();
        if forcing.is_empty() {
            return Ok(forcing);
        }
        // Disputes (K22).
        let mut failed: Vec<String> = Vec::new();
        let base_root = cmd_root.clone();
        for call in &self.disputes.legitimate_calls {
            let segments = shell::segments(call, shell::Dialect::Sh);
            let mut valid_for_any = false;
            let mut why_not = String::new();
            for dt in forcing.iter_mut().filter(|d| !is_file_check(&d.d.check)) {
                let bindings = dt.bindings(base);
                let Some(anchor) = command_anchor(&bindings) else { continue };
                let literal = tooth_literal(&dt.d.check).unwrap_or_default();
                let mut with = base.clone();
                with.check = Some(dt.d.check.clone());
                with.bindings = bindings.clone();
                let own_form = dt.tried.forbidden.iter().any(|(c, _)| c.shown.trim() == call.trim());
                let reaches = shell::reaches_any(anchor, &segments);
                let beyond = call.split_whitespace().count() > anchor.split_whitespace().count() + literal.split_whitespace().count();
                if own_form {
                    why_not = format!("'{call}' is the forbidden form THOR built itself, not a legitimate call");
                    continue;
                }
                if !reaches {
                    why_not = format!("'{call}' is not a call on '{anchor}'");
                    continue;
                }
                if !refuses_call_among(&with.id, &with, call, &base_root, &self.known) {
                    why_not = format!("'{call}' is not refused by {} - nothing to dispute there", describe(&dt.d.check, &bindings));
                    continue;
                }
                if !beyond {
                    why_not = format!("'{call}' carries nothing beyond '{anchor}' and '{literal}' - name the whole legitimate call");
                    continue;
                }
                valid_for_any = true;
                dt.blocked = Some(format!("disputed: the writer named '{call}' as legitimate"));
            }
            if valid_for_any {
                self.used_disputes.legitimate_calls.push(call.clone());
            } else {
                failed.push(if why_not.is_empty() { format!("'{call}' does not fit any tooth that forces") } else { why_not });
            }
        }
        for span in &self.disputes.may_change {
            let mut valid = false;
            for dt in forcing.iter_mut() {
                if let Check::Contains { path, literal } = &dt.d.check {
                    let present = root.is_some_and(|r| target_file(r, path, |c| c.contains(literal.as_str())).is_ok());
                    if literal == span && present && matches!(dt.d.origin, Origin::Text(_)) {
                        valid = true;
                        dt.blocked = Some(format!("disputed: the writer named '{span}' as a span that may change"));
                    }
                }
            }
            if valid {
                self.used_disputes.may_change.push(span.clone());
            } else {
                failed.push(format!("may_change '{span}' is not exactly the literal of a contains THOR derived and found in its file"));
            }
        }
        let still: Vec<DerivedTrial> = forcing.iter().filter(|d| d.blocked.is_none()).cloned().collect();
        if !failed.is_empty() {
            let mut message = self.forcing_message(base, &still);
            message.push_str(&format!(" Your dispute does not hold: {}.", failed.join("; ")));
            return Err(self.refuse(RefuseCode::Forcing, message));
        }
        forcing.retain(|d| d.blocked.is_none());
        Ok(forcing)
    }

    /// The refusal for forcing teeth (8): each one, its forms, both
    /// polarities when both bite, and both exits with a built example.
    pub(crate) fn forcing_message(&mut self, base: &Item, forcing: &[DerivedTrial]) -> String {
        let mut parts: Vec<String> = Vec::new();
        for dt in forcing {
            let words = dt.words(base);
            self.forcing_words.push(words.clone());
            let bindings = dt.bindings(base);
            let verb = if matches!(dt.d.origin, Origin::History { .. }) { "restore it" } else { "hang it" };
            let mut hang = format!("{verb}: {}", hang_it(&dt.d.check));
            if let Some(Binding::Target { value, .. }) = &dt.d.proposed {
                hang.push_str(&format!(", and bind it to the command '{value}'"));
            }
            let exit = match &dt.d.check {
                Check::Contains { literal, .. } => format!(
                    "Or, if that span may change: may_change: ['{}'] with because: '<one sentence, at least 20 characters, why it may change while the rule stays true>' - \
                     dispute only an incidental span; if the literal IS the rule's subject, hang the check instead",
                    gate::shown_literal(literal)
                ),
                _ => {
                    let anchor = command_anchor(&bindings).unwrap_or_default();
                    let literal = tooth_literal(&dt.d.check).unwrap_or_default();
                    format!(
                        "Or, if a real call legitimately carries it: legitimate_calls: ['{anchor} {literal} <the rest of the real call>'] with because: '<one sentence, at least 20 characters, why that call is legitimate while the rule stays true>' - \
                         dispute only an incidental call; if the literal IS the rule's subject, hang the check instead"
                    )
                }
            };
            parts.push(format!("{words}. {}. {exit}.", capitalise(&hang)));
        }
        // Both polarities of one fragment, side by side (F4).
        let fragments: Vec<(&str, bool)> = forcing
            .iter()
            .filter_map(|d| tooth_literal(&d.d.check).map(|l| (l, matches!(d.d.check, Check::Requires { .. }))))
            .collect();
        let both = fragments.iter().any(|(l, req)| *req && fragments.iter().any(|(m, r2)| m == l && !r2));
        let mut message = format!("THOR built a tooth from your own text and it bites: {}", parts.join(" Also: "));
        if both {
            message.push_str(
                " Both polarities bite on the same fragment: a text that forbids it wants the forbidden one, a text that \
                 recommends it wants the requires one.",
            );
        }
        if base.check.is_none() && gate::teeth_reason_tag(base).is_some() {
            message.push_str(
                " A no-literal reason no longer stands in for a tooth that works. Send the tags without that no-literal tag \
                 in the same revise as the check, or THOR refuses it (a check that refuses and a no-literal tag contradict).",
            );
        }
        message
    }
}
