//! The state of one trial, its small helpers, and the entry point `trial`.

use super::*;

// ------------------------------------------------------------- the trial

pub(crate) enum Mode {
    Write,
    Retest,
}

/// The decision a trial reached, before it is shaped into a `Trial` or a
/// retest outcome.
pub(crate) enum Decision {
    Rule { proven: bool },
    Note { pending: Option<PendingCheck>, by_dispute: bool, dropped: Option<String> },
    Undecided { why: String },
    Refuse { code: RefuseCode, message: String, retest: RetestAs },
}

/// What a refusal is at a retest.
pub(crate) enum RetestAs {
    NeedsAgent,
    Blocked(Blocker),
}

pub(crate) struct Work<'a> {
    pub(crate) env: &'a Env<'a>,
    /// The other projects the real store holds (`known_projects`).
    pub(crate) known: Vec<String>,
    pub(crate) write: &'a Write<'a>,
    pub(crate) root: &'a Result<PathBuf, RootProblem>,
    pub(crate) session: &'a SessionCtx,
    pub(crate) corpus: &'a Corpus,
    pub(crate) disputes: &'a Disputes,
    pub(crate) history: &'a [TrialHistory],
    pub(crate) mode: Mode,
    // what the trial learned, for the record
    pub(crate) attempts: Vec<TrialAttempt>,
    pub(crate) corpus_summary: TrialCorpus,
    pub(crate) clean_failed: Vec<String>,
    pub(crate) evidence: Vec<TrialEvidence>,
    pub(crate) uncommitted: bool,
    pub(crate) file_blob: Option<String>,
    pub(crate) used_disputes: TrialDisputes,
    pub(crate) accepted: Vec<String>,
    pub(crate) receipt: Vec<String>,
    pub(crate) forcing_words: Vec<String>,
    /// At a retest: the rule's check is old contains stock (Q24), so A4 waits
    /// for the trial - `Some` only then.
    pub(crate) old_stock: Option<OldContainsStock>,
    /// The old contains check bit: the record carries `old_stock`.
    pub(crate) old_stock_granted: bool,
    /// At a retest that A4 refuses: the check itself bites - it holds and the
    /// hook's pipeline refuses its forbidden form and lets every clean form
    /// through - so ONLY the naming is missing (K23).
    pub(crate) a4_only: bool,
    /// At a write: the check was KEPT although the rule's bindings never
    /// reach a write to its file - what is still missing, recorded
    /// so the verdict stays undecided (`TrialFields::unreached`).
    pub(crate) unreached: Option<String>,
}

pub(crate) fn attempts_of(tried: &Tried, what: &str) -> Vec<TrialAttempt> {
    let via = |c: &Call| c.tool.clone();
    let mut out: Vec<TrialAttempt> = tried
        .forbidden
        .iter()
        .chain(tried.clean.iter())
        .map(|(c, r)| TrialAttempt {
            form: format!("{what}: {}", c.shown),
            via: via(c),
            outcome: if *r { AttemptOutcome::Refused } else { AttemptOutcome::LetThrough },
        })
        .collect();
    if let Some(why) = &tried.none {
        out.push(TrialAttempt { form: format!("{what}: nothing could be built - {why}"), via: "none".to_string(), outcome: AttemptOutcome::LetThrough });
    }
    out
}

pub(crate) fn same_project(a: Option<&str>, b: Option<&str>) -> bool {
    let a = model::normalize::normalize_project(a);
    a.is_some() && a == model::normalize::normalize_project(b)
}

/// True when the rule's text or falsifier names `rel` (the whole relative path
/// or its file name, either slash form, case-insensitive).
pub(crate) fn text_names_file(item: &Item, rel: &str) -> bool {
    let rel = rel.replace('\\', "/").to_lowercase();
    let base = rel.rsplit('/').next().unwrap_or(&rel).to_string();
    let hay = format!("{} {}", item.text, item.falsifier.as_deref().unwrap_or("")).replace('\\', "/").to_lowercase();
    hay.contains(&rel) || (!base.is_empty() && hay.contains(&base))
}

/// Why a `contains` check is hollow when its literal sits ONLY in comments of
/// its file (`model::check::literal_only_in_comments`), as one sentence a
/// reply can carry; `None` for any other check, or a literal that is also in
/// code, or a file that cannot be read.
///
/// Used at a WRITE (a writer's own check, and a tooth built from the text) and
/// at a retest of a rule with no check (so a listed tooth is one the write gate
/// accepts), never against a check a rule already carries: a rule already on
/// the rule track is never demoted by this. Such a tooth guards nothing the rule is about - the
/// behaviour can move or go while the remark stays - and it refuses a harmless
/// comment cleanup. A rule that really is about comment text keeps a check by
/// pointing it at a documentation file (a Markdown file is never read as
/// comments) or at a literal that also occurs in code.
pub(crate) fn comment_only_contains(check: &Check, root: &Path) -> Option<String> {
    let Check::Contains { path, literal } = check else { return None };
    let file = target_file(root, path, |c| c.contains(literal.as_str())).ok()?;
    if !model::check::literal_only_in_comments(&file.content, &file.rel, literal) {
        return None;
    }
    Some(format!(
        "'{}' sits only in comments of {} (usage and help text counts as a comment), so it guards no behaviour the rule is about and would refuse a harmless \
         comment cleanup. If the comment text itself is what the rule is about, point the check at a documentation \
         file (a Markdown file is never read as comments) or at a literal that also occurs in code",
        gate::shown_literal(literal),
        file.rel
    ))
}

/// Whether a file check holds in `root`: `Ok(())`, `Err(Ok(what))` when it is
/// false (with what is missing or present), `Err(Err(why))` when the file
/// cannot be read.
pub(crate) fn truth(item: &Item, check: &Check, root: &Path) -> Result<(), Result<String, String>> {
    let Some(path) = check_path(check) else { return Ok(()) };
    if !root.join(path).exists() {
        return Err(Ok(format!("{path} does not exist")));
    }
    // A rule with no project and an absolute path is tried directly.
    let outcome = if model::checkout::absolute_path_check_without_project(item).is_some() {
        model::check::run_absolute(check)
    } else {
        model::check::run(check, root)
    };
    match outcome {
        model::check::Outcome::Holds => Ok(()),
        model::check::Outcome::Fails => Err(Ok(match check {
            Check::Contains { literal, .. } => format!("{path} does not contain '{}'", gate::shown_literal(literal)),
            Check::Absent { literal, .. } => format!("{path} already contains '{}'", gate::shown_literal(literal)),
            Check::AbsentAll { literals, .. } => format!(
                "{path} already contains one of {}",
                literals.iter().map(|l| format!("'{}'", gate::shown_literal(l))).collect::<Vec<_>>().join(", ")
            ),
            _ => format!("{path} does not exist"),
        })),
        model::check::Outcome::CannotRun => Err(Err(format!("{path} cannot be read as text"))),
    }
}

/// The receipt's line for old contains stock counted as a tooth (Q24): the
/// guarded fragment, and what the reader does with it.
pub(crate) fn old_stock_line(mark: &OldContainsStock) -> String {
    format!(
        "old contains check (Q24): counted as a tooth although the text does not name its literal - {}. Judge whether \
         that fragment guards this rule's subject: if it does, name it in the text; if it does not, clear the check \
         with a because. A revise of the check, text or anchors ends this exemption, and A4 applies from then on",
        mark.describe()
    )
}

pub(crate) fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// `'a'`, `'a' and 'b'`, `'a', 'b' and 'c'`.
pub(crate) fn and_join(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Why a check THOR tried did not reach the forbidden form, in the words
/// that name the fix.
pub(crate) fn no_reach_why(check: &Check) -> String {
    match check {
        // What the hook really does
        // serve/tests/contains_check_reach.rs): the check guards writes to its
        // OWN path, and it is looked at only for a rule that carries some file
        // or folder anchor - any one, it need not be {path}.
        Check::Contains { path, .. } => format!(
            "a contains check guards writes to {path} only for a rule that carries a file or folder anchor (a path or dir binding - any one; a rule bound Always or to a command is never looked at for a write) - bind it to {path}"
        ),
        Check::Absent { path, .. } | Check::AbsentAll { path, .. } => {
            format!("this rule's bindings never reach a write to {path} - bind it to {path}")
        }
        Check::PathExists { path } => format!(
            "a path_exists check refuses a write only on an irreversible rule anchored to exactly {path}"
        ),
        _ => "this rule's anchor never reaches the call".to_string(),
    }
}

/// THOR's trial of one write (see this module's doc comment). `root` is the
/// item's registered checkout (`project::registered_checkout`); `reality`
/// is not a parameter of its own - field evidence is read from `env.store`
/// (`attest::field_refusals`) for a check that is not changing.
pub fn trial(
    env: &Env<'_>,
    write: &Write<'_>,
    root: &Result<PathBuf, RootProblem>,
    session: &SessionCtx,
    corpus: &Corpus,
    disputes: &Disputes,
    history: &[TrialHistory],
) -> Trial {
    let mut work = new_work(env, write, root, session, corpus, disputes, history, Mode::Write);
    let decision = work.decide();
    finish(work, decision)
}

// Each argument is a different input of one operation, passed as they are by its one call site; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn new_work<'a>(
    env: &'a Env<'a>,
    write: &'a Write<'a>,
    root: &'a Result<PathBuf, RootProblem>,
    session: &'a SessionCtx,
    corpus: &'a Corpus,
    disputes: &'a Disputes,
    history: &'a [TrialHistory],
    mode: Mode,
) -> Work<'a> {
    Work {
        known: known_projects(env.store),
        env,
        write,
        root,
        session,
        corpus,
        disputes,
        history,
        mode,
        attempts: Vec::new(),
        corpus_summary: TrialCorpus { reached: 0, whole_hits: 0, cut: 0, stopped_forcing: Vec::new() },
        clean_failed: Vec::new(),
        evidence: Vec::new(),
        uncommitted: false,
        file_blob: None,
        used_disputes: TrialDisputes { legitimate_calls: Vec::new(), may_change: Vec::new() },
        accepted: Vec::new(),
        receipt: Vec::new(),
        forcing_words: Vec::new(),
        old_stock: None,
        old_stock_granted: false,
        a4_only: false,
        unreached: None,
    }
}

fn finish(work: Work<'_>, decision: Decision) -> Trial {
    let item = work.item();
    match decision {
        Decision::Rule { proven } => {
            let verdict = if proven { RecordedVerdict::RuleProven } else { RecordedVerdict::RuleWired };
            let record = work.record(item, verdict, None);
            Trial { outcome: Outcome::Rule { proven }, check: item.check.clone(), receipt: work.receipt, record: Some(record), forcing: vec![] }
        }
        Decision::Undecided { why } => {
            let record = work.record(item, RecordedVerdict::RuleWired, None);
            Trial { outcome: Outcome::Undecided { why }, check: item.check.clone(), receipt: work.receipt, record: Some(record), forcing: vec![] }
        }
        Decision::Note { pending, by_dispute, .. } => {
            let mut stored = item.clone();
            stored.check = None;
            let record = work.record(&stored, RecordedVerdict::Note, pending.clone());
            Trial { outcome: Outcome::Note { pending, by_dispute }, check: None, receipt: work.receipt, record: Some(record), forcing: vec![] }
        }
        Decision::Refuse { code, message, .. } => Trial {
            outcome: Outcome::Refuse { code, message },
            check: None,
            receipt: work.receipt,
            record: None,
            forcing: work.forcing_words,
        },
    }
}

/// How many real calls that "do not count" a reply names before it says "and N more".
pub(crate) const MAX_NOT_COUNTING_NAMED: usize = 3;

/// The item as a trial stores it: its check as the trial decided, and its
/// `teeth:` tags replaced by the one the verdict implies. `None` for a
/// refusal.
pub fn stored_item(item: &Item, trial: &Trial) -> Option<Item> {
    let tag = match &trial.outcome {
        Outcome::Rule { proven: true } => Some(model::store::TEETH_PROVEN_TAG),
        Outcome::Rule { proven: false } => Some(model::store::TEETH_WIRED_TAG),
        Outcome::Note { .. } => Some(model::store::TEETH_NOTE_TAG),
        Outcome::Undecided { .. } => None,
        Outcome::Refuse { .. } => return None,
    };
    let mut out = item.clone();
    out.check = trial.check.clone();
    out.tags.retain(|t| !t.starts_with(model::store::TEETH_TAG_PREFIX));
    if let Some(tag) = tag {
        out.tags.push(tag.to_string());
    }
    Some(out)
}
