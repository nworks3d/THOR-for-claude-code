use super::*;

// GROUND 7 WAS HERE, AND THE DATA KILLED IT.
//
// The rule was "a Target must be named in the item's own sentence, otherwise
// the binding is noise". It was reasoned, not measured. Run over 2962 real
// extracted items it refused 566 of them (19%), and every sampled refusal was
// a correctly bound, useful item:
//
//   target lib/analyze.js <- "Capt machine-volumes op de safe envelope."
//   target consumer-orders.test.js
//                          <- "Zet alle imports voor de eerste test-aanroep."
//   target docs/BUILD-NOTES.md
//                          <- "De veiligheidswaarschuwingen hier... nooit afzwakken."
//
// A sentence delivered AT a file does not repeat that file's name - supplying
// that context is what delivery is for, and "hier" is a correct way to write it.
// Meanwhile the failure this rule guarded against was already measured on the
// same corpus: of 143 anchored notes exactly 1 pointed somewhere wrong (0.7%),
// and that one had a vague anchor, not a wrong path. Refusing 19% to prevent
// 0.7% is a bad trade, and a first widening attempt (accept the file name
// alone) recovered only 92 of the 566 - the shape of the rule was wrong, not
// its strictness.
//
// R9 says a compensating mechanism is a reported design failure, so this is not
// patched with an exception list. It is removed, and the numbers are in
// RESULTS.md. Ground 8 stays: a binding that matches EVERYTHING is a real
// failure, and it caught 7 real cases on the same run.
//
// What ground 7 was groping for still exists, but it is the opposite test and
// it is not mechanical: erase the target name from a sentence that does carry
// it, and if the sentence stays true and complete, the binding is noise. That
// needs a model, so it belongs in the extraction contract, not in a write gate.

/// Words that introduce a line-number reference: English "line" and the
/// Dutch "regel". Matched case-insensitively and only when the next token
/// is a plain integer (see `plain_integer`), so "line up", a "regel" meaning
/// "a rule", and "regel " (a date) never match.
const LINE_NUMBER_WORDS: &[&str] = &["line", "regel"];

/// A conservative set of source/text file extensions that recognise a
/// "file.ext:93" line-number suffix (e.g. "guard.rs:610"). Deliberately
/// narrow and letters-only: a wider match would also catch a host:port like
/// "quote.example.com:8080" or an IP:port like "127.0.0.1:8080" - a missed
/// case is acceptable here, a false refusal is not.
pub const FILE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "java", "rb", "php", "c", "h",
    "cpp", "hpp", "cc", "cs", "swift", "kt", "scala", "sh", "ps1", "psm1", "md", "txt", "json",
    "toml", "yaml", "yml", "html", "htm", "css", "scss", "sql", "vue", "lua",
];

/// A whitespace-delimited token stripped of the punctuation that commonly
/// wraps or follows one - "(L93)", "line 93,", "guard.rs:610." - while
/// leaving internal characters (the ':' and '.' the checks below key on)
/// untouched.
fn strip_edge_punctuation(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Whether `token` is exactly a capital 'L' followed by one or more digits
/// and nothing else: "L93" matches, "XL93" does not (does not start with
/// 'L'), and "L93x" does not (something other than a digit after the 'L').
fn is_capital_l_line_token(token: &str) -> bool {
    if !token.starts_with('L') || token.len() < 2 {
        return false;
    }
    token[1..].bytes().all(|b| b.is_ascii_digit())
}

/// Whether `token` ends in ":<digits>" directly attached to a filename-
/// looking stem (a '.' followed by a known extension): "guard.rs:610"
/// matches, "127.0.0.1:8080" does not (the "extension" "1" is not a
/// letter), and "quote.example.com:8080" does not ("com" is not a known
/// source/text extension).
fn looks_like_file_line_suffix(token: &str) -> bool {
    let colon_idx = match token.rfind(':') {
        Some(idx) => idx,
        None => return false,
    };
    let (before, after) = (&token[..colon_idx], &token[colon_idx + 1..]);
    if after.is_empty() || !after.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let dot_idx = match before.rfind('.') {
        Some(idx) => idx,
        None => return false,
    };
    let (stem, ext) = (&before[..dot_idx], &before[dot_idx + 1..]);
    if stem.is_empty() || ext.is_empty() {
        return false;
    }
    FILE_EXTENSIONS.contains(&ext.to_lowercase().as_str())
}

/// Extensions that name PROGRAM SOURCE - a file that only exists inside one
/// repository. Deliberately not the same list as `FILE_EXTENSIONS` above:
/// that one recognises a line-number suffix and can afford to be wide, this
/// one decides a REFUSAL (ground 19), so it holds only what a repository
/// compiles or runs.
///
/// Configuration, documentation and operator scripts are left out on
/// purpose, and the measurement is why. On the owner's store, 59 of 421
/// global items name a file. Of those, the ones naming `settings.json`,
/// `CLAUDE.md`, `AGENTS.md`, `scripts/check-private-data.sh`,
/// `docker-compose.yml` or `ship-once.ps1` were all correctly global: they
/// are about the machine, or about every repository at once. Refusing those
/// would have been roughly 46 false refusals to catch 9 real ones. Program
/// source has no such counter-examples: not one global item named a `.rs`
/// file for a reason that survived reading.
const SOURCE_CODE_EXTENSIONS: &[&str] = &[
    "rs", "py", "go", "java", "rb", "php", "c", "h", "cpp", "hpp", "cc", "cs", "swift", "kt",
    "scala", "vue", "sql",
];

/// The JavaScript/TypeScript family, where a BARE token names a LIBRARY far
/// more often than a file: "Chart.js", "Node.js", "Vue.js". Measured on the
/// owner's store, 4 of the 5 bare `.js` tokens in global items were the
/// Chart.js library and every real repository file among them carried a
/// directory ("server/lib/pdf.js"). So these count only when the token also
/// carries a path separator - a deliberate miss on a bare "server.js",
/// because this gate's rule throughout is that a missed case is acceptable
/// and a false refusal is not.
const PATH_REQUIRED_EXTENSIONS: &[&str] = &["js", "jsx", "mjs", "cjs", "ts", "tsx"];

/// File names an ecosystem gives to EVERY project of its kind and that are run or read as a
/// tool: `python manage.py migrate`, `pip install` reading `setup.py`, cargo running
/// `build.rs`. Written with no folder, such a name is a convention, not one repository's
/// source, so a note for every project may name it ("run `manage.py migrate` before the
/// tests" must not be refused as naming a file "which exists in only one").
const CONVENTIONAL_FILE_NAMES: &[&str] =
    &["setup.py", "manage.py", "conftest.py", "__init__.py", "__main__.py", "noxfile.py", "build.rs"];

/// The source file `token` names, if it names one. `None` for anything with
/// no extension, an extension this does not treat as program source, a bare
/// role name every project has one of (`main.rs`, `mod.rs` - see
/// [`is_bare_role_name`]), a JS/TS-family name with no directory in it, or a
/// wildcard pattern.
///
/// The wildcard case is the fifth false-positive class the measurement found:
/// a global rule about pinning ESP32 library versions ends "anders faalt de
/// build op een ontbrekende esp32-hal-*.h header". That names a header the
/// toolchain ships, in a whole family of them, in no repository at all. A
/// pattern names a class of files; this ground is only ever about ONE file
/// that lives in ONE repository.
pub(crate) fn source_file_in_token(token: &str) -> Option<&str> {
    if token.contains('*') || token.contains('?') {
        return None;
    }
    let dot = token.rfind('.')?;
    let (stem, ext) = (&token[..dot], &token[dot + 1..]);
    if stem.is_empty() || ext.is_empty() {
        return None;
    }
    let ext = ext.to_lowercase();
    let normalized = token.replace('\\', "/");
    let has_directory = normalized.contains('/');
    let known = if SOURCE_CODE_EXTENSIONS.contains(&ext.as_str()) {
        true
    } else if PATH_REQUIRED_EXTENSIONS.contains(&ext.as_str()) {
        has_directory
    } else {
        false
    };
    if !known || is_bare_role_name(&normalized) {
        return None;
    }
    if !has_directory && CONVENTIONAL_FILE_NAMES.contains(&normalized.to_lowercase().as_str()) {
        return None;
    }
    Some(token)
}

/// The first source file `text` names, if any, returned as the exact token
/// matched so a refusal can quote it. Tokenised exactly like
/// [`find_line_number_reference`], so "(serve/src/capture.rs)" and
/// "guard.rs," both reduce to the bare name.
pub(crate) fn find_source_file_reference(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(strip_edge_punctuation)
        .find_map(|token| source_file_in_token(token).map(str::to_string))
}

/// The digits of `raw` when the token is a plain integer, allowing only
/// sentence punctuation around it ("93", "(93)", "93,", "93:"). `None` for a
/// date (""), a version ("1.0.124"), a time ("09:30"), a range or
/// anything with a letter or a '%' in it ("50%"). Reads the RAW token because
/// `strip_edge_punctuation` would drop the '%' off "50%" and leave "50".
fn plain_integer(raw: &str) -> Option<&str> {
    let digits = raw
        .trim_start_matches(['(', '[', '{', '"', '\''])
        .trim_end_matches([')', ']', '}', '"', '\'', ',', ';', ':', '.', '!', '?']);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        Some(digits)
    } else {
        None
    }
}

/// The line-number reference in `text`, if any - "line 93", the Dutch
/// "regel 93", "L93", or a "file.ext:93" suffix - returned as the exact
/// fragment matched, so the refusal can quote it instead of saying "some
/// line number somewhere". A version number, a percentage, a byte count, a
/// date, a time and a port in prose must never match here: see the ground
/// 11 tests below for exactly which forms are covered and which are
/// deliberately left alone.
pub(crate) fn find_line_number_reference(text: &str) -> Option<String> {
    let raw_tokens: Vec<&str> = text.split_whitespace().collect();
    let tokens: Vec<&str> = raw_tokens.iter().copied().map(strip_edge_punctuation).collect();
    for (i, token) in tokens.iter().enumerate() {
        if LINE_NUMBER_WORDS.contains(&token.to_lowercase().as_str()) {
            if let Some(number) = raw_tokens.get(i + 1).and_then(|raw| plain_integer(raw)) {
                return Some(format!("{token} {number}"));
            }
        }
        if is_capital_l_line_token(token) || looks_like_file_line_suffix(token) {
            return Some((*token).to_string());
        }
    }
    None
}

/// The write-time gate for a new item. Called by `store::declare` before
/// anything is appended to the log; `store::revise` calls this too (a
/// revise must still satisfy every ground a fresh declaration would) and
/// then layers the field-preservation check on top (ground 9).
/// Every SHAPE problem an item has, not just the first.
///
/// WHY THIS COLLECTS INSTEAD OF RETURNING EARLY. Measured on a throwaway
/// install a newcomer's very first fact took four attempts,
/// because each refusal named one missing thing at a time - no binding, then
/// still no binding, then no falsifier. Every message was clear and the
/// sequence was still discouraging, and this is the first thing anyone
/// experiences of the gate.
///
/// Only grounds that are INDEPENDENT of each other live here: fixing any one
/// of them cannot change the verdict on another, so listing them together is
/// honest. The grounds that interact - a target binding's own validity, a
/// check's shape, the project/anchor pair - keep first-wins, because there a
/// combined list could name a problem that disappears once the first is fixed.
///
/// A single problem returns byte-identical to what it always did. The wording
/// only changes when there really are several.
/// The concrete thing a rule's own text names, if it names one: something a
/// guard could actually be told to look for.
///
/// Deliberately narrow, and it stays narrow. Three shapes only - a span in
/// backticks, a long flag, and a token that looks like a path. Widening it to
/// catch more would trade a real question for a stream of pointless ones, and
/// a debt nobody believes is a debt nobody pays.
pub fn candidate_literal(text: &str) -> Option<String> {
    if let Some(rest) = text.split_once('`').map(|(_, r)| r) {
        if let Some((inside, _)) = rest.split_once('`') {
            let inside = inside.trim();
            if !inside.is_empty() && inside.len() <= 60 {
                return Some(inside.to_string());
            }
        }
    }
    for word in text.split_whitespace() {
        let w = word.trim_matches(|c: char| !c.is_ascii_graphic() || c == ',' || c == ';' || c == '.');
        if w.len() < 4 || w.len() > 60 {
            continue;
        }
        if w.starts_with("--") {
            return Some(w.to_string());
        }
        // A path, not prose: a separator AND an extension, so "en/of" and
        // "dev->prod" never qualify.
        let has_sep = w.contains('/') || w.contains('\\');
        let has_ext = w.rsplit('.').next().map(|e| e.len() >= 2 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            == Some(true)
            && w.contains('.');
        if has_sep && has_ext {
            return Some(w.to_string());
        }
    }
    None
}
