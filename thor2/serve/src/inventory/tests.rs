use super::*;

fn folder(ordered: bool) -> FolderInfo {
    FolderInfo {
        folder: "C:/Users/ann/Documents/Tuinhuis".to_string(),
        folder_exists: true,
        ordered,
        why_not_ordered: (!ordered).then(|| "no project".to_string()),
        without_folder: false,
        nothing_to_move: false,
        sessions: vec![],
    }
}

fn inventory_of(folders: Vec<FolderInfo>) -> Inventory {
    Inventory {
        sessions_found: folders.len(),
        sessions_left_out: 0,
        sessions_left_out_unordered: 0,
        sessions_left_out_ordered: 0,
        folders,
        loose_files: vec![],
        loose_files_left_out: 0,
        vanished: vec![],
        snapshot_unreadable: false,
    }
}

/// The first-session text tells the assistant to stay silent when the listing says
/// there is nothing to order, so the listing must say it in so many words.
#[test]
fn a_listing_with_every_folder_in_order_says_nothing_to_order() {
    let text = render_text(&inventory_of(vec![folder(true)]));
    assert!(text.contains(NOTHING_TO_ORDER_LINE), "{text}");
    let text = render_text(&inventory_of(vec![folder(true), folder(false)]));
    assert!(!text.contains(NOTHING_TO_ORDER_LINE), "a folder that is not in order is something to order: {text}");
    let mut loose = inventory_of(vec![folder(true)]);
    loose.vanished.push("C:/Users/ann/Desktop/cv.md".to_string());
    assert!(!render_text(&loose).contains(NOTHING_TO_ORDER_LINE));
    assert!(render_text(&inventory_of(vec![])).contains("Nothing to order: no earlier sessions found."));
}

/// A loose file that was there at the install and has vanished keeps
/// "nothing to order" away for the first weeks, and not for ever: a cleared
/// scratch folder must not hold a person to a proposal about files that no
/// longer exist.
#[test]
fn a_vanished_loose_file_stops_counting_once_the_install_is_weeks_old() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let gone = dir.path().join("Documents").join("cv.md");
    std::fs::write(snapshot_path(&db), serde_json::to_string(&vec![gone.display().to_string()]).unwrap()).unwrap();
    let set_age = |days: u64| {
        let file = std::fs::OpenOptions::new().write(true).open(snapshot_path(&db)).unwrap();
        file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days * 24 * 3600)).unwrap();
    };

    // The first week: the file is gone and nobody moved it, so the step is not nothing.
    set_age(3);
    let mut young = inventory_of(vec![folder(true)]);
    apply_snapshot(&mut young, &db);
    assert_eq!(young.vanished, vec![gone.display().to_string()]);
    assert!(!young.nothing_to_order());

    // Weeks later the same file is simply gone.
    set_age(20);
    let mut old = inventory_of(vec![folder(true)]);
    apply_snapshot(&mut old, &db);
    assert!(old.vanished.is_empty(), "{:?}", old.vanished);
    assert!(old.nothing_to_order(), "nothing is left to order, so the step can settle");
}

#[test]
fn a_claude_scratchpad_under_temp_is_at_risk_and_other_temp_files_are_not() {
    let pad = Path::new("C:/Users/ann/AppData/Local/Temp/claude/C--Users-ann-x/s1/scratchpad/cv.md");
    assert!(is_temp_scratchpad(pad) && is_at_risk(pad));
    assert!(!is_at_risk(Path::new("C:/Users/ann/AppData/Local/Temp/installer.log")));
    assert!(!is_at_risk(Path::new("C:/Users/ann/Documents/cv.md")));
    let home = Path::new("C:/Users/ann");
    assert_eq!(file_source_system_place(home, pad), None, "a file in a scratchpad may be moved out");
    assert!(file_source_system_place(home, Path::new("C:/Users/ann/AppData/Local/Temp/installer.log")).is_some());
}

#[test]
fn broad_places_are_named() {
    let home = Path::new("C:/Users/ann");
    assert_eq!(broad_place(home, Path::new("C:/Users/ann")).as_deref(), Some("home folder"));
    assert_eq!(broad_place(home, Path::new("C:/Users/Ann/Desktop")).as_deref(), Some("Desktop"));
    assert_eq!(broad_place(home, Path::new("C:/Users/ann/Documenten")).as_deref(), Some("Documents"));
    assert_eq!(broad_place(home, Path::new("C:/Users/ann/OneDrive/Documents")).as_deref(), Some("Documents"));
    assert_eq!(broad_place(home, Path::new("C:/")).as_deref(), Some("drive root"));
    assert_eq!(broad_place(home, Path::new("C:/Users/ann/Documents/Cv en werk zoeken")), None);
}

/// The three broad folders under the names of every language the
/// product offers (nl, en, de, fr, es, it) are too broad to be one subject,
/// directly in the home folder and below a OneDrive folder.
#[test]
fn the_broad_folders_of_every_language_the_product_offers_are_known() {
    let home = Path::new("C:/Users/ann");
    for (name, want) in [
        ("Documenten", "Documents"),
        ("Bureaublad", "Desktop"),
        ("Dokumente", "Documents"),
        ("Schreibtisch", "Desktop"),
        ("Bureau", "Desktop"),
        ("T\u{e9}l\u{e9}chargements", "Downloads"),
        ("Telechargements", "Downloads"),
        ("Documentos", "Documents"),
        ("Escritorio", "Desktop"),
        ("Descargas", "Downloads"),
        ("Documenti", "Documents"),
        ("Scrivania", "Desktop"),
        ("Scaricati", "Downloads"),
        ("Download", "Downloads"),
    ] {
        assert_eq!(broad_place(home, &home.join(name)).as_deref(), Some(want), "{name}");
        assert_eq!(broad_place(home, &home.join("OneDrive").join(name)).as_deref(), Some(want), "{name} below OneDrive");
        assert_eq!(broad_place(home, &home.join(name).join("Reizen")), None, "a subject folder inside {name} is fine");
    }
    assert_eq!(broad_place(home, Path::new("C:/Users/ann/Projects/Dokumente")), None, "only directly in the home folder");
}

/// A home folder named by hand is looked at as it is: `CLAUDE_CONFIG_DIR` (set on this machine
/// or not) is read only for this process's own home folder.
#[test]
fn a_home_named_by_hand_is_taken_as_it_is() {
    let not_mine = Path::new("/not/the/home/folder/of/this/test/run");
    assert_eq!(default_projects_dir(not_mine), not_mine.join(".claude").join("projects"));
}

/// One list for two questions: for every name of `model::checkout::BROAD_FOLDER_NAMES`
/// the inventory names the folder (with the word the list gives) and the yes-or-no question
/// of `model::checkout::is_too_broad_folder_with` says broad, and for a name that is not on
/// the list neither does. The two never disagree.
#[test]
fn the_naming_and_the_yes_or_no_question_read_the_same_list() {
    let home = Path::new("C:/Users/ann");
    for (name, label) in model::checkout::BROAD_FOLDER_NAMES {
        assert_eq!(broad_place(home, &home.join(name)).as_deref(), Some(label), "{name}: named");
        assert!(model::checkout::is_too_broad_folder_with(Some(home), &home.join(name)), "{name}: too broad");
    }
    for name in ["Kitchen", "Projects", "Cv en werk zoeken"] {
        assert_eq!(broad_place(home, &home.join(name)), None, "{name}: named");
        assert!(!model::checkout::is_too_broad_folder_with(Some(home), &home.join(name)), "{name}: too broad");
    }
}

// ------------------------------------------------ case: identity vs recognising names

/// The two behaviours of `norm`, on every system: `false` is what Linux and
/// macOS do, `true` is what Windows does.
#[test]
fn identity_folds_case_on_windows_and_for_drive_letters_only() {
    let n = |s: &str, fold: bool| norm_with(Path::new(s), fold);
    assert_eq!(n("/tmp/.tmpAbC/Docs", false), "/tmp/.tmpAbC/Docs", "Linux: case is kept");
    assert_eq!(n("/tmp/.tmpAbC/Docs", true), "/tmp/.tmpabc/docs", "Windows: case is folded");
    assert_eq!(n("C:/Users/Ann/x", false), "c:/users/ann/x", "a drive letter path folds even on Linux");
    assert_eq!(n("c:\\Users\\ANN", false), "c:/users/ann");
    assert_eq!(n("/a/B/../c/./d/", false), "/a/c/d");
}

#[test]
fn a_home_folder_with_capitals_in_its_name_is_still_the_home_folder_on_linux() {
    // A tempdir-like name with capitals, as the CI machines make them.
    let home = Path::new("/tmp/.tmpjloTEP");
    for fold in [false, true] {
        assert_eq!(broad_place_with(home, home, fold).as_deref(), Some("home folder"), "fold {fold}");
        assert_eq!(broad_place_with(home, &home.join("Desktop"), fold).as_deref(), Some("Desktop"), "fold {fold}");
        assert!(is_inside_with(home, &home.join("Documents").join("Cv"), fold), "fold {fold}");
        assert!(!is_inside_with(home, home, fold));
    }
}

#[test]
fn folder_names_are_recognised_in_any_case_on_every_system() {
    let home = Path::new("/tmp/.tmpAbC");
    for fold in [false, true] {
        for (dir, want) in [
            ("/tmp/.tmpAbC/DESKTOP", "Desktop"),
            ("/tmp/.tmpAbC/documenten", "Documents"),
            ("/tmp/.tmpAbC/DownLoads", "Downloads"),
            ("/tmp/.tmpAbC/OneDrive - Contoso/Documents", "Documents"),
            ("/tmp/.tmpAbC/ONEDRIVE/desktop", "Desktop"),
        ] {
            assert_eq!(broad_place_with(home, Path::new(dir), fold).as_deref(), Some(want), "{dir} fold {fold}");
        }
        assert_eq!(broad_place_with(home, Path::new("/tmp/.tmpAbC/Documents/Cv"), fold), None);
        // Program folders below the home folder, in the case Windows writes them.
        for dir in ["/tmp/.tmpAbC/AppData/Local/Thing", "/tmp/.tmpAbC/Program Files/Thing", "/tmp/.tmpAbC/Program Files (x86)/T", "/tmp/.tmpAbC/.CLAUDE/projects"] {
            assert!(system_place_with(home, Path::new(dir), fold).is_some(), "{dir} fold {fold}");
        }
        assert_eq!(system_place_with(home, Path::new("/tmp/.tmpAbC/Documents/Cv"), fold), None);
    }
}

#[test]
fn a_temp_scratchpad_and_a_scratch_workspace_are_recognised_in_any_case() {
    for pad in [
        "/home/x/AppData/Local/Temp/claude/C--Users-ann/s1/scratchpad/cv.md",
        "/home/x/APPDATA/LOCAL/TEMP/Claude/s/SCRATCHPAD/cv.md",
        "C:/Users/ann/AppData/Local/Temp/claude/x/scratchpad/cv.md",
    ] {
        assert!(is_temp_scratchpad(Path::new(pad)) && is_at_risk(Path::new(pad)), "{pad}");
    }
    assert!(!is_at_risk(Path::new("/home/x/AppData/Local/Temp/installer.log")));
    for ws in [
        "/home/x/AppData/Roaming/Claude/local-agent-mode-sessions/scratch-workspaces/abc",
        "/home/x/APPDATA/Roaming/CLAUDE-Data/claude-1/Scratch-Workspaces/abc",
    ] {
        assert!(is_app_scratch(Path::new(ws)) && is_at_risk(Path::new(ws)), "{ws}");
    }
    assert!(!is_app_scratch(Path::new("/home/x/Documents/scratch-workspaces/abc")));
}

/// Identity: a sibling that differs only in case is another folder on Linux
/// and the same folder on Windows; a drive-letter path is case-blind anywhere.
#[test]
fn a_sibling_that_differs_only_in_case_is_another_folder_on_linux_and_the_same_on_windows() {
    let home = Path::new("/tmp/.tmpAbC");
    let sibling = Path::new("/tmp/.tmpabc/Desktop");
    assert_eq!(broad_place_with(home, sibling, false), None, "Linux: a different folder");
    assert_eq!(broad_place_with(home, sibling, true).as_deref(), Some("Desktop"), "Windows: the same folder");
    assert!(!is_inside_with(home, Path::new("/tmp/.tmpabc/x"), false));
    assert!(is_inside_with(home, Path::new("/tmp/.tmpabc/x"), true));
    // Drive letters fold on any system.
    let drive_home = Path::new("C:/Users/ann");
    assert_eq!(broad_place_with(drive_home, Path::new("C:/Users/Ann/Desktop"), false).as_deref(), Some("Desktop"));
    assert!(is_inside_with(drive_home, Path::new("c:/USERS/ann/x"), false));
}

#[test]
fn secrets_are_blanked() {
    let token = format!("{}{}", "ghp_", "a".repeat(30));
    let out = redact(&format!("use {token} now"));
    assert!(!out.contains(&token));
    assert!(out.contains("[secret removed]"));
}

/// A snapshot that cannot be read must not read as "no file vanished".
#[test]
fn an_unreadable_snapshot_stands_in_the_way_of_nothing_to_order() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    std::fs::write(snapshot_path(&db), "{ not a list").unwrap();
    let mut inv = inventory_of(vec![]);
    apply_snapshot(&mut inv, &db);
    assert!(inv.snapshot_unreadable);
    assert!(!inv.nothing_to_order());
    let mut without = inventory_of(vec![]);
    let elsewhere = tempfile::tempdir().unwrap();
    apply_snapshot(&mut without, &elsewhere.path().join("thor.db"));
    assert!(without.nothing_to_order(), "no snapshot at all keeps today's behaviour");
}
