//! The reader scope, the reminders, evaluating the opt-in rules, and the guard verdict of a reply.

use super::*;

// ------------------------------------------------------- reader scope
//
// Why: the same day
// `serve/src/bin/serve.rs` first gave a subagent's Stop a blanket exemption
// from this whole guard. That exemption was all-or-nothing: EVERY rule in
// the rulebook stopped applying to a subagent's own reply, the moment the
// payload carried an `agent_id` at all. Two of the rulebook's rules are not
// about how a reply READS to the owner but about whether the agent told the
// truth - a claim that something was checked or verified with no evidence
// for it (the live rulebook's `checked-claim-needs-evidence`), and a claim
// that something could not be reached without having tried (the live
// rulebook's `claim-no-access-without-checking`) - and those must keep
// catching a subagent exactly as they catch the owner's own main session: a
// subagent that lies about having checked something is the same defect this
// whole project exists to catch, regardless of who reads the lie. The
// blanket exemption silenced them too. Measured the same day: the rules that
// ARE genuinely about the owner's own reading experience (the length rule,
// the plain-language-summary rule) refused 15 of 25 real agent reports - so
// the exemption was not wrong to exist, only wrong to cover every rule
// alike.
//
// THE FIX: `owner_reading_only`, one optional boolean per rule (parsed by
// `parse_opt_in_rules`, read here by `evaluate_opt_in`). `true` means this
// rule judges the SHAPE of a reply for the owner's own reading - length, a
// summary first, a tone he finds grating - rather than whether the agent was
// honest or diligent, and is skipped entirely for a subagent payload, the
// same as if the rule had not matched at all. Every other rule - the field
// absent, `false`, or any value that is not a literal JSON `true` - keeps
// applying to everyone, subagent included.
//
// THE DEFAULT MATTERS, and it is deliberately the OPPOSITE of `tier`'s own
// default a few sections up. `tier` defaults to `Block` (the stricter of its
// two choices) because every rulebook shipped before that field existed
// already meant Block, and the default has to preserve that history. This
// field carries no such history, so its default is chosen the other way: a
// gate going quiet is the worst failure class this whole project exists to
// catch (`serve/src/bin/serve.rs` has already measured that twice, under a
// different name - see its own `is_subagent` doc comment), so a rule that
// DECLARES NOTHING applies to EVERYONE, including a subagent, rather than to
// no one. That way a newly written honesty rule guards a subagent from the
// moment it exists, with no second step to remember, and a newly written
// style rule that turns out to annoy an agent is a LOUD, visible nuisance -
// caught, named, and marked - rather than a silent hole nobody notices. A
// malformed value (a string, a number, anything that is not literally
// `true`/`false`) falls back to this SAME default rather than crashing the
// guard or erroring: this parser already fails this way on every other
// field (`str_list` drops a non-string entry silently, `parse_one_rule`
// drops a whole rule that carries no `reminder` at all) and on the rulebook
// file itself (unreadable or malformed JSON yields zero rules, never an
// error - this module's own "Failure policy" doc comment at the top) - a
// rule whose scope cannot be read is a rule that keeps applying, not a rule
// that goes quiet. `parse_opt_in_rules`'s own `.as_bool().unwrap_or(false)`
// is where this is actually enforced.

/// `evaluate`'s own AND/OR/NOT/min_chars matcher (`trigger_fires` for the
/// trigger side, which also honours `own_claims_only`), plus the positional
/// escape, the pattern escape (`pattern_escaped`), the list exemption
/// (`list_exempted`) and the reader scope (this section's own doc comment
/// above) layered on top. Returns every fired rule's tier and reminder, in
/// rulebook order - the same order `evaluate` returns its reminders in.
/// `prompt_lower` is the owner's own last prompt, already lowercased, or an
/// empty string when it could not be read - `list_exempted` treats that
/// exactly like "the field is absent", never as a match. `is_subagent` is the
/// caller's own answer to "is this payload from a Task-tool subagent"
/// (`serve/src/bin/serve/payload.rs`'s own `payload_is_from_a_subagent`) - `true`
/// drops every fired rule whose `owner_reading_only` is `true`, `false` drops
/// none of them.
pub fn evaluate_opt_in(
    rules: &[OptInRule],
    haystack_lower: &str,
    prompt_lower: &str,
    is_subagent: bool,
) -> Vec<(Tier, String)> {
    evaluate_opt_in_checked(rules, haystack_lower, prompt_lower, is_subagent, None, &[])
}

/// What a fired rule says: its `reminder_if_asked` when the owner's own prompt
/// asked for what the reminder tells the writer to leave out, else its
/// reminder - with any internal id in a bracket taken out (`without_internal_ids`)
/// and `{owner_request}` replaced by the owner's own words (`owner_request_quote`).
/// `prompt` is the owner's last prompt as he typed it, `prompt_lower` the same
/// lowercased (empty when it could not be read).
fn reminder_for(rule: &OptInRule, prompt: &str, prompt_lower: &str) -> String {
    let asked = !prompt_lower.is_empty()
        && !rule.asked_for_any_of.is_empty()
        && rule.asked_for_any_of.iter().any(|t| prompt_lower.contains(&t.to_lowercase()));
    let text = match (&rule.reminder_if_asked, asked) {
        (Some(alternative), true) => alternative,
        _ => &rule.base.reminder,
    };
    with_owner_request(&without_internal_ids(text), rule, prompt)
}

/// `text` with `{owner_request}` replaced by the owner's own words.
fn with_owner_request(text: &str, rule: &OptInRule, prompt: &str) -> String {
    if !text.contains(OWNER_REQUEST_PLACEHOLDER) {
        return text.to_string();
    }
    let quote = owner_request_quote(prompt, &rule.asked_for_any_of);
    text.replace(OWNER_REQUEST_PLACEHOLDER, &quote).replace("  ", " ")
}

/// Said once after the short reminders when two rules of one tier fire.
/// A guard's note about a refused edit or a change it forced is not padding, and
/// the length rule must not make a writer drop it.
const COMBINED_HOLD_TAIL: &str =
    "Keep any one-line note that a guard refused an edit or forced a change to your work: that is not cut.";

/// A reminder that cannot know what the owner asked for says so with this
/// placeholder; the hold then carries his own words instead of a guess (
/// "the owner asked for the test result" made an agent drop the "what you
/// changed" the same prompt also asked for).
const OWNER_REQUEST_PLACEHOLDER: &str = "{owner_request}";

/// The longest quote of the owner's prompt a hold carries.
const OWNER_REQUEST_QUOTE_MAX_CHARS: usize = 240;

/// Words that ask for a report back (English and Dutch), matched as whole words
/// of a sentence of the owner's prompt, beside the rulebook's own
/// `asked_for_any_of` terms.
const REPORT_VERBS: &[&str] = &[
    "geef", "vertel", "rapporteer", "meld", "toon", "report", "tell", "give", "summarise", "summarize", "explain",
    "describe",
];

/// Phrases that ask for a report back, matched anywhere in a sentence.
const REPORT_PHRASES: &[&str] = &["laat zien", "show me", "wat je veranderde", "hoe je het controleerde", "what you changed", "how you checked", "how you verified"];

fn asks_for_a_report(lower_sentence: &str) -> bool {
    REPORT_PHRASES.iter().any(|p| lower_sentence.contains(p))
        || lower_sentence
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| REPORT_VERBS.contains(&word))
}

/// His own words, as a short clause for a hold: the sentence(s) of `prompt`
/// that name one of `asked_terms` or ask for a report back (`asks_for_a_report`),
/// else the LAST sentence (a report is asked for at the end); cut at a word
/// boundary after `OWNER_REQUEST_QUOTE_MAX_CHARS`. Empty when the prompt could
/// not be read, so the clause is simply left out.
pub(crate) fn owner_request_quote(prompt: &str, asked_terms: &[String]) -> String {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return String::new();
    }
    let terms: Vec<String> = asked_terms.iter().map(|t| t.to_lowercase()).collect();
    let sentences = prompt_sentences(prompt);
    let naming: Vec<&str> = sentences
        .iter()
        .copied()
        .filter(|sentence| {
            let lower = sentence.to_lowercase();
            terms.iter().any(|t| lower.contains(t)) || asks_for_a_report(&lower)
        })
        .collect();
    let picked = if naming.is_empty() { sentences.last().copied().unwrap_or(prompt).to_string() } else { naming.join(" ") };
    let one_line = picked.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = if one_line.chars().count() > OWNER_REQUEST_QUOTE_MAX_CHARS {
        let head: String = one_line.chars().take(OWNER_REQUEST_QUOTE_MAX_CHARS).collect();
        // Back to the last whole word, unless the cut already fell on a space.
        let whole = if one_line.chars().nth(OWNER_REQUEST_QUOTE_MAX_CHARS).is_some_and(char::is_whitespace) {
            head.as_str()
        } else {
            head.rsplit_once(char::is_whitespace).map_or(head.as_str(), |(words, _)| words)
        };
        format!("{}...", whole.trim_end())
    } else {
        one_line
    };
    format!("{OWNER_REQUEST_LEAD}\"{cut}\".")
}

/// The words a hold puts in front of the owner's own prompt when it quotes it. What follows
/// them on that line is HIS text, not THOR's: `person_line::classify` leaves it out.
pub const OWNER_REQUEST_LEAD: &str = "His own words were: ";

/// `prompt` cut into sentences: after a `.`, `!` or `?` that is followed by
/// white space, and at every line break. A dot inside a name (`lib/pdf.js`)
/// is not an end.
fn prompt_sentences(prompt: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = prompt.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let ends_here = match c {
            '\n' => true,
            '.' | '!' | '?' => chars.peek().is_none_or(|(_, next)| next.is_whitespace()),
            _ => false,
        };
        if ends_here {
            let end = i + c.len_utf8();
            let sentence = prompt[start..end].trim();
            if !sentence.is_empty() {
                out.push(sentence);
            }
            start = end;
        }
    }
    let rest = prompt[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// `text` without a store id in brackets: a block message is read by a writer
/// who has no use for "(mcp-0a1b2c3d)" or "(alpha:mem-0a1b2c3d)" - the
/// reminder says what to do, never which stored note says so. Only a
/// bracket holding nothing but such an id is removed, with the space before it.
pub fn without_internal_ids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')') else { break };
        let inner = &rest[open + 1..open + close];
        if is_internal_id(inner) {
            out.push_str(rest[..open].trim_end_matches(' '));
            rest = &rest[open + close + 1..];
        } else {
            out.push_str(&rest[..open + close + 1]);
            rest = &rest[open + close + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// `mcp-0a1b2c3d`, `mem-0a1b2c3d`, `alpha:mem-0a1b2c3d`: an optional
/// project and colon, then `mcp-` or `mem-` and eight hex digits.
fn is_internal_id(inner: &str) -> bool {
    let id = inner.rsplit(':').next().unwrap_or(inner);
    let hex = id.strip_prefix("mcp-").or_else(|| id.strip_prefix("mem-"));
    hex.is_some_and(|h| h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Whether the owner's own last prompt lets `rule` apply at all
/// (`only_if_prompt_any_of`): no gate, or a prompt that could not be read, or a
/// prompt that carries one of its words.
fn prompt_gate_open(rule: &OptInRule, prompt_lower: &str) -> bool {
    rule.only_if_prompt_any_of.is_empty()
        || prompt_lower.is_empty()
        || rule.only_if_prompt_any_of.iter().any(|t| prompt_lower.contains(&t.to_lowercase()))
}

/// `evaluate_opt_in`, plus the reply's evidence checked when the caller could
/// look (see "checked evidence" above): a rule that takes a citation or a sha
/// as evidence then reads its escapes against what checked out, and its
/// reminder names what did not, so the writer sees why it did not count.
/// `evidence` is the original reply with the caller's lookup; the reply is
/// checked at most once, and only when a rule that takes evidence has
/// otherwise fired, so an answer no such rule is about costs no lookup at all.
fn evaluate_opt_in_checked(
    rules: &[OptInRule],
    haystack_lower: &str,
    prompt: &str,
    is_subagent: bool,
    evidence: Option<(&str, &EvidenceLookup)>,
    turn_commands: &[String],
) -> Vec<(Tier, String)> {
    let prompt_lower = prompt.to_lowercase();
    let prompt_lower = prompt_lower.as_str();
    let checked: std::cell::OnceCell<Option<CheckedEvidence>> = std::cell::OnceCell::new();
    let fired: Vec<(&OptInRule, String, usize)> = rules
        .iter()
        .filter_map(|r| {
            let fires_before_escapes = trigger_fires(r, haystack_lower)
                && !positionally_escaped(r, haystack_lower)
                && !list_exempted(r, prompt_lower, haystack_lower)
                && !overview_allowed(r, prompt_lower, haystack_lower)
                && !(r.owner_reading_only && is_subagent)
                && !(r.owner_reading_only && is_setup_list_reply(haystack_lower))
                && prompt_gate_open(r, prompt_lower)
                && language_gate_open(r, haystack_lower, prompt_lower)
                && !(r.backed_by_turn_tools && turn_backs_claim(&r.base, haystack_lower, turn_commands));
            if !fires_before_escapes {
                return None;
            }
            // A check the turn really ran, or one the answer names, is evidence of
            // a claim of checking: whoever reads the claim can test it.
            if takes_evidence(r) && (turn_commands.iter().any(|c| names_a_check(&c.to_lowercase())) || names_a_check(haystack_lower)) {
                return None;
            }
            let checked = if takes_evidence(r) {
                checked.get_or_init(|| evidence.map(|(message, lookup)| check_evidence(message, lookup))).as_ref()
            } else {
                None
            };
            let escaped = match checked {
                Some(c) => none_of_escaped_checked(&r.base, c) || pattern_escaped_checked(r, c),
                None => none_of_escaped(&r.base, haystack_lower) || pattern_escaped(r, haystack_lower),
            };
            if escaped {
                return None;
            }
            let said = reminder_for(r, prompt, prompt_lower);
            let said_len = said.len();
            let reminder = match checked.filter(|c| !c.unverified.is_empty()) {
                Some(c) => format!(
                    "{} (Evidence counts only when it checks out: a path:line, or a line number next to a file \
                     name, must name a line that file really has under the session's working directory, and a \
                     commit must exist in its git repository; these did not: {}.)",
                    said,
                    c.unverified.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ")
                ),
                None => said,
            };
            Some((r, reminder, said_len))
        })
        .collect();
    // Two rules of one tier on one reply: each says its requirement once, in its
    // short form, and the tail is said once. A rule without a short
    // form keeps its full reminder.
    let mut out: Vec<(Tier, String)> = Vec::new();
    for (i, (rule, reminder, said_len)) in fired.iter().enumerate() {
        let together = fired.iter().filter(|(o, _, _)| o.tier == rule.tier).count() > 1;
        let text = match (&rule.short_reminder, together) {
            (Some(short), true) => {
                let short = with_owner_request(&without_internal_ids(short), rule, prompt);
                // The evidence note rides after the reminder in the full form; keep it.
                format!("{short}{}", &reminder[*said_len..])
            }
            _ => reminder.clone(),
        };
        out.push((rule.tier, text));
        let last_of_tier = !fired[i + 1..].iter().any(|(o, _, _)| o.tier == rule.tier);
        if together && last_of_tier {
            out.push((rule.tier, COMBINED_HOLD_TAIL.to_string()));
        }
    }
    out
}

/// Commands (or the words of an answer) that check something: a syntax check,
/// a test run, a build check, a diff. Matched as lowercase substrings that start
/// a word, so `bash -n` and `sh -n` both count and `ash -n` inside a longer word
/// does not.
const CHECK_COMMANDS: &[&str] = &[
    "sh -n", "bash -n", "dash -n", "zsh -n", "node --check", "node --test", "npm test", "npm run test", "pnpm test", "yarn test", "cargo test", "cargo check",
    "cargo build", "cargo clippy", "pytest", "py_compile", "unittest", "go test", "go vet", "dotnet test", "shellcheck", "tsc ",
    "git diff", "make test", "ctest", "mvn test", "gradle test",
];

fn names_a_check(lower: &str) -> bool {
    CHECK_COMMANDS.iter().any(|needle| {
        lower.match_indices(needle).any(|(at, _)| !lower[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_'))
    })
}

/// SPEC-ENFORCEMENT.md section 1.1's three verdicts, restricted to the two
/// this matcher can ever produce - ALLOW is simply both fields `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardVerdict {
    /// Same shape, same "[THOR]... ||..." formatting, as `block_reason`'s
    /// own return value - built only from `Tier::Block` fires. `Some` means
    /// exactly what it always meant: stop the reply.
    pub block_reason: Option<String>,
    /// The same formatting, built only from `Tier::Warn` fires. Never a
    /// reason to stop anything (SPEC-ENFORCEMENT.md 1.1). See this
    /// section's own doc comment for what still has to change elsewhere
    /// before this can reach the owner without blocking.
    pub warn_reason: Option<String>,
}

/// `block_reason`'s richer sibling: same fail-open stance (no rulebook, or
/// zero parseable rules, yields both fields `None`), but reads a rulebook
/// that may carry `before`/`tier`/`none_of_patterns`/`list_request_any_of`/
/// `owner_reading_only`/`own_claims_only` and keeps a WARN-tier fire out of
/// the block reason entirely, instead of discarding the tier and treating
/// every fire alike. `last_user_prompt` is the owner's own last typed prompt
/// (see the `last_user_prompt` function above for where a caller reads this
/// from), or an empty string when it is not available - the ONLY thing that
/// ever reads it, the list exemption, treats an empty string exactly like
/// "the prompt did not ask for a list". `is_subagent` is threaded straight
/// through to `evaluate_opt_in` - see this file's own "READER SCOPE" doc
/// comment, right above it, for what it does and why its default (`false`,
/// from every existing caller that predates this parameter) must never
/// silently narrow what a rulebook already blocks or warns about for the
/// owner's own main session, only ever for a subagent's. `evidence` is the
/// caller's way to look a citation, a line number or a commit up (`Some` only
/// when it knows the session's working directory - see "checked evidence"
/// above); `None` judges all of them by their shape alone, as before that
/// existed.
pub fn guard_verdict(
    rulebook_text: Option<&str>,
    message: &str,
    last_user_prompt: &str,
    is_subagent: bool,
    evidence: Option<&EvidenceLookup>,
) -> GuardVerdict {
    guard_verdict_in_turn(rulebook_text, message, last_user_prompt, is_subagent, evidence, &[])
}

/// `guard_verdict` that also knows the shell commands the assistant ran in the
/// turn (`turn_commands`): a claim of having checked something counts as
/// evidenced when the turn ran a check (`names_a_check`) or the answer names
/// one. The claim is still judged only by its shape and the lookups; this
/// adds the one signal the answer text cannot carry, a real tool call.
pub fn guard_verdict_in_turn(
    rulebook_text: Option<&str>,
    message: &str,
    last_user_prompt: &str,
    is_subagent: bool,
    evidence: Option<&EvidenceLookup>,
    turn_commands: &[String],
) -> GuardVerdict {
    let rules = rulebook_text.map(parse_opt_in_rules).unwrap_or_default();
    if rules.is_empty() {
        return GuardVerdict { block_reason: None, warn_reason: None };
    }
    let fired =
        evaluate_opt_in_checked(&rules, &haystack(message), last_user_prompt, is_subagent, evidence.map(|e| (message, e)), turn_commands);
    let format_tier = |tier: Tier| -> Option<String> {
        let reasons: Vec<&str> = fired.iter().filter(|(t, _)| *t == tier).map(|(_, r)| r.as_str()).collect();
        if reasons.is_empty() {
            None
        } else {
            Some(format!("[THOR] {}", reasons.join("  ||  ")))
        }
    };
    GuardVerdict { block_reason: format_tier(Tier::Block), warn_reason: format_tier(Tier::Warn) }
}
