use super::*;

// ---------------------------------------------------------------------------
// Write-time WARNINGS: a smell worth a second look, never a reason to stop a
// write. Everything above this banner can refuse a declaration; nothing
// below it can. Two classes, both measured on a real store, neither provable
// from an item's own fields the certain way a refusal ground must be (see
// `Warning`'s own doc comment for why that line matters):
//
//   1. A falsifier that is ALREADY TRUE the moment it is written is a
//      guaranteed false alarm later, and nothing today checks a falsifier
//      against the text it is meant to guard - only that one exists at all
//      (ground 10, above). Whether a falsifier truly contradicts or restates
//      the text is a judgement call free text cannot settle mechanically.
//      What CAN be settled mechanically, and is settled below, is the
//      degenerate case: a falsifier built entirely out of words the text
//      itself already uses cannot be naming an observation distinct from
//      what the text already claims, so it cannot do a falsifier's one job.
//      General contradiction detection (text now reading "without a space"
//      against a falsifier still reading "wrong as soon as a format other
//      than with a space appears") is deliberately NOT attempted here - see
//      `falsifier_restates_text_warning`'s own doc comment for why, and
//      ground 7's removal note in `gate/source_refs.rs` for the precedent: a
//      plausible-sounding rule with no corpus behind it is exactly how a
//      false-positive rate nobody measured gets shipped.
//
//   2. A check that cannot fail is worse than no check at all (ground 18's
//      own doc comment already makes this case for a refusal; the same
//      reasoning applies one notch down, to a check that is merely weak
//      rather than provably useless). Two of the four sub-cases measured on
//      a real 127-check corpus are decidable from the check's own fields,
//      with no file to read: a literal pulled from its own check path's
//      filename (`filename_overlap_warning`), and a literal under 8
//      characters (`short_literal_warning`). The other two - a literal with
//      25 or more occurrences in the file, and a literal that only ever
//      appears inside a comment - need the file's actual content, which
//      this gate never reads (see `check.rs`'s own module doc comment: that
//      runner ends at the model boundary, and this module sits above even
//      that). Those two belong beside `crate::check::run`, in a tool that
//      already opens the file - `serve/examples/check_census.rs` is the
//      natural home; this module does not grow a filesystem dependency to
//      reach them.
// ---------------------------------------------------------------------------

/// A write-time observation that never blocks. Unlike `Refusal`, nothing
/// returns a `Warning` as an `Err`, and `declare`/`revise` above never
/// produce one - a caller that wants both calls `declare`/`revise` for the
/// hard gate and `warnings` (below) for this, separately, and a write that
/// passes the first must never be stopped by anything the second reports.
///
/// The line this module draws between the two kinds of signal: a `Refusal`
/// requires the SHAPE alone to settle the question, with no real case going
/// the other way (see ground 18's own doc comment: "shorter than three
/// characters AND entirely ASCII alphanumeric" refuses only what can never,
/// in any real case, prove anything). A `Warning` is for exactly the cases
/// that doctrine rules out of a refusal: real, measured, but not certain - a
/// smell that is often right and sometimes wrong. Promoting one of these to
/// a refusal on the strength of the same evidence is the mistake ground 7
/// already made once, reasoned rather than measured, refusing 19% of a real
/// corpus to catch a 0.7% defect; its removal note in `gate/source_refs.rs` is
/// the reason that mistake is not repeated here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub problem: String,
    pub advice: String,
}

impl Warning {
    fn new(problem: impl Into<String>, advice: impl Into<String>) -> Self {
        Self { problem: problem.into(), advice: advice.into() }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} - {}", self.problem, self.advice)
    }
}

/// A word significant enough to compare a falsifier against its own item's
/// text: alphanumeric only, split on everything else, at least this many
/// characters long. Not measured - there is no corpus of falsifier/text
/// pairs to measure against yet, so this is reasoned the same way
/// `MAX_CHECK_FILE_BYTES` is (see that constant's own doc comment): short
/// enough to keep real content words ("format", "config", "space"), long
/// enough to drop most English AND Dutch stopwords ("the", "een", "dat",
/// "van") without building or maintaining a stopword list for either
/// language.
const MIN_SIGNIFICANT_WORD_CHARS: usize = 4;

/// How many significant words a falsifier must contain before "every one of
/// them already appears in the text" counts as a real signal. Below it, one
/// coincidentally shared word (a project name, a shared noun) would fire the
/// warning on almost no evidence at all. Not measured, reasoned the same way.
const MIN_SIGNIFICANT_FALSIFIER_WORDS: usize = 3;

/// The lowercased, alphanumeric-only words of `text` that are at least
/// `MIN_SIGNIFICANT_WORD_CHARS` long, as a set - order and repetition both
/// thrown away on purpose, since only "does this word appear at all" matters
/// to the comparison this feeds.
fn significant_words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_SIGNIFICANT_WORD_CHARS)
        .map(str::to_lowercase)
        .collect()
}

/// WARNING - a falsifier that uses no word beyond what the text already
/// uses cannot be naming an observation the text does not already make, so
/// it cannot do the one thing a falsifier exists to do: name what would
/// prove the fact wrong.
///
/// This narrows, and never fully closes, (see this section's own
/// banner comment above): a falsifier left stale after the text it guards
/// was corrected, measured twice on a real store - text corrected to read
/// "without a space" while the falsifier still read "wrong as soon as a
/// format other than with a space appears", and a fact about a config file
/// that had already stopped pointing at the system its falsifier named.
/// Neither example is a literal duplicate, and this function does not claim
/// to catch either one directly - general contradiction detection needs real
/// language understanding, not a word-overlap count, and this module has
/// already learned once (ground 7's removal note in `gate/source_refs.rs`) what shipping a
/// plausible-sounding, unmeasured rule like that costs. What IS safe to
/// catch mechanically is the narrower, degenerate case this same failure
/// class also produces: a falsifier that was never rewritten at all, and
/// just echoes the text's own words back - which can never be true only
/// sometimes, the way a genuine contradiction can, so flagging it costs
/// nothing when it turns out fine.
fn falsifier_restates_text_warning(text: &str, falsifier: &str) -> Option<Warning> {
    let falsifier_words = significant_words(falsifier);
    if falsifier_words.len() < MIN_SIGNIFICANT_FALSIFIER_WORDS {
        return None;
    }
    let text_words = significant_words(text);
    if falsifier_words.iter().all(|word| text_words.contains(word)) {
        return Some(Warning::new(
            format!("the falsifier uses no word the text does not already use ('{falsifier}')"),
            "name an observation the text does not already assert, and confirm it is not already true right now - a falsifier that is already true when it is written is a guaranteed false alarm later",
        ));
    }
    None
}

/// The write-time warning half of ground 10 (a falsifier is required for a
/// Rule/Orientation): gated on `Kind::can_fire` for the identical reason
/// ground 10 itself is - a Report/Lookup/Chunk's falsifier, if it carries
/// one at all, is never the thing standing between a stale claim and a
/// reader, so this has nothing useful to say about one. Safe to call on an
/// item `declare` would also refuse for an unrelated reason (a missing
/// falsifier, say): this only ever looks at the two fields it names.
pub fn falsifier_warnings(item: &Item) -> Vec<Warning> {
    if !item.kind.can_fire() {
        return Vec::new();
    }
    let Some(falsifier) = item.falsifier.as_deref().map(str::trim).filter(|f| !f.is_empty()) else {
        return Vec::new();
    };
    falsifier_restates_text_warning(&item.text, falsifier).into_iter().collect()
}

/// A filename or check literal boiled down to its bare letters and digits,
/// lowercased - "RELEASE-CHECKLIST", "Release Checklist" and
/// "release_checklist" all collapse to the same value, since none of that
/// punctuation is what makes two names "the same word" to a reader.
fn alnum_lowercase(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Below this many characters, a match between a literal and a filename
/// token is as likely to be coincidence as content - reuses ground 18's own
/// three-character boundary (`proves_something`) rather than a second,
/// independently chosen number.
const MIN_FILENAME_OVERLAP_CHARS: usize = 3;

/// The check path's own file name, boiled down two ways: as one
/// punctuation-free blob (`.0`, so "ReleaseChecklist" can match a
/// multi-word stem in one go), and as the individual words the stem's own
/// separators mark out (`.1`, so "RELEASE" alone can match one word of a
/// longer stem). The extension is dropped first - a `.md`/`.rs`/`.json`
/// suffix is a file TYPE, shared by thousands of files, never a name. Only
/// the file's own base name counts, never a directory it sits in:
/// `normalize::last_segment` (the same helper `check_target_binding` already
/// trusts for "the part a sentence realistically names") drops every
/// directory component before either shape below is built.
fn filename_stem_shapes(path: &str) -> (String, Vec<String>) {
    let normalized = normalize_target(path);
    let file_name = last_segment(&normalized);
    let stem = match file_name.rfind('.') {
        Some(0) | None => file_name,
        Some(idx) => &file_name[..idx],
    };
    let whole = alnum_lowercase(stem);
    let tokens = stem.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(alnum_lowercase).collect();
    (whole, tokens)
}

/// WARNING - a literal that is itself (a word of) its own check path's
/// filename is a `PathExists` check wearing a disguise: a file's own name
/// tends to appear somewhere in that file - a title, a heading, a module doc
/// comment - regardless of whatever the check is actually meant to guard.
///
/// Flags what a real 127-check corpus showed: 11 checks
/// searched a file for a literal that was a word straight out of that same
/// file's own name - "RELEASE" checked for inside RELEASE-CHECKLIST.md.
///
/// Never a refusal: plenty of real symbols and constants legitimately share
/// a word with the file that defines them (a check for "Config" inside
/// warnings.rs is not automatically weak) - the shape proves a smell, not a
/// defect, exactly `Warning`'s own line between the two kinds of signal.
fn filename_overlap_warning(path: &str, literal: &str) -> Option<Warning> {
    let literal_norm = alnum_lowercase(literal);
    if literal_norm.chars().count() < MIN_FILENAME_OVERLAP_CHARS {
        return None;
    }
    let (stem_whole, stem_tokens) = filename_stem_shapes(path);
    let matches = literal_norm == stem_whole || stem_tokens.contains(&literal_norm);
    if matches {
        return Some(Warning::new(
            format!("the check literal '{literal}' is also a word in its own check path's filename ('{path}')"),
            "a word pulled from a file's own name tends to appear in that file no matter what it says - confirm this really proves the fact, or name a phrase the file's content alone would prove",
        ));
    }
    None
}

/// Below this length, an ordinary (letters-and-digits-only) literal is a
/// smell worth a second look - not a hard cutoff the way ground 18's
/// stricter, sub-three-character boundary is (`proves_something`), and
/// deliberately given, not derived: measured on a real 127-check corpus, 5
/// checks used a literal of 6 characters or fewer, none of them provably
/// empty of meaning the way ground 18's own boundary requires, all of them
/// weak enough that a reviewer would want a second look.
pub const SHORT_LITERAL_WARNING_CHARS: usize = 8;

/// WARNING - ground 18's REFUSAL above only fires on proof: shorter than
/// three characters AND entirely ordinary. This is the same shape, widened
/// to a warning band up to `SHORT_LITERAL_WARNING_CHARS`, and the "entirely
/// ordinary" half of the condition is kept for the identical reason ground
/// 18 keeps it: a single punctuation character (an em dash, a curly quote)
/// is exactly as distinctive at length one as this whole system's own
/// typography rule already proves, and pure whitespace can be a deliberate
/// thing to search for (`check_single_literal`'s own doc comment) - neither
/// is a smell just because it is short.
fn short_literal_warning(literal: &str) -> Option<Warning> {
    if literal.is_empty() {
        // Ground 13 already refuses this outright, with a clearer message
        // than a length smell would give.
        return None;
    }
    let len = literal.chars().count();
    let ordinary = literal.chars().all(|c| c.is_ascii_alphanumeric());
    if ordinary && len < SHORT_LITERAL_WARNING_CHARS {
        return Some(Warning::new(
            format!(
                "the check literal '{literal}' is {len} characters, under the {SHORT_LITERAL_WARNING_CHARS}-character smell threshold"
            ),
            "a short, ordinary literal is more likely to occur by coincidence than to prove the one thing this check is meant to guard - a longer, more specific phrase proves the same fact more safely, if one exists",
        ));
    }
    None
}

/// The write-time warning half of a `Check`: every literal a check carries,
/// run through both smells above. `PathExists` carries no literal at all, so
/// it never has anything to say here. `Forbidden` carries no path (see
/// `Check::Forbidden`'s own doc comment) - `filename_overlap_warning` never
/// runs for it, by construction, since there is no path to compare a literal
/// against, not because of an extra condition written here to skip it.
pub fn check_warnings(check: &Check) -> Vec<Warning> {
    let mut out = Vec::new();
    match check {
        Check::PathExists { .. } => {}
        // Nothing to warn about: there is no path to overlap with, and both
        // literals are the caller's own words about the call it is making.
        Check::Requires { .. } => {}
        Check::Contains { path, literal } | Check::Absent { path, literal } => {
            out.extend(short_literal_warning(literal));
            out.extend(filename_overlap_warning(path, literal));
        }
        Check::AbsentAll { path, literals } => {
            for literal in literals {
                out.extend(short_literal_warning(literal));
                out.extend(filename_overlap_warning(path, literal));
            }
        }
        Check::Forbidden { literals } => {
            for literal in literals {
                out.extend(short_literal_warning(literal));
            }
        }
    }
    out
}

/// Every write-time warning `item` produces - the one function a caller
/// needs, mirroring `declare` as the one function a caller needs for the
/// hard gate. Advisory only: nothing here is wired into `store::declare` or
/// `store::revise` (see this crate's `store` module) - a `Warning` is meant
/// to be shown alongside a successful write, never to change whether one
/// happens, and wiring that display in is a decision for whatever sits above
/// this crate, not for the gate itself to force.
pub fn warnings(item: &Item) -> Vec<Warning> {
    let mut out = falsifier_warnings(item);
    if let Some(check) = &item.check {
        out.extend(check_warnings(check));
    }
    out
}
