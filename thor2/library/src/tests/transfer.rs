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
