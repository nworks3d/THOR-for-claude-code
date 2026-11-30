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
/// HELP TEXT COUNTS AS COMMENTARY (field test 14, C4): a literal that sits in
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
/// ONE EXCEPTION, `lossy_text` (field test 5, defect D1): `Absent` and
/// `AbsentAll` over a DIRECTORY read a file that is not UTF-8 text (a zip, an
/// image, a `.3mf` in a fixtures folder) lossily instead of giving up on the
/// whole directory. An ASCII literal survives a lossy read - it is present in
/// the lossy text exactly when its bytes are in the file - so no `Holds` is
/// ever false, and one binary file no longer takes away a guard that could
/// run. Oversized and unreadable files still make the answer `CannotRun`.
/// `Contains` stays strict: a literal that is not found proves nothing about
/// a file this runner could not read as text.
///
/// THE GAP THIS CLOSES. A single check can only ever name one path, but a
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
mod tests {
    use super::*;
    use std::fs;

    // -------------------------------------------------------- run_absolute

    #[test]
    fn an_absolute_path_is_tried_only_through_the_absolute_door() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, b"keep me").unwrap();
        let abs = file.display().to_string();
        let exists = Check::PathExists { path: abs.clone() };
        assert_eq!(run(&exists, dir.path()), Outcome::CannotRun, "run keeps refusing an absolute path");
        assert_eq!(run_absolute(&exists), Outcome::Holds);
        assert_eq!(run_absolute(&Check::PathExists { path: format!("{abs}.gone") }), Outcome::Fails);
        assert_eq!(run_absolute(&Check::Absent { path: abs.clone(), literal: "keep".to_string() }), Outcome::Fails);
        assert_eq!(run_absolute(&Check::Absent { path: abs, literal: "other".to_string() }), Outcome::Holds);
        assert_eq!(run_absolute(&Check::Contains { path: "x".to_string(), literal: "y".to_string() }), Outcome::CannotRun);
    }

    // -------------------------------------------------------- PathExists

    #[test]
    fn a_path_that_exists_holds() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("here.txt"), b"anything").unwrap();
        let check = Check::PathExists { path: "here.txt".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_path_that_is_missing_fails_it_is_not_cannot_run() {
        // THE DEFECT THIS PREVENTS: existence is exactly what PathExists
        // measures, so a missing path is a decided "no" - collapsing it
        // into CannotRun would hide a real, useful answer behind "could not
        // tell".
        let dir = tempfile::tempdir().unwrap();
        let check = Check::PathExists { path: "never-written.txt".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn path_exists_holds_for_a_directory_too() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("subdir")).unwrap();
        let check = Check::PathExists { path: "subdir".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    // ---------------------------------------------------------- Contains

    #[test]
    fn a_file_containing_the_literal_holds_for_contains() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("LICENSE"), b"Licensed under GPLv3, see COPYING").unwrap();
        let check = Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_file_missing_the_literal_fails_for_contains() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("LICENSE"), b"Licensed under MIT").unwrap();
        let check = Check::Contains { path: "LICENSE".to_string(), literal: "GPLv3".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_missing_file_cannot_run_a_contains_check() {
        // THE DEFECT THIS PREVENTS: a missing file is not "does not contain
        // the literal" (that would be Holds for Absent / Fails for
        // Contains) - it was never read, so it proves nothing either way.
        let dir = tempfile::tempdir().unwrap();
        let check = Check::Contains { path: "never-written.txt".to_string(), literal: "x".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    // ------------------------------------------------------------ Absent

    #[test]
    fn a_file_without_the_literal_holds_for_absent() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rs"), b"fn main() {}").unwrap();
        let check = Check::Absent { path: "main.rs".to_string(), literal: "TODO".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_file_with_the_literal_fails_for_absent() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.rs"), b"fn main() { /* TODO */ }").unwrap();
        let check = Check::Absent { path: "main.rs".to_string(), literal: "TODO".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_missing_file_cannot_run_an_absent_check() {
        let dir = tempfile::tempdir().unwrap();
        let check = Check::Absent { path: "never-written.txt".to_string(), literal: "TODO".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    // --------------------------------------------------------- AbsentAll
    //
    // The set form of Absent: holds only when NONE of the literals is
    // present, fails as soon as ANY single one is. Each test below is named
    // after the exact failure mode it pins shut.

    #[test]
    fn a_file_containing_none_of_the_literals_holds_for_absent_all() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("STYLE.md"), b"plain ascii hyphens only").unwrap();
        let check = Check::AbsentAll {
            path: "STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_file_containing_the_first_literal_fails_for_absent_all() {
        // THE DEFECT THIS PREVENTS: a naive implementation that only ever
        // checks the LAST literal in the list (a copy-paste of the Absent
        // arm that forgot to loop) would miss a violation sitting in an
        // earlier position.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("STYLE.md"), "an em dash \u{2014} sneaks in here".as_bytes()).unwrap();
        let check = Check::AbsentAll {
            path: "STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_file_containing_a_middle_literal_fails_for_absent_all() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("STYLE.md"), "an en dash \u{2013} sneaks in here".as_bytes()).unwrap();
        let check = Check::AbsentAll {
            path: "STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_file_containing_the_last_literal_fails_for_absent_all() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("STYLE.md"), "an ellipsis ... sneaks in here".as_bytes()).unwrap();
        let check = Check::AbsentAll {
            path: "STYLE.md".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_missing_file_cannot_run_an_absent_all_check() {
        // Same CannotRun/Fails distinction Absent itself makes: a file that
        // was never read proves nothing about which literals it holds, so
        // this must not read back as Holds just because nothing was found.
        let dir = tempfile::tempdir().unwrap();
        let check = Check::AbsentAll {
            path: "never-written.txt".to_string(),
            literals: vec!["TODO".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn an_absent_all_check_escaping_the_root_with_dot_dot_cannot_run() {
        // Mirrors `a_contains_check_escaping_the_root_with_dot_dot_cannot_
        // run`: the shared root-containment guard in `run` sits BEFORE the
        // per-variant match, so it protects AbsentAll exactly like every
        // other form, never a second implementation to keep in sync.
        let outer = tempfile::tempdir().unwrap();
        fs::write(outer.path().join("secret.txt"), b"outside the root").unwrap();
        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();

        let check = Check::AbsentAll { path: "../secret.txt".to_string(), literals: vec!["outside".to_string()] };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    // ---------------------------------------------------- IO / encoding / size

    #[test]
    fn non_utf8_content_cannot_run() {
        let dir = tempfile::tempdir().unwrap();
        // Lone 0xFF byte: not valid UTF-8 on its own or in any continuation.
        fs::write(dir.path().join("bin.dat"), [0xFFu8, 0x00, 0xFF]).unwrap();
        let check = Check::Contains { path: "bin.dat".to_string(), literal: "x".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn a_file_over_the_size_limit_cannot_run() {
        let dir = tempfile::tempdir().unwrap();
        let oversized = vec![b'a'; (MAX_CHECK_FILE_BYTES + 1) as usize];
        fs::write(dir.path().join("big.txt"), &oversized).unwrap();
        let check = Check::Contains { path: "big.txt".to_string(), literal: "a".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn a_file_at_exactly_the_size_limit_can_still_run() {
        let dir = tempfile::tempdir().unwrap();
        let exact = vec![b'a'; MAX_CHECK_FILE_BYTES as usize];
        fs::write(dir.path().join("exact.txt"), &exact).unwrap();
        let check = Check::Contains { path: "exact.txt".to_string(), literal: "a".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    // ------------------------------------------------ a DIRECTORY check_path
    //
    // THE GAP THESE CLOSE: see `read_bounded_targets`'s own doc comment for
    // the full case this was built from - one literal, two files, in the
    // same directory, that a single-file `Absent`/`AbsentAll`/`Contains`
    // could only ever anchor one of. Each test below is named after the
    // exact behaviour it pins shut.
    //
    // THIS RETIRES `a_check_against_a_directory_instead_of_a_file_cannot_
    // run_and_does_not_panic`, previously here: a `Contains` check against a
    // directory used to report `CannotRun` unconditionally (a directory was
    // simply not a file `read_bounded_utf8` could open). Directories now
    // have real meaning for this form, so that fixture - an empty directory
    // - has a real, decided answer too: `a_contains_check_against_an_empty_
    // directory_fails` below is its direct successor, with the new,
    // intended outcome, `Fails`, never `CannotRun`, because there is no file
    // here that failed to be read.

    #[test]
    fn an_absent_check_holds_against_a_directory_where_no_direct_file_carries_the_literal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"fan_speed: 100").unwrap();
        fs::write(dir.path().join("macros.cfg"), b"fan_speed: 100").unwrap();
        let check = Check::Absent { path: ".".to_string(), literal: "fan_speed: 255".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn an_absent_check_fails_against_a_directory_when_any_direct_file_carries_the_literal() {
        // THE DEFECT THIS PREVENTS: an implementation that only reads ONE
        // file out of the directory (say, whichever `read_dir` happens to
        // return first) would miss a violation sitting in any other -
        // proven here with the offending literal in the SECOND file
        // created.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"fan_speed: 100").unwrap();
        fs::write(dir.path().join("macros.cfg"), b"fan_speed: 255 ; regressed").unwrap();
        let check = Check::Absent { path: ".".to_string(), literal: "fan_speed: 255".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_contains_check_holds_against_a_directory_when_at_least_one_direct_file_carries_the_literal() {
        // Contains is the mirror image of Absent (see `read_bounded_targets`'s
        // own doc comment): Holds as soon as ANY direct file has it, not
        // every one of them.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"no license header here").unwrap();
        fs::write(dir.path().join("macros.cfg"), b"Licensed under GPLv3").unwrap();
        let check = Check::Contains { path: ".".to_string(), literal: "GPLv3".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_contains_check_fails_against_a_directory_when_no_direct_file_carries_the_literal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"no license header here").unwrap();
        fs::write(dir.path().join("macros.cfg"), b"none here either").unwrap();
        let check = Check::Contains { path: ".".to_string(), literal: "GPLv3".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn an_absent_all_check_fails_against_a_directory_when_any_direct_file_carries_any_literal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"plain ascii hyphens only").unwrap();
        fs::write(dir.path().join("macros.cfg"), "an em dash \u{2014} sneaks in here".as_bytes()).unwrap();
        let check = Check::AbsentAll {
            path: ".".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn an_absent_all_check_holds_against_a_directory_when_no_direct_file_carries_any_literal() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"plain ascii hyphens only").unwrap();
        fs::write(dir.path().join("macros.cfg"), b"also plain ascii").unwrap();
        let check = Check::AbsentAll {
            path: ".".to_string(),
            literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()],
        };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_directory_check_never_recurses_into_a_subdirectory() {
        // THE DEFECT THIS PREVENTS: a recursive reading would reach into a
        // vendored dependency, a build output, or an archived backup nested
        // underneath the named directory - see `read_bounded_targets`'s own
        // doc comment. The forbidden literal sits only in a NESTED file
        // here, never a direct one, so Absent must still Holds.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("calibrate.cfg"), b"fan_speed: 100").unwrap();
        let nested = dir.path().join("archive");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("old-calibrate.cfg"), b"fan_speed: 255").unwrap();
        let check = Check::Absent { path: ".".to_string(), literal: "fan_speed: 255".to_string() };
        assert_eq!(
            run(&check, dir.path()),
            Outcome::Holds,
            "a literal sitting only in a subdirectory must never be reached"
        );
    }

    #[test]
    fn an_empty_directory_holds_for_absent_and_absent_all() {
        // Vacuous truth, decided rather than punted: no file at all directly
        // inside means no file contains the forbidden literal either.
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        assert_eq!(
            run(&Check::Absent { path: "empty".to_string(), literal: "x".to_string() }, dir.path()),
            Outcome::Holds
        );
        assert_eq!(
            run(&Check::AbsentAll { path: "empty".to_string(), literals: vec!["x".to_string()] }, dir.path()),
            Outcome::Holds
        );
    }

    #[test]
    fn a_contains_check_against_an_empty_directory_fails() {
        // The successor to the retired `a_check_against_a_directory_instead_
        // of_a_file_cannot_run_and_does_not_panic` - see this section's own
        // banner comment above.
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();
        let check = Check::Contains { path: "empty".to_string(), literal: "x".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_directory_check_cannot_run_when_one_direct_file_is_unreadable() {
        // THE DEFECT THIS PREVENTS: silently skipping a file this runner
        // could not read (too large, not UTF-8) and answering from the
        // readable rest would let a violation hide in exactly the file that
        // was skipped - proven here by putting the offending literal ONLY in
        // the oversized file, with a perfectly clean, readable file beside it
        // that alone would report Holds.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("clean.cfg"), b"fan_speed: 100").unwrap();
        let oversized = vec![b'a'; (MAX_CHECK_FILE_BYTES + 1) as usize];
        fs::write(dir.path().join("oversized.cfg"), &oversized).unwrap();
        let check = Check::Absent { path: ".".to_string(), literal: "fan_speed: 255".to_string() };
        assert_eq!(
            run(&check, dir.path()),
            Outcome::CannotRun,
            "an unreadable sibling file must never be silently skipped"
        );
    }

    #[test]
    fn an_absent_check_over_a_directory_reads_past_a_file_that_is_not_text() {
        // FIELD TEST 5 (D1): one zip (a .3mf) in a fixtures directory made the
        // whole directory CannotRun, so the check could not be tried and a
        // true guard had to be cleared. An ASCII literal survives a lossy
        // read, so the binary file is read lossily instead of sinking the answer.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("clean.js"), b"const a = 1;").unwrap();
        fs::write(dir.path().join("plate.3mf"), [0x50u8, 0x4B, 0x03, 0x04, 0xFF, 0xFE, 0x00, 0xFF]).unwrap();
        let absent = Check::Absent { path: ".".to_string(), literal: "from '../../lib/".to_string() };
        assert_eq!(run(&absent, dir.path()), Outcome::Holds);
        let absent_all = Check::AbsentAll { path: ".".to_string(), literals: vec!["from '../../lib/".to_string()] };
        assert_eq!(run(&absent_all, dir.path()), Outcome::Holds);
    }

    #[test]
    fn an_absent_check_still_fails_when_a_literal_sits_in_a_text_file_beside_a_binary_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("bad.js"), b"import x from '../../lib/x'").unwrap();
        fs::write(dir.path().join("plate.3mf"), [0xFFu8, 0x00, 0xFF]).unwrap();
        let absent = Check::Absent { path: ".".to_string(), literal: "from '../../lib/".to_string() };
        assert_eq!(run(&absent, dir.path()), Outcome::Fails);
    }

    #[test]
    fn an_absent_literal_inside_a_binary_file_of_a_directory_is_still_found() {
        // An ASCII literal inside a file that is mostly not text is still seen.
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0xFFu8, 0xFE, 0x00];
        bytes.extend_from_slice(b"from '../../lib/x");
        bytes.extend_from_slice(&[0xFF, 0x00]);
        fs::write(dir.path().join("blob.bin"), bytes).unwrap();
        let absent = Check::Absent { path: ".".to_string(), literal: "from '../../lib/".to_string() };
        assert_eq!(run(&absent, dir.path()), Outcome::Fails);
    }

    #[test]
    fn a_contains_check_over_a_directory_with_a_binary_file_stays_strict() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.js"), b"const a = 1;").unwrap();
        fs::write(dir.path().join("plate.3mf"), [0xFFu8, 0x00, 0xFF]).unwrap();
        let contains = Check::Contains { path: ".".to_string(), literal: "const".to_string() };
        assert_eq!(run(&contains, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn an_absent_check_on_one_binary_file_stays_strict() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("plate.3mf"), [0xFFu8, 0x00, 0xFF]).unwrap();
        let absent = Check::Absent { path: "plate.3mf".to_string(), literal: "x".to_string() };
        assert_eq!(run(&absent, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn a_directory_check_still_respects_the_root_containment_guard() {
        // The shared guard in `run` runs BEFORE the per-variant match, so it
        // protects a directory-shaped check_path exactly like every other
        // form - mirrors `an_absent_all_check_escaping_the_root_with_dot_
        // dot_cannot_run` above, never a second implementation to keep in
        // sync.
        let outer = tempfile::tempdir().unwrap();
        let secret_dir = outer.path().join("secret");
        fs::create_dir(&secret_dir).unwrap();
        fs::write(secret_dir.join("leak.txt"), b"outside the root").unwrap();
        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();

        let check = Check::Absent { path: "../secret".to_string(), literal: "outside".to_string() };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    // ------------------------------------------------------- root escape
    //
    // THE DEFECT THESE PREVENT: a check whose path climbs out of the root it
    // was handed could read (or prove the presence/absence of a literal in)
    // any file the process can see, far beyond whatever the item was meant
    // to anchor. Every escape attempt must come back CannotRun WITHOUT the
    // path ever being opened - proven here by pointing the escape at a real
    // file that exists just outside the root and confirming it is never
    // read.

    #[test]
    fn a_path_exists_check_escaping_the_root_with_dot_dot_cannot_run() {
        let outer = tempfile::tempdir().unwrap();
        fs::write(outer.path().join("secret.txt"), b"outside the root").unwrap();
        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();

        let check = Check::PathExists { path: "../secret.txt".to_string() };
        // Sanity check: the escaped file really is there, so a CannotRun
        // here can only mean the guard fired - not that PathExists
        // correctly reported a missing file.
        assert!(outer.path().join("secret.txt").exists());
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    #[test]
    fn a_contains_check_escaping_the_root_with_dot_dot_cannot_run() {
        // Same guard, proven again on a form that would otherwise read file
        // content - confirms the escape is refused before any read is
        // attempted, not just for the variant that only checks existence.
        let outer = tempfile::tempdir().unwrap();
        fs::write(outer.path().join("secret.txt"), b"outside the root").unwrap();
        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();

        let check = Check::Contains { path: "../secret.txt".to_string(), literal: "outside".to_string() };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    #[test]
    fn an_absolute_path_cannot_run() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let absolute = outside.path().join("secret.txt");
        fs::write(&absolute, b"outside the root").unwrap();

        let check = Check::PathExists { path: absolute.to_string_lossy().into_owned() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[cfg(windows)]
    #[test]
    fn a_root_anchored_path_without_a_drive_prefix_cannot_run() {
        // Windows-specific footgun: `\temp` is NOT `Path::is_absolute()`
        // (it has a root but no drive prefix), yet plain `Path::join` still
        // lets it replace everything but `root`'s own drive prefix. Proven
        // separately from `an_absolute_path_cannot_run` because it exercises
        // a different `Component` (`RootDir` without `Prefix`), which a
        // guard that only checked `is_absolute()` would miss entirely.
        let dir = tempfile::tempdir().unwrap();
        let rooted = format!("{}temp", std::path::MAIN_SEPARATOR);
        let naive_join = dir.path().join(&rooted);
        assert_ne!(
            naive_join, dir.path().join("temp"),
            "this test's premise: plain Path::join does not treat \\temp as a normal relative segment"
        );

        let check = Check::PathExists { path: rooted };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn an_empty_path_cannot_run() {
        let dir = tempfile::tempdir().unwrap();
        let check = Check::PathExists { path: "".to_string() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    // ------------------------------------------------ root escape via a link
    //
    // THE GAP THESE CLOSE: every escape proven above is caught lexically, by
    // `resolve_within_root`, before the filesystem is ever touched - none of
    // them prove anything about a path that is lexically clean but reads,
    // through a reparse point PLANTED INSIDE the root, to somewhere outside
    // it (`root/link -> C:\Windows`, then a check path of
    // `link/whatever` never contains `..` or a drive prefix at all).
    // `escapes_root` is the guard that closes this, by actually resolving
    // the path with `Path::canonicalize` and checking containment for real.
    //
    // A true NTFS symlink needs an elevated process or Developer Mode to
    // CREATE (confirmed by hand in this environment: `New-Item -ItemType
    // SymbolicLink` fails with "Administrator privilege required for this
    // operation") - but not to FOLLOW, which is all `escapes_root` ever
    // does. An NTFS junction is a different reparse point that any user may
    // create, and Windows resolves it through the exact same
    // `GetFinalPathNameByHandle` call `Path::canonicalize` makes for a
    // symlink - proven identical below, by canonicalising both sides of a
    // junction and asserting the results are equal, before trusting it as
    // this guard's test double for a symlink.

    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) {
        let out = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "mklink /J must succeed for this test's premise to hold: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_resolves_through_canonicalize_exactly_like_a_symlink_would() {
        // This test's own premise, checked before trusting any test below
        // it: `Path::canonicalize` really does follow a junction, all the
        // way to the same canonical path as the real target directory.
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let link = outer.path().join("link");
        make_junction(&link, &outside);

        assert_eq!(
            link.canonicalize().unwrap(),
            outside.canonicalize().unwrap(),
            "a junction must canonicalise to the same path as its real target"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_path_exists_check_through_a_junction_that_escapes_the_root_cannot_run() {
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("secret.txt"), b"outside the root").unwrap();

        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();
        let junction = root.join("escape-junction");
        make_junction(&junction, &outside);

        // Sanity check: the escaped file really is reachable through the
        // junction on disk, so a CannotRun here can only mean the guard
        // fired - not that the path never resolved to anything.
        assert!(junction.join("secret.txt").exists());

        let check = Check::PathExists { path: "escape-junction/secret.txt".to_string() };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    #[cfg(windows)]
    #[test]
    fn a_contains_check_through_a_junction_that_escapes_the_root_cannot_run() {
        // Same guard, proven again on a form that would otherwise read file
        // content, mirroring `a_contains_check_escaping_the_root_with_dot_
        // dot_cannot_run` above - confirms this is refused before any read
        // is attempted, not just for the variant that only checks existence.
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("secret.txt"), b"outside the root").unwrap();

        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();
        let junction = root.join("escape-junction");
        make_junction(&junction, &outside);

        let check = Check::Contains { path: "escape-junction/secret.txt".to_string(), literal: "outside".to_string() };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    #[cfg(windows)]
    #[test]
    fn a_missing_leaf_past_an_escaping_junction_cannot_run_not_fails() {
        // The other half of `escapes_root`'s own doc comment: the escape can
        // sit on an existing ANCESTOR even when the leaf itself is missing -
        // proves the walk-up-to-the-nearest-existing-ancestor loop, not just
        // the all-exists case above. Must come back CannotRun, not the
        // ordinary Fails a ContainsCheck a merely-missing file gets
        // (`a_missing_file_cannot_run_a_contains_check`) - the leaf being
        // missing is incidental here; the escaping ancestor is the reason.
        let outer = tempfile::tempdir().unwrap();
        let outside = outer.path().join("outside");
        fs::create_dir(&outside).unwrap();

        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();
        let junction = root.join("escape-junction");
        make_junction(&junction, &outside);

        assert!(!junction.join("never-written.txt").exists(), "sanity: the leaf really is missing");

        let check = Check::PathExists { path: "escape-junction/never-written.txt".to_string() };
        assert_eq!(run(&check, &root), Outcome::CannotRun);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_that_stays_inside_the_root_does_not_false_positive() {
        // The guard must not be so broad that it refuses every reparse
        // point - only ones that actually escape `root`. A junction planted
        // inside root, pointing at another directory also inside root, must
        // still run exactly as if there were no junction at all.
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("root");
        fs::create_dir(&root).unwrap();
        let inside = root.join("inside");
        fs::create_dir(&inside).unwrap();
        fs::write(inside.join("here.txt"), b"anything").unwrap();

        let junction = root.join("link-to-inside");
        make_junction(&junction, &inside);

        let check = Check::PathExists { path: "link-to-inside/here.txt".to_string() };
        assert_eq!(
            run(&check, &root),
            Outcome::Holds,
            "a reparse point that stays inside root must not be refused"
        );
    }

    // ------------------------------------------------------------ Forbidden
    //
    // Unlike every form above, Forbidden carries no path - there is no file
    // whose current content could ever make it Fails or CannotRun, so it
    // always Holds, and it never touches the filesystem to get there. Each
    // test below is named after the exact property it pins shut.

    #[test]
    fn a_forbidden_check_holds() {
        let dir = tempfile::tempdir().unwrap();
        let check =
            Check::Forbidden { literals: vec!["\u{2014}".to_string(), "\u{2013}".to_string(), "...".to_string()] };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    #[test]
    fn a_forbidden_check_with_a_single_literal_holds() {
        // A list of one is an ordinary, if unusual, forbidden check - not a
        // reason to answer any differently than a longer list would.
        let dir = tempfile::tempdir().unwrap();
        let check = Check::Forbidden { literals: vec!["TODO".to_string()] };
        assert_eq!(run(&check, dir.path()), Outcome::Holds);
    }

    // ------------------------------------------------------------- Requires
    //
    // Unlike Forbidden, a Requires check names no path but is NOT
    // unconditionally true - it reads the call, which this runner never
    // sees, so it must report CannotRun (proves nothing either way), never
    // Holds. Each test below is named after the exact property it pins shut.

    #[test]
    fn a_requires_check_cannot_run_it_has_no_call_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let check =
            Check::Requires { when: "git commit".to_string(), required: vec!["issue:".to_string()], exempt: Vec::new() };
        assert_eq!(run(&check, dir.path()), Outcome::CannotRun);
    }

    #[test]
    fn a_requires_check_cannot_run_even_against_a_root_that_does_not_exist() {
        // Mirrors `a_forbidden_check_holds_even_against_a_root_that_does_not_
        // exist`: proves the early return does not depend on `root` at all,
        // by handing it a directory that was never created.
        let outer = tempfile::tempdir().unwrap();
        let missing_root = outer.path().join("this-directory-was-never-created");
        assert!(!missing_root.exists(), "sanity: the root really does not exist");

        let check = Check::Requires { when: "Agent".to_string(), required: vec!["haiku".to_string()], exempt: Vec::new() };
        assert_eq!(run(&check, &missing_root), Outcome::CannotRun);
    }

    #[test]
    fn a_forbidden_check_holds_even_against_a_root_that_does_not_exist() {
        // THE DEFECT THIS PREVENTS: every other form's containment guard
        // (`escapes_root`) fails closed - CannotRun - the instant `root`
        // itself cannot be canonicalised (see that function's own doc
        // comment). If Forbidden's early return in `run` were ever removed
        // or bypassed, it would fall into that same guard and start
        // reporting CannotRun for a condition that has nothing to do with
        // any root at all. Proven here by pointing `root` at a directory
        // that was never created - every path-carrying form would answer
        // CannotRun against this same root; Forbidden must not.
        let outer = tempfile::tempdir().unwrap();
        let missing_root = outer.path().join("this-directory-was-never-created");
        assert!(!missing_root.exists(), "sanity: the root really does not exist");

        let check = Check::Forbidden { literals: vec!["TODO".to_string()] };
        assert_eq!(run(&check, &missing_root), Outcome::Holds);
    }

    // ------------------------------------------------ literal_only_in_comments

    #[test]
    fn a_literal_on_comment_lines_only_is_comment_only() {
        assert!(literal_only_in_comments("// note about widgets\nlet a = 1;\n", "a.rs", "widgets"));
        assert!(literal_only_in_comments("# widgets\nrun: x\n", "ci.yml", "widgets"));
        assert!(literal_only_in_comments("/*\n * widgets here\n */\ncode();\n", "a.js", "widgets"));
    }

    #[test]
    fn a_literal_that_is_also_in_code_or_absent_or_in_markdown_is_not_comment_only() {
        assert!(!literal_only_in_comments("// widgets\nlet widgets = 1;\n", "a.rs", "widgets"));
        assert!(!literal_only_in_comments("let a = 1;\n", "a.rs", "widgets"), "absent is a failing check, not a hollow one");
        assert!(!literal_only_in_comments("# widgets\nbody\n", "README.md", "widgets"), "a heading is content");
        assert!(!literal_only_in_comments("#define WIDGETS 1\n", "pins.h", "WIDGETS"));
    }

    /// Field test 14, C4: the literal of `device-approve.js` sat in a header
    /// comment and in the HELP template literal, and a check on it was labelled
    /// "proven guard". Help text is commentary too.
    #[test]
    fn a_literal_only_in_comments_and_help_text_is_comment_only() {
        let script = "/**\n * a device sees \"not approved yet\" here\n */\nconst HELP = `\nWHAT A MARK IS\n  A device that is not approved yet sees a code.\n`;\nrun(HELP);\n";
        assert!(literal_only_in_comments(script, "device-approve.js", "not approved yet"));
        assert!(literal_only_in_comments("console.log('Usage: widgets <name>');\nrun();\n", "a.js", "widgets"));
        assert!(literal_only_in_comments("USAGE = \"\"\"\nrun widgets now\n\"\"\"\nmain()\n", "a.py", "widgets"));
        // The help text is not the only place: a use in code keeps the check.
        let used = format!("{script}if (state === 'not approved yet') stop();\n");
        assert!(!literal_only_in_comments(&used, "device-approve.js", "not approved yet"));
        // A template literal that is not help text (a query, a message) is code.
        assert!(!literal_only_in_comments("const q = `\nselect widgets from t\n`;\n", "a.js", "widgets"));
        // The string closes: a literal after it is code again.
        assert!(!literal_only_in_comments("const HELP = `\nuse it\n`;\nlet widgets = 1;\n", "a.js", "widgets"));
        // Another file type has no multi-line strings read here.
        assert!(!literal_only_in_comments("HELP = `\nwidgets\n`\n", "a.rs", "widgets"));
    }
}
