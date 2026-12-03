#![cfg(test)]

use super::*;

/// A lock that keeps changing hands is busy, not stuck: four holders take it one after the other,
/// each keeping it until the test hands it on, and every waiter takes it for real. A waiter that
/// gave up before the lock came free would write beside the others and lose their updates. No
/// clock is involved: a holder lets go only when the test says so.
#[test]
fn a_waiter_outlasts_a_lock_that_keeps_changing_hands() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    let (taken_tx, taken_rx) = std::sync::mpsc::channel::<(usize, bool)>();
    let mut release = Vec::new();
    let handles: Vec<_> = (0..4)
        .map(|n| {
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            release.push(release_tx);
            let (lock_file, taken_tx) = (lock_file.clone(), taken_tx.clone());
            std::thread::spawn(move || {
                let held = lock(&lock_file);
                taken_tx.send((n, held.is_taken())).unwrap();
                release_rx.recv().unwrap();
                drop(held);
            })
        })
        .collect();
    let mut taken = Vec::new();
    for _ in 0..4 {
        let (n, is_taken) = taken_rx.recv().unwrap();
        taken.push(is_taken);
        release[n].send(()).unwrap();
    }
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(taken, vec![true; 4], "every waiter got the lock for real");
}

/// A holder of the same process that is slow is not stuck: the waiter does not finish while the
/// holder has the lock, and takes it for real once the holder lets go.
#[test]
fn a_waiter_outlasts_a_slow_holder_of_its_own_process() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("state.json.lock");
    let held = lock(&lock_file);
    assert!(held.is_taken());
    let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
    let waiter = {
        let lock_file = lock_file.clone();
        std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            lock(&lock_file).is_taken()
        })
    };
    started_rx.recv().unwrap();
    assert!(!waiter.is_finished(), "the waiter must not get past a lock that is held");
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
    // A wait of zero allows exactly one look at the lock: it is taken over on that look or not at all.
    let held = lock_with(&lock_file, MS(500), MS(0));
    assert!(held.is_taken(), "a dead holder's lock is taken over at once, not after a wait");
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
/// exist. The wait here is ten minutes; the call must answer long before, on another thread.
#[test]
fn a_lock_in_a_folder_that_is_not_there_is_given_up_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let lock_file = dir.path().join("no-such-folder").join("state.json.lock");
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer.send(lock_with(&lock_file, MS(500), std::time::Duration::from_secs(600)).is_taken());
    });
    let taken = answered.recv_timeout(std::time::Duration::from_secs(60)).expect("the lock call did not wait for a lock that cannot exist");
    assert!(!taken);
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

/// Adds one to a counter file 100 times, each time under the lock, and checks that its own
/// 100 updates are in the file at the end. `two_processes_never_lose_an_update` starts two
/// copies of it on one counter file (`THOR_LOCK_TEST_DIR`); run alone it counts in a folder of
/// its own and the file must hold exactly 100.
#[test]
fn counter_child() {
    let own_dir = tempfile::tempdir().unwrap();
    let (dir, shared) = match std::env::var("THOR_LOCK_TEST_DIR") {
        Ok(dir) => (PathBuf::from(dir), true),
        Err(_) => (own_dir.path().to_path_buf(), false),
    };
    let state = dir.join("counter.json");
    for _ in 0..100 {
        let _held = lock(&lock_path_of(&state));
        let n: u64 = std::fs::read_to_string(&state).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
        write(&state, (n + 1).to_string()).expect("the lock was taken, so the write is allowed");
    }
    let total: u64 = std::fs::read_to_string(&state).unwrap().trim().parse().unwrap();
    if shared {
        assert!(total >= 100, "this process's own 100 updates are in the file: {total}");
    } else {
        assert_eq!(total, 100);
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

/// More bytes than one disk block holds: a power loss leaves a file of this size filled with NULs.
const SEVERAL_DISK_BLOCKS: usize = 21015;

#[test]
fn a_state_file_a_power_loss_filled_with_nul_bytes_starts_again_from_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state.json");
    std::fs::write(&state, vec![0u8; SEVERAL_DISK_BLOCKS]).unwrap();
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
    // The lock is old once its age passes `stale_after`; zero here, so any age counts once the
    // clock has moved on from the moment the folder was made.
    let clock_moved = (0..400).any(|_| {
        let moved = age_of(&lock_path).is_some_and(|age| !age.is_zero());
        if !moved {
            std::thread::sleep(MS(5));
        }
        moved
    });
    assert!(clock_moved, "the lock must read as older than a zero stale age");
    let taken = lock_with(&lock_path, std::time::Duration::ZERO, MS(800));
    assert!(!taken.is_taken(), "no lock was taken, and the wait ended");
    assert!(lock_path.is_dir(), "the thing under the lock's name is still there");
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
                // An update that cannot take the lock in time is skipped with `WouldBlock`, never
                // written without it, so it is tried again: no update that WAS written is lost.
                for _ in 0..50 {
                    while let Err(e) = update_json::<Counter, ()>(&path, |c| c.n += 1) {
                        assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock, "{e}");
                        std::thread::sleep(MS(20));
                    }
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(read_json_for_update::<Counter>(&path), Some(Some(Counter { n: 100 })));
}

#[allow(clippy::permissions_set_readonly_false)] // the flag is what `cannot_be_written` reads, on a temp file
#[test]
fn a_memory_file_cannot_be_written_when_it_is_read_only_and_not_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    assert!(!cannot_be_written(&db), "a memory file that is not there is not a fault");
    std::fs::write(&db, b"x").unwrap();
    assert!(!cannot_be_written(&db), "a file in a folder that takes writes");
    let mut permissions = std::fs::metadata(&db).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&db, permissions.clone()).unwrap();
    assert!(cannot_be_written(&db), "a read-only memory file cannot be written");
    {
        let _hold = hold(&db);
        assert!(!cannot_be_written(&db), "a hold on purpose is not a fault");
    }
    permissions.set_readonly(false);
    std::fs::set_permissions(&db, permissions).unwrap();
    assert!(!cannot_be_written(&db));
}

#[test]
fn a_held_directory_opens_the_store_read_only_and_never_makes_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let _hold = hold(&db);
    assert!(open_for_hook(&db).is_none(), "a held call does not create a store that is not there");
    assert!(!db.exists());
    assert!(open_existing(&db).is_err(), "and does not open one that is not there");
    drop(_hold);
    EventStore::new(&db).unwrap();
    let _hold = hold(&db);
    let mut store = open_existing(&db).unwrap();
    let refused = store.append_event("a", "a", "a", thor_core::event_store::EventKind::FactCreated, "x", None, "{}");
    assert!(refused.is_err(), "a store opened under a hold takes no event");
}
