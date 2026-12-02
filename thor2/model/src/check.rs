//! The runner for `crate::item::Check`: runs one machine-runnable check
//! against a root the caller supplies, and reports one of three outcomes -
//! `Holds`, `Fails`, `CannotRun` - never a boolean. Collapsing "could not
//! tell" into "failed" would read a check that never actually ran as if it
//! had proven the fact false, which is worse than not running it at all.
//!
//! This module ends at the model boundary: nothing here is wired into
//! anything that blocks, serves, or ranks (see `gate::declare` for the
//! write-time rules on when an item may carry a check at all - that is
//! where this stops). It only runs a check and reports what happened.
//!
//! Four of the five `Check` forms answer by reading a file relative to
//! `root`. Three of those four - `Contains`, `Absent`, `AbsentAll` - accept a
//! DIRECTORY there too, meaning every regular file directly inside it, never
//! a subdirectory - see `read_bounded_targets`'s own doc comment for the gap
//! this closes and why the reading stops at one level. The fifth form,
//! `Check::Forbidden`, carries no path at all and so never touches the
//! filesystem - `run`'s own doc comment on its early return explains why
//! `Outcome::Holds` is the only answer that could ever be correct for it.

use crate::item::Check;
use std::path::{Component, Path, PathBuf};

/// What running a `Check` found.
///
/// Three outcomes, never a boolean: `CannotRun` is a real, distinct answer
/// from both `Holds` and `Fails` - it means the check proved nothing either
/// way, not that it failed. Only a `Holds` outcome, observed at read time,
/// is ever meant to stand in for a prose falsifier that might already be
/// stale - a `Fails` or a `CannotRun` says nothing about whether the item's
/// TEXT is still true, only about the check itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The check's condition is true right now.
    Holds,
    /// The check's condition is false right now, decided by an actual
    /// look: `PathExists` on a path that is definitely not there, or
    /// `Contains`/`Absent` on a file that WAS read successfully and either
    /// did or did not hold the literal.
    Fails,
    /// The check could not be run at all, so it proves nothing either way:
    /// the file is missing (for `Contains`/`Absent`/`AbsentAll` only - a
    /// missing file was never actually read, so "does it contain X" has no
    /// answer), any IO error, the content is not valid UTF-8, the file is
    /// over `MAX_CHECK_FILE_BYTES`, the path does not stay inside the
    /// supplied root, or - when the path names a DIRECTORY instead (see
    /// `read_bounded_targets`) - any one of the regular files directly
    /// inside it hits any of those same failure modes.
    CannotRun,
}

/// The largest file this runner will read into memory, in bytes: 1 MiB
/// (1,048,576 bytes).
///
/// Not a measured value - this is the first check any item can carry, so
/// there is no real corpus of check targets yet to measure. Chosen as a
/// round, generous bound instead: every realistic target (a piece of source
/// code, a doc file, a config file) measures in the tens of kilobytes at
/// most, so 1 MiB is headroom above any of them, while still bounding the
/// worst case if a check is ever pointed at a large generated or binary
/// file - one bad check can never force this runner to read an unbounded
/// amount of data into memory.
pub const MAX_CHECK_FILE_BYTES: u64 = 1_048_576;

/// The path named by `check`, before it is resolved against a root - `None`
/// for `Forbidden`, the one form with no path at all (see its own doc
/// comment on `Check`). `run` below treats `None` as a complete answer in
/// its own right and never reaches the root-resolution machinery this
/// exists to feed.
pub fn named_path(check: &Check) -> Option<&str> {
    match check {
        Check::PathExists { path } => Some(path),
        Check::Contains { path, .. } => Some(path),
        Check::Absent { path, .. } => Some(path),
        Check::AbsentAll { path, .. } => Some(path),
        // Neither of these names a file: one forbids text wherever it is
        // written, the other reads the call itself.
        Check::Forbidden { .. } | Check::Requires { .. } => None,
    }
}

/// Whether `line` is a comment, judged narrowly and on purpose.
///
/// The census that first counted hollow checks read a leading `#` as a
/// comment marker everywhere, which made a Markdown heading and a C
/// `#define` look like commentary: it reported 28 comment-only checks where
/// hand-checking found 6. This is the corrected rule, and it is deliberately
/// conservative - it would rather miss a real comment than call working code
/// one, because what it feeds is a judgement about weakening a proof.
pub fn looks_like_comment(line: &str, extension: &str) -> bool {
    let s = line.trim_start();
    match extension {
        // A heading is content, not commentary.
        "md" | "markdown" => false,
        _ if s.starts_with("#define") || s.starts_with("#include") => false,
        "sh" | "py" | "yml" | "yaml" | "toml" | "ps1" if s.starts_with('#') => true,
        _ => s.starts_with("//") || s.starts_with("<!--") || s.starts_with("/*") || s.starts_with('*'),
    }
}

/// Whether `literal` occurs in `body` (the content of the file at `path`)
/// ONLY on lines that `looks_like_comment`. False when it never occurs at all:
/// a literal that is absent is a failing check, not a comment-only one.
///
/// A contains check on such a literal holds while the behaviour it is meant
/// to guard drifts or leaves, and refuses a harmless comment cleanup: the one
/// outcome this system counts as most expensive.
///
/// HELP TEXT COUNTS AS COMMENTARY: a literal that sits in
/// the usage text of a script (a multi-line string opened on a line that names
/// help or usage, or a line printing "usage"/"help" before it) is prose about
/// the behaviour, not the behaviour. A check on it was labelled "proven guard"
/// and would refuse a harmless edit of the help.
pub fn literal_only_in_comments(body: &str, path: &str, literal: &str) -> bool {
    let extension = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("");
    let in_help = lines_in_help_strings(body, extension);
    let mut hits = body
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains(literal))
        .map(|(i, l)| looks_like_comment(l, extension) || in_help[i] || help_before_literal(l, literal))
        .peekable();
    hits.peek().is_some() && hits.all(|commentary| commentary)
}

/// Whether the text before the first `literal` on `line` names help or usage
/// (`console.log('Usage: ...`, `help: '...`): a one-line help string.
fn help_before_literal(line: &str, literal: &str) -> bool {
    let before = line.split(literal).next().unwrap_or("").to_lowercase();
    before.contains("usage") || before.contains("help")
}

/// For each line of `body`, whether it lies in a multi-line string (a JS or
/// TS template literal in backticks, a Python triple-quoted string) whose
/// opening line names help or usage (`const HELP = \``, `USAGE = """`). Other
/// extensions have none. Comment lines are skipped so a backtick in a remark
/// does not open a string.
fn lines_in_help_strings(body: &str, extension: &str) -> Vec<bool> {
    let delimiters: &[&str] = match extension {
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => &["`"],
        "py" => &["\"\"\"", "'''"],
        _ => &[],
    };
    let mut flags = Vec::new();
    // The help flag of the string the scan is inside, if it is inside one.
    let mut open: Option<(&str, bool)> = None;
    for line in body.lines() {
        if open.is_none() && looks_like_comment(line, extension) {
            flags.push(false);
            continue;
        }
        let mut inside = open.is_some_and(|(_, help)| help);
        for &delimiter in delimiters {
            if open.is_some_and(|(d, _)| d != delimiter) {
                continue;
            }
            if line.matches(delimiter).count() % 2 == 0 {
                continue;
            }
            open = match open {
                Some(_) => None,
                None => {
                    let help = help_before_literal(line, delimiter);
                    inside = help;
                    Some((delimiter, help))
                }
            };
        }
        flags.push(inside);
    }
    flags
}

/// Resolve `relative` against `root`, refusing anything that could reach
/// outside it. Purely lexical - no filesystem access, so this works whether
/// or not the target exists, which matters because a missing target is a
/// real, meaningful outcome for every check form (see `Outcome`), not an
/// error to raise here.
///
/// Two escapes are refused, neither of which needs the path to exist to
/// recognise:
///   - an absolute path. Plain `Path::join` does not report an error for
///     this - it REPLACES `root` with the absolute path outright (a well
///     known footgun: `Path::new("/root").join("/etc/passwd")` is
///     `/etc/passwd`, not an error). `Path::is_absolute` alone is not
///     enough on Windows either: a root-anchored path with no drive prefix
///     (`\temp`) is not "absolute" by that method, yet `join` still
///     replaces everything except the prefix of `root` with it. Both
///     shapes are refused explicitly below, via `Component::Prefix` and
///     `Component::RootDir`, rather than trusting `is_absolute` alone.
///   - a `..` component, which walks back out of `root` one level at a
///     time regardless of whether the walk ever touches disk.
///
/// Returns `None` for either escape, and for an empty (or whitespace-only)
/// path, since there is nothing to resolve.
fn resolve_within_root(root: &Path, relative: &str) -> Option<PathBuf> {
    if relative.trim().is_empty() {
        return None;
    }
    let candidate = Path::new(relative);
    if candidate.is_absolute() {
        return None;
    }
    for component in candidate.components() {
        match component {
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => return None,
            Component::CurDir | Component::Normal(_) => {}
        }
    }
    Some(root.join(candidate))
}

/// The second, non-lexical half of the containment guard: whether
/// `resolved` still lands inside `root` once every reparse point along the
/// way (a symlink or, on Windows, an NTFS junction/mount point) is actually
/// followed.
///
/// `resolve_within_root` above only rules out `..` and an absolute/
/// root-anchored path, purely by looking at the text of the path - it says
/// nothing about a symlink planted INSIDE `root` whose target lives
/// outside it (`root/link -> C:\Windows`, then a check path of
/// `link/whatever` is lexically clean but reads through `link` to
/// somewhere this check was never supposed to reach). Resolving that
/// requires an actual look at the filesystem, which is what this function
/// does, via `Path::canonicalize` (`std` alone - on Windows this calls
/// `GetFinalPathNameByHandleW`, which resolves every reparse point in the
/// path, symlink or junction, and needs no elevated privilege to do so:
/// only CREATING a symlink is privileged on Windows, not following one).
///
/// `resolved` need not exist: only the nearest EXISTING ancestor is ever
/// canonicalised, walking upward one component at a time. This matters for
/// two reasons:
///   - a missing target is a real, meaningful outcome for every check form
///     (see `Outcome`), never an error to raise here - `PathExists` on a
///     path that is simply not there must still come back `Fails`, not
///     `CannotRun`, exactly as it did before this guard existed.
///   - a symlink can still sit on an EXISTING ancestor of an otherwise
///     missing leaf (`root/link/not-written-yet.txt`, where `link` itself
///     escapes) - canonicalising only the leaf would miss that case
///     entirely, so the walk keeps popping the last component off and
///     retrying until it finds something that is actually there.
///
/// Returns `true` (treat as an escape) whenever `root` itself cannot be
/// canonicalised - there is then nothing to prove containment against, so
/// the safe default is to refuse rather than to guess.
fn escapes_root(root: &Path, resolved: &Path) -> bool {
    let Ok(canonical_root) = root.canonicalize() else {
        return true;
    };
    let mut candidate = resolved.to_path_buf();
    loop {
        match candidate.canonicalize() {
            Ok(canonical) => return !canonical.starts_with(&canonical_root),
            Err(_) => {
                if !candidate.pop() {
                    // No existing ancestor at all - only possible if `root`
                    // itself does not exist, already handled above. Kept as
                    // a safe, non-panicking default rather than reachable
                    // in practice.
                    return false;
                }
            }
        }
    }
}

/// Read `path` as a UTF-8 string, provided it exists, is a regular file
/// (not a directory), and is at most `MAX_CHECK_FILE_BYTES`. Every failure
/// mode collapses to `None` rather than a distinguishable error: the only
/// use `run` has for this is "so I can look for a literal in it", and every
/// one of these failure modes means the identical thing for that purpose -
/// this check cannot run. Never panics: every step is a `Result`/`Option`
/// combinator, never an `unwrap`.
fn read_bounded_utf8(path: &Path) -> Option<String> {
    String::from_utf8(read_bounded_bytes(path)?).ok()
}

/// The bytes of `path`, under the same limits as `read_bounded_utf8` (a
/// regular file, at most `MAX_CHECK_FILE_BYTES`) but with no opinion on the
/// encoding.
fn read_bounded_bytes(path: &Path) -> Option<Vec<u8>> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    if metadata.len() > MAX_CHECK_FILE_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

/// The content(s) `Contains`/`Absent`/`AbsentAll` must search: the single
/// file `resolved` names, exactly as before, or - when `resolved` is a
/// DIRECTORY - the content of every regular file DIRECTLY inside it, one
/// entry per file, in whatever order `std::fs::read_dir` happens to return
/// (every caller here only ever asks "does ANY/NONE of these contain the
/// literal", which does not depend on order). `None` means `CannotRun`,
/// exactly like `read_bounded_utf8`'s own `None`: one unreadable file inside
/// the directory (oversized, not UTF-8, an IO error) makes the WHOLE
/// directory unreadable for this check, never silently skipped and left out
/// of the answer - a literal hiding in the one file this runner gave up on
/// would otherwise let `Absent`/`AbsentAll` report a false `Holds`, which is
/// worse than not running the check at all (see `Outcome`'s own doc
/// comment).
///
/// ONE EXCEPTION, `lossy_text`: `Absent` and
/// `AbsentAll` over a DIRECTORY read a file that is not UTF-8 text (a zip, an
/// image, a `.3mf` in a fixtures folder) lossily instead of giving up on the
/// whole directory. An ASCII literal survives a lossy read - it is present in
/// the lossy text exactly when its bytes are in the file - so no `Holds` is
/// ever false, and one binary file no longer takes away a guard that could
/// run. Oversized and unreadable files still make the answer `CannotRun`.
/// `Contains` stays strict: a literal that is not found proves nothing about
/// a file this runner could not read as text.
///
/// Why: A single check can only ever name one path, but a
/// real fact routinely spans two files at once - the case this was built
/// from: a Klipper fan setting that must never regress, duplicated by the
/// printer's own config format across `calibrate.cfg` and `macros.cfg` in
/// the same directory. `Absent`/`AbsentAll` could only ever anchor one of
/// the two, so the other stayed unguarded; `Check::Forbidden` (no path at
/// all) would have caught the pair, but at the cost of also refusing the
/// SAME text sitting untouched in a `reference/` copy and an older
/// `machines/51` mirror elsewhere in the checkout - text that is not a
/// mistake there, only a historical record. A directory path is the narrow
/// middle: one check for both files, and nothing outside the one directory
/// actually named.
///
/// NEVER RECURSIVE, on purpose, and this is the whole reason a directory is
/// not simply walked with a recursive reader. Reaching into a subdirectory
/// would just as easily reach into a vendored dependency, a build output, or
/// an archived backup nested underneath the named directory - the same false
/// block a path-less `Forbidden` check would have caused above, only moved
/// one level down instead of sideways, never avoided. A subdirectory's own
/// files get their own check, pointed at them directly, if they ever need
/// one.
///
/// A directory with no regular file directly inside it (empty, or holding
/// only subdirectories) is a DECIDED answer, never `CannotRun`: there is
/// nothing here that failed to be read, so `Absent`/`AbsentAll` correctly
/// `Holds` (no file contains anything) and `Contains` correctly `Fails` (no
/// file contains the literal either) - see `run`'s own match arms for where
/// that falls out of this returning `Some(vec![])`.
pub fn read_bounded_targets(resolved: &Path, lossy_text: bool) -> Option<Vec<String>> {
    if resolved.is_dir() {
        let mut contents = Vec::new();
        for entry in std::fs::read_dir(resolved).ok()? {
            let entry = entry.ok()?;
            // A subdirectory, a symlink (to either shape), or anything else
            // that is not a plain regular file is simply not "a file
            // directly inside" this directory: skipped, never recursed into,
            // and never treated as an unreadable file that would sink the
            // whole answer to `CannotRun`. Excluding a symlink here also
            // means this loop needs no root-escape guard of its own: `run`'s
            // shared containment check already cleared `resolved` itself
            // before this function is ever called, and a plain regular file
            // directly inside an already-cleared directory cannot itself be
            // a reparse point pointing somewhere else.
            if !entry.file_type().ok()?.is_file() {
                continue;
            }
            if lossy_text {
                contents.push(String::from_utf8_lossy(&read_bounded_bytes(&entry.path())?).into_owned());
            } else {
                contents.push(read_bounded_utf8(&entry.path())?);
            }
        }
        Some(contents)
    } else {
        read_bounded_utf8(resolved).map(|content| vec![content])
    }
}

/// Run `check` against `root`. Never panics, and never reads or reports on
/// anything outside `root` - a path that tries to escape it comes back as
/// `Outcome::CannotRun`, the same answer as any other reason this check
/// cannot prove anything, without the path ever being opened. Containment is
/// checked twice: `resolve_within_root` refuses a `..`/absolute/root-anchored
/// path lexically, and `escapes_root` then refuses a path that is lexically
/// clean but reads, through a symlink or junction planted inside `root`, to
/// somewhere outside it - see that function's own doc comment.
///
/// `Check::Forbidden` carries no path at all, so none of the above ever runs
/// for it: `named_path` returns `None`, and this function returns
/// `Outcome::Holds` immediately, touching neither `root` nor the
/// filesystem - proven by `a_forbidden_check_holds_even_against_a_root_that_
/// does_not_exist` below, which hands it a root that was never created.
///
/// That answer is not a shortcut or a default standing in for "unknown" -
/// it is the only answer that could ever be correct here. `Forbidden` names
/// a standing prohibition with nothing external backing it ("never write an
/// em dash" depends on no file, no directory, nothing that could change out
/// from under it), so there is no state to inspect that could make it
/// `Fails`, and no failure mode (a missing file, an escape attempt, a read
/// error) that could make it `CannotRun` either - both of those outcomes
/// exist to report on an attempt to look at something, and `Forbidden` gives
/// this function nothing to look at. `Holds`, unconditionally, is simply
/// what "the check's condition is true right now" (`Outcome::Holds`'s own
/// doc comment) means for a condition with no external state left to be
/// false about.
pub fn run(check: &Check, root: &Path) -> Outcome {
    // `named_path` returns `None` for both `Requires` and `Forbidden` - "no
    // file names this" - but that is where the two stop meaning the same
    // thing. `Forbidden` has no external state at all, so `Holds` is the
    // only answer that could ever be correct (see the doc comment on that
    // early return, and on the `Forbidden` match arm below). `Requires`
    // reads the CALL, which `run` never sees - it does not lack something to
    // prove wrong, it lacks any way to try, so `CannotRun` is the honest
    // answer, decided HERE rather than by falling through to the generic
    // "no path" default below (which would silently read it as `Holds`,
    // the wrong one of the two).
    if matches!(check, Check::Requires { .. }) {
        return Outcome::CannotRun;
    }
    let Some(path) = named_path(check) else {
        return Outcome::Holds;
    };
    let Some(resolved) = resolve_within_root(root, path) else {
        return Outcome::CannotRun;
    };
    if escapes_root(root, &resolved) {
        return Outcome::CannotRun;
    }
    match check {
        // Unreachable in practice - the early return at the top of this
        // function already answers for Requires, before `path` above is
        // even resolved - but a real, correct arm rather than a panic, for
        // the same reason the Forbidden arm below is: exhaustive by
        // construction, and still the right answer even if some future
        // change ever let a Requires value reach this far.
        Check::Requires { .. } => Outcome::CannotRun,
        Check::PathExists { .. } => {
            // Existence is exactly what this variant measures: a path that
            // is not there is a real, decided "no" - `Fails`, never
            // `CannotRun`. This is different from `Contains`/`Absent`
            // below, where a missing file means the literal's presence was
            // never actually looked at.
            if resolved.exists() {
                Outcome::Holds
            } else {
                Outcome::Fails
            }
        }
        Check::Contains { literal, .. } => match read_bounded_targets(&resolved, false) {
            Some(contents) => {
                // Holds as soon as ANY one target contains the literal - the
                // directory form's honest mirror of `Absent` below, which
                // Holds only when NONE does. For a single file `contents` is
                // always exactly one entry, so this is byte-for-byte the same
                // question the pre-directory code asked.
                if contents.iter().any(|content| content.contains(literal.as_str())) {
                    Outcome::Holds
                } else {
                    Outcome::Fails
                }
            }
            None => Outcome::CannotRun,
        },
        Check::Absent { literal, .. } => match read_bounded_targets(&resolved, true) {
            Some(contents) => {
                if contents.iter().any(|content| content.contains(literal.as_str())) {
                    Outcome::Fails
                } else {
                    Outcome::Holds
                }
            }
            None => Outcome::CannotRun,
        },
        Check::AbsentAll { literals, .. } => match read_bounded_targets(&resolved, true) {
            // Set form of Absent immediately above: Holds only when NONE of
            // the literals is present in ANY target, Fails as soon as any
            // single one is - same CannotRun conditions either way, since
            // every form here shares the identical read_bounded_targets step.
            Some(contents) => {
                if contents.iter().any(|content| literals.iter().any(|literal| content.contains(literal.as_str()))) {
                    Outcome::Fails
                } else {
                    Outcome::Holds
                }
            }
            None => Outcome::CannotRun,
        },
        // Unreachable in practice - the early return above already answers
        // for Forbidden, since `named_path` gives it no path to resolve -
        // but a real, correct arm rather than a panic: exhaustive by
        // construction, and still the right answer even if some future
        // change to the guard above ever let a Forbidden value reach here.
        Check::Forbidden { .. } => Outcome::Holds,
    }
}

/// Try a `path_exists` or `absent` check that names an ABSOLUTE path, for a
/// rule with no project (it has no working copy to try the check in; see
/// `checkout::absolute_path_check_without_project`). `run` refuses every
/// absolute path on purpose - a project's check must stay inside its working
/// copy - so this is a separate door, open to those two kinds only.
/// `CannotRun` for any other check.
pub fn run_absolute(check: &Check) -> Outcome {
    match check {
        Check::PathExists { path } => {
            if Path::new(path).exists() {
                Outcome::Holds
            } else {
                Outcome::Fails
            }
        }
        Check::Absent { path, literal } => match read_bounded_targets(Path::new(path), true) {
            Some(contents) if contents.iter().any(|content| content.contains(literal.as_str())) => Outcome::Fails,
            Some(_) => Outcome::Holds,
            None => Outcome::CannotRun,
        },
        _ => Outcome::CannotRun,
    }
}

#[cfg(test)]
mod tests;
