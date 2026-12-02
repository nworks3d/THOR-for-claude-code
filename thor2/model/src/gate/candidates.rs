use super::*;

/// The codes of the write-time refusals the two tracks added to the gate
/// and the store, for the refusal table (G1): each names a fix the
/// writer can run itself. `mcp/tests/every_refusal_names_a_way_on.rs` holds
/// one row per code, and a code added here without a row fails it.
pub const TWO_TRACK_GROUND_CODES: &[&str] = &[
    "a4",
    "a4_no_longer_named",
    "note_carries_check",
    "teeth_tag",
    "weakening_widened",
    "replica_evaluation_filing",
    // An id or tag THOR keeps for its evaluation start records.
    "evaluation_start_reserved",
    // A tag only THOR writes on an open point (`open-point`,
    // `about:`, `blocker:`) - the way on is to drop it and settle the rule.
    "open_point_reserved",
    // A write on one of THOR's own open points. The point IS the
    // owner's item: it says what clears it, holds nothing of the agent's, and
    // closes itself - the way on for the agent is to leave it.
    "machine_point_reserved",
    // A filing while THOR's machine pass has not finished - the way
    // on is to end the turn once; the next Stop finishes the pass.
    "evaluation_still_deciding",
    // An evaluation report that does not come through a THOR tool
    // call Claude Code made (a script, a second client, the model CLI) - the
    // way on is the THOR tool itself.
    "evaluation_not_attested",
    // A report for a project this session has no evaluation open
    // for - there is nothing to file; the way on is to file none.
    "evaluation_not_open",
    // An item on the evaluation's frozen lists was changed
    // outside an attested call of the evaluation - the evaluation is void and
    // the next Stop starts a fresh one.
    "evaluation_changed_behind",
    // A verdict or a write of the filing turn is not verified yet -
    // the way on is to end the turn once and file again.
    "evaluation_turn_not_ended",
    // A revise that edits a filed report's machine section, or an
    // agent text that carries a section header - the way on is to change only
    // the TLDR and remarks.
    "evaluation_machine_section",
    // A write to an item on an open evaluation's frozen lists
    // from a side door, refused on the spot - the way on is the THOR tool
    // itself, inside Claude Code.
    "frozen_item_side_door",
    // (G1, the final gate): the two filing refusals older than the
    // table - an item on the frozen judgement list still owes a verdict (the
    // way on is `mark`, or the not-judgeable tag), and a rule on the frozen
    // batch or A4 list has no current verdict (the way on is THOR's trial:
    // `revise` with the rule's id, or the fix the start note names).
    "evaluation_judgement_owed",
    "evaluation_batch_owed",
];

/// Where a teeth candidate was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateSource {
    /// A span between backticks in the text.
    Backtick,
    /// A span of 3 to 120 characters between straight quotes in the text.
    Quoted,
    /// A flag token in the text (`-a`, `--force`).
    Flag,
    /// A flag token that sits in an ASIDE of the text (see `aside_tokens`): it
    /// is mentioned as an example, not forbidden or prescribed, so no tooth is
    /// built from it and removing it from the text costs nothing.
    Aside,
    /// A path token in the text.
    Path,
    /// The value of one of the item's Command, Path or Dir anchors.
    Anchor(TargetKind),
}

impl CandidateSource {
    /// Whether the candidate was read out of the text as something a tooth
    /// can be built from (every source but an anchor and an aside).
    pub fn is_text(self) -> bool {
        !matches!(self, CandidateSource::Anchor(_) | CandidateSource::Aside)
    }
}

/// A fragment of a rule THOR could build a tooth from, and where it was
/// found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub value: String,
    pub source: CandidateSource,
}

/// The inside of every backtick pair in `text`, trimmed, empty ones skipped.
/// An unpaired backtick opens nothing.
fn backtick_spans(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('`').collect();
    let mut out = Vec::new();
    let mut i = 1;
    while i + 1 < parts.len() {
        let span = parts[i].trim();
        if !span.is_empty() {
            out.push(span);
        }
        i += 2;
    }
    out
}

/// Every span of 3 to 120 characters between a matching pair of straight
/// quotes (`'` or `"`). A quote opens only at the start of a word (nothing
/// alphanumeric before it, something other than whitespace after it) and
/// closes only at the end of one, so an apostrophe inside a word (`don't`,
/// `the owner's go`) opens nothing.
fn quoted_spans(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for quote in ['\'', '"'] {
        let mut from = 0;
        while let Some(pos) = text[from..].find(quote) {
            let open = from + pos;
            from = open + 1;
            let before = text[..open].chars().next_back();
            let after = text[open + 1..].chars().next();
            if before.is_some_and(char::is_alphanumeric) || after.is_none_or(char::is_whitespace) {
                continue;
            }
            let mut search = open + 1;
            let mut close = None;
            while let Some(p) = text[search..].find(quote) {
                let at = search + p;
                let prev = text[..at].chars().next_back();
                let next = text[at + 1..].chars().next();
                if !prev.is_some_and(char::is_whitespace) && !next.is_some_and(char::is_alphanumeric) {
                    close = Some(at);
                    break;
                }
                search = at + 1;
            }
            let Some(close) = close else { break };
            let span = text[open + 1..close].trim();
            let len = span.chars().count();
            if (3..=120).contains(&len) {
                out.push(span);
            }
            from = close + 1;
        }
    }
    out
}

/// A whitespace token with the punctuation around it removed: quotes,
/// backticks and brackets on both sides, and sentence punctuation at the end.
fn bare_token(token: &str) -> &str {
    token
        .trim_start_matches(['`', '\'', '"', '(', '[', '{'])
        .trim_end_matches(['`', '\'', '"', ')', ']', '}', ',', ';', ':', '.', '!', '?'])
}

/// The flag at the start of `token`, if it opens with one: `^--?[A-Za-z]
/// [A-Za-z0-9-]*`, at least two characters (`--sort=-date` gives `--sort`).
fn flag_token(token: &str) -> Option<&str> {
    let rest = token.strip_prefix("--").or_else(|| token.strip_prefix('-'))?;
    if !rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len());
    let flag = &token[..token.len() - rest.len() + end];
    (flag.len() >= 2).then_some(flag)
}

/// Words that say a flag beside them is forbidden or avoided. Lowercase,
/// English and Dutch.
pub const NEGATING: &[&str] = &[
    "never", "not", "no", "don't", "dont", "avoid", "nooit", "niet", "geen", "vermijd", "zonder", "without", "forbidden",
    "verboden",
];

/// Words that say the call beside them goes wrong or is refused: a sentence
/// holding one of them quotes the call to warn off it, never to prescribe it.
pub const WARNING: &[&str] = &[
    "refuse", "refuses", "refused", "block", "blocks", "blocked", "break", "breaks", "broke", "clash", "clashes", "fail", "fails",
    "failed", "hang", "hangs", "kills", "destroys", "wipes", "deletes", "loses", "corrupts", "crash", "crashes", "error", "errors",
    "dangerous", "destructive", "unsafe", "bad", "wrong", "harmful", "botst", "faalt", "kapot", "gevaarlijk", "fout",
];

/// Example markers: what follows one, up to the end of the sentence, is an
/// example. Compared on lowercase tokens with their edge punctuation removed.
const EXAMPLE_MARKERS: &[&str] = &["like", "e.g", "i.e", "zoals", "bijvoorbeeld", "bv", "such", "for"];

/// For each whitespace-separated token of `text`: whether it sits in an ASIDE,
/// a place where the text only MENTIONS a flag as an example, so no tooth may
/// be built from it. An aside is a parenthesis or bracket, or what follows an
/// example marker (`like`, `e.g.`, `i.e.`, `such as`, `for example`, `zoals`,
/// `bijvoorbeeld`, `bv.`) up to the end of its sentence - and only in a
/// sentence with no NEGATING and no WARNING word anywhere in it, so a real
/// prohibition ("never use --force", "(--watch hangs the session)") keeps its
/// tooth. A token on or inside a backtick span is never in an aside. Narrow on
/// purpose: it can only REMOVE a tooth, never add one.
pub fn aside_tokens(text: &str) -> Vec<bool> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let word = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    let mut aside = vec![false; raw.len()];
    // Sentences: a run of tokens ending at one that ends in. ! ? (an example
    // marker such as "e.g." or "bv." does not end one).
    let mut start = 0;
    while start < raw.len() {
        let mut end = start;
        while end < raw.len() {
            let t = raw[end];
            let w = word(t);
            let marker = matches!(w.as_str(), "e.g" | "i.e" | "bv");
            if !marker && t.ends_with(['.', '!', '?']) {
                break;
            }
            end += 1;
        }
        let end = end.min(raw.len() - 1);
        let sentence = &raw[start..=end];
        let blocked = sentence.iter().any(|t| {
            let w = word(t);
            NEGATING.contains(&w.as_str()) || WARNING.contains(&w.as_str())
        });
        if !blocked {
            let mut depth = 0i32;
            let mut in_example = false;
            let mut ticks_open = false;
            for (k, t) in sentence.iter().enumerate() {
                let at = start + k;
                let ticks = t.matches('`').count();
                let on_span = ticks_open || ticks > 0;
                if ticks % 2 == 1 {
                    ticks_open = !ticks_open;
                }
                let w = word(t);
                if !in_example {
                    let two = sentence.get(k + 1).map(|n| word(n));
                    in_example = match w.as_str() {
                        "such" => two.as_deref() == Some("as"),
                        "for" => two.as_deref() == Some("example"),
                        other => EXAMPLE_MARKERS.contains(&other) && other != "such" && other != "for",
                    };
                }
                depth += t.matches(['(', '[']).count() as i32;
                aside[at] = !on_span && (depth > 0 || in_example);
                depth -= t.matches([')', ']']).count() as i32;
                depth = depth.max(0);
            }
        }
        start = end + 1;
    }
    aside
}

/// Whether `token` looks like a path: an absolute drive path (`C:/x`,
/// `C:\x`), a UNC path (`\\server\share`), or a separator plus an extension
/// (`docs/a.md`, `src\main.rs`) - so prose like `en/of` never qualifies.
pub(crate) fn path_token(token: &str) -> bool {
    let bytes = token.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\');
    let unc = token.len() > 2 && token.starts_with("\\\\");
    if drive || unc {
        return true;
    }
    if !token.contains(['/', '\\']) {
        return false;
    }
    let last = token.rsplit(['/', '\\']).next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, ext)) => (1..=10).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()),
        None => false,
    }
}

/// Every fragment of `item` THOR could build a tooth from, in this order:
/// every backtick span, every quoted span of 3 to 120 characters, every flag
/// token and every path token of the text (in text order), then every
/// Command, Path and Dir anchor value. A value is listed once, under the
/// first place it was found. Pure: reads only the item.
pub fn teeth_candidates(item: &Item) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    fn push(out: &mut Vec<Candidate>, value: &str, source: CandidateSource) {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if !value.is_empty() && !out.iter().any(|c| c.value == value) {
            out.push(Candidate { value, source });
        }
    }
    for span in backtick_spans(&item.text) {
        push(&mut out, span, CandidateSource::Backtick);
    }
    for span in quoted_spans(&item.text) {
        push(&mut out, span, CandidateSource::Quoted);
    }
    let aside = aside_tokens(&item.text);
    let mut aside_flags: Vec<&str> = Vec::new();
    for (i, token) in item.text.split_whitespace().enumerate() {
        let token = bare_token(token);
        if let Some(flag) = flag_token(token) {
            if aside.get(i).copied().unwrap_or(false) {
                aside_flags.push(flag);
            } else {
                push(&mut out, flag, CandidateSource::Flag);
            }
        }
        if path_token(token) {
            push(&mut out, token, CandidateSource::Path);
        }
    }
    // A flag that is ONLY ever named in an aside is listed as one; a flag also
    // named outside any aside stays the real candidate it already is.
    for flag in aside_flags {
        push(&mut out, flag, CandidateSource::Aside);
    }
    for binding in &item.bindings {
        if let Binding::Target { kind: kind @ (TargetKind::Command | TargetKind::Path | TargetKind::Dir), value } = binding {
            push(&mut out, value, CandidateSource::Anchor(*kind));
        }
    }
    out
}
