use super::*;

/// The longest refused call a line shows, in characters. The log keeps the whole call (secrets blanked);
/// 120 cut an ssh call before the part that shows whether the refusal was right.
pub(super) const REFUSED_CALL_SHOWN: usize = 800;

/// How many probable false blocks the machine section, the start note and
/// doctor name before they say how many more there are.
pub const FALSE_BLOCKS_LISTED: usize = 8;

/// The call a `gate_refused` event refused: the `target` of its body (the log
/// redacted it when it was written, `serve::deliver::redact_secrets`), a
/// secret shape masked once more, flattened to one plain line and cut to
/// `REFUSED_CALL_SHOWN` characters. `None` when the body names no call.
pub fn refused_call_excerpt(event: &Event) -> Option<String> {
    let body = serde_json::from_str::<serde_json::Value>(&event.body).ok()?;
    let target = body.get("target")?.as_str()?;
    let mut masked = String::new();
    let mut from = 0;
    for found in crate::secrets::find(target) {
        masked.push_str(&target[from..found.start]);
        masked.push_str("[redacted]");
        from = found.end;
    }
    masked.push_str(&target[from..]);
    let flat = plain_to(&masked, usize::MAX);
    if flat.is_empty() {
        return None;
    }
    Some(if flat.chars().count() > REFUSED_CALL_SHOWN {
        format!("{}...", flat.chars().take(REFUSED_CALL_SHOWN).collect::<String>())
    } else {
        flat
    })
}

/// A string as a call writes it: JSON, with every character outside plain
/// ASCII named by its escape, so a rule about a dash survives a plain-text
/// reply.
pub fn ascii_json(text: &str) -> String {
    let mut out = String::new();
    for c in serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string()).chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// A check as the `check_*` arguments of a remember or revise call.
pub(super) fn check_arguments(check: &Check) -> String {
    let list = |literals: &[String]| literals.iter().map(|l| ascii_json(l)).collect::<Vec<_>>().join(", ");
    match check {
        Check::PathExists { path } => format!("check_kind: \"path_exists\", check_path: {}", ascii_json(path)),
        Check::Contains { path, literal } => {
            format!("check_kind: \"contains\", check_path: {}, check_literal: {}", ascii_json(path), ascii_json(literal))
        }
        Check::Absent { path, literal } => {
            format!("check_kind: \"absent\", check_path: {}, check_literal: {}", ascii_json(path), ascii_json(literal))
        }
        Check::AbsentAll { path, literals } => {
            format!("check_kind: \"absent_all\", check_path: {}, check_literals: [{}]", ascii_json(path), list(literals))
        }
        Check::Forbidden { literals } => format!("check_kind: \"forbidden\", check_literals: [{}]", list(literals)),
        Check::Requires { when, required, exempt } => {
            let mut all = vec![when.clone()];
            all.extend(required.iter().cloned());
            let mut call = format!("check_kind: \"requires\", check_literals: [{}]", list(&all));
            if !exempt.is_empty() {
                call.push_str(&format!(", check_exempt: [{}]", list(exempt)));
            }
            call
        }
    }
}

/// Bindings as the `moments`, `targets` and `always` arguments of a call.
pub fn binding_arguments(bindings: &[Binding]) -> String {
    let moments: Vec<String> = bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Moment(action) => Some(ascii_json(action.as_str())),
            _ => None,
        })
        .collect();
    let targets: Vec<String> = bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind, value } => {
                let kind = serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                Some(format!("{{kind: {}, value: {}}}", ascii_json(&kind), ascii_json(value)))
            }
            _ => None,
        })
        .collect();
    let always = bindings.iter().any(|b| matches!(b, Binding::Always));
    format!("moments: [{}], targets: [{}], always: {always}", moments.join(", "), targets.join(", "))
}

/// The call that puts a rule back the way it stood when it refused: a revise
/// naming only what differs from the rule as it reads now, or - for a rule
/// that is retracted - a remember of the whole rule under a NEW id (the old id
/// stays a clean record of the retraction and the `restored-from` tag traces
/// the restore; a remember on the old id would also work and continue its life). A
/// weakening that was a mistake takes this and a reason.
pub(super) fn restore_call(id: &str, then: &Item, now: Option<&Item>) -> String {
    let because = "because: \"<why the weakening was a mistake - at least 20 characters>\"";
    let Some(now) = now else {
        let mut args = vec![
            format!("id: {}", ascii_json(&format!("{id}-restored"))),
            format!("kind: {}", ascii_json(&serde_json::to_value(then.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "rule".to_string()))),
            format!("text: {}", ascii_json(&then.text)),
        ];
        if then.severity.is_some() {
            args.push(format!("severity: {}", ascii_json(severity_name(then.severity))));
        }
        if let Some(project) = &then.project {
            args.push(format!("project: {}", ascii_json(project)));
        }
        if let Some(falsifier) = &then.falsifier {
            args.push(format!("falsifier: {}", ascii_json(falsifier)));
        }
        args.push(format!("tags: [{}]", ascii_json(&format!("restored-from:{id}"))));
        args.push(binding_arguments(&then.bindings));
        if let Some(check) = &then.check {
            args.push(check_arguments(check));
        }
        return format!("mcp__thor__remember({})", args.join(", "));
    };
    let mut args = vec![format!("id: {}", ascii_json(id))];
    if then.text != now.text {
        args.push(format!("text: {}", ascii_json(&then.text)));
    }
    if then.check != now.check {
        if let Some(check) = &then.check {
            args.push(check_arguments(check));
        }
    }
    if then.bindings != now.bindings {
        args.push(binding_arguments(&then.bindings));
    }
    if then.severity != now.severity {
        match then.severity {
            Some(_) => args.push(format!("severity: {}", ascii_json(severity_name(then.severity)))),
            None => args.push("clear_severity: true".to_string()),
        }
    }
    if args.len() == 1 {
        return "nothing to restore: the rule already reads as it did when it refused".to_string();
    }
    args.push(because.to_string());
    format!("mcp__thor__revise({})", args.join(", "))
}

/// One probable false block: a refusal of a real call followed by a weakening
/// or retract of the refusing rule by someone other than THOR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FalseBlock {
    pub rule: String,
    /// "'rule': refused 'call' at log seq N, then weakened (check cleared) at log seq M".
    pub line: String,
    /// The call that restores the rule, when the refusal was right
    /// (`restore_call`).
    pub restore: String,
}

/// One rule (or answer-rulebook entry) the false-block sweep (`serve::sweep`)
/// named: it would refuse (fire on) real calls (replies) of the last 30 days
/// that ran fine. Frozen with the evaluation start, so the note and the record
/// name the same ones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SweepHit {
    pub rule: String,
    /// "rule" (a call) or "answer" (a reply and the answer rulebook).
    pub kind: String,
    /// How many distinct real calls (replies) it would refuse (fire on).
    pub refuses: usize,
    /// How many real calls (replies) were tried.
    pub of: u64,
    /// How many of those ran fine.
    pub ran_fine: usize,
    /// One example, already worded for a reader.
    pub example: String,
}

pub(super) struct RefusalOutcomes {
    pub(super) verified: usize,
    pub(super) probable: usize,
    pub(super) blocks: Vec<FalseBlock>,
    /// Every rule with a verified refusal in the window and how many, most refusals first.
    pub(super) refusing: Vec<(String, usize)>,
}

/// The real refusals the hook made in `window` (the same ones the REFUSED
/// line calls verified; `except_session`'s own calls left out when given) and
/// what became of each refusing rule before the log position `log` reads to.
///
/// `project`, when given, leaves out the rules of ANOTHER project: an evaluation of one project
/// must not list every project's weakened rules as probable false blocks, or the same one
/// would come back in the evaluation of each project in turn. A rule of no project
/// applies everywhere and is always read.
pub(super) fn refusal_outcomes(log: &LogAt, window: &[Event], except_session: Option<&str>, project: Option<&str>) -> RefusalOutcomes {
    let in_window: HashSet<i64> = window
        .iter()
        .filter(|e| e.kind == EventKind::GateRefused && e.actor == ASSISTANT_DELIVERY_ACTOR && Some(e.session_id.as_str()) != except_session)
        .map(|e| e.seq)
        .collect();
    let rules: std::collections::BTreeSet<&str> =
        window.iter().filter(|e| in_window.contains(&e.seq)).map(|e| e.entity_id.as_str()).collect();
    let mut out = RefusalOutcomes { verified: 0, probable: 0, blocks: Vec::new(), refusing: Vec::new() };
    for rule in rules {
        let events = log.entity(rule);
        if let Some(project) = project {
            // The rule as it last read, also when it was retracted since.
            let last: Option<Item> = events.iter().filter(|e| changes_an_item(e.kind)).filter_map(|e| parse_body(&e.body).ok()).next_back();
            if last.and_then(|item| item.project).is_some_and(|of| of != project) {
                continue;
            }
        }
        let verdicts = recorded_refusal_verdicts(&events);
        let is_real = |e: &Event, _: &Item, _: i64| in_window.contains(&e.seq) && verdicts.get(&e.seq).is_some_and(|(field, _)| *field);
        let mut refused = 0;
        for fate in crate::refusal_outcome::fates(rule, &events, &is_real, &|_, _| true) {
            refused += 1;
            out.verified += 1;
            if !fate.probable_false_block() {
                continue;
            }
            out.probable += 1;
            let call = events
                .iter()
                .find(|e| e.seq == fate.refusal_seq)
                .and_then(refused_call_excerpt)
                .map_or("a call whose text the log did not keep".to_string(), |c| format!("'{c}'"));
            let then = match &fate.fate {
                crate::refusal_outcome::Fate::Weakened(labels) => {
                    format!("weakened ({}) at log seq {}", plain(labels), fate.fate_seq.unwrap_or_default())
                }
                _ => format!("retracted at log seq {}", fate.fate_seq.unwrap_or_default()),
            };
            let now = item_before(&events, log.until.saturating_add(1));
            out.blocks.push(FalseBlock {
                rule: plain(rule),
                line: format!("'{}': refused {call} at log seq {}, then {then}", plain(rule), fate.refusal_seq),
                restore: restore_call(&plain(rule), &fate.then, now.as_ref()),
            });
        }
        if refused > 0 {
            out.refusing.push((plain(rule), refused));
        }
    }
    rank_by_refusals(&mut out.blocks);
    out.refusing.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The probable false blocks with the rule that refused most real calls
/// first, so the few a list shows are the worst ones; blocks of one rule stay
/// together and every tie keeps the order the log gave.
pub fn rank_by_refusals(blocks: &mut [FalseBlock]) {
    // (how many blocks, where the rule first appears) per rule.
    let mut seen: std::collections::HashMap<String, (usize, usize)> = Default::default();
    for (place, block) in blocks.iter().enumerate() {
        seen.entry(block.rule.clone()).or_insert((0, place)).0 += 1;
    }
    blocks.sort_by_key(|block| {
        let (count, first) = seen.get(&block.rule).copied().unwrap_or((0, 0));
        (std::cmp::Reverse(count), first)
    });
}

/// The command that lists EVERY probable false block, not only the first
/// `FALSE_BLOCKS_LISTED`: doctor with `--full`, naming the memory it reads.
pub fn doctor_full_command_for(db: Option<&Path>) -> String {
    format!("doctor{} --db \"{}\" --full", std::env::consts::EXE_SUFFIX, db_argument(db))
}

/// The summary sentence of REFUSAL OUTCOMES for `place` ("in the window").
pub(super) fn refusal_outcomes_sentence(o: &RefusalOutcomes, place: &str, whose: &str) -> String {
    if o.verified == 0 {
        return format!("REFUSAL OUTCOMES {place}: no verified refusal {place} to follow. {whose}");
    }
    format!(
        "REFUSAL OUTCOMES {place}: {} verified refusal(s), {} followed by a weakening or retract of the \
         refusing rule (probable false blocks), {}. A proxy read from the log: a rule can change for other reasons, and it \
         feeds no ranking and no gate. {whose}",
        o.verified,
        o.probable,
        crate::refusal_outcome::rate_words(o.probable, o.verified)
    ) + &refusing_named(o)
}

/// The rules that refused real calls, most refusals first, at most
/// `REFUSING_RULES_NAMED`, then "and N more": the sentence says which rules,
/// not only how many calls.
pub(super) fn refusing_named(o: &RefusalOutcomes) -> String {
    let named: Vec<String> = o.refusing.iter().take(REFUSING_RULES_NAMED).map(|(rule, n)| format!("'{rule}' ({n}x)")).collect();
    match o.refusing.len().saturating_sub(REFUSING_RULES_NAMED) {
        0 => format!(" Rules that refused: {}.", named.join(", ")),
        more => format!(" Rules that refused: {} and {more} more.", named.join(", ")),
    }
}

/// How many refusing rules a REFUSAL OUTCOMES line names.
pub(super) const REFUSING_RULES_NAMED: usize = 8;

/// Whose refusals a REFUSAL OUTCOMES line counts: the start note's line covers
/// the whole span since the previous report, the evaluating session's own
/// verified refusals included.
pub(super) const REFUSALS_OF_EVERY_SESSION: &str = "Refusals of every session count, yours included.";

/// The machine section's line covers the evaluation itself, where a call the
/// evaluating session made proves nothing (see REFUSED).
pub(super) const REFUSALS_OF_OTHER_SESSIONS: &str =
    "Other sessions' refusals only: the evaluating session's own calls inside its evaluation are not counted here.";

/// The lines under REFUSAL OUTCOMES: each probable false block, at most
/// `FALSE_BLOCKS_LISTED`, then how many more there are.
pub(super) fn false_block_lines(blocks: &[FalseBlock]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "\nprobable false blocks, each with the call that was refused and what followed (at most {FALSE_BLOCKS_LISTED} are listed, \
         the rules that refused the most calls first):"
    );
    for block in blocks.iter().take(FALSE_BLOCKS_LISTED) {
        // The same two lines the start note gives, so the filing reply never
        // names a refusal it does not say how to settle.
        out.push_str(&format!(
            "\n- {}\n  Read: mcp__thor__history(id: \"{}\")\n  If the refusal was right, restore: {}",
            block.line, block.rule, block.restore
        ));
    }
    if blocks.len() > FALSE_BLOCKS_LISTED {
        out.push_str(&format!(
            "\n- and {} more, not listed here; every one is listed by: {}",
            blocks.len() - FALSE_BLOCKS_LISTED,
            doctor_full_command_for(None)
        ));
    }
    out
}
