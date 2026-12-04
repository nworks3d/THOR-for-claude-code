//! The opt-in rules: their fields, tiers, parsing, and the escapes by position and by pattern.

use super::*;

// ---------------------------------------------------------------- opt-in
//
// An `OptInRule` is a `Rule` plus what `Rule` cannot say on its own: a position-aware escape
// (`before`), a tier (block or warn), structural escapes (`none_of_patterns`), request words in the
// owner's prompt, and the reader and wording switches below. A rulebook entry opts in by adding
// the matching key; an entry with none of them reads exactly as a plain `Rule`. `Rule` stays a
// separate type because `capture/rulebook.rs` builds one by struct literal to run its fallback
// rulebook through the same matcher.
//
// `before` is anchored to the rule's own `any_of`: if a `before` term occurs strictly earlier than
// the earliest matched `any_of` term, the rule is compliant. That tells "TLDR: ... commit ..."
// (compliant) from "commit ... TLDR: ..." (not) where a fixed opening window cannot, and it
// names no second vocabulary. An empty `before` means no positional constraint. Byte offsets from
// `str::find` are compared: UTF-8 byte order and char order agree.
//
// `tier` is `Block` or `Warn` (an allow is simply a rule that did not fire). A missing or
// unrecognised tier reads as `Block`, where `capture::parse_rulebook` drops an entry with no valid
// tier: a rule with no `tier` key blocks when it fires, and defaulting keeps it that way. A warn
// verdict reaches the caller as `GuardVerdict::warn_reason`, worded like `block_reason`.

/// How a rule's verdict is used, for the response guard and the capture guard alike: `Block`
/// stops the reply (the capture guard only ever lets the judge produce one), `Warn` emits text and
/// never stops it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Block,
    Warn,
}

impl Tier {
    /// The tier a rulebook names, or `None` for any other word.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "block" => Some(Tier::Block),
            "warn" => Some(Tier::Warn),
            _ => None,
        }
    }
}

/// What happens when a reply breaks a BLOCK-tier rule (the rule's `on_break` field). `Hold` is
/// today's behaviour and the default: the turn is held at Stop and the answer is written again,
/// which shows the owner it twice. `NextPrompt` holds nothing: the breach is said once to the
/// assistant at the session's next prompt (`reply_breach`). Anything else in the field, or no
/// field at all, is `Hold`: a rulebook written before this existed acts as it always did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnBreak {
    Hold,
    NextPrompt,
}

impl OnBreak {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "hold" => Some(OnBreak::Hold),
            "next_prompt" => Some(OnBreak::NextPrompt),
            _ => None,
        }
    }
}

/// A `Rule` plus the two capabilities it cannot express on its own - see
/// this section's own doc comment for why this is a separate type from
/// `Rule` rather than new fields on it. Parsed by `parse_opt_in_rules`,
/// matched by `evaluate_opt_in_checked`.
#[derive(Debug, Clone)]
pub struct OptInRule {
    pub base: Rule,
    /// Terms whose earliest occurrence, if strictly before the earliest
    /// occurrence of whichever `any_of` term matched, suppresses firing -
    /// the rule is then treated as compliant. Empty = no positional
    /// constraint (today's behaviour).
    pub before: Vec<String>,
    /// Defaults to `Block` when the rulebook carries no `tier` key, or one
    /// this parser does not recognise.
    pub tier: Tier,
    /// What a break of this rule does at Stop: see `OnBreak`. Only a BLOCK-tier rule can be held,
    /// so only there does `NextPrompt` change anything.
    pub on_break: OnBreak,
    /// Named STRUCTURAL escapes - recognised by shape, not by literal
    /// substring - that suppress firing exactly like a `none_of` hit. See
    /// `pattern_matches` for the recognised names (today: `"commit_sha"`,
    /// `"path_line"`) and FALSE BLOCK B in this section's own doc comment
    /// for the defect this exists to fix. An unrecognised name matches
    /// nothing (fail-soft, same stance as everywhere else in this parser) -
    /// it never errors and never grants an escape "by accident". Empty
    /// (every rulebook before this field existed) means no such escape,
    /// unchanged from today.
    pub none_of_patterns: Vec<String>,
    /// Terms whose presence in the OWNER'S OWN LAST PROMPT (never in the
    /// reply being judged - see `last_user_prompt` above), combined with the
    /// reply itself actually reading as a list (`is_mostly_list_lines`),
    /// suppress firing. See FALSE BLOCK A in this section's own doc comment.
    /// Empty (every rulebook before this field existed) means no such
    /// exemption, unchanged from today.
    pub list_request_any_of: Vec<String>,
    /// Terms whose presence in the OWNER'S OWN LAST PROMPT mean he explicitly
    /// asked for a summary or an overview ("samenvatten", "overzicht",
    /// "summarize", "overview", "list"). Unlike `list_request_any_of` this
    /// does not ask the reply to be list-shaped: a summary is often prose. It
    /// raises the length at which the rule fires to `overview_max_chars`, so a
    /// reply that IS that overview may run longer, but not without end. Empty
    /// or `overview_max_chars` 0 (every rulebook before this field existed)
    /// means no such allowance.
    pub overview_request_any_of: Vec<String>,
    /// The length (in characters) up to which a reply to an explicit request
    /// for a summary or overview is left alone - see `overview_request_any_of`.
    pub overview_max_chars: usize,
    /// `true` marks this rule as being about the OWNER's own reading of a
    /// reply, not about whether the agent was honest or diligent - skipped
    /// for a subagent payload (`evaluate_opt_in_checked`'s own `is_subagent`
    /// parameter) as if the rule had not matched at all. Missing, `false`,
    /// or a malformed value all mean the same thing: this rule keeps
    /// applying to everyone, subagent included. See this section's own
    /// "READER SCOPE" doc comment in `verdict.rs`, for why that is the
    /// direction this field fails in, and `parse_opt_in_rules` for exactly
    /// how a malformed value is read as `false` rather than rejected.
    pub owner_reading_only: bool,
    /// `true` marks this rule as being about the assistant's OWN claims: a
    /// trigger term counts only where the assistant says it in its own voice,
    /// never where it reports or quotes what another party said. See the
    /// "reported speech" section of `reported_speech.rs`. Missing, `false` or malformed all
    /// mean the rule reads every occurrence, as before this field existed.
    pub own_claims_only: bool,
    /// `true` marks this rule as being about something the assistant CLAIMS
    /// is so ("pushed", "deployed", "now running"): a trigger term does not
    /// count where a negation just before it turns it into the opposite claim
    /// ("niets gepusht of gedeployd"). See the "negated claims"
    /// section of `reported_speech.rs`. Missing, `false` or malformed all mean the rule reads every
    /// occurrence, as before this field existed.
    pub affirmative_only: bool,
    /// `true` makes a trigger term count only where a word begins: the
    /// character before it is no letter and no digit. "commit " then matches
    /// "commit 3ab9" and "de commit staat", not "gecommit " or "ongecommit ".
    /// Most holds that fire on "commit " alone are such a longer word or a negation.
    /// Missing, `false` or malformed all mean a term matches anywhere.
    pub word_start: bool,
    /// `true` marks a rule whose trigger words are a PHRASE the assistant must
    /// not use ("nog te controleren"): where the phrase sits inside quotation
    /// marks or inline code it is mentioned, not used, whoever is speaking -
    /// even in the assistant's own first-person sentence ('what I would once
    /// have written as "nog te controleren"'). Missing, `false` or malformed
    /// all mean quotes are read as before.
    pub quotes_exempt: bool,
    /// `true` marks a rule whose trigger term only counts OUTSIDE a fenced
    /// code block. Inline backticks and plain quotes do not exempt it: the
    /// rule wants the term on its own line in a fence, so the reader can copy
    /// it. Missing, `false` or malformed: fences are read as ordinary text.
    pub fenced_only_exempt: bool,
    /// The language the owner writes in ("nl", "de", "fr", "es"): the rule
    /// fires only for a reply that clearly reads as English while the owner's
    /// last prompt was in this language (see "reply language" below). Missing:
    /// no language condition at all. Present but not a string, or a code with
    /// no word list: the rule never fires, because a guess about a language is
    /// never worth a hold.
    pub expected_language: Option<String>,
    /// Terms whose presence in the OWNER'S OWN LAST PROMPT means he asked for
    /// what the rule's reminder tells the writer to leave out (the
    /// length rule says "no test counts", and the prompt may be "give me the
    /// real test result"). Then `reminder_if_asked` is said instead of the
    /// reminder. Empty, or no prompt that could be read: the reminder as ever.
    pub asked_for_any_of: Vec<String>,
    /// What is said instead of the reminder when `asked_for_any_of` matches the
    /// owner's prompt.
    pub reminder_if_asked: Option<String>,
    /// What this rule says when another rule of the same tier fires on the same
    /// reply: each requirement once, short, instead of two full
    /// reminders that repeat each other. Absent: the reminder as ever.
    pub short_reminder: Option<String>,
    /// `true` marks a rule about a claim of having looked at something ("checked",
    /// "cannot reach"): it does not fire when the turn itself looked at
    /// something THE CLAIM NAMES (`turn_backs_claim`: a shell command, a read, a
    /// search or a page of the turn shares a naming word with the claim - a file
    /// name, a command word, an address). Launching an agent or writing does not
    /// count, so a claim relayed from an agent's report, or made in a turn that
    /// looked at nothing, is still held; so is one whose turn looked only at
    /// something else. Known limit, stated here rather than rediscovered: a
    /// shared word is not proof that the call checked the claim.
    /// Missing, `false` or malformed all mean the rule reads every claim.
    pub backed_by_turn_tools: bool,
    /// Words of which the OWNER'S OWN LAST PROMPT must carry at least one for
    /// the rule to apply at all: "do not bounce his commit request back at him"
    /// is only a defect when he asked for a commit. Empty, or a prompt that
    /// could not be read: the rule applies as ever.
    pub only_if_prompt_any_of: Vec<String>,
    /// Single words that, standing earlier in the SAME sentence as a trigger
    /// term, turn that occurrence into a mention of a future or conditional
    /// state ("controleer ik of alles klopt", "once everything is verified"),
    /// not a claim. Whole words, case-insensitive. Empty: no such reading.
    pub hedge_words_before: Vec<String>,
    /// Single words that, standing later in the same clause as a trigger term
    /// (up to the next full stop, colon, semicolon or line break), say what
    /// the claim covers or leaves out ("alles klopt op de totalen", "all
    /// verified except the build"): a claim that names its scope is not an
    /// absolute one. Empty: no such reading.
    pub scope_words_after: Vec<String>,
    /// `true` reads a trigger term on a list line that opens with a label and
    /// a colon ("- **Deploy config:** alles klopt") as scoped by that label.
    /// Missing, `false` or malformed all mean the label scopes nothing.
    pub list_label_scopes: bool,
    /// `true` marks the rule THOR adds itself when the owner chose a language
    /// (`install --set-language`): `expected_language` is then the language
    /// the owner chose, the rule needs no proof from the owner's last prompt
    /// (that prompt may be a machine message in English), and it fires for a
    /// reply that clearly reads as ANY other supported language. Missing,
    /// `false` or malformed: the older English-after-a-Dutch-prompt reading.
    pub language_chosen: bool,
}

/// A boolean switch of a rulebook entry: only a literal `true` turns it on, so a missing or
/// malformed value reads as off.
fn flag(entry: &Value, key: &str) -> bool {
    entry.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Parse the rulebook into `OptInRule`s: every field `parse_rules` reads,
/// plus `before`, `tier`, `none_of_patterns`, `list_request_any_of` and
/// `owner_reading_only`. Same fail-open stance as `parse_rules` - malformed
/// JSON, or an entry missing `reminder`, drops that entry rather than
/// erroring.
pub fn parse_opt_in_rules(text: &str) -> Vec<OptInRule> {
    parse_opt_in_rules_checked(text).0
}

/// `parse_opt_in_rules` that also returns the entries it left out, with the reason.
pub fn parse_opt_in_rules_checked(text: &str) -> (Vec<OptInRule>, Vec<DroppedRule>) {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(text) else {
        return (vec![], vec![]);
    };
    let mut dropped = Vec::new();
    let rules = arr
        .iter()
        .filter_map(|r| {
            let base = match parse_one_rule(r) {
                Ok(base) => base,
                Err(why) => {
                    dropped.push(why);
                    return None;
                }
            };
            let before = str_list(r, "before");
            let tier =
                r.get("tier").and_then(|v| v.as_str()).and_then(Tier::from_name).unwrap_or(Tier::Block);
            let on_break =
                r.get("on_break").and_then(|v| v.as_str()).and_then(OnBreak::from_name).unwrap_or(OnBreak::Hold);
            let none_of_patterns = str_list(r, "none_of_patterns");
            let list_request_any_of = str_list(r, "list_request_any_of");
            let overview_request_any_of = str_list(r, "overview_request_any_of");
            let overview_max_chars = r.get("overview_max_chars").and_then(|v| v.as_u64()).map_or(0, |n| n as usize);
            // `.as_bool()` is `None` for anything that is not a literal JSON
            // `true`/`false` - absent, a string, a number, an object, an
            // array - and `unwrap_or(false)` reads every one of those the
            // SAME way the field's total absence already reads: this rule is
            // NOT owner-reading-only, so it keeps applying to everyone. See
            // `verdict.rs`'s own "READER SCOPE" doc comment, above
            // `evaluate_opt_in_checked`, for why a malformed value must fail toward a
            // rule applying rather than toward it going quiet.
            let owner_reading_only =
                flag(r, "owner_reading_only");
            // Same direction as `owner_reading_only`: anything but a literal
            // `true` keeps the rule reading every occurrence of its terms.
            let own_claims_only = flag(r, "own_claims_only");
            let affirmative_only = flag(r, "affirmative_only");
            let word_start = flag(r, "word_start");
            let quotes_exempt = flag(r, "quotes_exempt");
            let fenced_only_exempt = flag(r, "fenced_only_exempt");
            // Present but unusable (a number, an empty string) is kept as an
            // empty code with no word list, so the rule never fires: a rule
            // with no other trigger would otherwise fire on every reply.
            let expected_language = r.get("expected_language").map(|v| v.as_str().unwrap_or("").trim().to_lowercase());
            let asked_for_any_of = str_list(r, "asked_for_any_of");
            let reminder_if_asked = r.get("reminder_if_asked").and_then(|v| v.as_str()).map(str::to_string);
            let short_reminder = r.get("short_reminder").and_then(|v| v.as_str()).map(str::to_string);
            let backed_by_turn_tools = flag(r, "backed_by_turn_tools");
            let only_if_prompt_any_of = str_list(r, "only_if_prompt_any_of");
            let hedge_words_before = str_list(r, "hedge_words_before");
            let scope_words_after = str_list(r, "scope_words_after");
            let list_label_scopes = flag(r, "list_label_scopes");
            let language_chosen = flag(r, "language_chosen");
            Some(OptInRule {
                base,
                before,
                tier,
                on_break,
                none_of_patterns,
                list_request_any_of,
                overview_request_any_of,
                overview_max_chars,
                owner_reading_only,
                own_claims_only,
                affirmative_only,
                word_start,
                quotes_exempt,
                fenced_only_exempt,
                expected_language,
                asked_for_any_of,
                reminder_if_asked,
                short_reminder,
                backed_by_turn_tools,
                only_if_prompt_any_of,
                hedge_words_before,
                scope_words_after,
                list_label_scopes,
                language_chosen,
            })
        })
        .collect();
    (rules, dropped)
}

/// The byte offset (see this section's own doc comment for why that is the
/// right unit here) of the earliest occurrence of any of `terms` in
/// `haystack_lower`, or `None` if none occur at all.
fn earliest_index(terms: &[String], haystack_lower: &str) -> Option<usize> {
    terms.iter().filter_map(|t| haystack_lower.find(&t.to_lowercase())).min()
}

/// Whether `rule.before` positionally excuses a match that `rule_matches`
/// already confirmed: true when at least one `before` term occurs strictly
/// earlier than the earliest matched `any_of` term. `before` empty, or no
/// `any_of` term to measure against (nothing for a bare `all_of` rule to be
/// "before"), both mean the constraint does not apply - never an escape,
/// exactly as if `before` were empty.
pub(crate) fn positionally_escaped(rule: &OptInRule, haystack_lower: &str) -> bool {
    if rule.before.is_empty() {
        return false;
    }
    let Some(trigger_at) = earliest_index(&rule.base.any_of, haystack_lower) else {
        return false;
    };
    rule.before.iter().any(|t| haystack_lower.find(&t.to_lowercase()).is_some_and(|i| i < trigger_at))
}

// ------------------------------------------------------- pattern escapes
//
// FALSE BLOCK B, reported by the owner from other sessions, fixed
// `checked-claim-needs-evidence` refused an answer that named
// five real commit shas ("commits a2770f8e (...), be1e8b3b (...), ...") and
// two real files, because its `none_of` escape is pure literal-substring
// matching and named the trigger word as "commit " (a trailing space) - this
// answer said "commits" (plural), so the literal never matched, and none of
// the ten hand-listed file extensions (`.py:`, `.rs:`, ...) matched either
// since neither file mentioned was followed by a colon at all. The rule's
// OWN reminder text already states what should have counted: "Noem het
// bestand met regelnummer (pad:regel) of de commit" - a file WITH a line
// number (path:line), or the commit (a sha) - so that is exactly, and only,
// what these two patterns detect. A bare path with an extension but no line
// number, or a path merely sitting near an unrelated concrete token (a
// version number, a quoted identifier), deliberately does NOT count: the
// rule's own reminder never asked for that, and accepting it would let
// nearly any answer that names a filename in passing through unverified,
// which is the opposite of what this rule exists to catch. This is a
// decision, not an oversight - see this task's own report for the fixture
// that would have needed it and why it was left out.

/// A commit sha anywhere in the text: 7 to 40 ASCII hex characters (case
/// insensitive), word-bounded (so this can only ever match a WHOLE token -
/// a 6-character or a 41+-character run of hex characters never matches at
/// any length inside it, because `\b` cannot land in the middle of a longer
/// run of word characters), containing at least one digit AND at least one
/// letter. The digit+letter mix is checked in plain Rust rather than the
/// regex itself: the `regex` crate (this workspace's only regex engine,
/// deliberately - see its own README) has no lookaround, so "at least one of
/// each" cannot be expressed as part of the pattern; checked this way it is
/// exact rather than approximated, and needs no lookaround to begin with.
/// This is what tells "a2770f8e"
/// letters) apart from an all-digit run (a count, a version, a phone number -
/// no letters at all) or an all-letter run (an ordinary word - `facade` and
/// `deedbead` are both valid hex-alphabet words with no digit at all).
pub(crate) fn commit_sha_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b[0-9a-f]{7,40}\b").unwrap())
}

pub(crate) fn contains_commit_sha(haystack_lower: &str) -> bool {
    commit_sha_regex().find_iter(haystack_lower).any(|m| {
        let s = m.as_str();
        s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// A `path:line` citation anywhere in the text: one or more path-shaped
/// characters (letters, digits, `_ . / \ ~ -`), a short alphanumeric
/// extension, then `:` and a run of digits - `server/public/dashboard.html:42`,
/// `gate.rs:610`. Deliberately a SHAPE check rather than the fixed,
/// hand-enumerated extension list `checked-claim-needs-evidence`'s own
/// `none_of` already carries (`.py:`, `.rs:`, ... ten languages) so a real
/// citation in any OTHER extension - `.yaml:12`, `.toml:3`, one nobody
/// thought to list by hand - is recognised too. Additive, not a replacement:
/// the existing fixed list stays exactly as it was.
fn path_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[a-z0-9_./\\~-]+\.[a-z0-9]{1,8}:\d+").unwrap())
}

/// One `none_of_patterns` name resolved against the haystack. An
/// unrecognised name matches nothing - see `OptInRule::none_of_patterns`'s
/// own doc comment for why that is fail-soft rather than an error.
pub(crate) fn pattern_matches(name: &str, haystack_lower: &str) -> bool {
    match name {
        "commit_sha" => contains_commit_sha(haystack_lower),
        "path_line" => path_line_regex().is_match(haystack_lower),
        _ => false,
    }
}

/// Whether any of `rule`'s `none_of_patterns` is present - same suppressing
/// effect as a literal `none_of` hit, just resolved by shape instead of by
/// substring. Empty `none_of_patterns` always yields `false`, exactly as if
/// the field did not exist.
pub(crate) fn pattern_escaped(rule: &OptInRule, haystack_lower: &str) -> bool {
    rule.none_of_patterns.iter().any(|name| pattern_matches(name, haystack_lower))
}
