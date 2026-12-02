use super::*;

#[test]
fn test_export_restore_roundtrip_is_bit_identical() {
    let mut src = EventStore::in_memory().unwrap();
    let src_hashes = seed(&mut src);
    // export
    let mut buf: Vec<u8> = Vec::new();
    let n = export_jsonl(&src, &mut buf).unwrap();
    assert_eq!(n, 3);
    // restore into a fresh store
    let mut dst = EventStore::in_memory().unwrap();
    let restored = restore_jsonl(&mut dst, Cursor::new(&buf)).unwrap();
    assert_eq!(restored, 3);
    // the restored store is byte-identical: same events, same hashes
    let src_all = src.get_all_events().unwrap();
    let dst_all = dst.get_all_events().unwrap();
    assert_eq!(src_all.len(), dst_all.len());
    for (a, b) in src_all.iter().zip(dst_all.iter()) {
        assert_eq!(a.this_hash, b.this_hash, "restored hash must match original");
        assert_eq!(a.body, b.body);
        assert_eq!(a.entity_id, b.entity_id);
    }
    // the head hashes survive (the head of e1 is the revised rev)
    assert!(dst_all.iter().any(|e| e.this_hash == src_hashes[1]));
}

#[test]
fn test_reproject_survives_roundtrip() {
    let mut src = EventStore::in_memory().unwrap();
    src.append_event("s", "l", "act", EventKind::FactCreated, "ProjA:mem-x", None, "a decision")
        .unwrap();
    src.append_event(
        "s",
        "l",
        "act",
        EventKind::FactReprojected,
        "ProjA:mem-x",
        None,
        r#"{"project":"ProjB"}"#,
    )
    .unwrap();
    let mut buf: Vec<u8> = Vec::new();
    export_jsonl(&src, &mut buf).unwrap();
    let mut dst = EventStore::in_memory().unwrap();
    let n = restore_jsonl(&mut dst, Cursor::new(&buf)).unwrap();
    assert_eq!(n, 2, "the fact_reprojected event replays with a verified hash");
    // the effective project reassignment travelled to the fresh replica
    let projects = crate::cas::compute_projects(&dst.get_all_events().unwrap());
    assert_eq!(projects["ProjA:mem-x"], Some("ProjB".to_string()));
}

#[test]
fn test_restore_refuses_nonempty_store() {
    let mut dst = EventStore::in_memory().unwrap();
    seed(&mut dst);
    let err = restore_jsonl(&mut dst, Cursor::new(b"".to_vec()));
    assert!(err.is_err(), "restore must refuse a non-empty target");
}

#[test]
fn test_restore_detects_tampered_hash() {
    let mut src = EventStore::in_memory().unwrap();
    seed(&mut src);
    let mut buf: Vec<u8> = Vec::new();
    export_jsonl(&src, &mut buf).unwrap();
    // corrupt a body but keep the recorded this_hash -> replay must diverge
    let tampered = String::from_utf8(buf).unwrap().replace("second body", "TAMPERED body");
    let mut dst = EventStore::in_memory().unwrap();
    let err = restore_jsonl(&mut dst, Cursor::new(tampered.into_bytes()));
    assert!(err.is_err(), "a tampered body must fail the replay-hash check");
}

/// The defect this guards against: a subdirectory carrying a path could
/// escape the directory it is supposed to own - `--subdir ../thor` would
/// write over 1.0's backup, which is the one fallback a switchover must
/// not destroy. Refused before anything is exported or staged.
#[test]
fn a_subdirectory_that_is_a_path_is_refused() {
    let store = EventStore::in_memory().unwrap();
    let repo = std::path::Path::new(".");
    for bad in ["", "..", "../thor", "a/b", "a\\b"] {
        let err = backup_to_repo(&store, repo, bad, true);
        assert!(
            err.is_err(),
            "subdir {bad:?} must be refused before any git command runs"
        );
    }
}

#[test]
fn the_export_is_split_into_segments_that_stay_under_the_limit() {
    let store = big_store(300);
    let dir = tempfile::tempdir().unwrap();
    let n = export_segments(&store, dir.path(), 100_000).unwrap();
    assert_eq!(n, 300);
    let names = segment_files(dir.path()).unwrap();
    assert!(names.len() >= 3, "300 events of ~1.2 KB at 100 KB each need several segments: {names:?}");
    for f in &names {
        let size = std::fs::metadata(f).unwrap().len();
        assert!(size <= 100_000, "{} is {size} bytes, over the segment limit", f.display());
    }
    let first = names[0].file_name().unwrap().to_string_lossy().to_string();
    assert_eq!(first, "events-0001.jsonl");
}

#[test]
fn closed_segments_do_not_change_when_the_log_grows() {
    let mut store = big_store(300);
    let dir = tempfile::tempdir().unwrap();
    export_segments(&store, dir.path(), 100_000).unwrap();
    let before = segment_files(dir.path()).unwrap();
    let first_bytes = std::fs::read(&before[0]).unwrap();
    store
        .append_event("s", "l", "act", EventKind::FactCreated, "later", None, "one more")
        .unwrap();
    export_segments(&store, dir.path(), 100_000).unwrap();
    assert_eq!(std::fs::read(&segment_files(dir.path()).unwrap()[0]).unwrap(), first_bytes);
}

#[test]
fn restoring_from_the_folder_reads_every_segment_in_order() {
    let src = big_store(300);
    let dir = tempfile::tempdir().unwrap();
    export_segments(&src, dir.path(), 100_000).unwrap();
    let mut dst = EventStore::in_memory().unwrap();
    let n = restore_path(&mut dst, dir.path()).unwrap();
    assert_eq!(n, 300);
    let a = src.get_all_events().unwrap();
    let b = dst.get_all_events().unwrap();
    assert_eq!(a.last().unwrap().this_hash, b.last().unwrap().this_hash);
}

#[test]
fn restoring_from_the_old_single_file_path_finds_the_segments_next_to_it() {
    let src = big_store(300);
    let dir = tempfile::tempdir().unwrap();
    export_segments(&src, dir.path(), 100_000).unwrap();
    let mut dst = EventStore::in_memory().unwrap();
    let n = restore_path(&mut dst, &dir.path().join("events.jsonl")).unwrap();
    assert_eq!(n, 300, "the old file name must lead to the segments that replaced it");
}

#[test]
fn restoring_from_a_legacy_single_file_still_works() {
    let src = big_store(5);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    let mut f = std::fs::File::create(&path).unwrap();
    export_jsonl(&src, &mut f).unwrap();
    drop(f);
    let mut dst = EventStore::in_memory().unwrap();
    assert_eq!(restore_path(&mut dst, &path).unwrap(), 5);
}

#[test]
fn a_missing_segment_fails_the_restore_loudly() {
    let src = big_store(300);
    let dir = tempfile::tempdir().unwrap();
    export_segments(&src, dir.path(), 100_000).unwrap();
    std::fs::remove_file(dir.path().join("events-0002.jsonl")).unwrap();
    let mut dst = EventStore::in_memory().unwrap();
    assert!(restore_path(&mut dst, dir.path()).is_err(), "a gap in the segments must not restore quietly");
}

/// A segment is written in one piece. A reader that looks while it is being
/// replaced sees the old text or the new text, never part of either, and nothing is
/// left beside it.
#[test]
fn a_reader_never_sees_half_a_segment() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events-0001.jsonl");
    let old = vec![b'a'; 1_500_000];
    let new = vec![b'b'; 1_500_000];
    write_in_one_piece(&path, &old).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let (path, stop, old, new) = (path.clone(), stop.clone(), old.clone(), new.clone());
        std::thread::spawn(move || {
            let (mut whole, mut partial) = (0u32, 0u32);
            while !stop.load(Ordering::Relaxed) {
                // A read refused for an instant while the rename lands is no half file.
                if let Ok(bytes) = std::fs::read(&path) {
                    if bytes == old || bytes == new {
                        whole += 1;
                    } else {
                        partial += 1;
                    }
                }
            }
            (whole, partial)
        })
    };
    for round in 0..150 {
        write_in_one_piece(&path, if round % 2 == 0 { &new } else { &old }).unwrap();
    }
    stop.store(true, Ordering::Relaxed);
    let (whole, partial) = reader.join().unwrap();
    assert_eq!(partial, 0, "a reader saw part of a segment ({whole} whole reads)");
    assert!(whole > 0, "the reader never got to read");
    let names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["events-0001.jsonl".to_string()], "no temporary file is left behind");
}

/// What a run that was cut off in the middle of a write left behind is not part of
/// the backup: the next export deletes it (it would otherwise be committed), and deletes
/// nothing that is not its own.
#[test]
fn the_leftover_of_a_cut_off_write_is_deleted_by_the_next_export_and_nothing_else() {
    let store = big_store(10);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".events-0001.jsonl.4242.0.tmp"), "half").unwrap();
    std::fs::write(dir.path().join(".notes.tmp"), "mine").unwrap();
    std::fs::write(dir.path().join("README.md"), "mine too").unwrap();

    export_segments(&store, dir.path(), 100_000).unwrap();

    let mut names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec![".notes.tmp", "README.md", "events-0001.jsonl"], "{names:?}");
    assert!(is_write_leftover(".events-0012.jsonl.7.3.tmp"));
    assert!(!is_write_leftover(".events-0012.jsonl") && !is_write_leftover("events-0001.jsonl.1.0.tmp") && !is_write_leftover(".other.jsonl.1.0.tmp"));
}
