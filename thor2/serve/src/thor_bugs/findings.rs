use super::*;

/// Which of THOR's own signals a candidate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Signal {
    FilingSkew,
    FilingMismatch,
    FilingGate,
    HookLaunch,
    HookPanic,
    FalseBlockPattern,
    Sweep,
    SeedRefused,
    StartNoteCut,
    DoctorRoutine,
    TranscriptCopies,
}

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::FilingSkew => "filing-skew",
            Signal::FilingMismatch => "filing-mismatch",
            Signal::FilingGate => "filing-gate",
            Signal::HookLaunch => "hook-launch",
            Signal::HookPanic => "hook-panic",
            Signal::FalseBlockPattern => "false-block-pattern",
            Signal::Sweep => "sweep",
            Signal::SeedRefused => "seed-refused",
            Signal::StartNoteCut => "start-note-cut",
            Signal::DoctorRoutine => "doctor-routine",
            Signal::TranscriptCopies => "transcript-copies",
        }
    }
}

/// What a detector saw, before it has a status. `key` is what makes two
/// sightings the same bug; it never holds a path, a name or a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub signal: Signal,
    pub key: String,
    /// A short issue title.
    pub title: String,
    pub summary: String,
    pub why_thor: String,
    pub evidence: Vec<String>,
    pub expected: String,
    pub actual: String,
    pub fix_area: String,
}

impl Finding {
    /// The stable name of this bug: the signal and a hash of its key. The
    /// same bug seen again - another session, another day - has the same one.
    pub fn fingerprint(&self) -> String {
        let hash = thor_core::event_store::hash_event("thor-bug-fingerprint-v1", &format!("{}|{}", self.signal.as_str(), self.key));
        format!("{}-{}", self.signal.as_str(), &hash[..8])
    }

    pub(crate) fn capped(mut self) -> Self {
        self.evidence.truncate(EVIDENCE_LINES);
        for line in &mut self.evidence {
            if line.chars().count() > EVIDENCE_LINE_CHARS {
                *line = format!("{}...", line.chars().take(EVIDENCE_LINE_CHARS).collect::<String>());
            }
        }
        self
    }
}

/// A finished evaluation report that did not count, from the validator's
/// reason (`eval_filing::judge`). `None` for every reason that is the agent's
/// or the machine's and not THOR's: not attested, void, a missing transcript,
/// a write outside the tools, a drifted transcript.
pub fn filing_finding(why: &str) -> Option<Finding> {
    if why.starts_with(SKEW_WHY) {
        let theirs = between(why, "rendered by format ", ", this checker reads format ").unwrap_or("?").to_string();
        let ours = why.split("this checker reads format ").nth(1).and_then(|r| r.split(' ').next()).unwrap_or("?").to_string();
        return Some(Finding {
            signal: Signal::FilingSkew,
            title: "Evaluation report refused: tool server and checker render different formats".to_string(),
            key: format!("{theirs}>{ours}"),
            summary: format!(
                "A finished evaluation report was refused because the tool server rendered its machine section in \
                 format {theirs} while the checker reads format {ours}."
            ),
            why_thor: "Both programs are THOR's own and ship together; neither an agent nor a user's rule can change a \
                       renderer format. Either the write-time check that refuses such a filing before it is written did \
                       not run, or the install left the two programs at different builds."
                .to_string(),
            evidence: vec![
                "the validator's record says the report does not count, with the version-skew reason".to_string(),
                format!("tool server format: {theirs}; checker format: {ours}"),
            ],
            expected: "After an upgrade a filing either counts, or is refused before it is written with the instruction \
                       to restart Claude."
                .to_string(),
            actual: "The report was written, and refused only at the next end of turn, so the evaluation was lost.".to_string(),
            fix_area: "eval_filing::checker_skew_refusal in serve, and the installer's step that replaces the tool server".to_string(),
        });
    }
    if why.contains("its machine section is not the one THOR derives from the log") {
        return Some(Finding {
            signal: Signal::FilingMismatch,
            title: "Evaluation report refused: machine section differs although the format is the same".to_string(),
            key: format!("mismatch-rev{}", model::gate::MACHINE_RENDERER_REV),
            summary: "A finished evaluation report was refused because its machine section differs from the one the \
                      checker derives from the log, although both use the same format."
                .to_string(),
            why_thor: "The machine section is written by THOR from the log, not typed by the agent. With the same format \
                       on both sides, a difference means the renderer is not deterministic, or the log the checker replays \
                       is not the log the writer read. The checker's reason also covers a hand edit, so confirm in the log \
                       that nobody edited the section before reporting."
                .to_string(),
            evidence: vec![
                "the validator's record says the machine section is not the derived one".to_string(),
                format!("renderer format on both sides: {}", model::gate::MACHINE_RENDERER_REV),
            ],
            expected: "The same log renders to the same machine section, byte for byte, in the tool server and in the checker."
                .to_string(),
            actual: "The two renderings differed and the report did not count.".to_string(),
            fix_area: "model::store::render_machine_section and the truncated_copy replay in serve::eval_filing".to_string(),
        });
    }
    if why.starts_with("the filing gate, run again on the log as it stood") {
        return Some(Finding {
            signal: Signal::FilingGate,
            title: "Evaluation report refused at the Stop by a gate that accepted it at write time".to_string(),
            key: "gate-rerun".to_string(),
            summary: "The filing gate, run again at the end of the turn, refused a report the write-time gate had accepted."
                .to_string(),
            why_thor: "The same gate ran twice on the same log and gave two answers, so one of the two paths differs from \
                       the other; that is not something the agent's text decides."
                .to_string(),
            evidence: vec!["the validator's record says the re-run of the filing gate refused the report".to_string()],
            expected: "The write-time gate and the Stop-time re-run agree.".to_string(),
            actual: "The write was accepted and then judged not to count.".to_string(),
            fix_area: "model::store::evaluation_filing_refusal and its two callers (mcp write, serve::eval_filing)".to_string(),
        });
    }
    if why.contains("holds two different tool calls under") {
        return Some(Finding {
            signal: Signal::TranscriptCopies,
            title: "Evaluation report refused: two copies of one tool call in the transcript differ".to_string(),
            key: "two-copies".to_string(),
            summary: "A finished evaluation report was refused because the session's transcript holds two different \
                      tool calls under the one id of the filing call."
                .to_string(),
            why_thor: "Only Claude Code writes a tool call into the transcript, and an id belongs to one call, so two \
                       copies that differ mean Claude Code now writes the copy in a form THOR does not read as the same \
                       call (seen 2026-11-21: lists written as JSON text). The agent cannot cause it."
                .to_string(),
            evidence: vec!["the validator's record says the transcript holds two different tool calls under the filing's id".to_string()],
            expected: "Every copy Claude Code writes of one call counts as that one call.".to_string(),
            actual: "The report was written, and refused at the next end of turn, so the evaluation was lost.".to_string(),
            fix_area: "serve::attest scalars_as_text, text_as_scalars and found_of".to_string(),
        });
    }
    None
}

pub(crate) fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let start = text.find(from)? + from.len();
    let end = text[start..].find(to)? + start;
    Some(&text[start..end])
}

/// A hook launch failure that was not the machine going to sleep.
pub fn hook_launch_finding(event: &str, exit_code: i64) -> Finding {
    let cause = crate::hook_faults::cause_in_words(exit_code, "");
    Finding {
        signal: Signal::HookLaunch,
        title: format!("Hook launch failure: {event} hook, exit code {exit_code}"),
        key: format!("{event}:{exit_code}"),
        summary: format!("Claude Code could not start THOR's {event} hook (exit code {exit_code})."),
        why_thor: "No other program's hook failed at the same moment, so the machine was not suspending; the failing \
                   program is THOR's own hook command."
            .to_string(),
        evidence: vec![
            format!("hook event: {event}; exit code: {exit_code}"),
            format!("what that code usually means: {cause}"),
        ],
        expected: "The hook starts and answers.".to_string(),
        actual: "Claude Code reported a launch failure and carried on without THOR, so the memory was silent.".to_string(),
        fix_area: "the command the installer writes for the hook (ops::install::standard_hooks) and how the programs are packaged"
            .to_string(),
    }
}

/// A panic inside a hook: always THOR's.
pub fn hook_panic_finding(event: &str, location: &str) -> Finding {
    Finding {
        signal: Signal::HookPanic,
        title: format!("Hook panic at {location}"),
        key: location.to_string(),
        summary: format!("THOR's {event} hook panicked at {location} and said nothing."),
        why_thor: "A panic is a defect in the program by definition; the hook fails open and silent, so nothing else ever \
                   reports it."
            .to_string(),
        evidence: vec![format!("hook event: {event}"), format!("source location: {location}")],
        expected: "The hook answers, or stays silent on purpose.".to_string(),
        actual: "The hook failed internally after starting and wrote nothing.".to_string(),
        fix_area: location.to_string(),
    }
}

/// Several unrelated rules loosened after refusing the same kind of call.
pub fn false_block_pattern_finding(command_word: &str, rules: usize, blocks: usize) -> Finding {
    Finding {
        signal: Signal::FalseBlockPattern,
        title: format!("Several rules loosened after refusing '{command_word}' calls"),
        key: command_word.to_string(),
        summary: format!(
            "{rules} different rules were weakened or retracted soon after refusing calls that start with '{command_word}'."
        ),
        why_thor: "When unrelated rules are loosened after refusing the same kind of call, the common factor is the engine \
                   that decided to refuse, not any one rule's wording."
            .to_string(),
        evidence: vec![format!("{blocks} refusals of calls starting with '{command_word}', each followed by a weakening or retract by someone other than THOR")],
        expected: "A rule refuses the call it forbids and lets the ordinary calls of the same program through.".to_string(),
        actual: "Ordinary calls were refused, and the rules were then loosened by hand.".to_string(),
        fix_area: "serve::guard_verdict and serve::shell (how a command is split and matched), and the trial in serve::teeth and serve::legit"
            .to_string(),
    }
}

/// What a sweep over real calls found about one engine class. The sweep that
/// replays real calls against rules calls `sweep_finding` and then `add`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepHit {
    /// The engine behaviour, without a rule id: "tool pseudo-segments", "Monitor loops", ...
    pub engine_class: String,
    pub refused: usize,
    pub of_calls: usize,
    /// The SHAPE of one refused call (a command word and its flags), no paths.
    pub example_shape: String,
}

pub fn sweep_finding(hit: &SweepHit) -> Finding {
    Finding {
        signal: Signal::Sweep,
        title: format!("Guard refuses ordinary calls: {}", hit.engine_class),
        key: hit.engine_class.clone(),
        summary: format!("A replay of real calls found the guard refusing ordinary ones ({}).", hit.engine_class),
        why_thor: "The sweep replays real calls against every rule that can refuse; a class of calls refused across \
                   several rules points at the engine's reading of the call, not at one rule."
            .to_string(),
        evidence: vec![
            format!("engine class: {}", hit.engine_class),
            format!("{} of {} replayed calls were refused", hit.refused, hit.of_calls),
            format!("shape of one refused call: {}", hit.example_shape),
        ],
        expected: "Calls that do not do what a rule forbids pass.".to_string(),
        actual: "They were refused in the replay.".to_string(),
        fix_area: format!("the guard's handling of: {}", hit.engine_class),
    }
}

/// The write gate refused one of THOR's own starting notes.
pub fn seed_refused_finding(note_id: &str, refusal: &str) -> Finding {
    let first: String = refusal.lines().next().unwrap_or("").chars().take(200).collect();
    Finding {
        signal: Signal::SeedRefused,
        title: format!("Write gate refuses THOR's own starting note '{note_id}'"),
        key: note_id.to_string(),
        summary: format!("The write gate refused THOR's own starting note '{note_id}' at install."),
        why_thor: "The starting notes ship with THOR and are written by the installer; a user cannot have caused their \
                   refusal, so the note and the gate disagree."
            .to_string(),
        evidence: vec![format!("starting note: {note_id}"), format!("the gate's first line: {first}")],
        expected: "Every starting note passes the gate it ships with.".to_string(),
        actual: "The note was refused and is missing from a new memory.".to_string(),
        fix_area: "ops::install::working_contract against model::gate".to_string(),
    }
}

/// A start note that had to leave out items that need action.
pub fn start_note_cut_finding(lists: &[&str]) -> Finding {
    let names = lists.join(", ");
    Finding {
        signal: Signal::StartNoteCut,
        title: format!("Start note cuts items that need action: {names}"),
        key: names.clone(),
        summary: format!("The evaluation start note had to leave out items of: {names}."),
        why_thor: "The size budget and the order in which lists are given up are THOR's; items that need action were held \
                   back, so the evaluation cannot be completed from the note alone."
            .to_string(),
        evidence: vec![
            format!("lists with items not shown: {names}"),
            "the note says how many are held back and where the whole note is".to_string(),
        ],
        expected: "Every item that needs action is in the note the agent is shown.".to_string(),
        actual: "The note was cut to fit the size Claude Code shows whole.".to_string(),
        fix_area: "serve::eval_session::START_NOTE_BUDGET and Caps::shrink".to_string(),
    }
}

/// A doctor line the installed routine does not mention.
pub fn doctor_routine_finding(label: &str) -> Finding {
    Finding {
        signal: Signal::DoctorRoutine,
        title: format!("doctor line '{label}:' is not described in the evaluation routine"),
        key: label.to_string(),
        summary: format!("doctor prints a line labelled '{label}:' that the installed evaluation routine never mentions."),
        why_thor: "Doctor and the routine are written together and ship together; the routine is what tells the agent what \
                   each doctor line means and what to do about it, so a line it does not know is read wrongly or skipped."
            .to_string(),
        evidence: vec![format!("doctor line label: {label}"), "the installed routine text does not contain the label".to_string()],
        expected: "Every line doctor --eval prints is described in the routine.".to_string(),
        actual: "The routine is silent about it.".to_string(),
        fix_area: "ops::health::eval_report against thor2/eval-command.example.md".to_string(),
    }
}

/// The labels of the `lines` (the text before the first colon of an unindented
/// line) that `routine` never mentions. Case does not matter. A line without
/// a short label (no colon within 40 characters) has none to check.
pub fn routine_gaps(routine: &str, lines: &[String]) -> Vec<String> {
    let routine = routine.to_ascii_lowercase();
    let mut gaps: Vec<String> = Vec::new();
    for line in lines {
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let Some((label, _)) = line.split_once(':') else { continue };
        let label = label.trim().to_ascii_lowercase();
        let plain = !label.is_empty()
            && label.len() <= 40
            && label.chars().all(|c| c.is_ascii_lowercase() || c == ' ' || c == '-' || c == '(' || c == ')' || c.is_ascii_digit());
        if plain && !routine.contains(&label) && !gaps.contains(&label) {
            gaps.push(label);
        }
    }
    gaps
}

// ------------------------------------------------------------------- the book
