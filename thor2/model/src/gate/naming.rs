use super::*;

// ------------------------------------------ the two tracks at the write
//
// FUNCTIONS ONLY, on purpose. Nothing in the write path calls anything in
// this section yet: `declare`, `revise` and `revise_weakening` above are
// untouched. The build switches these on as grounds all at once, at the same
// moment every write starts carrying a trial record - switching one on
// earlier would refuse writes the old path still makes, with no trial to
// answer them.
//
// - `literal_is_named` / `check_names_its_literals` (A4): a check's literal
//   must be named in the rule's own words. A made-up literal the rule never
//   speaks about is the leak this closes at the source.
// - `teeth_candidates` (A5's raw material): every fragment in a rule's text
//   or anchors THOR could build a tooth from.
// - `weakenings_widened` (A6): `weakenings`, widened to every Rule and
//   Orientation, plus a candidate leaving the text and the kind leaving the
//   rule track.

/// How many characters of the 300-character text naming one literal may
/// take before the A4 refusal proposes a shorter literal instead.
pub const A4_NAMING_BUDGET: usize = 120;

/// Whether `c` is written as itself when a literal is named: printable ASCII
/// or ASCII whitespace. Every other character is also named by its code
/// point (`U+2014`).
fn is_plain_ascii(c: char) -> bool {
    c.is_ascii_graphic() || c.is_ascii_whitespace()
}

/// Lowercased, every run of whitespace collapsed to one space, trimmed.
fn collapsed_lower(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// One character outside plain ASCII in the notation a text names it by,
/// lowercased for matching: `u+2014`, `u+1f600`.
fn code_point(c: char) -> String {
    format!("u+{:04x}", c as u32)
}

/// A literal split into the pieces a text names it by, in order and
/// lowercased: each run of plain ASCII (whitespace collapsed, trimmed) as
/// itself, and each other character as its code point.
/// `"\u{2500}\u{2500} end"` gives `["u+2500", "u+2500", "end"]`.
fn spelled_pieces(literal: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut run = String::new();
    for c in literal.chars() {
        if is_plain_ascii(c) {
            run.push(c);
            continue;
        }
        let ascii = collapsed_lower(&run);
        if !ascii.is_empty() {
            pieces.push(ascii);
        }
        run.clear();
        pieces.push(code_point(c));
    }
    let ascii = collapsed_lower(&run);
    if !ascii.is_empty() {
        pieces.push(ascii);
    }
    pieces
}

/// How a literal is shown in a message: as itself when it is plain ASCII,
/// else in its named form (`U+2500 U+2500 end`), so a refusal never prints a
/// glyph it is asking the writer not to type.
pub fn shown_literal(literal: &str) -> String {
    if literal.chars().all(is_plain_ascii) {
        return literal.to_string();
    }
    spelled_pieces(literal)
        .into_iter()
        .map(|p| if p.starts_with("u+") { p.to_uppercase() } else { p })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How many characters of the text naming `literal` takes: the literal
/// itself (whitespace collapsed) when it is plain ASCII, else its spelled
/// form (`shown_literal`).
pub fn naming_cost(literal: &str) -> usize {
    if literal.chars().all(is_plain_ascii) {
        return literal.split_whitespace().collect::<Vec<_>>().join(" ").chars().count();
    }
    shown_literal(literal).chars().count()
}

/// Whether `pieces` (from `spelled_pieces`) occur in `text` (already
/// `collapsed_lower`) in order, with at most one space between two pieces. A
/// code point never counts inside a longer one (`u+2014` is not named by
/// `u+20140`); a literal shorter than four characters must stand as a whole
/// word, the same rule `mentions` holds a short needle to.
fn spelled_in(text: &str, pieces: &[String], short: bool) -> bool {
    let Some(first) = pieces.first() else { return false };
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    let mut from = 0;
    while let Some(pos) = text[from..].find(first.as_str()) {
        let start = from + pos;
        from = start + first.len();
        let before = text[..start].chars().next_back();
        let blocked_before = match before {
            Some(c) if first.starts_with("u+") => c.is_ascii_alphanumeric(),
            Some(c) if short => is_word(c),
            _ => false,
        };
        if blocked_before {
            continue;
        }
        let mut at = start;
        let mut matched = true;
        for (i, piece) in pieces.iter().enumerate() {
            if i > 0 && text[at..].starts_with(' ') {
                at += 1;
            }
            if !text[at..].starts_with(piece.as_str()) {
                matched = false;
                break;
            }
            at += piece.len();
            let next = text[at..].chars().next();
            if piece.starts_with("u+") && next.is_some_and(|c| c.is_ascii_hexdigit()) {
                matched = false;
                break;
            }
        }
        if !matched {
            continue;
        }
        let after = text[at..].chars().next();
        if short && after.is_some_and(is_word) {
            continue;
        }
        return true;
    }
    false
}

/// A4: whether `text` names `literal` in its own words.
///
/// - Case does not matter, and every run of whitespace counts as one space,
///   in the text and in the literal alike.
/// - A literal shorter than four characters must stand as a whole word (the
///   same rule `mentions` holds a short trigger to): `-a` is never named by
///   `--all`, `gh` never by `ghost`.
/// - A literal outside plain ASCII is ALSO named by its code points in
///   `U+XXXX` notation: an em dash by `U+2014`, so a rule can name the glyph
///   it forbids without typing it.
/// - A literal that MIXES the two is named when its ASCII runs appear as text
///   and each other character appears as `U+XXXX`, in order, with at most one
///   space between them: `"\u{2500}\u{2500} end"` is named by
///   `U+2500 U+2500 end`, never by `end` alone.
///
/// An empty or whitespace-only literal is never named: it would be named by
/// every text.
pub fn literal_is_named(text: &str, literal: &str) -> bool {
    if literal.trim().is_empty() {
        return false;
    }
    let text = collapsed_lower(text);
    let short = literal.trim().chars().count() < 4;
    if mentions(&text, &collapsed_lower(literal)) {
        return true;
    }
    if literal.chars().all(is_plain_ascii) {
        return false;
    }
    spelled_in(&text, &spelled_pieces(literal), short)
}

/// A shorter distinctive literal to propose when naming `literal` would take
/// more than `A4_NAMING_BUDGET` characters of the text: the longest run of
/// the literal whose naming fits the budget and that occurs exactly once in
/// `file` (a contains check, when its file is known), or else that is at
/// least six characters long. `None` when naming the literal fits the budget,
/// or when no run qualifies.
pub fn shorter_literal(literal: &str, file: Option<&str>) -> Option<String> {
    if naming_cost(literal) <= A4_NAMING_BUDGET {
        return None;
    }
    // Every run of two or more occurrences stays two or more: when the whole
    // literal occurs twice in the file, no run of it occurs once.
    if file.is_some_and(|f| f.contains(literal) && !occurs_exactly_once(f, literal)) {
        return None;
    }
    let chars: Vec<char> = literal.chars().collect();
    // A run's naming costs at least one character per character, so no run
    // longer than the budget can fit it.
    let longest = (chars.len() - 1).min(A4_NAMING_BUDGET);
    for len in (1..=longest).rev() {
        for start in 0..=chars.len() - len {
            let run: String = chars[start..start + len].iter().collect();
            let run = run.trim();
            if run.chars().count() != len || naming_cost(run) > A4_NAMING_BUDGET {
                continue;
            }
            let fits = match file {
                Some(file) => occurs_exactly_once(file, run),
                None => len >= 6,
            };
            if fits {
                return Some(run.to_string());
            }
        }
    }
    None
}

/// Whether `needle` occurs in `hay` exactly once, overlapping occurrences
/// counted.
fn occurs_exactly_once(hay: &str, needle: &str) -> bool {
    let Some(first) = hay.find(needle) else { return false };
    let next_from = first + needle.chars().next().map_or(1, char::len_utf8);
    !hay[next_from..].contains(needle)
}

/// The parts of `item`'s check that A4 finds unnamed, in check order: every
/// forbidden or absent_all literal the text does not name; the absent or
/// contains literal; for requires, the trigger when it is neither one of the
/// item's own Command anchors (`requires_trigger_names_a_binding`) nor named
/// (a star trigger by its stem), and every required answer not named; for
/// path_exists, the path when it is not one of the item's own Path or Dir
/// anchors (the location guard reads exactly that pair). Empty when the item
/// carries no check or every part is named.
///
/// The one definition: `check_names_its_literals` refuses on it, and a trial
/// records it (the record's `a4`).
pub fn unnamed_literals(item: &Item) -> Vec<String> {
    let Some(check) = &item.check else { return Vec::new() };
    let text = item.text.as_str();
    let named = |literal: &String| literal_is_named(text, literal);
    match check {
        Check::Forbidden { literals } | Check::AbsentAll { literals, .. } => {
            literals.iter().filter(|l| !named(l)).cloned().collect()
        }
        Check::Absent { literal, .. } | Check::Contains { literal, .. } => {
            if named(literal) { Vec::new() } else { vec![literal.clone()] }
        }
        Check::Requires { when, required, .. } => {
            let mut out = Vec::new();
            let trimmed = when.trim();
            let stem = trimmed.strip_suffix('*').unwrap_or(trimmed).trim();
            if !requires_trigger_names_a_binding(when, &item.bindings) && !literal_is_named(text, stem) {
                out.push(when.clone());
            }
            // THE OWNER'S GO: the answer of a rule marked
            // owner-approval stands in the owner's own message, never in the
            // call - so its marker is exempt from being named in the text,
            // which says it needs the owner's explicit go instead. Naming it
            // only published the marker to every agent the rule was served to.
            if !crate::store::is_owner_approval(item) {
                // The reserved absolute-path answer is a documented form, not
                // a word the text could spell.
                out.extend(required.iter().filter(|r| r.as_str() != crate::shell::ABSOLUTE_PATH_ANSWER && !named(r)).cloned());
            }
            out
        }
        Check::PathExists { path } => {
            let anchored = item.bindings.iter().any(|b| {
                matches!(b, Binding::Target { kind: TargetKind::Path | TargetKind::Dir, value } if value == path)
            });
            if anchored { Vec::new() } else { vec![path.clone()] }
        }
    }
}

/// `'a'`, `'a', 'b'` - literals quoted for a message, each in its
/// `shown_literal` form.
pub(crate) fn quoted_list(literals: &[String]) -> String {
    literals.iter().map(|l| format!("'{}'", shown_literal(l))).collect::<Vec<_>>().join(", ")
}

/// A4 as a refusal: `Ok` when `unnamed_literals` is empty, else a refusal
/// naming every unnamed part and the fix. `file` is the content of a
/// contains check's file when the caller has it; it only shapes the
/// shorter-literal proposal (`shorter_literal`).
///
/// The words of the ground; `a4_ground` decides WHEN it refuses.
pub fn check_names_its_literals(item: &Item, file: Option<&str>) -> Result<(), Refusal> {
    let unnamed = unnamed_literals(item);
    if unnamed.is_empty() {
        return Ok(());
    }
    if let Some(Check::PathExists { path }) = &item.check {
        return Err(Refusal::new(
            format!(
                "this check's path '{path}' is not one of the rule's own path or dir anchors - a path_exists check \
                 guards only the path the rule is anchored to"
            ),
            format!("anchor the rule to '{path}' (a path or dir target with exactly that value), or drop the check"),
        ));
    }
    let mut problems = Vec::new();
    if let Some(Check::Requires { when, .. }) = &item.check {
        if unnamed.first() == Some(when) {
            problems.push(format!(
                "this requires check's trigger '{}' is neither one of the rule's own command anchors nor named in its \
                 text",
                shown_literal(when)
            ));
        }
    }
    let literals: Vec<String> = match &item.check {
        Some(Check::Requires { when, .. }) => unnamed.iter().filter(|l| *l != when).cloned().collect(),
        _ => unnamed.clone(),
    };
    if !literals.is_empty() {
        let (noun, verb) = if literals.len() == 1 { ("literal", "is") } else { ("literals", "are") };
        problems.push(format!(
            "this check's {noun} {} {verb} not named anywhere in the rule's own text - a rule's tooth has to say in \
             its own words what it refuses",
            quoted_list(&literals)
        ));
    }
    let mut fix = if unnamed.len() == 1 {
        "put it in the text, or drop the check".to_string()
    } else {
        "put them in the text, or drop the check".to_string()
    };
    if unnamed.iter().any(|l| !l.chars().all(is_plain_ascii)) {
        fix.push_str(
            ". A character outside plain ASCII is named by its code point, written as shown here (U+2014 for an \
             em dash)",
        );
    }
    let contains_file = if matches!(item.check, Some(Check::Contains { .. })) { file } else { None };
    for literal in &unnamed {
        let cost = naming_cost(literal);
        if cost <= A4_NAMING_BUDGET {
            continue;
        }
        match shorter_literal(literal, contains_file) {
            Some(shorter) => fix.push_str(&format!(
                ". Naming '{}' takes {cost} of the text's {MAX_TEXT_CHARS} characters - use the shorter literal \
                 '{}' instead, and name that",
                shown_literal(literal),
                shown_literal(&shorter)
            )),
            None => fix.push_str(&format!(
                ". Naming '{}' takes {cost} of the text's {MAX_TEXT_CHARS} characters - choose a shorter literal \
                 that still marks the mistake, and name that",
                shown_literal(literal)
            )),
        }
    }
    Err(Refusal::new(problems.join("; "), fix))
}

/// THE A4 GROUND: a Rule or
/// Orientation whose check names a literal its own text does not name is
/// refused - but only by a write that attaches or changes that check, or
/// whose text change makes a literal that WAS named unnamed (K23). A write
/// that leaves both alone (a pin, an unpin, a tag, an unrelated text edit)
/// never refuses on an older failure: it lands, and the trial leaves the
/// item undecided with the reason.
///
/// `before` is the item as it stood (`None` for a new item); `file` is the
/// content of a contains check's file when the caller has it (only for the
/// shorter-literal proposal). The one place that decides when A4 refuses:
/// `declare`, `model::store`'s revise paths and THOR's own trial all call it.
pub fn a4_ground(before: Option<&Item>, updated: &Item, file: Option<&str>) -> Result<(), Refusal> {
    if !updated.kind.can_fire() || updated.check.is_none() {
        return Ok(());
    }
    let unnamed = unnamed_literals(updated);
    if unnamed.is_empty() {
        return Ok(());
    }
    let Some(before) = before else { return check_names_its_literals(updated, file) };
    if before.check != updated.check {
        return check_names_its_literals(updated, file);
    }
    let was = if before.kind.can_fire() { unnamed_literals(before) } else { Vec::new() };
    let newly: Vec<String> = unnamed.iter().filter(|l| !was.contains(l)).cloned().collect();
    if newly.is_empty() {
        return Ok(());
    }
    let (noun, verb) = if newly.len() == 1 { ("literal", "is") } else { ("literals", "are") };
    Err(Refusal::new(
        format!(
            "the check's {noun} {} {verb} no longer named in the text - this revise takes {} out of the rule's own \
             words, and a rule's tooth has to say in its own words what it refuses",
            quoted_list(&newly),
            if newly.len() == 1 { "it" } else { "them" }
        ),
        "keep it named in the text, or clear the check in the same revise (clear_check) with a because saying why",
    ))
}
