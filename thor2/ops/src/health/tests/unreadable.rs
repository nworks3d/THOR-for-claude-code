use super::*;

#[test]
fn a_stranded_file_that_cannot_be_read_is_said_not_taken_for_none() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert_eq!(drain_refusals_line(&db), None, "no file at all is silent");
    std::fs::create_dir(crate::drain::stranded_path(&db)).unwrap();
    let said = drain_refusals_line(&db).expect("a file that cannot be read is not silence");
    assert!(said.starts_with("drain: could not be checked"), "{said}");
}

#[test]
fn calls_let_through_on_the_owners_words_say_when_the_memory_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("no-such-memory.db");
    let lines = owner_asked_lines(&missing, serve::time::now_unix());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("could not be checked"), "{lines:?}");
}
