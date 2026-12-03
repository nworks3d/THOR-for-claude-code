//! The two lookups the Response Guard's "checked evidence" needs and the
//! `respond` module (which does no I/O) is handed: does a cited `path:line`
//! name a real line, and which sha-shaped tokens name a real commit. They live
//! in the library, not in the Stop hook's binary, so a replay of recorded
//! replies (`sweep`) asks the very same functions the hook does.

use std::path::Path;

/// How much of a cited file is read to count its lines. A line number past what this many bytes
/// hold is not confirmed: a citation has to be checkable to count as evidence.
const MAX_CITED_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Whether a `path:line` citation from an answer names a real line: `cited`
/// resolves (relative to `root`, or as written when absolute) to a file that
/// lies under `root` - the session's own working directory, already
/// canonicalized by the caller - and that file has at least `line` lines.
/// Line 0, a directory, a path that climbs out of `root` (`../`), and anything
/// that cannot be read all answer `false`: a citation has to be checkable to
/// count as evidence (see `respond`'s own "checked citations" section).
pub fn cited_line_exists(root: &Path, cited: &str, line: u64) -> bool {
    use std::io::Read as _;
    if line == 0 {
        return false;
    }
    let Ok(file) = root.join(cited).canonicalize() else { return false };
    if !file.starts_with(root) || !file.is_file() {
        return false;
    }
    let Ok(opened) = std::fs::File::open(&file) else { return false };
    // Counted in a stream and stopped as soon as the line is reached or the read limit is: the
    // file is never held whole, so a huge file costs a bounded read.
    let mut reader = opened.take(MAX_CITED_FILE_BYTES);
    let mut buffer = [0u8; 64 * 1024];
    let (mut newlines, mut last_byte) = (0u64, b'\n');
    loop {
        let Ok(read) = reader.read(&mut buffer) else { return false };
        if read == 0 {
            break;
        }
        newlines += buffer[..read].iter().filter(|&&b| b == b'\n').count() as u64;
        if newlines >= line {
            return true;
        }
        last_byte = buffer[read - 1];
    }
    let lines = if last_byte != b'\n' { newlines + 1 } else { newlines };
    line <= lines
}

/// Which of `candidates` (sha-shaped tokens from an answer) name a real commit
/// in the git repository `cwd` stands in - `None` when no repository answers
/// (git missing, `cwd` in no repository, any error), so the Response Guard
/// judges a sha by its shape instead (see `respond`'s own "checked evidence"
/// section). One `git cat-file --batch-check` for the whole list, reading only
/// the local object store: nothing is fetched, nothing is written. An
/// ambiguous short sha names real objects, so it counts as real.
pub fn real_commits(cwd: &Path, candidates: &[String]) -> Option<std::collections::HashSet<String>> {
    use std::io::Write as _;
    let mut command = std::process::Command::new("git");
    command
        .arg("-C")
        .arg(cwd)
        .args(["cat-file", "--batch-check"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    // A hook never opens a console window.
    thor_core::process::without_console_window(&mut command);
    let mut child = command.spawn().ok()?;
    let input: String = candidates.iter().map(|c| format!("{c}^{{commit}}\n")).collect();
    // A write error (git already gone) shows up in the exit status below.
    let _ = child.stdin.take()?.write_all(input.as_bytes());
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let answers: Vec<&str> = text.lines().collect();
    if answers.len() != candidates.len() {
        return None;
    }
    Some(
        candidates
            .iter()
            .zip(answers)
            .filter(|(_, answer)| !answer.ends_with(" missing"))
            .map(|(c, _)| c.clone())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cited_line_counts_only_when_the_file_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("a.txt"), "one\ntwo\nthree").unwrap();
        std::fs::write(root.join("b.txt"), "one\ntwo\n").unwrap();
        assert!(cited_line_exists(&root, "a.txt", 3), "an unterminated last line counts");
        assert!(!cited_line_exists(&root, "a.txt", 4));
        assert!(cited_line_exists(&root, "b.txt", 2));
        assert!(!cited_line_exists(&root, "b.txt", 3), "a final newline starts no line");
        assert!(!cited_line_exists(&root, "a.txt", 0));
        assert!(!cited_line_exists(&root, "missing.txt", 1));
    }

    /// A path that climbs out of the root is refused for climbing, not for being missing:
    /// the file it names exists and has the line.
    #[test]
    fn a_citation_that_climbs_out_of_the_root_is_refused_though_the_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().canonicalize().unwrap();
        let root = outer.join("work");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(outer.join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
        assert!(cited_line_exists(&root, "a.txt", 1), "the same file inside the root counts");
        assert!(!cited_line_exists(&root, "../a.txt", 1));
    }

    #[test]
    fn a_commit_counts_only_when_the_repository_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().canonicalize().unwrap();
        thor_core::test_support::git::init(&repo);
        thor_core::test_support::git::isolate(&repo);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        thor_core::test_support::git::run(&repo, &["add", "a.txt"]);
        thor_core::test_support::git::run(&repo, &["commit", "-q", "-m", "first"]);
        let head = thor_core::test_support::git::run(&repo, &["rev-parse", "HEAD"]);
        let candidates = vec![head[..8].to_string(), "0000000000".to_string()];
        let real = real_commits(&repo, &candidates).expect("a repository answers");
        assert!(real.contains(&head[..8]), "a real short sha counts: {real:?}");
        assert!(!real.contains("0000000000"), "a made-up sha does not: {real:?}");
    }
}
