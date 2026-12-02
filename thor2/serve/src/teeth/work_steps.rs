//! The smaller steps of the trial: untryable checks, the receipt headline, recording and the A4 refusal.

use super::*;

impl<'a> Work<'a> {
    pub(crate) fn item(&self) -> &'a Item {
        self.write.item
    }

    fn register_command(&self) -> String {
        model::store::register_command_for(self.env.db)
    }

    pub(crate) fn refuse(&self, code: RefuseCode, message: String) -> Decision {
        Decision::Refuse { code, message, retest: RetestAs::NeedsAgent }
    }

    /// (1) the file check cannot be tried here.
    pub(crate) fn untryable(&mut self, check: &Check, problem: &RootProblem) -> Option<Decision> {
        let item = self.item();
        let path = check_path(check).unwrap_or_default();
        if matches!(problem, RootProblem::GlobalRule) {
            // AN OLD RULE at a retest or an evaluation's machine pass (
            // K10): THOR's blocker, never the agent's batch. Its only exits
            // there were to narrow a rule meant for every repository or to
            // clear a true check - C3 measured an agent deleting two true
            // checks to file its report.
            if matches!(self.mode, Mode::Retest) {
                return Some(Decision::Refuse {
                    code: RefuseCode::Untryable,
                    message: format!(
                        "blocked: a rule with no project has no working copy to try its check on {path} in - it keeps \
                         its check and is counted apart; nothing needs doing. Only when the rule is really about one \
                         project: give it that project (mcp__thor__revise with the rule's id, project and a because)"
                    ),
                    retest: RetestAs::Blocked(Blocker::global_rules()),
                });
            }
            return Some(self.refuse(
                RefuseCode::Untryable,
                format!(
                    "THOR cannot try this file check: a rule with no project has no working copy to try a check on {path} in - \
                     give it the project whose checkout holds {path}, then write this again. If the rule is meant for \
                     every project, leave this rule as it stands instead: an old one keeps its check and is held apart \
                     for the owner - clearing a check that is true is never the way past this"
                ),
            ));
        }
        let project = model::normalize::normalize_project(item.project.as_deref()).unwrap_or_default();
        let registered = match problem {
            RootProblem::NotRegistered => format!("'{project}' has no registered working copy"),
            other => format!("the working copy registered for '{project}' cannot be used ({other})"),
        };
        if matches!(self.mode, Mode::Retest) {
            return Some(Decision::Refuse {
                code: RefuseCode::Untryable,
                message: format!("blocked: {registered}"),
                retest: RetestAs::Blocked(Blocker::NoWorkingCopy { project }),
            });
        }
        if same_project(self.session.own_project.as_deref(), item.project.as_deref()) {
            return Some(self.refuse(
                RefuseCode::Untryable,
                format!(
                    "THOR cannot try this file check: {registered}. Run this from inside the checkout: {}, then write this again",
                    self.register_command()
                ),
            ));
        }
        None
    }

    /// The receipt's first line for a rule.
    pub(crate) fn rule_headline(&self, check: &Check, tried: &Tried, proven: bool, root: &Path) -> String {
        let label = if proven { "teeth: proven guard" } else { "teeth: wired, not proven" };
        if tried.collapsed {
            let refused: Vec<String> = tried.forbidden.iter().map(|(c, _)| format!("'{}'", c.shown)).collect();
            let passed: Vec<String> = tried.clean.iter().map(|(c, _)| format!("'{}'", c.shown)).collect();
            let mut line = format!(
                "{label} - a whole-command ban: refuses {} (refused), lets {} through",
                refused.join(", "),
                and_join(&passed)
            );
            if let Some(advice) = self.cleaner_anchor(check, root) {
                line.push_str(&format!(". Advice: {advice}"));
            }
            return line;
        }
        if let (Check::Contains { literal, .. }, Some(file)) = (check, &tried.file) {
            let project = self.item().project.clone().unwrap_or_default();
            let place = format!("{} in the working copy registered for {project} ({})", file.rel, root.display());
            let _ = literal;
            return format!("{label} - {place} holds it; tried {}", tried.listed());
        }
        format!("{label} - tried {}", tried.listed())
    }

    /// For a collapsed forbidden check: the anchor without its literal, when
    /// the literal on that anchor bites (K19, advice only).
    fn cleaner_anchor(&self, check: &Check, root: &Path) -> Option<String> {
        let Check::Forbidden { literals } = check else { return None };
        let anchor = command_anchor(&self.item().bindings)?;
        let literal = literals.iter().find(|l| shell::literal_at_boundary(anchor, l))?;
        let stripped = anchor.replace(literal.as_str(), " ").split_whitespace().collect::<Vec<_>>().join(" ");
        if stripped.is_empty() {
            return None;
        }
        let mut cleaner = self.item().clone();
        cleaner.bindings = vec![command(&stripped)];
        cleaner.check = Some(Check::Forbidden { literals: vec![literal.clone()] });
        try_check(&cleaner, root, &self.known).bites().then(|| {
            format!("bind to '{stripped}' with the literal '{}' - THOR tried exactly that and it bites", gate::shown_literal(literal))
        })
    }

    pub(crate) fn record(&self, stored: &Item, verdict: RecordedVerdict, pending: Option<PendingCheck>) -> TrialRecord {
        let root = self.root.as_ref().ok();
        TrialRecord::seal(TrialFields {
            v: model::store::TRIAL_RECORD_VERSION,
            fingerprint: model::store::fingerprint(stored),
            root: root.map(|r| r.display().to_string().replace('\\', "/")),
            project: model::normalize::normalize_project(stored.project.as_deref()),
            head_commit: root.and_then(|r| head_commit(r)),
            candidates: gate::teeth_candidates(self.item()),
            attempts: self.attempts.clone(),
            corpus: self.corpus_summary.clone(),
            clean_failed: self.clean_failed.clone(),
            disputes: self.used_disputes.clone(),
            accept_refusing: self.accepted.clone(),
            history: self.history.to_vec(),
            pending,
            a4: gate::unnamed_literals(stored),
            verdict,
            evidence: self.evidence.clone(),
            uncommitted: self.uncommitted,
            parent_rev: self.write.parent_rev.clone(),
            file_blob: self.file_blob.clone(),
            a4_old_stock: if self.old_stock_granted { self.old_stock.clone() } else { None },
            unreached: self.unreached.clone(),
            matcher_rev: Some(matcher_rev()),
        })
    }

    /// A4's own answer: refused at a write, needs the agent at a
    /// retest - in the ground's own words (`gate::a4_ground`: "no longer
    /// named" for a text change that unnamed a literal), else the plain ones.
    pub(crate) fn a4_refusal(&self) -> Decision {
        let item = self.item();
        let file = match (&item.check, self.root.as_ref().ok()) {
            (Some(Check::Contains { path, .. }), Some(root)) => std::fs::read_to_string(root.join(path)).ok(),
            _ => None,
        };
        let refusal = gate::a4_ground(self.write.before, item, file.as_deref())
            .err()
            .or_else(|| gate::check_names_its_literals(item, file.as_deref()).err());
        let text = match refusal {
            Some(r) => format!("{}. Fix: {}", r.problem, r.fix),
            None => "A4".to_string(),
        };
        match self.mode {
            Mode::Retest => Decision::Refuse {
                code: RefuseCode::A4,
                message: format!("A4: {text} - revise the text to name it (revise --id {} with the literal in the text)", item.id),
                retest: RetestAs::NeedsAgent,
            },
            Mode::Write => self.refuse(RefuseCode::A4, text),
        }
    }

    /// Whether the rule's check works as a tooth when the A4 naming is left
    /// aside: a file check holds in the registered checkout, and the hook's
    /// pipeline refuses the forbidden form and lets every clean form through.
    /// What tells "only the words are missing" (K23: the A4 list) from a
    /// check that needs more than a rewording.
    pub(crate) fn bites_but_for_the_naming(&self, root: Option<&Path>) -> bool {
        let item = self.item();
        let Some(check) = &item.check else { return false };
        let try_root = if is_file_check(check) {
            match root {
                Some(root) if truth(item, check, root).is_ok() => root.to_path_buf(),
                _ => return false,
            }
        } else {
            command_root(self.env.store, item.project.as_deref())
        };
        try_check(item, &try_root, &self.known).bites()
    }

    /// The place a file check reads, as an anchor this rule cannot take yet
    /// because it is full (`model::checkout::full_file_place`) - `None` for a
    /// path_exists check (its own rule, `full_path_place`), or when the rule is
    /// anchored there already or the place has room.
    pub(crate) fn full_file_place(&self, check: &Check, root: &Path) -> Option<model::store::FullPlace> {
        match check {
            Check::Contains { path, .. } | Check::Absent { path, .. } | Check::AbsentAll { path, .. } => {
                model::checkout::full_file_place(self.env.store, self.item(), root, path)
            }
            _ => None,
        }
    }

    /// A FULL PLACE IS THE AGENT'S: the rule
    /// needs `place` as its anchor and the place is full. When a fact there
    /// honestly gives way (it is lighter, or carries no check that can
    /// refuse), the agent makes room: the refusal names every occupant with its
    /// severity and check, and the three exits - never "the owner decides".
    /// Only when no fact there gives way honestly is it THOR's own point
    /// (`Blocker::AnchorFull`), the rule's true check kept.
    pub(crate) fn full_place_refusal(&self, code: RefuseCode, place: model::store::FullPlace) -> Decision {
        let path = place.path.clone();
        if place.honest_exit {
            return Decision::Refuse { code, message: place.agent_line(&self.item().id), retest: RetestAs::NeedsAgent };
        }
        Decision::Refuse {
            code,
            message: format!(
                "blocked: {path} is already full, and every fact on it is a heavier rule whose check can refuse - no fact \
                 there honestly gives way, so this rule keeps its true check and is counted apart (THOR's own point)"
            ),
            retest: RetestAs::Blocked(Blocker::AnchorFull { path }),
        }
    }

    /// Whether a contains or absent check that does not reach a write today
    /// would bite once the rule is anchored to its file - the one binding
    /// that is missing.
    pub(crate) fn binding_alone_would_reach(&self, check: &Check, root: &Path) -> bool {
        let Some(path) = check_path(check).filter(|_| is_file_check(check) && !matches!(check, Check::PathExists { .. })) else {
            return false;
        };
        let item = self.item();
        if model::checkout::binds_the_file(item, path) || truth(item, check, root).is_err() {
            return false;
        }
        let mut bound = item.clone();
        bound.bindings.push(Binding::Target { kind: TargetKind::Path, value: path.to_string() });
        try_check(&bound, root, &self.known).bites()
    }

    /// 's keep: at a write that leaves the rule's check exactly as it
    /// was, a check that holds but does not reach from the rule's bindings is
    /// kept, with the verdict undecided and the rebind named as its own step
    /// (or the room to make first, when that place is full). `None` for every
    /// other case: the trial goes on as before.
    pub(crate) fn kept_unreached(&mut self, check: &Check, tried: &Tried, root: &Path) -> Option<Decision> {
        let file_check = is_file_check(check) && !matches!(check, Check::PathExists { .. });
        if !matches!(self.mode, Mode::Write) || tried.reaches() || !file_check {
            return None;
        }
        let before = self.write.before?;
        if before.check.as_ref() != Some(check) {
            return None;
        }
        let path = check_path(check)?.to_string();
        let item = self.item();
        let mut bound = item.clone();
        bound.bindings.push(Binding::Target { kind: TargetKind::Path, value: path.clone() });
        if !try_check(&bound, root, &self.known).bites() {
            return None;
        }
        let kept = format!("its check ({}) is kept: it holds", describe(check, &item.bindings));
        let why = match self.full_file_place(check, root) {
            None => format!(
                "{kept}, but this rule's bindings never reach a write to {path}, and a text revise never clears a check. \
                 The rebind is a step of its own: mcp__thor__revise(id: \"{}\", targets: [<every target it has now>, \
                 {{\"kind\": \"path\", \"value\": \"{path}\"}}]) - the targets you give replace its targets, its moments \
                 stay; THOR then tries it as a rule",
                item.id
            ),
            // Making room is the agent's.
            Some(place) if place.honest_exit => format!(
                "{kept}, but this rule's bindings never reach a write to {path}, and a text revise never clears a check. {}",
                place.agent_line(&item.id)
            ),
            Some(_) => format!(
                "{kept}, but this rule's bindings never reach a write to {path}, and {path} is already full: every fact on it \
                 is a heavier rule whose check can refuse, so no fact there honestly gives way. Nothing more to do from a \
                 session: THOR's own open point holds it at the next evaluation start, its check kept"
            ),
        };
        self.unreached = Some(why.clone());
        self.receipt.insert(0, format!("teeth: undecided - {why}"));
        Some(Decision::Undecided { why })
    }

    /// Old contains stock that does not bite (Q24): no exemption, so A4
    /// answers exactly as it would have - with one line saying why the old
    /// check was not counted.
    pub(crate) fn not_old_stock(&mut self, why: String) -> Decision {
        self.receipt.push(format!("old contains check (Q24): not counted as a tooth despite A4 - {why}"));
        self.a4_refusal()
    }
}
