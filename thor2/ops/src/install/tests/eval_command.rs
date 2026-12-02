use super::*;

/// `doctor_invocation`'s own two platform forms, proven directly with
/// fixed inputs rather than through `cfg!(windows)` (which bakes into
/// whichever platform compiled this test binary and so could never let a
/// single suite prove the other form was even reachable) - see the
/// function's own doc comment for why `windows` is a parameter rather
/// than read from `cfg!` internally. Mirrors `serve::render`'s own
/// `the_windows_form_leads_with_the_call_operator_and_quotes_both_paths`,
/// the same pattern for the same reason.
#[test]
fn doctor_invocation_windows_form_uses_the_call_operator_backslash_and_exe_suffix() {
    assert_eq!(
        doctor_invocation(Path::new("C:\\thor2\\bin"), Path::new("C:\\thor2\\thor.db"), true),
        "& \"C:\\thor2\\bin\\doctor.exe\" --db \"C:\\thor2\\thor.db\""
    );
}

#[test]
fn doctor_invocation_non_windows_form_uses_a_forward_slash_and_no_suffix() {
    assert_eq!(
        doctor_invocation(Path::new("/home/user/thor2/bin"), Path::new("/home/user/thor2/thor.db"), false),
        "\"/home/user/thor2/bin/doctor\" --db \"/home/user/thor2/thor.db\""
    );
}

/// `doctor_allow_invocation`'s own Windows form: forward slashes even
/// though `bin_dir` itself carries backslashes, plus the `.exe` suffix -
/// see that function's own doc comment for why a `Bash(...)` allow-list
/// entry can never carry a literal backslash.
/// The Bash form must be one the `Bash(...)` allow entry pre-approves:
/// the command starts with the entry's prefix (the entry minus its
/// `Bash(` and `:*)`), on both platform forms.
#[test]
fn doctor_bash_invocation_is_covered_by_the_allow_entry_on_both_platforms() {
    for (bin, db, windows) in [
        ("C:\\thor2\\bin", "C:\\thor2\\thor.db", true),
        ("/home/user/thor2/bin", "/home/user/thor2/thor.db", false),
    ] {
        let command = doctor_bash_invocation(Path::new(bin), Path::new(db), windows);
        let entry = doctor_allow_invocation(Path::new(bin), windows);
        let prefix = entry.strip_prefix("Bash(").and_then(|e| e.strip_suffix(":*)")).expect("a Bash entry");
        assert!(command.starts_with(prefix), "{command} is not covered by {entry}");
        assert!(!command.starts_with('&') && !command.contains('\\'), "no PowerShell form: {command}");
    }
    assert_eq!(
        doctor_bash_invocation(Path::new("C:\\thor2\\bin"), Path::new("C:\\thor2\\thor.db"), true),
        "C:/thor2/bin/doctor.exe --db C:/thor2/thor.db"
    );
}

/// The fast form is the same call with `--eval` after it, and the Bash
/// form is still covered by the one `Bash(<doctor>:*)` entry the routine
/// pre-approves - no permission prompt may stand between the reader and
/// the numbers it has to wait for.
#[test]
fn the_fast_doctor_forms_end_in_eval_and_the_bash_one_is_pre_approved() {
    for (bin, db, windows) in [
        ("C:\\thor2\\bin", "C:\\thor2\\thor.db", true),
        ("/home/user/thor2/bin", "/home/user/thor2/thor.db", false),
    ] {
        let (bin, db) = (Path::new(bin), Path::new(db));
        assert_eq!(doctor_eval_invocation(bin, db, windows), format!("{} --eval", doctor_invocation(bin, db, windows)));
        let command = doctor_eval_bash_invocation(bin, db, windows);
        assert_eq!(command, format!("{} --eval", doctor_bash_invocation(bin, db, windows)));
        let entry = doctor_allow_invocation(bin, windows);
        let prefix = entry.strip_prefix("Bash(").and_then(|e| e.strip_suffix(":*)")).expect("a Bash entry");
        assert!(command.starts_with(prefix), "{command} is not covered by {entry}");
    }
    assert_eq!(
        doctor_eval_bash_invocation(Path::new("C:\\thor2\\bin"), Path::new("C:\\thor2\\thor.db"), true),
        "C:/thor2/bin/doctor.exe --db C:/thor2/thor.db --eval"
    );
}

/// The rendered routine tells a reader to wait for the fast form, names
/// both of its commands, and still names the full check beside it.
#[test]
fn the_rendered_routine_carries_the_fast_doctor_form_and_the_full_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor-eval.md");
    let (bin_dir, db) = (Path::new("/fake/thor2/bin"), Path::new("/fake/thor2/thor.db"));
    seed_eval_command(&path, bin_dir, db).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = written.lines().map(str::trim).collect();
    let eval = doctor_eval_invocation(bin_dir, db, cfg!(windows));
    let eval_bash = doctor_eval_bash_invocation(bin_dir, db, cfg!(windows));
    assert!(lines.contains(&eval.as_str()), "the fast PowerShell form must stand on a line of its own: {eval}");
    assert!(lines.contains(&eval_bash.as_str()), "the fast Bash form must stand on a line of its own: {eval_bash}");
    assert!(lines.contains(&doctor_invocation(bin_dir, db, cfg!(windows)).as_str()), "the full check stays in the routine");
    assert!(lines.contains(&doctor_bash_invocation(bin_dir, db, cfg!(windows)).as_str()), "the full Bash form stays in the routine");
    assert!(written.contains("RUN IT IN THE FOREGROUND"), "the routine must tell the reader to wait for the fast form");
}

#[test]
fn doctor_bash_invocation_quotes_a_path_with_whitespace() {
    assert_eq!(
        doctor_bash_invocation(Path::new("C:\\John Smith\\bin"), Path::new("C:\\John Smith\\thor.db"), true),
        "\"C:/John Smith/bin/doctor.exe\" --db \"C:/John Smith/thor.db\""
    );
}

#[test]
fn doctor_allow_invocation_windows_form_uses_forward_slashes_and_exe_suffix() {
    assert_eq!(doctor_allow_invocation(Path::new("C:\\thor2\\bin"), true), "Bash(C:/thor2/bin/doctor.exe:*)");
}

#[test]
fn doctor_allow_invocation_non_windows_form_uses_no_suffix() {
    assert_eq!(doctor_allow_invocation(Path::new("/home/user/thor2/bin"), false), "Bash(/home/user/thor2/bin/doctor:*)");
}

/// Proves the real wiring on THIS host: `render_eval_command` passes the
/// real `cfg!(windows)` (not a caller-chosen value) into
/// `doctor_invocation`, so a Windows build's own rendered eval command
/// actually carries the `&`-prefixed, `.exe`-suffixed PowerShell form -
/// not merely that the pure formatter can produce it when asked (see the
/// two form tests above). Mirrors `serve::render`'s own
/// `on_windows_the_real_hint_leads_with_the_ampersand_call_operator`.
#[cfg(windows)]
#[test]
fn on_windows_the_real_doctor_line_leads_with_the_call_operator_and_exe_suffix() {
    let rendered = render_eval_command(Path::new("C:\\thor2\\bin"), Path::new("C:\\thor2\\thor.db"));
    // `l.contains("doctor")` alone would also match the frontmatter's own
    // `allowed-tools` line since `{{THOR_DOCTOR_ALLOW}}` was added there
    // too (section 2 of this task), and the retest entry carries `--db` -
    // so the frontmatter line is left out, which narrows this to the
    // actual invocation line the report tells a reader to run.
    let line = rendered
        .lines()
        .find(|l| l.contains("doctor") && l.contains("--db") && !l.starts_with("allowed-tools:") && !l.ends_with("--eval"))
        .expect("the rendered eval command must carry a line naming doctor");
    let trimmed = line.trim();
    assert!(trimmed.starts_with("& \""), "the windows doctor line must start with the call operator: {trimmed}");
    assert!(
        trimmed.ends_with(".exe\" --db \"C:\\thor2\\thor.db\""),
        "the windows doctor line must end with the exe suffix and --db: {trimmed}"
    );
}

/// The identical real-wiring proof as the test above, for the
/// `allowed-tools` entry: `render_eval_command` passes the real
/// `cfg!(windows)` into `doctor_allow_invocation` too.
#[cfg(windows)]
#[test]
fn on_windows_the_real_doctor_allow_entry_uses_forward_slashes_and_exe_suffix() {
    let rendered = render_eval_command(Path::new("C:\\thor2\\bin"), Path::new("C:\\thor2\\thor.db"));
    assert!(rendered.contains("Bash(C:/thor2/bin/doctor.exe:*)"), "{rendered}");
}

/// Why: a template shipped with `{{THOR_DOCTOR}}`
/// still sitting in it is worse than no file at all - it reads as
/// finished and silently tells a new user to run a command that can
/// never resolve. The placeholder must be gone, replaced by the real
/// doctor invocation this run resolved, which itself names both the bin
/// directory and the store path.
#[test]
fn seed_eval_command_writes_with_the_doctor_placeholder_substituted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("commands").join("thor-eval.md");
    let bin_dir = Path::new("C:\\fake\\thor2\\bin");
    let db = Path::new("C:\\fake\\thor2\\thor.db");

    let report = seed_eval_command(&path, bin_dir, db).unwrap();
    assert_eq!(report.outcome, EvalCommandOutcome::Written);
    assert_eq!(report.path, path);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("C:\\fake\\thor2\\bin"), "the programs folder must be substituted in: {written}");
    assert!(written.contains("C:\\fake\\thor2\\thor.db"), "the store path must be substituted in: {written}");
    assert!(!written.contains("{{"), "no placeholder may survive substitution: {written}");
}

/// THE GAP SECTION 2 OF THIS TASK CLOSES:
/// the shipped evaluation command must pre-approve Bash only per
/// command, never a bare `Bash` that would let ANY shell command through
/// unasked during an evaluation, including a wrong or whispered one.
/// Proven on the rendered file's own `allowed-tools` line, entry by
/// entry (never a substring search over the whole file, which a bare
/// `Bash` sitting right next to a scoped `Bash(...)` entry could pass by
/// accident), so a future edit that reintroduces one anywhere in the
/// line is still caught regardless of how the rest of it changes.
#[test]
fn rendered_eval_command_never_pre_approves_a_bare_bash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor-eval.md");
    seed_eval_command(&path, Path::new("C:\\fake\\thor2\\bin"), Path::new("C:\\fake\\thor2\\thor.db")).unwrap();
    let written = fs::read_to_string(&path).unwrap();

    let allowed_tools_line =
        written.lines().find(|l| l.starts_with("allowed-tools:")).expect("the frontmatter must carry an allowed-tools line");
    let entries: Vec<&str> = allowed_tools_line.trim_start_matches("allowed-tools:").split(',').map(str::trim).collect();

    assert!(!entries.contains(&"Bash"), "a bare Bash entry pre-approves every shell command unasked: {allowed_tools_line}");
    assert!(
        entries.iter().any(|e| e.starts_with("Bash(")),
        "at least one scoped Bash(...) entry must still be present: {allowed_tools_line}"
    );
    assert!(entries.iter().any(|e| e.contains("doctor")), "the doctor entry must be present: {allowed_tools_line}");
    assert!(!allowed_tools_line.contains("{{"), "no placeholder may survive substitution: {allowed_tools_line}");
}

/// C3b E1: the retest command the Stop hook prints for a rot or teeth
/// hold must be one the seeded routine's own `allowed-tools` allows, or a
/// headless session is refused again and again and cannot run it. Proven
/// on the rendered routine: the printed command (with `--apply` too)
/// starts with the text of one of its `Bash(...)` entries.
#[test]
fn the_printed_retest_command_matches_an_allowed_tools_entry_of_the_seeded_routine() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thor-eval.md");
    let bin_dir = Path::new("C:\\fake\\thor2\\bin");
    let db = Path::new("C:\\fake\\thor2\\thor.db");
    seed_eval_command(&path, bin_dir, db).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    let line = written.lines().find(|l| l.starts_with("allowed-tools:")).expect("an allowed-tools line");
    let entries: Vec<&str> = line.trim_start_matches("allowed-tools:").split(", ").map(str::trim).collect();
    let allows = |command: &str| {
        entries.iter().any(|e| {
            e.strip_prefix("Bash(").and_then(|e| e.strip_suffix(":*)")).is_some_and(|prefix| command.starts_with(prefix))
        })
    };

    let printed = model::store::retest_command_with(&serve_program(bin_dir), Some(db), "unanswered-rule");
    assert!(allows(&printed), "the printed command {printed} matches no entry of: {line}");
    assert!(allows(&format!("{printed} --apply")), "the same command with --apply: {printed}");
    assert!(!printed.starts_with('&') && !printed.contains('\\'), "no PowerShell form: {printed}");
    assert!(!allows("C:/fake/thor2/bin/serve.exe --db C:/other/thor.db retest --id 'x'"), "another store is not allowed");
}

/// A sandbox for the routine tests: the commands folder file, the store
/// path beside which the record and the backups go, and the programs folder.
struct RoutineSandbox {
    _dir: tempfile::TempDir,
    path: PathBuf,
    db: PathBuf,
    bin: PathBuf,
}

impl RoutineSandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("commands").join("thor-eval.md");
        let db = dir.path().join("memory").join("thor.db");
        fs::create_dir_all(db.parent().unwrap()).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bin = dir.path().join("bin");
        Self { _dir: dir, path, db, bin }
    }
    fn seed(&self) -> EvalCommandReport {
        seed_eval_command(&self.path, &self.bin, &self.db).unwrap()
    }
    fn current(&self) -> String {
        render_eval_command(&self.bin, &self.db)
    }
    fn backups(&self) -> Vec<PathBuf> {
        match fs::read_dir(eval_routine_backup_dir(&self.db)) {
            Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }
    fn commands_folder_files(&self) -> usize {
        fs::read_dir(self.path.parent().unwrap()).unwrap().count()
    }
}

#[test]
fn eval_routine_missing_is_written_and_recorded() {
    let sb = RoutineSandbox::new();
    fs::remove_dir(sb.path.parent().unwrap()).unwrap();
    let report = sb.seed();
    assert_eq!(report.outcome, EvalCommandOutcome::Written);
    assert_eq!(fs::read_to_string(&sb.path).unwrap(), sb.current());
    assert_eq!(read_eval_routine_record(&sb.db), Some(eval_routine_hash(&sb.current())));
    assert!(sb.backups().is_empty());
}

#[test]
fn eval_routine_already_current_is_left_alone_and_gets_a_record_when_none_exists() {
    let sb = RoutineSandbox::new();
    fs::write(&sb.path, sb.current()).unwrap();
    assert_eq!(read_eval_routine_record(&sb.db), None);
    let report = sb.seed();
    assert_eq!(report.outcome, EvalCommandOutcome::AlreadyThere);
    assert_eq!(fs::read_to_string(&sb.path).unwrap(), sb.current());
    assert_eq!(read_eval_routine_record(&sb.db), Some(eval_routine_hash(&sb.current())));
    assert!(sb.backups().is_empty());
    assert_eq!(sb.seed().outcome, EvalCommandOutcome::AlreadyThere);
}

#[test]
fn every_eval_routine_case_leaves_the_record_with_both_values() {
    let sb = RoutineSandbox::new();
    let both = |sb: &RoutineSandbox| {
        assert_eq!(read_eval_routine_record(&sb.db), Some(eval_routine_hash(&sb.current())));
        assert_eq!(read_eval_routine_template(&sb.db), Some(eval_template_identity()));
    };
    fs::remove_dir(sb.path.parent().unwrap()).unwrap();
    sb.seed();
    both(&sb);
    // Up to date, but the record is one from an earlier build (no template).
    fs::write(eval_routine_record_path(&sb.db), format!(r#"{{"hash":"{}"}}"#, eval_routine_hash(&sb.current()))).unwrap();
    assert_eq!(read_eval_routine_template(&sb.db), None);
    assert_eq!(sb.seed().outcome, EvalCommandOutcome::AlreadyThere);
    both(&sb);
    // Replaced, with and without a copy.
    let old = "old\n";
    fs::write(&sb.path, old).unwrap();
    write_eval_routine_record(&sb.db, &eval_routine_hash(old));
    assert_eq!(sb.seed().outcome, EvalCommandOutcome::Refreshed);
    both(&sb);
    fs::write(&sb.path, "edited\n").unwrap();
    assert_eq!(sb.seed().outcome, EvalCommandOutcome::RefreshedKeepingCopy);
    both(&sb);
}

#[test]
fn eval_routine_written_by_thor_and_never_changed_is_replaced_without_a_backup() {
    let sb = RoutineSandbox::new();
    let old = "an older routine THOR wrote\n";
    fs::write(&sb.path, old).unwrap();
    write_eval_routine_record(&sb.db, &eval_routine_hash(old));
    let report = sb.seed();
    assert_eq!(report.outcome, EvalCommandOutcome::Refreshed);
    assert_eq!(report.backup, None);
    assert_eq!(fs::read_to_string(&sb.path).unwrap(), sb.current());
    assert_eq!(read_eval_routine_record(&sb.db), Some(eval_routine_hash(&sb.current())));
    assert!(sb.backups().is_empty());
}

#[test]
fn eval_routine_with_no_record_is_copied_aside_then_replaced() {
    let sb = RoutineSandbox::new();
    let old = "a routine from before there was a record\n";
    fs::write(&sb.path, old).unwrap();
    let report = sb.seed();
    assert_eq!(report.outcome, EvalCommandOutcome::RefreshedKeepingCopy);
    let backup = report.backup.expect("a backup path");
    assert_eq!(fs::read_to_string(&backup).unwrap(), old);
    assert!(backup.starts_with(eval_routine_backup_dir(&sb.db)));
    assert!(backup.to_string_lossy().ends_with(".md.bak"), "{backup:?}");
    assert_eq!(fs::read_to_string(&sb.path).unwrap(), sb.current());
    assert_eq!(read_eval_routine_record(&sb.db), Some(eval_routine_hash(&sb.current())));
    assert_eq!(sb.commands_folder_files(), 1, "no backup may sit in the commands folder");
}

#[test]
fn eval_routine_the_owner_changed_is_copied_aside_then_replaced() {
    let sb = RoutineSandbox::new();
    let written = "what THOR wrote\n";
    write_eval_routine_record(&sb.db, &eval_routine_hash(written));
    let edited = "what THOR wrote\nplus a line of the owner's own\n";
    fs::write(&sb.path, edited).unwrap();
    let report = sb.seed();
    assert_eq!(report.outcome, EvalCommandOutcome::RefreshedKeepingCopy);
    assert_eq!(fs::read_to_string(report.backup.unwrap()).unwrap(), edited);
    assert_eq!(fs::read_to_string(&sb.path).unwrap(), sb.current());
    assert_eq!(sb.commands_folder_files(), 1);
}

#[test]
fn eval_routine_backup_never_overwrites_an_earlier_one() {
    let sb = RoutineSandbox::new();
    let mut kept = Vec::new();
    for i in 0..3 {
        let old = format!("the owner's version number {i}\n");
        fs::write(&sb.path, &old).unwrap();
        let report = sb.seed();
        assert_eq!(report.outcome, EvalCommandOutcome::RefreshedKeepingCopy);
        kept.push((report.backup.unwrap(), old));
    }
    let names: std::collections::HashSet<&PathBuf> = kept.iter().map(|(p, _)| p).collect();
    assert_eq!(names.len(), 3, "three different backup files: {kept:?}");
    for (backup, old) in &kept {
        assert_eq!(&fs::read_to_string(backup).unwrap(), old, "{backup:?} was overwritten");
    }
    assert_eq!(sb.backups().len(), 3);
}
