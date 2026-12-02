//! Teeth derived from a rule's own text: the spans that name a command or a flag, and what they force.

use super::*;

// ------------------------------------------------------------ derivation

/// Where a derived tooth came from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Origin {
    /// Built from the current text (A5 (a)-(c), (e)).
    Text(String),
    /// An earlier check on the rule's own log (D7). `may_force`: no revise
    /// with a because removed it, and the current text names its literal.
    History { seq: i64, may_force: bool },
    /// Built from an earlier text of the rule (the one written at `seq`):
    /// tried and recorded, never forcing - the current text no longer
    /// composes it (D7).
    EarlierText { seq: i64 },
}

/// A tooth THOR builds, with the binding it would add.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Derived {
    pub(crate) check: Check,
    pub(crate) proposed: Option<Binding>,
    pub(crate) origin: Origin,
}

pub(crate) fn command(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

/// A flag at the start of `token`: `^--?[A-Za-z][A-Za-z0-9-]*`, two
/// characters or more.
fn leading_flag(token: &str) -> Option<&str> {
    let rest = token.strip_prefix("--").or_else(|| token.strip_prefix('-'))?;
    if !rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len());
    let flag = &token[..token.len() - rest.len() + end];
    (flag.len() >= 2).then_some(flag)
}

/// The teeth a span composing a call yields once `anchor_words` of it are the
/// anchor: forbidden F, forbidden "F next" when the next token is no flag,
/// and requires F when F is the first flag after the anchor (A5 (a)/(b)).
fn teeth_of_span(words: &[&str], anchor_len: usize, anchor: &str, proposed: Option<Binding>, from: &str) -> Vec<Derived> {
    let mut out = Vec::new();
    let Some(first) = words.get(anchor_len) else { return out };
    let origin = Origin::Text(from.to_string());
    out.push(Derived { check: Check::Forbidden { literals: vec![first.to_string()] }, proposed: proposed.clone(), origin: origin.clone() });
    if let Some(next) = words.get(anchor_len + 1).filter(|n| !n.starts_with('-')) {
        out.push(Derived {
            check: Check::Forbidden { literals: vec![format!("{first} {next}")] },
            proposed: proposed.clone(),
            origin: origin.clone(),
        });
    }
    if let Some(flag) = words[anchor_len..].iter().find_map(|w| leading_flag(w)) {
        out.push(Derived {
            check: Check::Requires { when: anchor.to_string(), required: vec![flag.to_string()], exempt: Vec::new() },
            proposed,
            origin,
        });
    }
    out
}

/// Words that RECOMMEND what follows them ("use X", "gebruik X"), and words
/// that turn a recommendation into a prohibition ("never use X"). Lowercase,
/// English and Dutch: the owner's rules are written in both.
const RECOMMENDING: &[&str] = &[
    "use", "using", "prefer", "run", "always", "pass", "add", "instead", "gebruik", "gebruiken", "liever", "altijd",
    "draai", "voeg", "kies",
    // A route prescribed through a quoted call ("pipe it via `x | ssh host 'sh -s'`"): the
    // recommending word sits before the whole backtick span, not before the command in it
    // (`recommended_inside_span`).
    "via", "through",
    // The present tense DESCRIBES running a flag ("verify draait set-version.js
    // --check"), which is no prohibition of it.
    "runs", "uses", "adds", "passes", "draait", "gebruikt", "voegt", "kiest", "voert", "voer", "geef", "geeft",
];

/// THE INVERSE TOOTH: whether the words just
/// before position `at` of `text`'s tokens - at most three, never across the
/// end of a sentence - RECOMMEND what starts there: a recommending word and no
/// negating one. Field case (git-grep-springt-naar-bovenliggende-git):
/// "Gebruik daar git grep --no-index" derived forbidden '--no-index', the very
/// flag the rule recommends; the write was refused until the agent named a
/// legitimate call carrying it, no such call existed, and the agent invented
/// one. A literal the text recommends is never forbidden.
fn recommended_at(raw: &[&str], at: usize) -> bool {
    let mut words: Vec<String> = Vec::new();
    for raw_word in raw[..at].iter().rev().take(3) {
        if raw_word.ends_with(['.', '!', '?', ';', ':']) {
            break;
        }
        words.push(raw_word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase());
    }
    words.iter().any(|w| RECOMMENDING.contains(&w.as_str())) && !words.iter().any(|w| NEGATING.contains(&w.as_str()))
}

/// The position of the token that opens the backtick span `at` sits inside, if
/// any: the first token whose backticks leave a span open, counting every token
/// before `at`. A span that closes before `at` opens nothing.
fn backtick_span_start(raw: &[&str], at: usize) -> Option<usize> {
    let mut open: Option<usize> = None;
    for (i, token) in raw[..at].iter().enumerate() {
        if token.matches('`').count() % 2 == 1 {
            open = match open {
                Some(_) => None,
                None => Some(i),
            };
        }
    }
    open
}

/// Whether position `at` of `raw` sits inside a backtick span that the words
/// before the span RECOMMEND ("pipe it via `... | ssh host 'sh -s'`"). The
/// 3-token window of `recommended_at` never reaches past a long span to the
/// word that prescribes it, so a command quoted deep inside a prescribed
/// route was read as a prohibition
/// `sh -s` forbidden by the very rule that prescribes piping to it).
fn recommended_inside_span(raw: &[&str], at: usize) -> bool {
    let Some(start) = backtick_span_start(raw, at) else { return false };
    recommended_at(raw, start) && !sentence_negates(raw, at)
}

/// Words that open a contrasting clause of a sentence ("use `x`, but `y`...").
const CLAUSE_WORDS: &[&str] = &["but", "maar", "while", "whereas", "terwijl", "however"];

/// A standalone dash, ASCII or typographic (U+2013, U+2014): it starts a new,
/// often contrasting, clause ("use `x` - a bare `y` clashes").
fn is_dash_token(token: &str) -> bool {
    matches!(token, "-" | "--" | "\u{2013}" | "\u{2014}")
}

/// Whether a clause ends or starts at `token`: a sentence stop, a dash, or a
/// clause word.
fn is_clause_boundary(token: &str) -> bool {
    let word = token.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    token.ends_with(['.', '!', '?', ';', ':']) || is_dash_token(token) || CLAUSE_WORDS.contains(&word.as_str())
}

/// Whether the backtick span that position `at` sits in (or opens) is the FIRST
/// span of a clause whose first word RECOMMENDS ("Gebruik op de NAS `sudo
/// docker compose -p x up -d` - kaal `docker compose up -d` botst"): the
/// recommending word opens the clause and may stand more than the three tokens
/// of `recommended_at` before the span, so the prescribed call was read as a
/// prohibition. The clause runs from the token after the
/// last boundary before the span to the next boundary after it; a dash, colon,
/// semicolon, sentence stop or clause word ends it, so a contrasting clause
/// ("kaal `...` botst") keeps its own reading, a second span of the clause is
/// never covered, and a negating word anywhere in the clause cancels it.
fn recommended_by_clause_opener(raw: &[&str], at: usize) -> bool {
    let opens = |t: &str| t.matches('`').count() % 2 == 1;
    let Some(start) = backtick_span_start(raw, at).or_else(|| raw.get(at).filter(|t| opens(t)).map(|_| at)) else {
        return false;
    };
    let mut first = start;
    while first > 0 && !is_clause_boundary(raw[first - 1]) && !raw[first - 1].contains('`') {
        first -= 1;
    }
    let word = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    if first == start || !RECOMMENDING.contains(&word(raw[first]).as_str()) {
        return false;
    }
    let mut open = false;
    let mut end = start;
    for (i, token) in raw.iter().enumerate().skip(start) {
        if i > start && !open && (is_dash_token(token) || CLAUSE_WORDS.contains(&word(token).as_str())) {
            break;
        }
        end = i + 1;
        if opens(token) {
            open = !open;
        }
        if !open && token.ends_with(['.', '!', '?', ';', ':']) {
            break;
        }
    }
    !raw[first..end].iter().any(|t| NEGATING.contains(&word(t).as_str()))
}

/// Whether a negating word stands anywhere in the sentence token `at` is in
/// ("never pipe scripts via `...`"): the recommending word may sit far from the
/// negation, so the 3-token window of `recommended_at` is not enough here.
fn sentence_negates(raw: &[&str], at: usize) -> bool {
    let ends = |t: &str| t.ends_with(['.', '!', '?', ';', ':']);
    let word = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    let before = raw[..at].iter().rev().take_while(|t| !ends(t));
    let after = raw[at..].iter().scan(false, |stop, t| {
        let done = std::mem::replace(stop, ends(t));
        (!done).then_some(t)
    });
    before.chain(after).any(|t| NEGATING.contains(&word(t).as_str()))
}

/// Whether the words just AFTER a command, up to the first flag and at most
/// three, say the command runs or uses what follows ("npm run verify draait
/// set-version.js --check"): a description of the flag, not a prohibition.
fn describes_running_after(raw: &[&str], anchor_at: usize, from: usize) -> bool {
    // A negating word just before the command ("never let X run...") makes it
    // a prohibition again.
    let mut before: Vec<String> = Vec::new();
    for raw_word in raw[..anchor_at].iter().rev().take(3) {
        if raw_word.ends_with(['.', '!', '?', ';', ':']) {
            break;
        }
        before.push(raw_word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase());
    }
    if before.iter().any(|w| NEGATING.contains(&w.as_str())) {
        return false;
    }
    let mut words: Vec<String> = Vec::new();
    for raw_word in raw.iter().skip(from).take(3) {
        if raw_word.starts_with('-') {
            break;
        }
        words.push(raw_word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase());
        if raw_word.ends_with(['.', '!', '?', ';', ':']) {
            break;
        }
    }
    words.iter().any(|w| RECOMMENDING.contains(&w.as_str())) && !words.iter().any(|w| NEGATING.contains(&w.as_str()))
}

/// The position in `raw` (the text's whitespace tokens) where the words of
/// `span` start, compared without surrounding quotes, backticks and
/// punctuation, case ignored.
fn span_position(raw: &[&str], span: &[&str]) -> Option<usize> {
    let bare = |t: &str| t.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | '(' | ')' | ',' | ';' | ':' | '.' | '!' | '?')).to_lowercase();
    let wanted: Vec<String> = span.iter().map(|w| bare(w)).collect();
    (0..raw.len()).find(|&i| i + wanted.len() <= raw.len() && raw[i..i + wanted.len()].iter().zip(&wanted).all(|(r, w)| bare(r) == *w))
}

/// A5: every tooth the rule's own text composes (see this module's doc
/// comment), plus (e) - a span or flag of the text present in the file of a
/// Path/Dir anchor or a text path that resolves in `root`. Only where the
/// TEXT composes a call with a fragment: a flag alone in prose, far from any
/// anchor, derives nothing. A command the text RECOMMENDS (`recommended_at`)
/// yields no forbidden tooth on what it recommends - only the requires one.
pub(crate) fn derive(item: &Item, root: Option<&Path>) -> Vec<Derived> {
    let out = derive_all(item, root);
    let raw: Vec<&str> = item.text.split_whitespace().collect();
    let recommended: Vec<String> = recommended_fragments(item, &raw);
    let prescribed = prescribed_spans(item, &raw);
    out.into_iter()
        .filter(|d| match &d.check {
            Check::Forbidden { literals } => {
                !literals.iter().any(|l| recommended.iter().any(|r| r == l))
                    && !literals.iter().any(|l| prescribed.iter().any(|span| contains_words(span, l)))
            }
            _ => true,
        })
        .collect()
}

/// Words that say the sentence tells HOW to do a job: a call quoted beside one is
/// the way to do it, not a thing to ban.
const ROUTE: &[&str] = &[
    "run", "runs", "running", "start", "starts", "started", "via", "over", "through", "goes", "go", "way", "route", "pipe", "pipes",
    "piped", "send", "sent", "feed", "feeds", "execute", "executes", "invoke", "invoked",
];

/// The words of every call the text quotes verbatim (a backtick or quote span of
/// two words or more) in a sentence that neither negates nor warns: the text
/// presents that call as the way to do the job, so a tooth built from it would
/// refuse the very call the rule prescribes (defect 61). A sentence ends at
/// `.`, `!` or `?` only: "Never do this: `x -f`" keeps its prohibition.
fn prescribed_spans(item: &Item, raw: &[&str]) -> Vec<Vec<String>> {
    let word = |t: &str| t.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    let ends = |t: &str| t.ends_with(['.', '!', '?']);
    let mut out = Vec::new();
    for c in gate::teeth_candidates(item) {
        if !matches!(c.source, gate::CandidateSource::Backtick | gate::CandidateSource::Quoted) {
            continue;
        }
        let words: Vec<&str> = c.value.split_whitespace().collect();
        if words.len() < 2 {
            continue;
        }
        let Some(at) = span_position(raw, &words) else { continue };
        let before = raw[..at].iter().rev().take_while(|t| !ends(t));
        let mut stop = false;
        let after = raw[at..].iter().take_while(|t| !std::mem::replace(&mut stop, ends(t)));
        let sentence: Vec<String> = before.chain(after).map(|t| word(t)).collect();
        if sentence.iter().any(|w| NEGATING.contains(&w.as_str()) || WARNING.contains(&w.as_str())) {
            continue;
        }
        if !sentence.iter().any(|w| ROUTE.contains(&w.as_str())) {
            continue;
        }
        out.push(words.iter().map(|w| w.to_string()).collect());
    }
    out
}

/// Whether `literal`'s whitespace-separated words stand next to each other, in
/// order, among `span`'s words.
fn contains_words(span: &[String], literal: &str) -> bool {
    let wanted: Vec<&str> = literal.split_whitespace().collect();
    !wanted.is_empty() && span.windows(wanted.len()).any(|w| w.iter().zip(&wanted).all(|(a, b)| a == b))
}

/// Every flag or fragment the text names right after a command it
/// RECOMMENDS: the literal a forbidden tooth would refuse, in the forms
/// `teeth_of_span` and the prose rule (c) build them.
fn recommended_fragments(item: &Item, raw: &[&str]) -> Vec<String> {
    let mut anchors: Vec<Vec<String>> = item
        .bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind: TargetKind::Command, value } => Some(value.split_whitespace().map(str::to_string).collect()),
            _ => None,
        })
        .collect();
    // A span with its own command (1 to 3 words before its first flag).
    for c in gate::teeth_candidates(item) {
        if !matches!(c.source, gate::CandidateSource::Backtick | gate::CandidateSource::Quoted) {
            continue;
        }
        let words: Vec<&str> = c.value.split_whitespace().collect();
        if let Some(k) = words.iter().position(|w| leading_flag(w).is_some()).filter(|k| (1..=3).contains(k)) {
            anchors.push(words[..k].iter().map(|w| w.to_string()).collect());
        }
    }
    let mut out: Vec<String> = Vec::new();
    for anchor in &anchors {
        let aw: Vec<&str> = anchor.iter().map(String::as_str).collect();
        let mut from = 0;
        while let Some(found) = span_position(&raw[from..], &aw).map(|i| i + from) {
            from = found + 1;
            if !recommended_at(raw, found)
                && !recommended_inside_span(raw, found)
                && !recommended_by_clause_opener(raw, found)
                && !describes_running_after(raw, found, found + aw.len())
            {
                continue;
            }
            let bare = |t: &str| t.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | '(' | ')' | ',' | ';' | ':' | '.' | '!' | '?')).to_string();
            let after: Vec<String> = raw[found + aw.len()..].iter().take(3).map(|t| bare(t)).collect();
            if let Some(first) = after.first() {
                out.push(first.clone());
                if let Some(next) = after.get(1).filter(|n| !n.starts_with('-') && !n.is_empty()) {
                    out.push(format!("{first} {next}"));
                }
            }
            out.extend(after.iter().filter_map(|t| leading_flag(t)).map(str::to_string));
        }
    }
    out
}

fn derive_all(item: &Item, root: Option<&Path>) -> Vec<Derived> {
    let candidates = gate::teeth_candidates(item);
    let spans: Vec<&str> = candidates
        .iter()
        .filter(|c| matches!(c.source, gate::CandidateSource::Backtick | gate::CandidateSource::Quoted))
        .map(|c| c.value.as_str())
        .collect();
    let anchors: Vec<String> = item
        .bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind: TargetKind::Command, value } => Some(value.split_whitespace().collect::<Vec<_>>().join(" ")),
            _ => None,
        })
        .collect();
    let mut out: Vec<Derived> = Vec::new();
    for span in &spans {
        let words: Vec<&str> = span.split_whitespace().collect();
        let mut matched = false;
        for anchor in &anchors {
            let aw: Vec<&str> = anchor.split(' ').collect();
            if words.len() > aw.len() && words[..aw.len()] == aw[..] {
                matched = true;
                out.extend(teeth_of_span(&words, aw.len(), anchor, None, &format!("the span `{span}`")));
            }
        }
        if matched {
            continue;
        }
        // (b) a span starting with a command the rule is not bound to: 1 to 3
        // words before its first flag.
        if let Some(k) = words.iter().position(|w| leading_flag(w).is_some()).filter(|k| (1..=3).contains(k)) {
            let proposed_anchor = words[..k].join(" ");
            let plain = words[..k].iter().all(|w| w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
            if plain {
                out.extend(teeth_of_span(&words, k, &proposed_anchor, Some(command(&proposed_anchor)), &format!("the span `{span}`")));
            }
        }
    }
    // (c) a prose flag within 3 tokens after a Command anchor's words.
    let tokens: Vec<String> = item
        .text
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | '(' | ')' | ',' | ';' | ':' | '.' | '!' | '?')).to_string())
        .collect();
    // A flag named in an ASIDE (in parentheses, or after "like", "e.g.", "for
    // example", "zoals" with no negating or warning word in the sentence) is
    // mentioned, not prescribed or forbidden: no tooth is built from it.
    let aside = gate::aside_tokens(&item.text);
    for anchor in &anchors {
        let aw: Vec<&str> = anchor.split(' ').collect();
        for i in 0..tokens.len() {
            if i + aw.len() > tokens.len() || !tokens[i..i + aw.len()].iter().zip(&aw).all(|(t, a)| t.eq_ignore_ascii_case(a)) {
                continue;
            }
            let from = i + aw.len();
            let window = &tokens[from..(from + 3).min(tokens.len())];
            if let Some(flag) = window
                .iter()
                .enumerate()
                .find_map(|(k, t)| leading_flag(t).filter(|_| !aside.get(from + k).copied().unwrap_or(false)))
            {
                let origin = Origin::Text(format!("the flag '{flag}' after '{anchor}' in the text"));
                out.push(Derived { check: Check::Forbidden { literals: vec![flag.to_string()] }, proposed: None, origin: origin.clone() });
                out.push(Derived { check: Check::Requires { when: anchor.clone(), required: vec![flag.to_string()], exempt: Vec::new() }, proposed: None, origin });
            }
        }
    }
    // (e) a derived contains.
    if let Some(root) = root {
        let fragments: Vec<&str> = candidates
            .iter()
            .filter(|c| matches!(c.source, gate::CandidateSource::Backtick | gate::CandidateSource::Quoted | gate::CandidateSource::Flag))
            .map(|c| c.value.as_str())
            .collect();
        let mut places: Vec<String> = item
            .bindings
            .iter()
            .filter_map(|b| match b {
                Binding::Target { kind: TargetKind::Path | TargetKind::Dir, value } => Some(value.clone()),
                _ => None,
            })
            .collect();
        places.extend(candidates.iter().filter(|c| c.source == gate::CandidateSource::Path).map(|c| c.value.clone()));
        places.dedup();
        for place in places {
            if Path::new(&place).has_root() {
                continue;
            }
            for fragment in &fragments {
                // A fragment that is a piece of the file's own path ("README"
                // in README.md) is in the file by the way it is named: no
                // tooth. So is a bare short flag.
                if place.to_lowercase().contains(&fragment.to_lowercase()) || is_bare_short_flag(fragment) {
                    continue;
                }
                if target_file(root, &place, |c| c.contains(fragment)).is_ok() {
                    out.push(Derived {
                        check: Check::Contains { path: place.clone(), literal: fragment.to_string() },
                        proposed: None,
                        origin: Origin::Text(format!("'{fragment}' in {place}")),
                    });
                }
            }
        }
    }
    let mut unique: Vec<Derived> = Vec::new();
    for d in out {
        if !unique.iter().any(|u| u.check == d.check && u.proposed == d.proposed) {
            unique.push(d);
        }
    }
    // A literal holding a placeholder ("<pad>") never appears in a real call: no
    // tooth is built on it.
    unique.retain(|d| !derived_literals(&d.check).iter().any(|l| is_placeholder_literal(l)));
    // A bare short flag ("-n", "-f") is the weakest literal there is: it is
    // dropped when another tooth with a longer literal was built (D9).
    let has_longer = unique.iter().any(|d| derived_literals(&d.check).iter().any(|l| !is_bare_short_flag(l)));
    if has_longer {
        unique.retain(|d| {
            let literals = derived_literals(&d.check);
            literals.is_empty() || !literals.iter().all(|l| is_bare_short_flag(l))
        });
    }
    unique
}

/// Whether `literal` holds an angle-bracket placeholder: `<` straight followed
/// by a letter, then letters, digits, spaces, dashes or underscores, then `>`
/// ("<pad>", "-i <keyfile>", "<the rest>"). It names whatever the reader fills
/// in, so no real call ever carries it, and a tooth built on it can never
/// refuse anything. A `<` that opens none stays a literal: "<<EOF", "< file",
/// "2>&1".
pub(crate) fn is_placeholder_literal(literal: &str) -> bool {
    let chars: Vec<char> = literal.chars().collect();
    (0..chars.len()).any(|open| {
        if chars[open] != '<' || !chars.get(open + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
            return false;
        }
        chars[open + 2..]
            .iter()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')))
            .is_some_and(|c| *c == '>')
    })
}

/// `-n`, `-f`: one dash and one letter.
fn is_bare_short_flag(literal: &str) -> bool {
    let mut chars = literal.chars();
    chars.next() == Some('-') && chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
}

/// The literals a derived check carries.
pub(crate) fn derived_literals(check: &Check) -> Vec<&str> {
    match check {
        Check::Forbidden { literals } => literals.iter().map(String::as_str).collect(),
        Check::Requires { required, .. } => required.iter().map(String::as_str).collect(),
        Check::Contains { literal, .. } => vec![literal.as_str()],
        _ => Vec::new(),
    }
}
