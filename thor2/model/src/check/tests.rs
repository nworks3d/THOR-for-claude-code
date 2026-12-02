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
    // Why: existence is exactly what PathExists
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
    // Why: a missing file is not "does not contain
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
    // Why: a naive implementation that only ever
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
// Why: see `read_bounded_targets`'s own doc comment for
// the full case this was built from - one literal, two files, in the
// same directory, that a single-file `Absent`/`AbsentAll`/`Contains`
// could only ever anchor one of. Each test below is named after the
// exact behaviour it pins shut.
//
// THIS RETIRES `a_check_against_a_directory_instead_of_a_file_cannot_
// run_and_does_not_panic`: a `Contains` check against a
// directory reports `CannotRun` only when the directory cannot be read. A directory
// has a real meaning for this form, so an empty directory has a real, decided
// answer: `a_contains_check_against_an_empty_directory_fails` below pins it,
// `Fails`, never `CannotRun`, because there is no file here that failed to be read.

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
    // Why: an implementation that only reads ONE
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
    // Why: a recursive reading would reach into a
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
    // Why: silently skipping a file this runner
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
    // FIELD TEST 5 (D1): one zip (a.3mf) in a fixtures directory made the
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
// Why: a check whose path climbs out of the root it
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
// Why: every escape proven above is caught lexically, by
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
    // Why: every other form's containment guard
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
