//! Checked evidence: a claimed check must name a real commit or a real line of a real file.

use super::*;

// ------------------------------------------------------- checked evidence
//
// THE ESCAPE THIS CLOSES. `checked-claim-needs-evidence`
// accepts a `path:line` citation as evidence, twice over: the `path_line`
// pattern above, and literal `none_of` terms such as ".rs:". Both only look at
// the SHAPE, so an answer could type any file name and any line number, never
// having opened either, and walk through a rule whose whole job is to catch a
// claim of checking that nobody checked.
//
// So when the caller can look (it knows the session's working directory and
// hands over an `EvidenceLookup`), a citation only counts when it names a real
// file under that directory and a line that file really has. A citation that
// does not check out counts for nothing: it is blanked from the text the
// rule's escapes are read in, so neither the pattern nor a literal term inside
// it (".rs:", a hex-looking file name the `commit_sha` shape would take for a
// sha) can let the answer through.
//
// THE SAME DAY, THE REST OF THE ESCAPES. The rule's other evidence words were
// still read by shape: the literals "commit ", "line " and "regel " (anywhere -
// "pipeline " carries "line ", "vuistregel " carries "regel "), any typed
// sha-shaped token through `commit_sha`, and a bare "name.rs:" with no line at
// all through the ".rs:" literal. When the caller can look, each of them now
// counts only when it is real, the way a citation does:
// - a sha-shaped token, and the literal "commit", count only when a token names
//   a commit that exists in the working directory's git repository. Where no
//   repository answers (no git, no repository there), a sha cannot be looked up
//   and is judged by its shape, as before - the same stance as a citation with
//   no working directory to look in;
// - the literals "line"/"regel" count only for a line number that a file named
//   on the same line of the answer really has ("line 3 of src/lib.rs", "regel 4
//   van src/lib.rs", "src/lib.rs, line 3");
// - an extension literal such as ".rs:" counts only inside a citation that
//   checked out.
// Everything else stays as it was: the honest escapes ("not checked"), and a
// rule that names neither `path_line` nor `commit_sha` among its
// `none_of_patterns` - it never treated a citation or a sha as evidence, so
// there is nothing to check. Without a way to look, every escape is judged by
// its shape exactly as before.
//
// KNOWN LIMIT, stated rather than left to be rediscovered: a commit of ANOTHER
// repository than the working directory's does not count, the same way a file
// outside the working directory does not. An answer about another repository
// names a real line under the working directory, or says plainly that it was
// not checked.
//
// This file does no I/O of its own: the lookups are the caller's (see
// `serve::evidence`, `cited_line_exists` and `real_commits`: the Stop hook and the sweep use the same two).

/// How the caller looks evidence up, handed in because this file does no I/O.
pub struct EvidenceLookup<'a> {
    /// Whether `path` names a real file under the session's working directory
    /// with at least `line` lines.
    pub line_exists: &'a dyn Fn(&str, u64) -> bool,
    /// Which of `candidates` (lowercase sha-shaped tokens) name a real commit
    /// in the working directory's git repository - `None` when no repository
    /// answers, so the caller cannot look.
    pub real_commits: &'a dyn Fn(&[String]) -> Option<HashSet<String>>,
}

/// At most this many distinct sha-shaped tokens, and this many line-number
/// lookups, are tried for one answer: enough for any real report, and a bound
/// on the work one hook call can be made to do.
const MAX_SHA_LOOKUPS: usize = 16;
pub(crate) const MAX_LINE_LOOKUPS: usize = 24;

/// The line lookups of one answer: each distinct (file, line) is asked once, and at most
/// `MAX_LINE_LOOKUPS` distinct ones are asked at all; a citation past that is not checked, so it
/// counts as unverified.
struct LineLookups<'a> {
    ask: &'a dyn Fn(&str, u64) -> bool,
    answered: HashMap<(String, u64), bool>,
}

impl<'a> LineLookups<'a> {
    fn new(ask: &'a dyn Fn(&str, u64) -> bool) -> Self {
        Self { ask, answered: HashMap::new() }
    }

    fn exists(&mut self, path: &str, line: u64) -> bool {
        if let Some(&known) = self.answered.get(&(path.to_string(), line)) {
            return known;
        }
        if self.answered.len() >= MAX_LINE_LOOKUPS {
            return false;
        }
        let found = (self.ask)(path, line);
        self.answered.insert((path.to_string(), line), found);
        found
    }
}

/// A `path:line` citation as written in the ORIGINAL reply (a file name keeps
/// its case, which matters on most systems): the same shape as `path_line`,
/// plus an optional drive letter in front so an absolute Windows path is read
/// whole.
fn citation_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:\b[a-z]:)?[a-z0-9_./\\~-]+\.[a-z0-9]{1,8}:\d+").unwrap())
}

/// "line 3", "lines 3-9", "regel 4", "regels 4 tot 9": the number a line
/// reference names.
fn line_reference_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:lines?|regels?)\s+(\d{1,12})\b").unwrap())
}

/// A file name with an extension, as a line reference names it: the citation
/// shape without its `:line`.
fn file_name_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:\b[a-z]:)?[a-z0-9_./\\~-]*[a-z0-9_]\.[a-z0-9]{1,8}\b").unwrap())
}

/// What a reply's evidence turned out to prove.
pub(crate) struct CheckedEvidence {
    /// The citations that name a real line of a real file, lowercased.
    pub(crate) verified_citations: Vec<String>,
    /// Whether a sha-shaped token names a real commit: `Some` when the caller
    /// could look, `None` when it could not (judged by shape then).
    pub(crate) real_sha: Option<bool>,
    /// Whether a "line N"/"regel N" names a line a file on the same line of
    /// the answer really has.
    pub(crate) real_line_reference: bool,
    /// What did not check out, as written, for the reason.
    pub(crate) unverified: Vec<String>,
    /// The reply with every unverified citation blanked, as a haystack - what
    /// a verifying rule's escapes are read in.
    pub(crate) escapes_lower: String,
}

pub(crate) fn check_evidence(message: &str, lookup: &EvidenceLookup) -> CheckedEvidence {
    let mut verified_citations = Vec::new();
    let mut unverified = Vec::new();
    let mut lines = LineLookups::new(lookup.line_exists);
    let mut kept = String::with_capacity(message.len());
    let mut last = 0;
    for m in citation_regex().find_iter(message) {
        let (path, line) = m.as_str().rsplit_once(':').expect("the pattern always ends in ':' and digits");
        // A number too long for u64 names no real line either.
        if lines.exists(path, line.parse::<u64>().unwrap_or(u64::MAX)) {
            verified_citations.push(m.as_str().to_lowercase());
            continue;
        }
        unverified.push(m.as_str().to_string());
        kept.push_str(&message[last..m.start()]);
        kept.push(' ');
        last = m.end();
    }
    kept.push_str(&message[last..]);
    let escapes_lower = haystack(&kept);

    let real_line_reference = check_line_references(message, &mut lines, &mut unverified);

    let mut candidates: Vec<String> = Vec::new();
    for m in commit_sha_regex().find_iter(&escapes_lower) {
        let s = m.as_str();
        let shaped = s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic());
        // A real sha can be all digits (its first eight characters are, one
        // commit in forty-three); written next to "commit" or "sha" it is
        // asked of the repository, which is the judge. Bare, it is a number.
        if (shaped || named_as_a_commit(&escapes_lower, m.start())) && !candidates.iter().any(|c| c == s) && candidates.len() < MAX_SHA_LOOKUPS {
            candidates.push(s.to_string());
        }
    }
    // Asked even with no candidates: whether a repository answers at all
    // decides how the bare word "commit" is read.
    let real_sha = (lookup.real_commits)(&candidates).map(|real| {
        for c in candidates.iter().filter(|c| !real.contains(*c)) {
            unverified.push(format!("{c} (no such commit in this repository)"));
        }
        !real.is_empty()
    });
    CheckedEvidence { verified_citations, real_sha, real_line_reference, unverified, escapes_lower }
}

/// Whether the text just before `start` is the word commit, sha, hash, rev or
/// revision (white space, a colon, a hash sign, quotes, backticks and an open
/// bracket allowed in between), as a whole word.
fn named_as_a_commit(haystack_lower: &str, start: usize) -> bool {
    let before = haystack_lower[..start].trim_end_matches(|c: char| c.is_whitespace() || ":#`'\"(".contains(c));
    ["commit", "sha", "hash", "revision", "rev"].iter().any(|word| {
        before.strip_suffix(word).is_some_and(|rest| !rest.chars().next_back().is_some_and(char::is_alphanumeric))
    })
}

/// Whether some "line N"/"regel N" in `message` names a line that a file named
/// on the same line of the answer really has. A reference that names no file
/// there, or none that has that line, goes into `unverified`.
fn check_line_references(message: &str, lines: &mut LineLookups, unverified: &mut Vec<String>) -> bool {
    for m in line_reference_regex().captures_iter(message) {
        let whole = m.get(0).expect("group 0 always exists");
        let line: u64 = m[1].parse().unwrap_or(u64::MAX);
        let text_line_start = message[..whole.start()].rfind('\n').map_or(0, |i| i + 1);
        let text_line_end = message[whole.end()..].find('\n').map_or(message.len(), |i| whole.end() + i);
        for file in file_name_regex().find_iter(&message[text_line_start..text_line_end]) {
            if lines.exists(file.as_str(), line) {
                return true;
            }
        }
        unverified.push(whole.as_str().to_string());
    }
    false
}

/// Whether this rule takes a citation or a sha as evidence, which is what
/// makes its evidence worth checking.
pub(crate) fn takes_evidence(rule: &OptInRule) -> bool {
    rule.none_of_patterns.iter().any(|p| p == "path_line" || p == "commit_sha")
}

/// `pattern_escaped` for a rule whose evidence was checked: `path_line` holds
/// only for a citation that checked out, `commit_sha` only for a real commit
/// (by shape when no repository answers), and every other shape is read in
/// the reply with the unverified citations blanked.
pub(crate) fn pattern_escaped_checked(rule: &OptInRule, checked: &CheckedEvidence) -> bool {
    rule.none_of_patterns.iter().any(|name| match name.as_str() {
        "path_line" => !checked.verified_citations.is_empty(),
        "commit_sha" => checked.real_sha.unwrap_or_else(|| contains_commit_sha(&checked.escapes_lower)),
        other => pattern_matches(other, &checked.escapes_lower),
    })
}

/// The evidence a literal `none_of` term stands for, when it stands for any:
/// the word "commit", a line word, or a file extension followed by a colon.
enum EvidenceWord {
    Commit,
    Line,
    ExtensionColon,
}

fn evidence_word(term_lower: &str) -> Option<EvidenceWord> {
    match term_lower.trim() {
        "commit" | "commits" => Some(EvidenceWord::Commit),
        "line" | "lines" | "regel" | "regels" => Some(EvidenceWord::Line),
        t if t.len() >= 3
            && t.starts_with('.')
            && t.ends_with(':')
            && t[1..t.len() - 1].chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            Some(EvidenceWord::ExtensionColon)
        }
        _ => None,
    }
}

/// The `none_of` side of a rule whose evidence was checked: an evidence word
/// counts only when what it stands for is real (see this section's own
/// comment); every other term is read in the reply with the unverified
/// citations blanked, as before.
pub(crate) fn none_of_escaped_checked(rule: &Rule, checked: &CheckedEvidence) -> bool {
    rule.none_of.iter().any(|term| {
        let t = term.to_lowercase();
        match evidence_word(&t) {
            Some(EvidenceWord::Commit) => checked.real_sha.unwrap_or_else(|| checked.escapes_lower.contains(&t)),
            Some(EvidenceWord::Line) => checked.real_line_reference,
            Some(EvidenceWord::ExtensionColon) => checked.verified_citations.iter().any(|c| c.contains(&t)),
            None => checked.escapes_lower.contains(&t),
        }
    })
}
