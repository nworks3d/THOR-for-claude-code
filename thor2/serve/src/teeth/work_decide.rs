//! The trial's whole decision, in the order the module doc describes.

use super::*;

impl<'a> Work<'a> {
    /// The whole decision (see this module's doc comment for the order).
    pub(crate) fn decide(&mut self) -> Decision {
        let item = self.item();
        for entry in self.disputes.legitimate_calls.iter().chain(&self.disputes.may_change).chain(&self.disputes.accept_refusing) {
            if entry.trim().is_empty() {
                return self.refuse(
                    RefuseCode::Untryable,
                    "legitimate_calls, may_change and accept_refusing each take a whole call or span, and one entry is empty - \
                     remove it, then write this again"
                        .to_string(),
                );
            }
        }
        let root_ok: Option<PathBuf> = self.root.as_ref().ok().cloned();
        let w = item.check.clone();
        let unnamed = gate::unnamed_literals(item);
        let touches_check = match self.write.before {
            None => true,
            Some(before) => {
                let was = gate::unnamed_literals(before);
                before.check != item.check || unnamed.iter().any(|l| !was.contains(l))
            }
        };
        // (1) untryable.
        if let (Some(check), Err(problem)) = (&w, self.root) {
            if is_file_check(check) {
                if let Some(refused) = self.untryable(check, problem) {
                    return refused;
                }
                if !unnamed.is_empty() {
                    return self.a4_refusal();
                }
                let mut base = item.clone();
                base.check = None;
                let forcing = match self.forcing(&base, None, true) {
                    Ok(f) => f,
                    Err(refused) => return refused,
                };
                if !forcing.is_empty() {
                    let message = self.forcing_message(&base, &forcing);
                    return self.refuse(RefuseCode::Forcing, message);
                }
                let project = model::normalize::normalize_project(item.project.as_deref()).unwrap_or_default();
                self.receipt.push(format!(
                    "teeth: note - this file check could not be tried here because '{project}' has no registered working copy \
                     on this machine; THOR tries it again at the first evaluation after that project is registered, and \
                     hangs it if it bites"
                ));
                return Decision::Note {
                    pending: Some(PendingCheck { check: check.clone(), why: PendingWhy::NoWorkingCopy }),
                    by_dispute: false,
                    dropped: None,
                };
            }
        }

        // (2) A4 - or, at a retest, old contains stock (Q24): its trial goes on
        // as if the literal were named, and only a check that bites both ways
        // in the registered working copy becomes a rule; anything else gets
        // A4's own answer (`not_old_stock`).
        let a4_pre_existing = !unnamed.is_empty();
        let old_stock = a4_pre_existing && matches!(self.mode, Mode::Retest) && self.old_stock.is_some();
        if a4_pre_existing && !old_stock && (touches_check || matches!(self.mode, Mode::Retest)) {
            if matches!(self.mode, Mode::Retest) {
                // A path_exists check on a file the rule is not anchored to,
                // whose one fix - anchoring the rule there - the crowding cap
                // refuses: THOR's blocker, never the
                // agent's batch. Its other exit was to clear a TRUE check.
                // Making room is the agent's: the batch line names
                // every fact there and the honest exits; only when no fact
                // there honestly gives way is it THOR's own point.
                if let (Some(Check::PathExists { path }), Some(root)) = (&w, &root_ok) {
                    if let Some(place) = model::checkout::full_path_place(self.env.store, self.item(), root, path) {
                        return self.full_place_refusal(RefuseCode::A4, place);
                    }
                }
                // A contains or absent check the rule is not anchored to, whose
                // anchor is full: naming its literal would never be
                // enough - room is made first.
                if let (Some(check), Some(root)) = (&w, &root_ok) {
                    if !matches!(check, Check::PathExists { .. }) && self.binding_alone_would_reach(check, root) {
                        if let Some(place) = self.full_file_place(check, root) {
                            return self.full_place_refusal(RefuseCode::A4, place);
                        }
                    }
                }
                self.a4_only = self.bites_but_for_the_naming(root_ok.as_deref());
                if !self.a4_only {
                    if let (Some(check), Some(root)) = (&w, &root_ok) {
                        if self.binding_alone_would_reach(check, root) {
                            let path = check_path(check).unwrap_or_default();
                            if let Decision::Refuse { code, message, retest } = self.a4_refusal() {
                                return Decision::Refuse {
                                    code,
                                    message: format!(
                                        "{message} - and its bindings never reach a write to {path}: bind it to path:{path} \
                                         too, or naming the literal alone keeps the check undecided"
                                    ),
                                    retest,
                                };
                            }
                        }
                    }
                }
            }
            return self.a4_refusal();
        }

        // (3) false in the registered checkout.
        if let (Some(check), Some(root)) = (&w, &root_ok) {
            if is_file_check(check) {
                match truth(item, check, root) {
                    Ok(()) => {}
                    Err(Err(why)) if old_stock => return self.not_old_stock(format!("{why} in {}", root.display())),
                    Err(Ok(what)) if old_stock => return self.not_old_stock(format!("{what} in {}", root.display())),
                    Err(Err(why)) => {
                        return self.refuse(
                            RefuseCode::Untryable,
                            format!(
                                "THOR cannot try this check: {why} in {} - make it a readable text file, or drop the check, then \
                                 write this again",
                                root.display()
                            ),
                        )
                    }
                    Err(Ok(what)) => {
                        let own = self.session.own_checkout.as_ref().filter(|own| *own != root);
                        let holds_in_own = own.is_some_and(|own| truth(item, check, own).is_ok())
                            && same_project(self.session.own_project.as_deref(), item.project.as_deref());
                        if holds_in_own && matches!(self.mode, Mode::Write) {
                            self.receipt.push(format!(
                                "teeth: note - your check holds in your own checkout but not in the working copy registered for \
                                 this project ({}): {what}. THOR keeps it pending and hangs it once it holds and bites there - \
                                 hanging it now would refuse every edit of that file in the registered checkout",
                                root.display()
                            ));
                            return Decision::Note {
                                pending: Some(PendingCheck { check: check.clone(), why: PendingWhy::NotTrueInRegisteredCheckout }),
                                by_dispute: false,
                                dropped: None,
                            };
                        }
                        if matches!(self.mode, Mode::Retest) {
                            if let Check::Contains { path, literal } = check {
                                if root.join(path).is_file() && in_blob(root, &default_branch(root), path, literal) {
                                    return Decision::Refuse {
                                        code: RefuseCode::FalseNow,
                                        message: format!("blocked: {what} in {}, but the default branch still has it", root.display()),
                                        retest: RetestAs::Blocked(Blocker::WorkingTreeDiffers { path: path.clone() }),
                                    };
                                }
                            }
                            return self.refuse(
                                RefuseCode::FalseNow,
                                format!("its check is false in {} right now: {what} - revise the check, or restore the file", root.display()),
                            );
                        }
                        return self.refuse(
                            RefuseCode::FalseNow,
                            format!(
                                "your check is false in {} right now: {what}. Fix the check (or the file), then write this again",
                                root.display()
                            ),
                        );
                    }
                }
            }
        }

        // (4)/(5) the writer's own check.
        let cmd_root = command_root(self.env.store, item.project.as_deref());
        let mut dropped: Option<String> = None;
        if let Some(check) = &w {
            let try_root = if is_file_check(check) { root_ok.clone().unwrap_or_else(|| cmd_root.clone()) } else { cmd_root.clone() };
            let tried = try_check(item, &try_root, &self.known);
            self.attempts.extend(attempts_of(&tried, &format!("your {}", describe(check, &item.bindings))));
            // A NEW or CHANGED contains check on a literal that sits only in
            // comments is not hung (write time only: a check the rule already
            // carried is never demoted by a revise of its text).
            let hollow = if matches!(self.mode, Mode::Write) && touches_check && tried.bites() {
                comment_only_contains(check, &try_root)
            } else {
                None
            };
            self.clean_failed = tried.clean_failed();
            if let Some(file) = &tried.file {
                self.file_blob = git(&try_root, &["hash-object", "--", &git_path(&file.rel)]).map(|s| s.trim().to_string());
            }
            let replayed = replay(item, self.corpus, &try_root, &self.known);
            if let Some(r) = &replayed {
                self.corpus_summary.reached = r.reached;
                self.corpus_summary.whole_hits = r.whole_hits;
                self.corpus_summary.cut = r.cut;
                self.receipt.push(r.line());
                if r.trigger_raw > 0 && r.trigger_found == 0 {
                    self.receipt.push(format!(
                        "the trigger is blind to how it is really typed: it occurs in {} reached call(s) and the matcher finds \
                         it in {}; if it names a family of names, end it with *",
                        r.trigger_raw, r.trigger_found
                    ));
                }
            }
            if tried.bites() && hollow.is_none() {
                if let Some(r) = replayed.as_ref().filter(|r| r.majority()) {
                    let listed: Vec<String> = r.refused_texts();
                    let accepted: Vec<String> =
                        self.disputes.accept_refusing.iter().filter(|a| listed.contains(a)).cloned().collect();
                    let bad: Vec<&String> = self.disputes.accept_refusing.iter().filter(|a| !listed.contains(a)).collect();
                    if !bad.is_empty() {
                        return self.refuse(
                            RefuseCode::Majority,
                            format!(
                                "accept_refusing names {}, which is not one of the listed calls. Name one of: {}",
                                bad.iter().map(|b| format!("'{b}'")).collect::<Vec<_>>().join(", "),
                                shown_calls(&listed)
                            ),
                        );
                    }
                    if accepted.is_empty() {
                        let mut message = format!(
                            "your check would refuse {} of the {} real calls it reaches in the log: {}. Two ways on: narrow \
                             the check (a longer literal, a narrower anchor - try this first), or - only when refusing them is \
                             the intent - name one of these calls in accept_refusing, together with because (one sentence of at \
                             least 20 characters saying why refusing them is right)",
                            listed.len(),
                            r.reached + r.refused_cut.len(),
                            shown_calls(&listed)
                        );
                        // F4 (R8.4): when a tooth THOR builds from the rule's own
                        // text bites, name it too - it is the narrower check.
                        let mut base = item.clone();
                        base.check = None;
                        if let Ok(forcing) = self.forcing(&base, root_ok.as_deref(), false) {
                            if !forcing.is_empty() {
                                message.push_str(&format!(". {}", self.forcing_message(&base, &forcing)));
                            }
                        }
                        return self.refuse(RefuseCode::Majority, message);
                    }
                    self.accepted = accepted;
                    self.receipt.push(format!("refusing these real calls is accepted: {}", self.accepted.join(", ")));
                }
                // Evidence (the proven label; never settlement).
                let mut refusals = Vec::new();
                if let Some(before) = self.write.before {
                    if before.check.as_ref() == Some(check) {
                        refusals = crate::attest::field_refusals(self.env.store, &item.id, item);
                    }
                }
                if let Some((seq, target)) = refusals.first() {
                    self.evidence.push(TrialEvidence::FieldRefusal { seq: *seq });
                    self.receipt.push(format!("the real hook refused '{target}' (log seq {seq}) in a Claude Code session"));
                }
                if let (Check::Contains { literal, .. }, Some(file)) = (check, &tried.file) {
                    // The literal in HEAD, plus the refused removal, shows the tooth
                    // bites - not that the literal guards what the rule is about. Only a rule
                    // that names the file (in its text or falsifier) is about that file's
                    // content; any other (a click in a web UI, a command on a host) stays
                    // wired, never proven by this evidence.
                    if text_names_file(item, &file.rel) {
                        match head_commit(&try_root).filter(|_| in_blob(&try_root, "HEAD", &file.rel, literal)) {
                            Some(commit) => self.evidence.push(TrialEvidence::InHead { commit }),
                            None => self.uncommitted = true,
                        }
                    } else {
                        self.receipt.push(format!(
                            "the rule's text and falsifier never names {}, so the literal there is a proxy: the tooth bites, \
                             but that does not prove it guards what the rule is about",
                            file.rel
                        ));
                    }
                }
                let absent = match check {
                    Check::Absent { path, literal } => Some((path, literal.clone())),
                    Check::AbsentAll { path, literals } => literals.first().map(|l| (path, l.clone())),
                    _ => None,
                };
                if let (Some((path, literal)), Mode::Write) = (absent, &self.mode) {
                    if let Some(commit) = crate::prove::lived_in_history(&try_root, path, &literal) {
                        self.evidence.push(TrialEvidence::LivedInHistory { commit });
                    }
                }
                let proven = !self.evidence.is_empty();
                self.receipt.insert(0, self.rule_headline(check, &tried, proven, &try_root));
                if old_stock {
                    // Q24: a tooth, with the fragment it guards in the record
                    // and on the receipt's second line, for a reader to judge.
                    self.old_stock_granted = true;
                    let mark = self.old_stock.as_ref().expect("old_stock is only true with a mark");
                    self.receipt.insert(1, old_stock_line(mark));
                    return Decision::Rule { proven };
                }
                if a4_pre_existing {
                    let why = format!(
                        "A4: {} not named in the text - revise the text to name it, or clear the check with a because",
                        unnamed.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", ")
                    );
                    // The verdict first: the check bites, and still no verdict
                    // counts while its literal is unnamed (K23).
                    self.receipt.insert(0, format!("teeth: undecided - {why}"));
                    return Decision::Undecided { why };
                }
                return Decision::Rule { proven };
            }
            // (6) the writer's check does not bite.
            if old_stock {
                let why = if tried.reaches() {
                    tried.why_not_biting()
                } else {
                    format!("an Edit removing it is let through ({})", no_reach_why(check))
                };
                return self.not_old_stock(why);
            }
            if a4_pre_existing {
                let why = format!(
                    "A4: {} not named in the text - revise the text to name it, or clear the check with a because",
                    unnamed.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", ")
                );
                self.receipt.insert(0, format!("teeth: undecided - {why}"));
                return Decision::Undecided { why };
            }
            let failed_form = if !tried.reaches() {
                match (&tried.none, tried.forbidden.first()) {
                    (Some(why), _) => format!("nothing could be tried: {why}"),
                    (None, Some((c, _))) => format!("tried {} through the hook; let through ({})", c.shown, no_reach_why(check)),
                    _ => "nothing reached it".to_string(),
                }
            } else {
                tried.why_not_biting()
            };
            // A TEXT REVISE NEVER CLEARS A CHECK AS A SIDE EFFECT. The
            // check is the one the rule already carried, it holds, and only its
            // anchor keeps it from reaching a write: it is kept, the verdict
            // stays undecided, and the rebind is named as a step of its own -
            // or, when that place is full, left to the owner. Field case
            // Rewording two rules as the evaluation asked cleared
            // their true contains checks, and the rebind was then refused.
            if let Some(kept) = self.kept_unreached(check, &tried, &try_root) {
                return kept;
            }
            // At a retest, a file check that only lacks its anchor needs the
            // agent: THOR can name the one binding that makes it bite - or,
            // when that place is full, the room the agent makes first, or
            // THOR's own point when nothing there honestly gives way.
            if matches!(self.mode, Mode::Retest) && !tried.reaches() {
                if let Some(path) = check_path(check).filter(|_| is_file_check(check)) {
                    let mut bound = item.clone();
                    bound.bindings.push(Binding::Target { kind: TargetKind::Path, value: path.to_string() });
                    if try_check(&bound, &try_root, &self.known).bites() {
                        if let Some(place) = self.full_file_place(check, &try_root) {
                            return self.full_place_refusal(RefuseCode::Untryable, place);
                        }
                        return Decision::Refuse {
                            code: RefuseCode::Forcing,
                            message: format!(
                                "forbidden form: {} -> let through (this rule's bindings never reach a write to {path}); bind it \
                                 to path:{path}",
                                tried.forbidden.first().map(|(c, _)| c.shown.clone()).unwrap_or_default()
                            ),
                            retest: RetestAs::NeedsAgent,
                        };
                    }
                }
            }
            dropped = Some(format!(
                "your check ({}) was not stored: {}",
                describe(check, &item.bindings),
                hollow.unwrap_or(failed_form)
            ));
        }

        // (6)-(8) derived teeth.
        let mut base = item.clone();
        base.check = None;
        let forcing = match self.forcing(&base, root_ok.as_deref(), false) {
            Ok(f) => f,
            Err(refused) => return refused,
        };
        if !forcing.is_empty() {
            let mut message = self.forcing_message(&base, &forcing);
            // The writer's own check was dropped on the way here: say so, and
            // why, so the refusal does not read as if it was never looked at.
            if let Some(dropped) = &dropped {
                message = format!("{}. {message}", capitalise(dropped));
            }
            return self.refuse(RefuseCode::Forcing, message);
        }
        let by_dispute = !self.used_disputes.legitimate_calls.is_empty() || !self.used_disputes.may_change.is_empty();
        let headline = if by_dispute {
            format!(
                "teeth: note by dispute - a tooth THOR built bites, and you named {} as legitimate; doctor lists this for the \
                 owner",
                self.used_disputes
                    .legitimate_calls
                    .iter()
                    .chain(&self.used_disputes.may_change)
                    .map(|c| format!("'{c}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else if let Some(dropped) = &dropped {
            format!("teeth: note - {dropped}")
        } else if gate::teeth_candidates(item).is_empty() {
            "teeth: note - nothing in the text or anchors to build a tooth from (no flag, quoted call, backtick span or path)"
                .to_string()
        } else {
            "teeth: note - THOR tried every tooth your text and anchors compose, and none of them bites".to_string()
        };
        self.receipt.insert(0, headline);
        Decision::Note { pending: None, by_dispute, dropped }
    }
}
