use super::*;
use std::sync::Mutex;

const DAY: i64 = 86_400;
/// 00:00:00 UTC.
const NOW: i64 = 1_792_454_400;

fn store(dir: &Path) -> PathBuf {
    let db = dir.join("thor.db");
    std::fs::write(&db, b"").unwrap();
    db
}

fn write_settings(db: &Path, json: &str) {
    std::fs::write(path(db), json).unwrap();
}

fn make_production(root: &Path, name: &str, status: Option<&str>) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(status) = status {
        std::fs::write(dir.join("STATUS.txt"), status).unwrap();
    }
}

fn make_tool(root: &Path, name: &str, readme: Option<(&str, &str)>) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some((file, text)) = readme {
        std::fs::write(dir.join(file), text).unwrap();
    }
}

fn json_path(p: &Path) -> String {
    serde_json::to_string(&p.display().to_string()).unwrap()
}

// --------------------------------------------------------- settings

#[test]
fn with_no_settings_file_nothing_is_set() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    assert!(settings(&db).is_empty());
    assert_eq!(settings(&db).temp_max_age_days, 30);
}

#[test]
fn a_malformed_settings_file_reads_as_nothing_set() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    for bad in ["not json", "[]", "\"x\"", ""] {
        write_settings(&db, bad);
        assert!(settings(&db).is_empty(), "{bad}");
    }
}

#[test]
fn the_settings_are_read_and_a_bad_age_falls_back_to_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    write_settings(&db, r#"{"temp_until_live":" C:\\work\\temp ","temp_max_age_days":14,"tools":"C:\\work\\tools"}"#);
    let s = settings(&db);
    assert_eq!(s.temp_until_live, Some(PathBuf::from(r"C:\work\temp")));
    assert_eq!(s.tools, Some(PathBuf::from(r"C:\work\tools")));
    assert_eq!(s.temp_max_age_days, 14);
    for bad in ["0", "-3", "\"many\"", "null"] {
        write_settings(&db, &format!(r#"{{"tools":"x","temp_max_age_days":{bad}}}"#));
        assert_eq!(settings(&db).temp_max_age_days, 30, "{bad}");
    }
    write_settings(&db, r#"{"tools":"   ","temp_until_live":""}"#);
    assert!(settings(&db).is_empty(), "a blank path is no path");
}

#[test]
fn a_byte_order_mark_does_not_hide_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    write_settings(&db, "\u{feff}{\"tools\":\"/srv/tools\"}");
    assert_eq!(settings(&db).tools, Some(PathBuf::from("/srv/tools")));
}

#[test]
fn setting_and_removing_the_folders_round_trips_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    // A UNC path has backslashes that JSON must escape and read back whole.
    let unc = r"\\server\share\temp until live";
    set_temp_folder(&db, Some(unc)).unwrap();
    set_tools_folder(&db, Some(r"\\server\share\tools")).unwrap();
    let s = settings(&db);
    assert_eq!(s.temp_until_live.as_deref(), Some(Path::new(unc)));
    assert_eq!(s.tools.as_deref(), Some(Path::new(r"\\server\share\tools")));
    let text = std::fs::read_to_string(path(&db)).unwrap();
    assert!(text.contains("temp_max_age_days"), "the age knob is written where it can be seen: {text}");
    assert!(!text.contains('\r'), "LF line endings only");

    // A hand-made age limit and an unknown key survive a change.
    write_settings(&db, &format!(r#"{{"temp_until_live":"x","temp_max_age_days":7,"note":"mine","tools":{}}}"#, json_path(Path::new("y"))));
    set_temp_folder(&db, Some("z")).unwrap();
    let s = settings(&db);
    assert_eq!(s.temp_max_age_days, 7);
    assert!(std::fs::read_to_string(path(&db)).unwrap().contains("\"note\""));

    set_temp_folder(&db, None).unwrap();
    set_tools_folder(&db, None).unwrap();
    assert!(settings(&db).is_empty());
    set_tools_folder(&db, None).unwrap();
}

#[test]
fn a_folder_the_owner_names_must_be_a_full_path_to_a_folder_that_answers() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().display().to_string();
    assert_eq!(check_folder(&real).unwrap(), real);
    assert_eq!(check_folder(&format!("  \"{real}\"  ")).unwrap(), real, "quotes and spaces from a paste come off");
    let relative = check_folder("tools").unwrap_err();
    assert!(relative.contains("not a full path") && relative.contains("Give the whole path"), "{relative}");
    let missing = check_folder(&dir.path().join("nope").display().to_string()).unwrap_err();
    assert!(missing.contains("there is no folder at") && missing.contains("network folder"), "{missing}");
    let file = dir.path().join("a-file.txt");
    std::fs::write(&file, "x").unwrap();
    assert!(check_folder(&file.display().to_string()).is_err(), "a file is not a folder");
    assert!(check_folder("   ").is_err());
}

#[test]
fn a_settings_file_that_cannot_be_read_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    write_settings(&db, "{ \"tools\": \"a\", oops");
    assert!(set_tools_folder(&db, Some("b")).is_err());
    assert_eq!(std::fs::read_to_string(path(&db)).unwrap(), "{ \"tools\": \"a\", oops", "what a person typed is kept");
}

// ------------------------------------------------------ the status

#[test]
fn live_is_a_status_line_that_starts_with_status_live() {
    for yes in ["STATUS: live", "status: LIVE", "STATUS:live", "  STATUS: live (site online since 2026-10-01)", "STATUS: live, may be deleted", "STATUS: Live."] {
        assert!(is_live(yes), "{yes}");
    }
    for no in ["STATUS: lives", "STATUS: not live", "STATUS: in progress", "STATUS: liveliness", "live", "", "NOTE: STATUS: live", "STATUS:"] {
        assert!(!is_live(no), "{no}");
    }
}

#[test]
fn text_is_decoded_whatever_an_editor_wrote() {
    assert_eq!(decode_text(b"\xEF\xBB\xBFSTATUS: live"), "STATUS: live");
    let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("STATUS: live\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(decode_text(&utf16), "STATUS: live\r\n");
    let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain("STATUS: live".encode_utf16().flat_map(u16::to_be_bytes)).collect();
    assert_eq!(decode_text(&be), "STATUS: live");
    assert_eq!(decode_text(b"plain"), "plain");
}

#[test]
fn text_that_is_cut_or_broken_is_decoded_without_a_panic() {
    // A read cut in the middle of a letter: the odd last byte is dropped.
    assert_eq!(decode_text(&[0xFF, 0xFE, b'A', 0, b'B']), "A");
    assert_eq!(decode_text(&[0xFE, 0xFF, 0, b'A', 0]), "A");
    // Only the byte-order mark, or nothing at all.
    assert_eq!(decode_text(&[0xFF, 0xFE]), "");
    assert_eq!(decode_text(b""), "");
    // An unpaired surrogate becomes the replacement character, and what follows is kept.
    assert_eq!(decode_text(&[0xFF, 0xFE, 0x00, 0xD8, b'A', 0]), "\u{fffd}A");
    // Bytes that are no UTF-8 are replaced, not refused.
    assert_eq!(decode_text(&[b'o', b'k', b' ', 0xFF, 0xFD, b' ', b'e']), "ok \u{fffd}\u{fffd} e");
}

#[test]
fn the_date_prefix_of_a_name_is_read() {
    let day = |y: i32, m: u32, d: u32| time::unix_from_iso8601(&format!("{y:04}-{m:02}-{d:02}T00:00:00Z")).unwrap();
    assert_eq!(date_prefix_unix("2026-09-03_shop_banner"), Some(day(2026, 9, 3)));
    assert_eq!(date_prefix_unix("2026-09-03"), Some(day(2026, 9, 3)), "a name that is only a date");
    for no in ["shop_banner", "2026-9-3_shop", "2026-13-03_shop", "2026-09-03shop", "x2026-09-03_shop", "2026-09-0_", "", "2026"] {
        assert_eq!(date_prefix_unix(no), None, "{no}");
    }
    assert_eq!(date_prefix_unix("20\u{e9}6-09-03_x"), None, "multi-byte characters never panic");
}

#[test]
fn productions_are_judged_live_old_or_neither() {
    let entry = |name: &str, status: Option<&str>| TempEntry { name: name.to_string(), status_line: status.map(str::to_string) };
    let date = |days_ago: i64| time::iso8601_from_unix(NOW - days_ago * DAY)[..10].to_string();
    let entries = vec![
        entry(&format!("{}_shop_live-one", date(2)), Some("STATUS: live")),
        entry(&format!("{}_shop_live-and-old", date(90)), Some("STATUS: live")),
        entry(&format!("{}_shop_old", date(31)), Some("STATUS: waiting for the client")),
        entry(&format!("{}_shop_exactly-thirty", date(30)), Some("STATUS: waiting")),
        entry(&format!("{}_shop_fresh", date(5)), None),
        entry("no-date-at-all", Some("STATUS: waiting")),
        entry(&format!("{}_shop_old-no-status", date(60)), None),
    ];
    let report = judge_temp(&entries, NOW, 30);
    assert_eq!(report.total, 7);
    assert_eq!(report.live, vec![entries[0].name.clone(), entries[1].name.clone()]);
    assert_eq!(report.old, vec![entries[2].name.clone(), entries[6].name.clone()], "a live production is never also old; exactly 30 days is not older");
    let tight = judge_temp(&entries, NOW, 3);
    assert_eq!(tight.old.len(), 4, "a lower limit names more");
}

#[test]
fn the_temp_line_names_the_folders_and_says_nothing_is_deleted() {
    let report = TempReport {
        total: 9,
        max_age_days: 30,
        live: vec!["2026-09-01_a_one".into(), "2026-09-02_a_two".into()],
        old: vec!["2026-08-01_a_old".into()],
    };
    let line = report.session_line().unwrap();
    assert!(line.starts_with("temp-until-live: 2 production folder(s) say they may be deleted (2026-09-01_a_one, 2026-09-02_a_two)"), "{line}");
    assert!(line.contains("1 folder(s) are older than 30 days and not marked live (2026-08-01_a_old)"), "{line}");
    assert!(line.contains("THOR deletes nothing"), "{line}");
    assert_eq!(TempReport { max_age_days: 30, ..Default::default() }.session_line(), None);

    let many = TempReport { live: (0..12).map(|i| format!("2026-09-{:02}_{}", i + 1, "x".repeat(80))).collect(), max_age_days: 30, ..Default::default() };
    let line = many.session_line().unwrap();
    assert!(line.contains("and 8 more"), "{line}");
    assert!(line.len() < 700, "a long list stays short: {} bytes", line.len());
}

#[test]
fn the_temp_folder_is_read_for_its_sub_folders_only() {
    let dir = tempfile::tempdir().unwrap();
    make_production(dir.path(), "2026-10-01_shop_b", Some("\u{feff}STATUS: live\r\nrest"));
    make_production(dir.path(), "2026-09-01_shop_a", None);
    make_production(dir.path(), ".hidden", Some("STATUS: live"));
    std::fs::write(dir.path().join("2026-08-01_loose_file.txt"), "STATUS: live").unwrap();
    let entries = read_temp_folder(dir.path()).unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["2026-09-01_shop_a", "2026-10-01_shop_b"]);
    assert_eq!(entries[0].status_line, None);
    assert_eq!(entries[1].status_line.as_deref(), Some("STATUS: live"));
    assert!(read_temp_folder(&dir.path().join("missing")).is_err());
}

// --------------------------------------------------- the tools folder

#[test]
fn a_readme_line_is_cleaned_and_cut() {
    assert_eq!(clean_summary("# Resize   images\tin bulk").as_deref(), Some("Resize images in bulk"));
    assert_eq!(clean_summary("###"), None);
    assert_eq!(clean_summary("   "), None);
    let long = "word ".repeat(50);
    let cut = clean_summary(&long).unwrap();
    assert_eq!(cut.chars().count(), 100);
    assert!(cut.ends_with("..."));
}

#[test]
fn script_names_are_recognised_by_extension() {
    for yes in ["a.py", "A.PS1", "x.psm1", "x.mjs", "x.cjs", "x.js", "x.ts", "x.sh", "x.bat", "x.cmd", "x.vbs"] {
        assert!(is_script_name(yes), "{yes}");
    }
    for no in ["README.md", "notes.txt", "py", "x.pyc", ".gitignore", "x.json"] {
        assert!(!is_script_name(no), "{no}");
    }
}

fn many_tools(count: usize) -> String {
    let tools: Vec<ToolEntry> = (0..count)
        .map(|n| ToolEntry { name: format!("tool-{n:02}"), readme: ReadmeState::Line(format!("does job number {n} in one plain line")) })
        .collect();
    assemble("/srv/tools", &tools, &[]).0
}

/// The overview shrinks to what is left: fewer tool lines with a right
/// count, then one line, then nothing; it never grows and an overview that
/// fits is unchanged.
#[test]
fn the_overview_shrinks_to_the_room_and_disappears_only_when_one_line_does_not_fit() {
    let full = many_tools(30);
    assert_eq!(shrink_overview(&full, full.len()).as_deref(), Some(full.as_str()), "room enough: unchanged");

    let half = shrink_overview(&full, full.len() / 2).expect("shrinks");
    assert!(half.len() <= full.len() / 2 && half.starts_with("Helper tools available in /srv/tools:\n"), "{half}");
    let shown = half.lines().filter(|l| l.starts_with("tool-")).count();
    assert!(shown > 0 && shown < 30, "{half}");
    assert!(half.contains(&format!("... and {} more in /srv/tools", 30 - shown)), "{half}");
    assert!(half.ends_with(OVERVIEW_ADVICE), "{half}");

    // An overview that already named more tools keeps counting them.
    let capped = many_tools(80);
    let again = shrink_overview(&capped, capped.len() / 2).unwrap();
    let shown = again.lines().filter(|l| l.starts_with("tool-")).count();
    assert!(again.contains(&format!("... and {} more in /srv/tools", 80 - shown)), "{again}");

    let one = overview_one_line("/srv/tools", 30);
    assert!(one.contains("30 tool(s)") && one.contains("/srv/tools") && one.contains("before writing a new helper script"), "{one}");
    assert_eq!(shrink_overview(&full, one.len()).as_deref(), Some(one.as_str()));
    assert_eq!(shrink_overview(&full, one.len() - 1), None, "not even one line fits: dropped");
    assert!(!one.contains('\n'));
}

fn tools_fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tools");
    std::fs::create_dir_all(&root).unwrap();
    make_tool(&root, "pdf-merge", Some(("README.txt", "\n\nMerge several PDF files into one.\nUsage: ...")));
    make_tool(&root, "img-resize", Some(("README.md", "# Resize every image in a folder to a given width")));
    make_tool(&root, "empty-readme", Some(("README.txt", "\n   \n")));
    make_tool(&root, "no-readme", None);
    make_tool(&root, ".git", None);
    std::fs::write(root.join("quick.py"), "print(1)").unwrap();
    std::fs::write(root.join("README.md"), "about this folder").unwrap();
    (dir, root)
}

#[test]
fn the_overview_has_one_line_per_tool_built_from_the_folders() {
    let (_dir, root) = tools_fixture();
    let ToolsRead::Built { overview, findings, tool_count, .. } = read_tools(&root, None).unwrap() else { panic!("built") };
    let label = root.display().to_string();
    assert_eq!(tool_count, 4);
    let expected = format!(
        "Helper tools available in {label}:\nempty-readme - (README has no first line)\nimg-resize - Resize every image in a folder to a given width\nno-readme - (no README)\npdf-merge - Merge several PDF files into one.\n{OVERVIEW_ADVICE}"
    );
    assert_eq!(overview, expected);
    assert_eq!(findings.no_readme, ["no-readme"]);
    assert_eq!(findings.empty_readme, ["empty-readme"]);
    assert_eq!(findings.loose_scripts, ["quick.py"], "a README beside the tools is not a script");
}

#[test]
fn an_empty_tools_folder_still_teaches_the_convention() {
    let dir = tempfile::tempdir().unwrap();
    let ToolsRead::Built { overview, findings, .. } = read_tools(dir.path(), None).unwrap() else { panic!("built") };
    assert!(overview.contains("none yet"), "{overview}");
    assert!(overview.ends_with(OVERVIEW_ADVICE), "{overview}");
    assert!(findings.is_empty());
}

#[test]
fn a_long_overview_is_capped_and_says_how_many_more() {
    let tools: Vec<ToolEntry> = (0..80)
        .map(|i| ToolEntry { name: format!("tool-{i:02}"), readme: ReadmeState::Line(format!("does thing number {i} with a sentence of moderate length to fill space")) })
        .collect();
    let (overview, _) = assemble("/srv/tools", &tools, &[]);
    assert!(overview.len() <= OVERVIEW_BYTES, "{} bytes", overview.len());
    assert!(overview.len() > OVERVIEW_BYTES - 150, "the room is used: {} bytes", overview.len());
    let more = overview.lines().find(|l| l.starts_with("... and ")).expect("a line saying how many more");
    let n: usize = more.trim_start_matches("... and ").split(' ').next().unwrap().parse().unwrap();
    let shown = overview.lines().filter(|l| l.starts_with("tool-")).count();
    assert_eq!(shown + n, 80, "nothing is lost from the count: {more}");
    assert!(more.ends_with("in /srv/tools"), "{more}");
    assert!(overview.ends_with(OVERVIEW_ADVICE), "the advice is always there");
    assert!(overview.starts_with("Helper tools available in /srv/tools:\ntool-00 - "));

    let (small, _) = assemble("/srv/tools", &tools[..3], &[]);
    assert!(!small.contains("more in"), "{small}");
}

#[test]
fn the_fingerprint_follows_names_and_readmes_and_nothing_else() {
    let (_dir, root) = tools_fixture();
    let first = fingerprint(&list_tools_folder(&root).unwrap());
    assert_eq!(first, fingerprint(&list_tools_folder(&root).unwrap()), "stable while nothing changes");

    std::fs::write(root.join("pdf-merge").join("README.txt"), "Merge PDF files into one single file.").unwrap();
    let edited = fingerprint(&list_tools_folder(&root).unwrap());
    assert_ne!(first, edited, "a README that changed size");

    make_tool(&root, "zip-all", Some(("README.txt", "Zip things.")));
    assert_ne!(edited, fingerprint(&list_tools_folder(&root).unwrap()), "a new tool folder");

    let before = fingerprint(&list_tools_folder(&root).unwrap());
    std::fs::write(root.join("other.sh"), "echo").unwrap();
    assert_ne!(before, fingerprint(&list_tools_folder(&root).unwrap()), "a new loose script");

    let before = fingerprint(&list_tools_folder(&root).unwrap());
    std::fs::write(root.join("pdf-merge").join("notes.txt"), "not a README").unwrap();
    std::fs::write(root.join("notes.txt"), "not a script").unwrap();
    assert_eq!(before, fingerprint(&list_tools_folder(&root).unwrap()), "other files change nothing");
}

#[test]
fn a_folder_that_has_not_changed_is_not_read_again() {
    let (_dir, root) = tools_fixture();
    let ToolsRead::Built { fingerprint: fp, .. } = read_tools(&root, None).unwrap() else { panic!("built") };
    assert_eq!(read_tools(&root, Some(&fp)).unwrap(), ToolsRead::Unchanged { fingerprint: fp.clone() });
    assert!(matches!(read_tools(&root, Some("v1|something-else")).unwrap(), ToolsRead::Built { .. }));
    // README.txt wins over README.md when both exist.
    make_tool(&root, "img-resize", Some(("README.txt", "Resize images.")));
    assert!(matches!(read_tools(&root, Some(&fp)).unwrap(), ToolsRead::Built { .. }));
}

// ----------------------------------------------------- session start

/// Every folder `counting_temp` has read, so a test counts the reads of its own folder only.
static TEMP_READS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn counting_temp(root: &Path) -> std::io::Result<Vec<TempEntry>> {
    TEMP_READS.lock().unwrap().push(root.to_path_buf());
    read_temp_folder(root)
}

fn temp_reads_of(root: &Path) -> usize {
    TEMP_READS.lock().unwrap().iter().filter(|read| read.as_path() == root).count()
}

/// What a hung share does: it never answers. The reader waits until the test that
/// configured the folder has removed it (the test's temporary folder goes at the end
/// of the test), or for a minute at the most.
fn hang_until_the_folder_is_gone(root: &Path) {
    for _ in 0..6_000 {
        if !root.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn slow_temp(root: &Path) -> std::io::Result<Vec<TempEntry>> {
    hang_until_the_folder_is_gone(root);
    Ok(Vec::new())
}

fn slow_tools(root: &Path, _: Option<&str>) -> std::io::Result<ToolsRead> {
    hang_until_the_folder_is_gone(root);
    Err(std::io::Error::other("never answers in time"))
}

/// A bound on how long a call may take while a reader hangs: the call is cut at its own
/// limit, so reaching this means it waited for the reader.
const HANG_GUARD: Duration = Duration::from_secs(20);

fn broken_tools(_: &Path, _: Option<&str>) -> std::io::Result<ToolsRead> {
    Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "access is denied"))
}

const START: fn(&Path, i64, bool, bool, Duration, &Readers) -> StartLines = session_start_lines;

fn configured(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let db = store(dir);
    let temp = dir.join("temp-until-live");
    let tools = dir.join("tools");
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::create_dir_all(&tools).unwrap();
    write_settings(&db, &format!(r#"{{"temp_until_live":{},"tools":{}}}"#, json_path(&temp), json_path(&tools)));
    (db, temp, tools)
}

#[test]
fn with_no_settings_a_session_start_says_nothing_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let lines = START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    assert_eq!(lines, StartLines::default());
    assert!(lines.into_lines().is_empty());
    let mut names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    names.sort();
    assert_eq!(names, ["thor.db"], "no cache, no notice log");
}

#[test]
fn a_session_start_hands_over_the_tools_overview_every_time() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, tools) = configured(dir.path());
    make_tool(&tools, "pdf-merge", Some(("README.txt", "Merge several PDF files into one.")));
    for run in 0..3 {
        let lines = START(&db, NOW + run * 60, true, true, HOOK_READ_LIMIT, &READERS);
        let overview = lines.tools_overview.unwrap_or_else(|| panic!("run {run}: no overview"));
        assert!(overview.contains("pdf-merge - Merge several PDF files into one."), "run {run}: {overview}");
        assert!(overview.contains(OVERVIEW_ADVICE));
    }
}

#[test]
fn the_overview_is_rebuilt_only_when_the_folder_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, tools) = configured(dir.path());
    make_tool(&tools, "pdf-merge", Some(("README.txt", "Merge several PDF files into one.")));
    START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    let cache: ToolsCache = serde_json::from_str(&std::fs::read_to_string(cache_path(&db)).unwrap()).unwrap();
    assert_eq!(cache.built_at, NOW);
    assert!(cache.overview.contains("pdf-merge"));

    // Nothing changed: the cache is used and left as it was.
    let again = START(&db, NOW + 600, true, true, HOOK_READ_LIMIT, &READERS);
    assert_eq!(again.tools_overview.as_deref(), Some(cache.overview.as_str()));
    let kept: ToolsCache = serde_json::from_str(&std::fs::read_to_string(cache_path(&db)).unwrap()).unwrap();
    assert_eq!(kept.built_at, NOW, "an unchanged folder does not rewrite the cache");

    // A README changed: built again.
    std::fs::write(tools.join("pdf-merge").join("README.txt"), "Join PDF files.").unwrap();
    let changed = START(&db, NOW + 1200, true, true, HOOK_READ_LIMIT, &READERS);
    assert!(changed.tools_overview.unwrap().contains("pdf-merge - Join PDF files."));
    let rebuilt: ToolsCache = serde_json::from_str(&std::fs::read_to_string(cache_path(&db)).unwrap()).unwrap();
    assert_eq!(rebuilt.built_at, NOW + 1200);
    assert_ne!(rebuilt.fingerprint, cache.fingerprint);
}

#[test]
fn a_cache_for_another_tools_folder_is_not_used() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, tools) = configured(dir.path());
    make_tool(&tools, "a-tool", Some(("README.txt", "Does A.")));
    START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    let other = dir.path().join("other-tools");
    std::fs::create_dir_all(&other).unwrap();
    make_tool(&other, "b-tool", Some(("README.txt", "Does B.")));
    set_tools_folder(&db, Some(&other.display().to_string())).unwrap();
    let lines = START(&db, NOW + 10, true, true, HOOK_READ_LIMIT, &READERS);
    let overview = lines.tools_overview.unwrap();
    assert!(overview.contains("b-tool") && !overview.contains("a-tool"), "{overview}");
}

#[test]
fn a_share_that_does_not_answer_gives_the_old_overview_or_silence() {
    let dir = tempfile::tempdir().unwrap();
    let (db, temp, tools) = configured(dir.path());
    make_tool(&tools, "pdf-merge", Some(("README.txt", "Merge several PDF files into one.")));
    make_production(&temp, "2026-01-01_shop_old", Some("STATUS: live"));
    let slow = Readers { temp: slow_temp, tools: slow_tools };
    let limit = Duration::from_millis(250);

    // No cache yet: silent.
    let started = Instant::now();
    let silent = START(&db, NOW, true, true, limit, &slow);
    assert!(started.elapsed() < HANG_GUARD, "waited {:?}", started.elapsed());
    assert_eq!(silent, StartLines::default());

    // With a cache from an earlier day: the old answer, said to be old.
    START(&db, NOW - 3 * DAY, false, true, HOOK_READ_LIMIT, &READERS);
    let started = Instant::now();
    let stale = START(&db, NOW, true, true, limit, &slow);
    assert!(started.elapsed() < HANG_GUARD, "waited {:?}", started.elapsed());
    let overview = stale.tools_overview.expect("the cached overview");
    let date = &time::iso8601_from_unix(NOW - 3 * DAY)[..10];
    assert!(overview.starts_with(&format!("Helper tools available in {} (list from {date};", tools.display())), "{overview}");
    assert!(overview.contains("pdf-merge - Merge several PDF files into one."), "{overview}");
    assert_eq!(stale.temp_notice, None, "a temp folder that did not answer is silent");
    assert_eq!(stale.tools_check, None);
}

#[test]
fn a_folder_that_cannot_be_read_falls_back_the_same_way() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, tools) = configured(dir.path());
    make_tool(&tools, "pdf-merge", Some(("README.txt", "Merge several PDF files into one.")));
    START(&db, NOW - DAY, true, true, HOOK_READ_LIMIT, &READERS);
    let broken = Readers { tools: broken_tools, ..READERS };
    let lines = START(&db, NOW, true, true, HOOK_READ_LIMIT, &broken);
    assert!(lines.tools_overview.unwrap().contains("could not be reached just now"));
    // A folder that does not exist at all is an error too, not a crash.
    set_tools_folder(&db, Some(&dir.path().join("gone").display().to_string())).unwrap();
    assert_eq!(START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS), StartLines::default());
}

#[test]
fn the_temp_notice_comes_once_a_day_and_a_quiet_day_is_not_even_read() {
    let dir = tempfile::tempdir().unwrap();
    let (db, temp, _tools) = configured(dir.path());
    make_production(&temp, "2026-10-01_shop_done", Some("STATUS: live"));
    make_production(&temp, "2026-08-01_shop_forgotten", Some("STATUS: waiting"));
    make_production(&temp, "2026-10-15_shop_busy", Some("STATUS: in progress"));
    let counting = Readers { temp: counting_temp, ..READERS };

    let first = START(&db, NOW, true, true, HOOK_READ_LIMIT, &counting);
    let line = first.temp_notice.expect("the first start of the day says it");
    assert!(line.contains("1 production folder(s) say they may be deleted (2026-10-01_shop_done)"), "{line}");
    assert!(line.contains("older than 30 days") && line.contains("2026-08-01_shop_forgotten"), "{line}");
    assert!(!line.contains("2026-10-15_shop_busy"));

    let second = START(&db, NOW + 3_600, true, true, HOOK_READ_LIMIT, &counting);
    assert_eq!(second.temp_notice, None, "once a day");
    assert_eq!(temp_reads_of(&temp), 1, "the second start did not read the folder");

    let next_day = START(&db, NOW + DAY + 60, true, true, HOOK_READ_LIMIT, &counting);
    assert!(next_day.temp_notice.is_some(), "a day later it is due again");
}

#[test]
fn nothing_to_clean_up_says_nothing_and_does_not_use_up_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let (db, temp, _tools) = configured(dir.path());
    make_production(&temp, "2026-10-15_shop_busy", Some("STATUS: in progress"));
    assert_eq!(START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS).temp_notice, None);
    make_production(&temp, "2026-10-16_shop_done", Some("STATUS: live"));
    assert!(START(&db, NOW + 60, true, true, HOOK_READ_LIMIT, &READERS).temp_notice.is_some(), "a quiet look did not silence the day");
}

#[test]
fn a_measurement_run_leaves_no_trace_and_a_headless_run_gets_the_overview_only() {
    let dir = tempfile::tempdir().unwrap();
    let (db, temp, tools) = configured(dir.path());
    make_production(&temp, "2026-10-01_shop_done", Some("STATUS: live"));
    make_tool(&tools, "no-readme", None);
    // `record` false: the same lines, but the day is not used up.
    let probe = START(&db, NOW, true, false, HOOK_READ_LIMIT, &READERS);
    assert!(probe.temp_notice.is_some() && probe.tools_check.is_some());
    assert!(START(&db, NOW + 1, true, false, HOOK_READ_LIMIT, &READERS).temp_notice.is_some());
    // Headless: the overview, never the notices, and the day is kept for the owner.
    let headless = START(&db, NOW + 2, false, true, HOOK_READ_LIMIT, &READERS);
    assert!(headless.tools_overview.is_some());
    assert_eq!((headless.temp_notice, headless.tools_check), (None, None));
    assert!(START(&db, NOW + 3, true, true, HOOK_READ_LIMIT, &READERS).temp_notice.is_some());
}

#[test]
fn the_tools_check_is_said_once_a_day_with_the_names() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, tools) = configured(dir.path());
    make_tool(&tools, "no-readme", None);
    make_tool(&tools, "empty-readme", Some(("README.txt", "\n")));
    make_tool(&tools, "good", Some(("README.txt", "Does a good thing.")));
    std::fs::write(tools.join("quick.py"), "print(1)").unwrap();
    let first = START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    let line = first.tools_check.expect("findings are said");
    assert!(line.contains("1 tool folder(s) have no README.txt or README.md (no-readme)"), "{line}");
    assert!(line.contains("1 README(s) have no first line saying what the tool does (empty-readme)"), "{line}");
    assert!(line.contains("1 loose script file(s) sit directly in the tools folder (quick.py)"), "{line}");
    assert!(line.contains("README.txt whose first line says"), "the way out is spelled out: {line}");
    // The next start of the same day: the overview again, the check not.
    let second = START(&db, NOW + 3_600, true, true, HOOK_READ_LIMIT, &READERS);
    assert!(second.tools_overview.is_some());
    assert_eq!(second.tools_check, None);
    // A tools folder in order says nothing.
    let tidy = tempfile::tempdir().unwrap();
    let (db2, _t, tools2) = configured(tidy.path());
    make_tool(&tools2, "good", Some(("README.md", "Does a good thing.")));
    let lines = START(&db2, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    assert_eq!(lines.tools_check, None);
    assert!(lines.tools_overview.unwrap().contains("good - Does a good thing."));
}

#[test]
fn only_one_folder_configured_works_alone() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    let temp = dir.path().join("t");
    std::fs::create_dir_all(&temp).unwrap();
    make_production(&temp, "2026-10-01_shop_done", Some("STATUS: live"));
    write_settings(&db, &format!(r#"{{"temp_until_live":{}}}"#, json_path(&temp)));
    let lines = START(&db, NOW, true, true, HOOK_READ_LIMIT, &READERS);
    assert!(lines.temp_notice.is_some());
    assert_eq!((lines.tools_overview, lines.tools_check), (None, None));
}

// ------------------------------------------------------------ doctor

#[test]
fn doctor_says_nothing_without_settings() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    assert_eq!(doctor_lines(&db, NOW, DOCTOR_READ_LIMIT, &READERS), DoctorLines::default());
}

#[test]
fn doctor_says_when_the_settings_file_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path());
    for bad in ["not json", "[]", ""] {
        write_settings(&db, bad);
        let lines = doctor_lines(&db, NOW, DOCTOR_READ_LIMIT, &READERS);
        assert_eq!(lines.notes.len(), 1, "{bad}: {lines:?}");
        assert!(lines.notes[0].contains("could not be read"), "{bad}: {lines:?}");
        assert!(lines.detail[0].contains("settings file could not be read"), "{bad}: {lines:?}");
    }
}

#[test]
fn doctor_has_a_note_for_what_needs_a_look_and_a_detail_line_for_each_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (db, temp, tools) = configured(dir.path());
    make_production(&temp, "2026-10-01_shop_done", Some("STATUS: live"));
    make_production(&temp, "2026-10-15_shop_busy", Some("STATUS: in progress"));
    make_tool(&tools, "no-readme", None);
    let lines = doctor_lines(&db, NOW, DOCTOR_READ_LIMIT, &READERS);
    assert_eq!(lines.notes.len(), 2, "{:?}", lines.notes);
    assert!(lines.notes[0].starts_with("in your temp-until-live folder, 1 production folder(s) say they may be deleted"), "{:?}", lines.notes);
    assert!(lines.notes[1].starts_with("in your tools folder, 1 tool folder(s) have no README"), "{:?}", lines.notes);
    assert!(lines.notes.iter().all(|n| !n.contains('\n')));
    assert_eq!(lines.detail.len(), 2);
    assert!(lines.detail[0].contains("2 production folder(s)") && lines.detail[0].contains(&temp.display().to_string()), "{:?}", lines.detail);
    assert!(lines.detail[1].contains("1 tool folder(s)") && lines.detail[1].contains("no-readme"), "{:?}", lines.detail);

    // In order: detail lines, no notes.
    let tidy = tempfile::tempdir().unwrap();
    let (db2, temp2, tools2) = configured(tidy.path());
    make_production(&temp2, "2026-10-15_shop_busy", Some("STATUS: in progress"));
    make_tool(&tools2, "good", Some(("README.txt", "Does a good thing.")));
    let quiet = doctor_lines(&db2, NOW, DOCTOR_READ_LIMIT, &READERS);
    assert!(quiet.notes.is_empty(), "{:?}", quiet.notes);
    assert!(quiet.detail[0].contains("nothing to clean up") && quiet.detail[1].contains("in order"), "{:?}", quiet.detail);
}

#[test]
fn doctor_names_a_folder_that_does_not_answer() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, _tools) = configured(dir.path());
    let slow = Readers { temp: slow_temp, tools: slow_tools };
    let started = Instant::now();
    let lines = doctor_lines(&db, NOW, Duration::from_millis(250), &slow);
    assert!(started.elapsed() < HANG_GUARD, "waited {:?}", started.elapsed());
    assert_eq!(lines.notes.len(), 2);
    assert!(lines.notes[0].contains("did not answer within 1 second.") && lines.notes[0].contains("network share"), "{:?}", lines.notes);
    assert!(lines.detail[1].contains("did not answer within 1 second"), "{:?}", lines.detail);
}

#[test]
fn doctor_tells_a_folder_that_fails_from_one_that_is_silent() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _temp, _tools) = configured(dir.path());
    let broken = Readers { tools: broken_tools, ..READERS };
    let lines = doctor_lines(&db, NOW, DOCTOR_READ_LIMIT, &broken);
    assert_eq!(lines.notes.len(), 1, "only the tools folder failed: {:?}", lines.notes);
    assert!(lines.notes[0].starts_with("your tools folder (") && lines.notes[0].contains("could not be read (access is denied)"), "{:?}", lines.notes);
    assert!(lines.detail[1].contains("could not be read (access is denied)"), "{:?}", lines.detail);
}
