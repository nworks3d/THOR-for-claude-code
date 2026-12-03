use super::*;

/// A lock that keeps changing hands is busy, not stuck: six hooks that each hold it for 300 ms
/// (1.8 s in all) all take it for real. A waiter that gave up after a second would write beside
/// the others and lose their updates.
#[test]
fn a_waiter_outlasts_a_lock_that_keeps_changing_hands() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    let handles: Vec<_> = (0..6)
        .map(|_| {
            let lock_file = lock_file.clone();
            std::thread::spawn(move || {
                let held = lock(&lock_file);
                let taken = held.is_taken();
                std::thread::sleep(std::time::Duration::from_millis(300));
                taken
            })
        })
        .collect();
    let taken: Vec<bool> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(taken, vec![true; 6], "every waiter got the lock for real");
}

/// A holder of the same process that is slow (here 1.5 s, far below `LOCK_WAIT_MAX`) is not
/// stuck: the waiter still gets the lock for real.
#[test]
fn a_waiter_outlasts_a_slow_holder_of_its_own_process() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    let held = lock(&lock_file);
    assert!(held.is_taken());
    let waiter = {
        let lock_file = lock_file.clone();
        std::thread::spawn(move || lock(&lock_file).is_taken())
    };
    std::thread::sleep(std::time::Duration::from_millis(1500));
    drop(held);
    assert!(waiter.join().unwrap(), "the waiter waited for the slow holder instead of writing beside it");
}

const MS: fn(u64) -> std::time::Duration = std::time::Duration::from_millis;

/// A lock file as another process leaves it: a foreign process id, and a modified time `age` ago.
fn foreign_lock(path: &Path, age: std::time::Duration) {
    std::fs::write(path, (std::process::id() + 1).to_string()).unwrap();
    let old = std::time::SystemTime::now() - age;
    std::fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(old).unwrap();
}

/// A lock left by a holder that died (a foreign process id, a modified time long ago) is taken
/// over, and the lock then belongs to the new holder alone.
#[test]
fn a_stale_lock_of_another_process_is_taken_over() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    foreign_lock(&lock_file, std::time::Duration::from_secs(3600));
    let started = std::time::Instant::now();
    let held = lock_with(&lock_file, MS(500), MS(5_000));
    assert!(held.is_taken(), "a dead holder's lock is taken over");
    assert!(started.elapsed() < MS(2_000), "at once, not after the whole wait: {:?}", started.elapsed());
    assert_eq!(std::fs::read_to_string(&lock_file).unwrap(), std::process::id().to_string(), "the lock is ours now");
    assert!(!lock_file.with_file_name("state.json.lock.takeover").exists(), "the claim is gone");
}

/// A lock of another process that is still fresh is waited for; when the wait runs out with the
/// lock still fresh the guard is not taken and nothing is written beside the holder: the write
/// is refused, and a later one, once the guard is gone, goes through.
#[test]
fn a_fresh_lock_of_another_process_is_waited_for_and_then_the_write_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    let state = dir.path().join("state.json");
    foreign_lock(&lock_file, MS(0));
    let started = std::time::Instant::now();
    {
        let held = lock_with(&lock_file, std::time::Duration::from_secs(60), MS(300));
        assert!(!held.is_taken(), "a live holder's lock is not taken over");
        assert!(started.elapsed() >= MS(300), "it was waited for first: {:?}", started.elapsed());
        let refused = write(&state, "blind").unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::WouldBlock);
        assert!(write_durable(&state, "blind").is_err() && write_always(&state, "blind").is_err());
        assert!(!state.exists(), "nothing was written without the lock");
        assert!(lock_file.exists(), "the holder's lock is untouched");
    }
    write(&state, "free").unwrap();
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "free", "the guard is gone: writing works again");
}

/// A lock file that cannot be made at all (the folder is not there) is no holder: the guard
/// comes back not taken at once instead of waiting out the whole wait for a lock that does not
/// exist.
#[test]
fn a_lock_in_a_folder_that_is_not_there_is_given_up_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("no-such-folder").join("state.json.lock");
    let started = std::time::Instant::now();
    let held = lock_with(&lock_file, MS(500), std::time::Duration::from_secs(5));
    assert!(!held.is_taken());
    assert!(started.elapsed() < MS(1_000), "not waited for: {:?}", started.elapsed());
}

/// Eight waiters meet a dead holder's lock at the same moment: exactly one at a time takes it
/// over and none ever holds it together with another.
#[test]
fn waiters_that_meet_a_stale_lock_together_take_it_one_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    foreign_lock(&lock_file, std::time::Duration::from_secs(3600));
    let inside = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (lock_file, inside, barrier) = (lock_file.clone(), inside.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                let held = lock_with(&lock_file, MS(500), std::time::Duration::from_secs(20));
                let others = inside.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(MS(20));
                inside.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                (held.is_taken(), others)
            })
        })
        .collect();
    for handle in handles {
        let (taken, others) = handle.join().unwrap();
        assert!(taken, "every waiter got its turn");
        assert_eq!(others, 0, "nobody held the lock together with another");
    }
}

/// The child of `two_processes_never_lose_an_update`: adds one to a counter file 100 times,
/// each time under the lock. Does nothing unless the parent test started it.
#[test]
fn counter_child() {
    let Ok(dir) = std::env::var("THOR_LOCK_TEST_DIR") else { return };
    let state = Path::new(&dir).join("counter.json");
    for _ in 0..100 {
        let _held = lock(&lock_path_of(&state));
        let n: u64 = std::fs::read_to_string(&state).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        write(&state, (n + 1).to_string()).expect("the lock was taken, so the write is allowed");
    }
}

/// Two real processes (this test binary, started twice) add to one counter file under the lock
/// at the same time and lose no update.
#[test]
fn two_processes_never_lose_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let spawn = || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["store_dir::tests::counter_child", "--exact", "--test-threads=1"])
            .env("THOR_LOCK_TEST_DIR", dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let (mut a, mut b) = (spawn(), spawn());
    assert!(a.wait().unwrap().success() && b.wait().unwrap().success());
    let total: u64 = std::fs::read_to_string(dir.path().join("counter.json")).unwrap().trim().parse().unwrap();
    assert_eq!(total, 200, "no update was lost");
}

#[test]
fn many_threads_writing_one_state_file_always_leave_one_whole_value() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    let handles: Vec<_> = (0..10)
        .map(|n| {
            let state = state.clone();
            std::thread::spawn(move || {
                for round in 0..20 {
                    write(&state, format!("[\"{n}-{round}\"]{}", " ".repeat(n * 700))).unwrap();
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let text = std::fs::read_to_string(&state).unwrap();
    let parsed: Vec<String> = serde_json::from_str(&text).expect("whole JSON, nothing left over from a longer write");
    assert_eq!(parsed.len(), 1);
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(names.len(), 1, "no temporary file is left behind: {names:?}");
}

#[test]
fn a_state_file_that_cannot_be_parsed_is_told_apart_from_one_that_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
    // A file that does not parse is told apart by what is left beside it: it is set aside.
    std::fs::write(&state, "[\"a\"] and more").unwrap();
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
    assert_eq!(std::fs::read_to_string(dir.path().join("state.json.corrupt")).unwrap(), "[\"a\"] and more");
    std::fs::write(&state, "[\"a\"]").unwrap();
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(Some(vec!["a".to_string()])));
}

#[test]
fn a_state_file_a_power_loss_filled_with_nul_bytes_starts_again_from_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    std::fs::write(&state, vec![0u8; 21015]).unwrap();
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None), "no state in it to keep");
    std::fs::write(&state, "").unwrap();
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
}

/// What a power loss leaves when the file is larger than one disk block: the start of the
/// document, then NUL bytes. It never parses again, so it is set aside and the state starts
/// from nothing; the same for half a document and for bytes that are no text. A file that
/// parses is never touched.
#[test]
fn a_state_file_that_will_never_parse_is_set_aside_and_starts_again() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    let aside = dir.path().join("state.json.corrupt");
    let cases: [&[u8]; 4] = [b"[\"a\",\"b\0\0\0\0", b"\0\0[\"a\"]", b"{\"half\": [1, 2", &[0xff, 0xfe, 0x00, 0x41]];
    for broken in cases {
        std::fs::write(&state, broken).unwrap();
        assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None), "{broken:?}");
        assert!(!state.exists(), "the broken file is out of the way");
        assert_eq!(std::fs::read(&aside).unwrap(), broken, "and kept beside it for a look");
    }
    std::fs::write(&state, "[\"a\"]").unwrap();
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(Some(vec!["a".to_string()])));
    assert!(state.exists(), "a file that parses stays where it is");
}

/// A held directory (a measurement run) changes nothing: the broken file stays.
#[test]
fn a_held_directory_sets_nothing_aside() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let state = dir.path().join("state.json");
    std::fs::write(&state, "{\"half\": [1, 2").unwrap();
    let _hold = hold(&db);
    assert_eq!(read_json_for_update::<Vec<String>>(&state), Some(None));
    assert!(state.exists() && !dir.path().join("state.json.corrupt").exists());
}

#[test]
fn a_durable_write_lands_whole_and_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("choice.json");
    write_durable(&state, "{\"mode\":\"off\"}").unwrap();
    write_durable(&state, "{\"mode\":\"on\"}").unwrap();
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "{\"mode\":\"on\"}");
    let left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(left, vec!["choice.json".to_string()], "no temporary file is left behind");
}

/// A lock file that is old and cannot be removed is waited out, not retried without end.
#[test]
fn a_stale_lock_that_cannot_be_removed_is_waited_out() {
    let dir = tempfile::tempdir().unwrap();
    // A folder under the lock's name: creating the lock file fails, and removing it as a file fails too.
    let lock_path = dir.path().join("state.json.lock");
    std::fs::create_dir(&lock_path).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let _ = std::fs::File::open(&lock_path).and_then(|f| f.set_modified(old));
    let started = std::time::Instant::now();
    let taken = lock_with(&lock_path, std::time::Duration::from_secs(10), std::time::Duration::from_millis(800));
    assert!(!taken.is_taken(), "no lock was taken");
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "and the wait ended: {:?}", started.elapsed());
}

#[test]
fn a_held_directory_skips_writes_and_a_released_one_takes_them_again() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let state = dir.path().join("state.json");
    {
        let _hold = hold(&db);
        assert!(is_held(&state));
        write(&state, "held").unwrap();
        assert!(!state.exists(), "a held directory must take no write");
    }
    assert!(!is_held(&state));
    write(&state, "free").unwrap();
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "free");
}

#[test]
fn holding_one_directory_never_silences_another() {
    let held_dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let _hold = hold(&held_dir.path().join("t.db"));
    let state = other.path().join("state.json");
    write(&state, "written").unwrap();
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "written");
}

#[test]
fn a_copy_hold_skips_every_state_write_but_the_telemetry_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    std::fs::write(&db, b"x").unwrap();
    thor_core::copy_mode::write_marker(&db, &Default::default()).unwrap();
    assert!(is_copy(&db));
    let _hold = hold_for(&db, false).expect("a copy store is always held");
    let state = dir.path().join("eval-debt-state.json");
    write(&state, "no").unwrap();
    assert!(!state.exists(), "a copy takes no state write");
    let telemetry = thor_core::copy_mode::telemetry_path(&db);
    write(&telemetry, "yes\n").unwrap();
    assert!(telemetry.exists(), "the per-machine telemetry sidecar stays writable");
}

#[test]
fn a_plain_store_is_not_held_unless_asked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert!(hold_for(&db, false).is_none());
    let _h = hold_for(&db, true).expect("no_record holds");
    assert!(is_held(&dir.path().join("state.json")));
}

#[derive(Default, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
struct Counter {
    n: u32,
}

#[test]
fn update_json_always_writes_while_the_folder_is_held_and_update_json_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    let _held = hold(&dir.path().join("thor.db"));
    let _ = update_json::<Counter, ()>(&path, |c| c.n += 1);
    assert!(!path.exists(), "a held folder takes no ordinary write");
    update_json_always::<Counter, ()>(&path, |c| c.n += 2).unwrap();
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 2 })));
}

#[test]
fn update_json_starts_from_default_when_the_file_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    let seen = update_json::<Counter, u32>(&path, |c| {
        c.n += 1;
        c.n
    })
    .unwrap();
    assert_eq!(seen, 1);
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 1 })));
}

#[test]
fn update_json_keeps_and_changes_existing_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    std::fs::write(&path, r#"{"n":41}"#).unwrap();
    update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 42 })));
}

#[test]
fn update_json_sets_a_damaged_file_aside_and_still_lands() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    std::fs::write(&path, "{\"n\": 4").unwrap();
    update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 1 })));
    assert!(dir.path().join("counter.json.corrupt").exists());
}

#[test]
fn update_json_loses_no_update_across_threads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.json");
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || {
                for _ in 0..50 {
                    update_json::<Counter, ()>(&path, |c| c.n += 1).unwrap();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 100 })));
}
