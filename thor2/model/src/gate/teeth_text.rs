use super::*;

// ------------------------------------------------ what a reason must say
//
// A reason that fits every rule in the store is not a reason about this one.
// on a copy of a real store: "this is a judgement rule
// and not a fixed text" was accepted on a rule about deleting one named file.
// So a reason is held to saying something checkable about THIS rule: it
// quotes a call, or it names one of the rule's own triggers. That is still
// no proof the reason is TRUE, but a reader can check it against the rule.
//
// A teeth reason (`no-literal:<why>`) settles
// nothing - THOR's trial decides whether a rule has a tooth - so the one
// reason held to this is the one `store::retract` asks of a heavy rule.

/// Whether `needle` occurs in `haystack` (both already lowercased). A needle
/// shorter than four characters must stand as its own word, so a command like
/// `gh` does not count as named inside "ghost".
pub(crate) fn mentions(haystack: &str, needle: &str) -> bool {
    let needle = needle.trim();
    if needle.is_empty() {
        return false;
    }
    if needle.chars().count() >= 4 {
        return haystack.contains(needle);
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let mut from = 0;
    while let Some(pos) = haystack[from..].find(needle) {
        let start = from + pos;
        let end = start + needle.len();
        let before_ok = haystack[..start].chars().next_back().is_none_or(|c| !is_word(c));
        let after_ok = haystack[end..].chars().next().is_none_or(|c| !is_word(c));
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

/// Whether `reason` quotes something: a span of at least three characters
/// between a matching pair of `'`, `"` or a backtick. That is where the
/// legitimate call goes ("the same fragment appears in 'git push origin
/// main'"). An unpaired apostrophe ("don't") opens nothing.
pub(crate) fn quotes_a_call(reason: &str) -> bool {
    for quote in ['\'', '"', '`'] {
        let parts: Vec<&str> = reason.split(quote).collect();
        // parts[1], parts[3], ... sit inside a pair only when a closing quote
        // follows them, which is exactly when a later part exists.
        let mut i = 1;
        while i + 1 < parts.len() {
            if parts[i].trim().chars().count() >= 3 {
                return true;
            }
            i += 2;
        }
    }
    false
}

/// Everything a reason may name to count as naming what THIS rule is about:
/// its command anchors, its files and directories (whole and by their last
/// segment), its hosts and symbols, the moments it fires at, its check's own
/// literals, and the one concrete thing its own text names
/// (`candidate_literal`). Lowercased. `pub` so a refusal elsewhere can list
/// the exact words a reader could use.
pub fn teeth_triggers(item: &Item) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: &str| {
        let s = s.trim().to_lowercase();
        if s.chars().count() >= 2 && !out.contains(&s) {
            out.push(s);
        }
    };
    for binding in &item.bindings {
        match binding {
            Binding::Moment(action) => push(action.as_str()),
            Binding::Target { kind: TargetKind::Path | TargetKind::Dir, value } => {
                push(value);
                if let Some(last) = value.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next() {
                    if last.chars().count() >= 3 {
                        push(last);
                    }
                }
            }
            Binding::Target { value, .. } => push(value),
            Binding::Always => {}
        }
    }
    if let Some(check) = &item.check {
        match check {
            Check::Forbidden { literals } | Check::AbsentAll { literals, .. } => {
                literals.iter().for_each(|l| push(l));
            }
            Check::Absent { literal, .. } | Check::Contains { literal, .. } => push(literal),
            Check::Requires { when, required, .. } => {
                push(when);
                required.iter().for_each(|r| push(r));
            }
            Check::PathExists { path } => push(path),
        }
    }
    if let Some(literal) = candidate_literal(&item.text) {
        push(&literal);
    }
    out
}

/// Whether a teeth answer's reason says something about THIS rule: it quotes
/// the legitimate call, or it names one of the rule's own triggers
/// (`teeth_triggers`). See this section's own comment for why length alone
/// never could.
pub fn reason_names_its_subject(reason: &str, item: &Item) -> bool {
    if quotes_a_call(reason) {
        return true;
    }
    let lower = reason.to_lowercase();
    teeth_triggers(item).iter().any(|t| mentions(&lower, t))
}

/// Whether `tag` answers the COMMAND version of the teeth question - see
/// ground 11 (continued, command) in `shape_problems` below for when this
/// sharper question is asked instead of the plain one `store::teeth_answer`
/// reads. Mirrors that function exactly, one prefix pair instead of the
/// other. `pub`: `ops::health`'s own doctor line counts this same
/// population and must read the identical decision, never keep a second
/// copy that could silently drift from this one.
pub fn command_teeth_answer(tag: &str) -> Option<crate::store::TeethAnswer<'_>> {
    if let Some(reason) = tag.strip_prefix(crate::store::NO_CATCH_ON_COMMAND_REASON_PREFIX) {
        return Some(crate::store::TeethAnswer::Reasoned(reason.trim()));
    }
    (tag == crate::store::NO_CATCH_ON_COMMAND_TAG).then_some(crate::store::TeethAnswer::Bare)
}

/// The text's own last sentence, split on a plain full stop followed by a
/// space: `(dropped, kept)`, where `dropped` is that sentence's own length
/// and `kept` is what the text would be with it gone. `None` for a text with
/// no such split - one sentence, nothing to name a cut with - so the caller
/// must say that plainly instead of inventing one. Feeds the char-limit
/// refusal's cheapest-cut hint below; see that ground's own comment for why
/// it exists.
///
/// A byte offset doubles as a char boundary here with no extra care needed:
/// the pattern is two single-byte ASCII characters, and no UTF-8
/// continuation byte (0x80-0xBF) can ever equal either one, so a match can
/// only ever start on a real character boundary.
pub(crate) fn last_sentence_cut(text: &str) -> Option<(usize, usize)> {
    let idx = text.rfind(". ")?;
    let kept = text[..=idx].chars().count();
    let dropped = text[idx + 2..].chars().count();
    Some((dropped, kept))
}
