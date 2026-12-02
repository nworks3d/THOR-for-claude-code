use super::*;

// ------------------------------------------------ settlement
//
// THE ONE READER. The evaluation-filing gate, the Stop hook's teeth question
// and doctor all ask `settlement` whether a rule is settled - never a tag,
// never a reason, never a refusal on record, never a probe event. A rule is
// settled by its current verdict (a trial record whose fingerprint equals the
// head's), by being retracted or taken off the rule track, or - only while it
// holds - by a machine blocker, judged at READ time
// (`checkout::read_time_blocker`) the same way the retest judges it, so no
// reader ever demands a retest whose answer is "blocked" (F9). Severity plays
// no part: lowering it changes the fingerprint, so the rule is owed again
// (D8).

/// Why a maintenance verdict cannot be reached right now, on the machine's
/// side (K10) - nothing the agent can run settles it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// The rule's project has no usable registered working copy on this
    /// machine, and its check reads a file.
    NoWorkingCopy { project: String },
    /// A `contains` literal is missing from the registered working tree while
    /// the default branch's HEAD still has it.
    WorkingTreeDiffers { path: String },
    /// A file check needs a place the rule is not anchored to, the only way
    /// to name it (anchor the rule there) is refused because that place
    /// already holds the most facts a place ever shows, AND no fact there
    /// honestly gives way: every one is a heavier rule whose check can refuse
    /// A full place with an honest
    /// exit is the AGENT's to clear - fold, move or retract by THOR's rules -
    /// never the owner's (`FullPlace`).
    AnchorFull { path: String },
}

/// The subject of THOR's open point for rules with NO project whose check
/// reads a file - `Blocker::NoWorkingCopy { project: GLOBAL_RULES_SUBJECT }`
/// Such a rule
/// has no working copy THOR could try its check in, and giving it a project
/// would narrow a rule meant for every repository, so it is the machine's
/// blocker, never the agent's fix. "global" never names a project
/// (`normalize::normalize_project` folds it to none), so it cannot collide
/// with one.
pub const GLOBAL_RULES_SUBJECT: &str = "global";

/// The id of THOR's ONE open point for rules with no project held for lack
/// of a working copy: one for the whole store, never one per
/// evaluated project, so it counts once in the owner queue and against no
/// project's budget. It keeps the reserved prefix (only `eval-machine` writes
/// it), and the double hyphen keeps it apart from every project's own point:
/// a project's part of an id (`slug`) never starts with a hyphen.
pub const GLOBAL_RULES_POINT_ID: &str = "open-no-working-copy--global-rules";

impl Blocker {
    /// The blocker of a rule with no project whose check reads a file.
    pub fn global_rules() -> Self {
        Blocker::NoWorkingCopy { project: GLOBAL_RULES_SUBJECT.to_string() }
    }

    /// Whether this is `Blocker::global_rules`.
    pub fn is_global_rules(&self) -> bool {
        matches!(self, Blocker::NoWorkingCopy { project } if project == GLOBAL_RULES_SUBJECT)
    }

    /// The blocker's code, as THOR's open point carries it in its
    /// `blocker:` tag.
    pub fn code(&self) -> &'static str {
        match self {
            Blocker::NoWorkingCopy { .. } => "no-working-copy",
            Blocker::WorkingTreeDiffers { .. } => "working-tree-differs",
            Blocker::AnchorFull { .. } => "anchor-full",
        }
    }

    /// What the blocker is about - the subject of THOR's open point: the
    /// project for `NoWorkingCopy`, the file for `WorkingTreeDiffers`.
    pub fn subject(&self) -> &str {
        match self {
            Blocker::NoWorkingCopy { project } => project,
            Blocker::WorkingTreeDiffers { path } | Blocker::AnchorFull { path } => path,
        }
    }
}

impl std::fmt::Display for Blocker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Blocker::NoWorkingCopy { .. } if self.is_global_rules() => {
                write!(f, "a rule with no project - no working copy to try its file check in")
            }
            Blocker::NoWorkingCopy { project } => write!(f, "{project} - no registered working copy"),
            Blocker::WorkingTreeDiffers { path } => {
                write!(f, "{path} - the registered working tree lacks the literal the default branch still has")
            }
            Blocker::AnchorFull { path } => {
                write!(f, "{path} - the anchor this rule's check needs is full of heavier rules whose checks can refuse")
            }
        }
    }
}

/// How a rule is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// On the rule track, by its current verdict.
    Rule { proven: bool },
    /// On the note track, by its current verdict - a note keeping a pending
    /// check (K20) and a note by dispute (K22) included.
    Note { pending: Option<PendingWhy>, by_dispute: bool },
    /// Held by a machine blocker, only while it holds.
    Blocked(Blocker),
    /// Retracted: no longer live.
    Retracted,
    /// Its kind can no longer fire (archived, or moved to a Report).
    OffTheRuleTrack,
}

/// Whether a rule is settled, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settlement {
    Settled(Settled),
    /// Owed: `why` is what `current_verdict` says is missing.
    Owed { why: String },
}

impl Settlement {
    pub fn is_owed(&self) -> bool {
        matches!(self, Settlement::Owed { .. })
    }
}

/// Whether rule `id` is settled - the one reader (see this section's banner).
///
/// `start: None` judges it right now: a blocker is read at READ time
/// (`checkout::read_time_blocker`). That is what doctor and the Stop hook's
/// backlog burn ask, outside any evaluation.
///
/// `start: Some(evaluation)` judges it for that evaluation: what
/// holds a rule is what THOR's machine pass found AT THE START, written in the
/// start record (`Frozen::machine`), never the state of a folder at filing
/// time:
/// - a rule the pass found BLOCKED is settled by that blocker for this
///   evaluation - the machine's open point holds it, not the agent;
/// - a rule the pass handed to the agent (the frozen batch or the A4 list)
///   is settled only by a verdict written AFTER the start, by being retracted
///   or taken off the rule track, or - for a contains check whose literal was
///   gone - by the literal being back in the registered working copy. A
///   blocker that appears later settles nothing here: it did not hold at the
///   start, so the rule was this evaluation's to decide;
/// - any other rule is read by its current verdict alone, with no blocker.
pub fn settlement(store: &EventStore, id: &str, start: Option<&EvaluationStart>) -> Settlement {
    match start {
        None => settlement_now(store, id),
        Some(start) => settlement_at(store, id, start),
    }
}

/// `settlement` for one evaluation (see its doc comment).
pub(super) fn settlement_at(store: &EventStore, id: &str, start: &EvaluationStart) -> Settlement {
    let read = verdict_and_record(store, id);
    if read.retracted {
        return Settlement::Settled(Settled::Retracted);
    }
    let Some(item) = read.head else {
        let why = match read.verdict {
            CurrentVerdict::Undecided { why } => why,
            _ => format!("'{id}' does not read as an item"),
        };
        return Settlement::Owed { why };
    };
    if !item.kind.can_fire() {
        return Settlement::Settled(Settled::OffTheRuleTrack);
    }
    let found = start.frozen.machine.as_ref().and_then(|m| m.items.iter().find(|i| i.id == id));
    let handed_to_agent = found.is_some_and(|i| matches!(i.outcome, MachineOutcome::NeedsAgent | MachineOutcome::A4Only));
    let by_verdict = |verdict: CurrentVerdict, record: Option<TrialRecord>| match verdict {
        CurrentVerdict::RuleProven => Some(Settled::Rule { proven: true }),
        CurrentVerdict::RuleWired => Some(Settled::Rule { proven: false }),
        CurrentVerdict::Note => {
            let fields = record.as_ref().map(TrialRecord::fields);
            Some(Settled::Note {
                pending: fields.and_then(|f| f.pending.as_ref().map(|p| p.why)),
                by_dispute: fields
                    .is_some_and(|f| !f.disputes.legitimate_calls.is_empty() || !f.disputes.may_change.is_empty()),
            })
        }
        CurrentVerdict::Undecided { .. } => None,
    };
    let undecided_why = match &read.verdict {
        CurrentVerdict::Undecided { why } => Some(why.clone()),
        _ => None,
    };
    match by_verdict(read.verdict, read.record) {
        Some(settled) if !handed_to_agent => Settlement::Settled(settled),
        Some(settled) => {
            // Handed to the agent at the start while it carried a verdict: a
            // rule-track contains check THOR tried again and found false. A
            // verdict written since the start settles it; so does the literal
            // being back where the check reads it.
            let holds_again = matches!(&item.check, Some(Check::Contains { .. }))
                && crate::checkout::registered_checkout(store, item.project.as_deref())
                    .is_ok_and(|root| item.check.as_ref().is_some_and(|c| crate::check::run(c, &root) == crate::check::Outcome::Holds));
            if verdict_written_after(store, id, start.seq) || holds_again {
                Settlement::Settled(settled)
            } else {
                Settlement::Owed { why: found.map(|i| i.detail.clone()).unwrap_or_default() }
            }
        }
        None => match found {
            Some(MachineItem { outcome: MachineOutcome::Blocked, blocker: Some(blocker), .. }) => {
                Settlement::Settled(Settled::Blocked(blocker.to_blocker()))
            }
            Some(found) if handed_to_agent => Settlement::Owed { why: found.detail.clone() },
            _ => Settlement::Owed { why: undecided_why.unwrap_or_default() },
        },
    }
}

/// `settlement` right now, with a blocker read at read time.
pub(super) fn settlement_now(store: &EventStore, id: &str) -> Settlement {
    let read = verdict_and_record(store, id);
    if read.retracted {
        return Settlement::Settled(Settled::Retracted);
    }
    let Some(item) = read.head else {
        let why = match read.verdict {
            CurrentVerdict::Undecided { why } => why,
            _ => format!("'{id}' does not read as an item"),
        };
        return Settlement::Owed { why };
    };
    if !item.kind.can_fire() {
        return Settlement::Settled(Settled::OffTheRuleTrack);
    }
    match (read.verdict, read.record) {
        (CurrentVerdict::RuleProven, _) => Settlement::Settled(Settled::Rule { proven: true }),
        (CurrentVerdict::RuleWired, _) => Settlement::Settled(Settled::Rule { proven: false }),
        (CurrentVerdict::Note, record) => {
            let fields = record.as_ref().map(TrialRecord::fields);
            Settlement::Settled(Settled::Note {
                pending: fields.and_then(|f| f.pending.as_ref().map(|p| p.why)),
                by_dispute: fields
                    .is_some_and(|f| !f.disputes.legitimate_calls.is_empty() || !f.disputes.may_change.is_empty()),
            })
        }
        (CurrentVerdict::Undecided { why }, _) => match crate::checkout::read_time_blocker(store, &item) {
            Some(blocker) => Settlement::Settled(Settled::Blocked(blocker)),
            None => Settlement::Owed { why },
        },
    }
}
