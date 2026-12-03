use super::*;

/// A correction is only kept if it travels with the backup.
#[test]
fn a_correction_survives_an_export_and_a_restore() {
    let (lib, _d) = stocked();
    let id = lib.entries("eten", None).unwrap()[0].id;
    lib.revise(id, Some("Spareribs op de Kamado met appelhout"), None, None).unwrap();
    let mut out: Vec<u8> = Vec::new();
    lib.export_jsonl(&mut out).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    fresh.import_jsonl(&String::from_utf8(out).unwrap()).unwrap();
    let past = fresh.history(id).unwrap();
    assert_eq!(past.len(), 1, "what it used to say travels too");
    assert!(past[0].1.contains("kersenhout"), "{past:?}");
}

// -------------------------------------------------------------- backup

/// A backup you cannot restore is a promise, not a fallback - the same
/// lesson the event log learned.
#[test]
fn an_export_restores_into_an_empty_library_with_every_number_intact() {
    let (lib, _d) = stocked();
    let retired = lib.add("eten", "Mislukt experiment met bier", "", &[]).unwrap();
    lib.retire(retired, "smaakte nergens naar").unwrap();
    let mut out: Vec<u8> = Vec::new();
    let n = lib.export_jsonl(&mut out).unwrap();
    assert!(n >= 4, "one line per shelf and per entry, retired included");

    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    fresh.import_jsonl(&String::from_utf8(out).unwrap()).unwrap();

    assert_eq!(fresh.shelves().unwrap().len(), lib.shelves().unwrap().len());
    assert_eq!(fresh.entries("eten", None).unwrap().len(), lib.entries("eten", None).unwrap().len());
    let back = fresh.get(retired).unwrap().expect("the retired one travels too, under its own number");
    assert!(back.retired);
}

#[test]
fn restoring_into_a_library_that_already_holds_something_is_refused() {
    let (lib, _d) = stocked();
    let mut out: Vec<u8> = Vec::new();
    lib.export_jsonl(&mut out).unwrap();
    assert!(lib.import_jsonl(&String::from_utf8(out).unwrap()).is_err());
}

/// The shelf an entry stood on before it was moved is part of its history, so
/// it has to come back with the restore.
#[test]
fn a_moved_entry_keeps_its_old_shelf_in_the_history_after_a_restore() {
    let (lib, _d) = stocked();
    lib.create_shelf("bbq", "").unwrap();
    let id = lib.entries("eten", None).unwrap()[0].id;
    lib.move_to(id, "bbq").unwrap();
    let mut out: Vec<u8> = Vec::new();
    lib.export_jsonl(&mut out).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    fresh.import_jsonl(&String::from_utf8(out).unwrap()).unwrap();
    let past = fresh.history(id).unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(past[0].3, "eten", "the shelf it was moved from travels with the revision");
}

/// A line that cannot be read must stop the restore and name its line number,
/// and it must leave the library empty so the restore can be run again.
#[test]
fn a_broken_line_stops_the_restore_and_leaves_the_library_empty() {
    let (lib, _d) = stocked();
    let mut out: Vec<u8> = Vec::new();
    lib.export_jsonl(&mut out).unwrap();
    let mut text = String::from_utf8(out).unwrap();
    text.push_str("{\"kind\":\"entry\",\"id\":\"seven\",\"shelf\":\"eten\",\"title\":\"x\"}\n");
    let broken_line = text.lines().count();

    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    let err = fresh.import_jsonl(&text).unwrap_err();
    assert!(err.contains(&format!("line {broken_line}")), "{err}");
    assert!(fresh.shelves().unwrap().is_empty(), "nothing of a half restore is kept");
    fresh.import_jsonl(&text.lines().take(broken_line - 1).collect::<Vec<_>>().join("\n")).unwrap();
}

#[test]
fn a_line_missing_a_field_is_an_error_not_a_default() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    let err = fresh.import_jsonl("{\"kind\":\"shelf\",\"note\":\"\",\"created\":\"2026-01-01\"}\n").unwrap_err();
    assert!(err.contains("line 1") && err.contains("name"), "{err}");
}

/// An export written by v2.6.13 (every key present, the revision with its shelf) restores whole.
#[test]
fn an_export_written_by_the_published_release_restores() {
    let old = concat!(
        r#"{"kind":"shelf","name":"eten","note":"recepten","created":"2026-01-01"}"#, "\n",
        r#"{"kind":"entry","id":1,"shelf":"eten","title":"Ribben","body":"Op de Kamado","labels":["bbq"],"added":"2026-01-02","updated":"2026-01-03","retired":""}"#, "\n",
        r#"{"kind":"revision","entry_id":1,"title":"Spareribs","body":"Met kersenhout","labels":"bbq","replaced":"2026-01-03","shelf":"eten"}"#, "\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let fresh = Library::open(&dir.path().join("library.db")).unwrap();
    assert_eq!(fresh.import_jsonl(old).unwrap(), 3);
    assert_eq!(fresh.entries("eten", None).unwrap().len(), 1);
    assert_eq!(fresh.history(1).unwrap().len(), 1);
}
