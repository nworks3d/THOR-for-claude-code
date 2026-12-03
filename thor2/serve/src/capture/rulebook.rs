use super::*;

/// One capture rule, parsed from the FALLBACK rulebook
/// (`guard-capture-rulebook.json`). Same shape as `respond::Rule`
/// (all_of/any_of/none_of/min_chars), plus `tier` - though `tier` is now only
/// read for prioritizing which fallback rule wins when several fire; the
/// resulting `FlagDecision` is always forced to `Tier::Warn` before it can
/// ever reach a marker (`fallback_decision`).
#[derive(Debug, Clone)]
pub struct CaptureRule {
    pub id: String,
    pub tier: Tier,
    pub all_of: Vec<String>,
    pub any_of: Vec<String>,
    pub none_of: Vec<String>,
    pub min_chars: usize,
    /// An `any_of` phrase counts only where it begins the prompt or a sentence
    /// (`phrase_begins_a_sentence`). Off for an entry that does not say so.
    pub at_sentence_start: bool,
}

/// Parse the fallback rulebook. Any malformed JSON, or a rule missing/carrying
/// an invalid `tier`, yields no rule for that entry (fail-open, same stance
/// as `respond::parse_rules`): a broken rulebook silences the fallback,
/// never errors, and a rule this code cannot classify into a tier is dropped
/// rather than guessed at.
pub fn parse_rulebook(text: &str) -> Vec<CaptureRule> {
    parse_rulebook_checked(text).0
}

/// `parse_rulebook` that also returns the entries it left out, with the reason.
pub fn parse_rulebook_checked(text: &str) -> (Vec<CaptureRule>, Vec<respond::DroppedRule>) {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(text) else {
        return (vec![], vec![]);
    };
    let mut rules = Vec::new();
    let mut dropped = Vec::new();
    for r in &arr {
        let Some(tier) = r.get("tier").and_then(|v| v.as_str()).and_then(Tier::from_name) else {
            dropped.push(respond::DroppedRule { id: respond::entry_id(r), reason: respond::DROPPED_BAD_TIER });
            continue;
        };
        rules.push(CaptureRule {
            id: r.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            tier,
            all_of: respond::str_list(r, "all_of"),
            any_of: respond::str_list(r, "any_of"),
            none_of: respond::str_list(r, "none_of"),
            min_chars: respond::min_chars_of(r),
            at_sentence_start: r.get("at_sentence_start").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    (rules, dropped)
}

/// A rule of one of the two rulebooks beside the store that is ignored, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredRule {
    /// The rulebook's file name.
    pub file: String,
    pub rule: respond::DroppedRule,
}

impl IgnoredRule {
    /// One plain line for the person: which rule, in which file, and why it does nothing.
    pub fn line(&self) -> String {
        format!("[THOR] Rule {} in {} is ignored, because {}.", self.rule.id, self.file, self.rule.reason)
    }
}

/// Every rule that the reply rulebook and the capture rulebook beside the store leave out, read
/// from the files as they are now. A file that does not exist or cannot be read is not a problem
/// here (the built-in defaults apply). The Stop hook says it once per session
/// (`bin/serve/stop_guards.rs`), and a health check can call this same function.
pub fn ignored_rules(db: &Path) -> Vec<IgnoredRule> {
    let mut out = Vec::new();
    let mut read = |path: PathBuf, check: fn(&str) -> Vec<respond::DroppedRule>| {
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.extend(check(&text).into_iter().map(|rule| IgnoredRule { file: file.clone(), rule }));
    };
    read(respond::default_rulebook_path(db), |text| respond::parse_opt_in_rules_checked(text).1);
    read(default_rulebook_path(db), |text| parse_rulebook_checked(text).1);
    out
}

/// Adapt one `CaptureRule` into a `respond::Rule` so it can be run through
/// `respond::evaluate` - the ONE matcher this guard reuses rather than
/// reimplementing (SPEC-ENFORCEMENT.md section 0). `reminder` is
/// `respond::Rule`'s own required field and is otherwise unused by this
/// guard, so it is filled with the rule's own id: `evaluate` returns exactly
/// the fired rules' `reminder` strings, which turns that return value into
/// exactly "which rule id fired", for free.
pub(crate) fn to_respond_rule(rule: &CaptureRule) -> respond::Rule {
    respond::Rule {
        id: rule.id.clone(),
        all_of: rule.all_of.clone(),
        any_of: rule.any_of.clone(),
        none_of: rule.none_of.clone(),
        min_chars: rule.min_chars,
        reminder: rule.id.clone(),
    }
}

/// Does this one rule fire against this haystack? A single-rule call into
/// `respond::evaluate` - never a second AND/OR/NOT/min_chars implementation.
pub(crate) fn rule_fires(rule: &CaptureRule, haystack_lower: &str) -> bool {
    let mut adapted = to_respond_rule(rule);
    if rule.at_sentence_start {
        // Only the phrases that open a sentence are triggers; the rest of the rule (all_of,
        // none_of, min_chars) is read by the one matcher.
        adapted.any_of.retain(|phrase| phrase_begins_a_sentence(haystack_lower, &phrase.to_lowercase()));
        if adapted.any_of.is_empty() {
            return false;
        }
    }
    !respond::evaluate(std::slice::from_ref(&adapted), haystack_lower).is_empty()
}

/// Where each sentence of `text` begins: at the start, after a line break, and after a `.`, `!` or
/// `?` followed by white space.
fn sentence_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, c) in text.char_indices() {
        let after = i + c.len_utf8();
        let ends_a_sentence = matches!(c, '.' | '!' | '?') && text[after..].chars().next().is_some_and(char::is_whitespace);
        if c == '\n' || ends_a_sentence {
            starts.push(after);
        }
    }
    starts
}

/// `piece` without the quotes, list markers (`-`, `*`, a bullet, `1.`, `1)`) and spaces that stand
/// in front of a sentence's first word.
fn without_sentence_opening(piece: &str) -> &str {
    let mut rest = piece;
    loop {
        let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}' | '-' | '*' | '\u{2022}'));
        // `1.` or `1)` followed by a space.
        let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
        let numbered = digits > 0 && matches!(trimmed[digits..].chars().next(), Some('.' | ')')) && trimmed[digits + 1..].starts_with(' ');
        if !numbered {
            return trimmed;
        }
        rest = &trimmed[digits + 1..];
    }
}

/// Does `phrase` (lower case) begin the text or a sentence of `haystack_lower` (see
/// `respond::haystack`)? Sentences begin as `sentence_starts` says; quotes, list markers and spaces
/// in front of the phrase are skipped.
pub fn phrase_begins_a_sentence(haystack_lower: &str, phrase: &str) -> bool {
    !phrase.is_empty()
        && sentence_starts(haystack_lower).into_iter().any(|start| without_sentence_opening(&haystack_lower[start..]).starts_with(phrase))
}

/// The sentences of `text`, in order, trimmed, with the quotes and list markers in front of each
/// removed. A sentence ends where the next begins (`sentence_starts`); its closing mark stays.
pub fn sentences(text: &str) -> Vec<String> {
    let starts = sentence_starts(text);
    let ends = starts.iter().skip(1).copied().chain(std::iter::once(text.len()));
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| without_sentence_opening(&text[start..end]).trim())
        .filter(|body| !body.is_empty())
        .map(str::to_string)
        .collect()
}

/// What a capture decision settled on: the tier, the quoted trigger text,
/// which rule or source decided it, and whether it was a `style-` rule (C4,
/// SPEC-ENFORCEMENT.md 2.4 - only ever set by the fallback rulebook; the
/// judge has no notion of this dimension, see `from_judge_verdict`).
#[derive(Debug, Clone, PartialEq)]
pub struct FlagDecision {
    pub tier: Tier,
    pub quote: String,
    pub rule_id: String,
    pub house_style: bool,
}

/// The rule id recorded on every judge-decided `FlagDecision`
/// (`from_judge_verdict`) - not a real rulebook rule, but `block_reason`
/// still needs SOMETHING to name (SPEC-ENFORCEMENT.md 1.1's "must be able to
/// print WHICH rule fired" invariant), and this makes the source of a block
/// visible in its own reason text.
pub const JUDGE_RULE_ID: &str = "judge";

/// The fallback rulebook's decision (SPEC-ENFORCEMENT.md 2.1's matcher,
/// unchanged): does this prompt match a fallback rule, and which one wins?
/// Rulebook order is priority order - the first `block`-tier match wins
/// outright; only when none fires do we fall back to the first `warn`-tier
/// match. `rulebook_text` being unreadable, or parsing to zero rules, yields
/// `None` (fail-open) - never a guess.
///
/// This function's OWN `tier` field is NOT what reaches a marker unfiltered
/// any more - see `fallback_decision`, which forces `Tier::Warn` regardless
/// of what is returned here. `decide_capture` is kept exactly as before
/// (including its own tests) so the matching semantics are provably
/// unchanged; only what callers are allowed to DO with a `Block` result
/// changed.
pub fn decide_capture(rulebook_text: Option<&str>, prompt: &str) -> Option<FlagDecision> {
    let rules = rulebook_text.map(parse_rulebook).unwrap_or_default();
    if rules.is_empty() {
        return None;
    }
    let haystack = respond::haystack(prompt);
    let mut warn_hit: Option<&CaptureRule> = None;
    for rule in &rules {
        if !rule_fires(rule, &haystack) {
            continue;
        }
        match rule.tier {
            Tier::Block => return Some(make_decision(rule, prompt)),
            Tier::Warn if warn_hit.is_none() => warn_hit = Some(rule),
            Tier::Warn => {}
        }
    }
    warn_hit.map(|rule| make_decision(rule, prompt))
}

/// The fallback path, wired at Stop ONLY when the judge produced no verdict
/// (SPEC: "the fallback becomes the fallback, and the fallback NEVER
/// BLOCKS"). Identical matching to `decide_capture`, but the tier is always
/// forced to `Warn` before it is returned - a false-block rate of 11.4%
/// (measured, the frozen hold-out) is not a risk this guard may take
/// on the rulebook alone, no matter which tier the rulebook's own JSON
/// assigns a rule.
pub fn fallback_decision(rulebook_text: Option<&str>, prompt: &str) -> Option<FlagDecision> {
    let mut decision = decide_capture(rulebook_text, prompt)?;
    decision.tier = Tier::Warn;
    Some(decision)
}

/// The NARROW trigger rulebook (`guard-capture-rulebook.example.json`,
/// embedded verbatim at compile time - this task's own hard constraint
/// forbids ever editing that file's content, and `include_str!` only ever
/// reads it) - the compiled-in DEFAULT set of trigger rules, used whenever no
/// real `guard-capture-rulebook.json` exists yet beside the store. This is
/// what makes "the narrow trigger is the default" a real, running behavior
/// rather than only a documentation claim: an undeployed, freshly-set-up
/// guard already behaves as if the narrow rulebook were active
/// ~70% catch on real decisions, ~13% false-fire rate on ordinary prompts),
/// instead of silently matching nothing. This matters most for
/// `CaptureMode::SelfAdjudicate`, whose ENTIRE trigger signal is this rulebook
/// firing at all: a guard with nothing copied anywhere would never do anything.
pub(crate) const NARROW_TRIGGER_DEFAULT: &str = include_str!("../../../guard-capture-rulebook.example.json");

/// Resolve the rulebook text that actually matches a prompt, wherever a
/// caller would otherwise read `default_rulebook_path` and get nothing: an
/// on-disk `guard-capture-rulebook.json` beside the store, when present,
/// ALWAYS wins outright - an explicit, deliberate override, the same stance
/// every other config file in this workspace takes. Its absence falls back
/// to the compiled-in narrow trigger set (`NARROW_TRIGGER_DEFAULT`) rather
/// than matching nothing. To switch to the wide trigger set instead (higher
/// catch, much higher false-fire rate), copy
/// `guard-capture-trigger-wide.example.json` over `guard-capture-rulebook.json`
/// beside the store: any real on-disk file, of either kind, always beats this
/// compiled-in default.
pub fn resolve_rulebook_text(on_disk: Option<String>) -> String {
    on_disk.unwrap_or_else(|| NARROW_TRIGGER_DEFAULT.to_string())
}

/// Turn a judge verdict into the same shape the fallback path produces, so
/// `decide_stop`/`block_reason` never need to care which side decided.
/// `Allow` carries nothing to capture - `None`. `house_style` is always
/// `false`: the judge prompt has no notion of that dimension (it is a
/// rulebook-only enrichment, C4/SPEC-ENFORCEMENT.md 2.4), so a judge-decided
/// block never gets the extra "store the pointer, not the value" sentence.
pub fn from_judge_verdict(verdict: JudgeVerdict) -> Option<FlagDecision> {
    match verdict {
        JudgeVerdict::Allow => None,
        JudgeVerdict::Warn(citation) => Some(FlagDecision {
            tier: Tier::Warn,
            quote: truncate_chars(citation.trim(), QUOTE_MAX_CHARS),
            rule_id: JUDGE_RULE_ID.to_string(),
            house_style: false,
        }),
        JudgeVerdict::Block(citation) => Some(FlagDecision {
            tier: Tier::Block,
            quote: truncate_chars(citation.trim(), QUOTE_MAX_CHARS),
            rule_id: JUDGE_RULE_ID.to_string(),
            house_style: false,
        }),
    }
}

pub(crate) fn make_decision(rule: &CaptureRule, prompt: &str) -> FlagDecision {
    FlagDecision {
        tier: rule.tier,
        quote: matched_quote(prompt, rule),
        rule_id: rule.id.clone(),
        house_style: rule.id.starts_with("style-"),
    }
}

/// A quote (the fallback's matched line, or the judge's own citation) is
/// capped at this many characters (SPEC-ENFORCEMENT.md 2.1: "the matched
/// line, trimmed to 200 chars").
pub(crate) const QUOTE_MAX_CHARS: usize = 200;

/// "The matched line" (SPEC-ENFORCEMENT.md 2.1), for the FALLBACK path only:
/// the first line of the original prompt (original casing, for a real quote)
/// that alone satisfies the winning rule, trimmed to `QUOTE_MAX_CHARS`
/// chars. Falls back to the whole prompt (also trimmed) when no single line
/// does - an `all_of` rule whose required terms are spread across more than
/// one line - so a real match is never quoted as empty.
pub(crate) fn matched_quote(prompt: &str, rule: &CaptureRule) -> String {
    for line in prompt.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if rule_fires(rule, &respond::haystack(line)) {
            return truncate_chars(line, QUOTE_MAX_CHARS);
        }
    }
    truncate_chars(prompt.trim(), QUOTE_MAX_CHARS)
}

pub(crate) fn truncate_chars(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}
