use super::*;

#[test]
fn the_gate_sits_in_pre_commit_only_and_comes_before_the_chain() {
    let body = dispatcher_body("pre-commit", EXE, ROOT);
    let gate = body.find("thor_media_gate || exit 1").expect("pre-commit carries the gate");
    let chain = body.find("exec \"$repo_hook\"").expect("and still chains");
    assert!(gate < chain, "the gate must run before the repository's own hook");
    assert!(body.is_ascii(), "no curly quote or dash may reach a hook file");
    assert!(!body.contains("no-verify"));
    assert!(!body.contains("--git-path hooks"));
    for event in DISPATCHED_EVENTS.iter().filter(|e| **e != "pre-commit") {
        assert!(
            !dispatcher_body(event, EXE, ROOT).contains("thor_media_gate"),
            "{event} must not carry the media gate"
        );
    }
    assert!(dispatcher_body("post-commit", EXE, ROOT).contains(EXE), "post-commit still refreshes");
}

#[test]
fn an_install_over_an_older_pre_commit_dispatcher_replaces_it_with_the_gate() {
    let dir = tempfile::tempdir().unwrap();
    let older = format!("{HEADER}{}", CHAIN.replace("@EVENT@", "pre-commit"));
    fs::write(dir.path().join("pre-commit"), &older).unwrap();

    let results = install_git_hooks(dir.path(), EXE, ROOT).unwrap();

    let outcome = &results.iter().find(|(event, _)| event == "pre-commit").unwrap().1;
    assert_eq!(*outcome, HookOutcome::Replaced);
    let now = fs::read_to_string(dir.path().join("pre-commit")).unwrap();
    assert!(now.contains("thor_media_gate"));
}

#[test]
fn a_staged_video_is_refused_named_and_nothing_is_committed() {
    let repo = GateRepo::new();
    repo.write("clip.mp4", b"not really a video");
    repo.write("notes.txt", b"just notes");
    repo.stage_all();

    let out = repo.commit("add a clip");

    assert_refused(&out);
    let said = stderr_of(&out);
    assert!(said.contains("clip.mp4"), "{said}");
    assert!(said.contains("video"), "{said}");
    assert!(!said.contains("notes.txt"), "a file that breaks no rule is not named: {said}");
    assert!(!repo.has_commit(), "a refused commit must leave no commit behind");
    assert!(said.contains("git rm --cached \"clip.mp4\""), "a repository without a commit cannot use restore: {said}");
}

#[test]
fn the_advice_after_a_refusal_really_gets_the_commit_through() {
    let repo = GateRepo::new();
    repo.write("notes.txt", b"first");
    repo.stage_all();
    assert!(repo.commit("first").status.success());

    repo.write("clip.mp4", b"not really a video");
    repo.write("more.txt", b"second");
    repo.stage_all();
    let out = repo.commit("second");
    assert_refused(&out);
    assert!(stderr_of(&out).contains("git restore --staged \"clip.mp4\""), "{}", stderr_of(&out));

    repo.git_ok(&["restore", "--staged", "clip.mp4"]);
    let again = repo.commit("second");

    assert!(again.status.success(), "{}", stderr_of(&again));
    let tree = repo.git(&["ls-tree", "-r", "--name-only", "HEAD"]);
    let files = String::from_utf8_lossy(&tree.stdout).to_string();
    assert!(files.contains("more.txt") && !files.contains("clip.mp4"), "{files}");
}

#[test]
fn an_uppercase_extension_is_refused() {
    let repo = GateRepo::new();
    repo.write("HOLIDAY.MP4", b"loud");
    repo.write("Mixed.MoV", b"mixed");
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    assert!(stderr_of(&out).contains("HOLIDAY.MP4"));
    assert!(stderr_of(&out).contains("Mixed.MoV"));
}

#[test]
fn every_default_video_type_is_refused_and_a_sound_file_is_not() {
    let repo = GateRepo::new();
    for name in ["a.mp4", "b.mov", "c.mkv", "d.webm", "e.avi", "f.m4v", "song.mp3"] {
        repo.write(name, b"x");
    }
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    let said = stderr_of(&out);
    for name in ["a.mp4", "b.mov", "c.mkv", "d.webm", "e.avi", "f.m4v"] {
        assert!(said.contains(name), "{name} should be named: {said}");
    }
    assert!(!said.contains("song.mp3"), "{said}");
}

#[test]
fn a_file_name_with_spaces_is_refused_and_printed_whole() {
    let repo = GateRepo::new();
    repo.write("holiday films/my holiday clip.mp4", b"x");
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    let said = stderr_of(&out);
    assert!(said.contains("holiday films/my holiday clip.mp4"), "{said}");
    assert!(said.contains("git rm --cached \"holiday films/my holiday clip.mp4\""), "{said}");
    assert!(said.contains("\"holiday films/my holiday clip.mp4\" thor-media-ok"), "{said}");
}

#[test]
fn a_file_above_a_small_limit_in_the_repository_config_is_refused() {
    let repo = GateRepo::new();
    repo.set("thor.mediagate.maxbytes", "100");
    repo.write("sub dir/data file.bin", &[b'x'; 101]);
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    let said = stderr_of(&out);
    assert!(said.contains("sub dir/data file.bin"), "{said}");
    assert!(said.contains("this file is 0.0 MB (101 bytes), the limit is 0.0 MB (100 bytes)"), "{said}");
    assert!(!said.contains("this is a video file"), "a plain big file is not called a video: {said}");
}

#[test]
fn a_file_exactly_at_the_limit_passes() {
    let repo = GateRepo::new();
    repo.set("thor.mediagate.maxbytes", "100");
    repo.write("exact.bin", &[b'x'; 100]);
    repo.stage_all();

    let out = repo.commit("add");

    assert!(out.status.success(), "{}", stderr_of(&out));
}

#[test]
fn the_default_limit_is_25_mb() {
    let repo = GateRepo::new();
    repo.write("limit.bin", &vec![0u8; 26_214_400]);
    repo.stage_all();
    let at_limit = repo.commit("at the limit");
    assert!(at_limit.status.success(), "{}", stderr_of(&at_limit));

    repo.write("over.bin", &vec![0u8; 26_214_401]);
    repo.stage_all();
    let over = repo.commit("one byte over");

    assert_refused(&over);
    assert!(stderr_of(&over).contains("over.bin"), "{}", stderr_of(&over));
}

#[test]
fn a_normal_small_file_passes() {
    let repo = GateRepo::new();
    repo.write("src/main.rs", b"fn main() {}\n");
    repo.stage_all();

    let out = repo.commit("add");

    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(repo.has_commit());
}

#[test]
fn the_attribute_thor_media_ok_lets_exactly_that_path_through() {
    let repo = GateRepo::new();
    repo.write(".gitattributes", b"allowed.mp4 thor-media-ok\n\"my clip.mp4\" thor-media-ok\n");
    repo.write("allowed.mp4", b"x");
    repo.write("my clip.mp4", b"x");
    repo.stage_all();
    let both_allowed = repo.commit("on purpose");
    assert!(both_allowed.status.success(), "{}", stderr_of(&both_allowed));

    repo.write("allowed.mp4", b"changed");
    repo.write("other.mp4", b"x");
    repo.stage_all();
    let one_not = repo.commit("not on purpose");

    assert_refused(&one_not);
    let said = stderr_of(&one_not);
    assert!(said.contains("other.mp4"), "{said}");
    assert!(!said.contains("allowed.mp4"), "an allowed path is not named: {said}");
}

#[test]
fn enabled_false_in_any_spelling_switches_the_gate_off() {
    let repo = GateRepo::new();
    for (round, value) in ["false", "off", "no", "0"].iter().enumerate() {
        repo.set("thor.mediagate.enabled", value);
        repo.write(&format!("clip{round}.mp4"), b"x");
        repo.stage_all();

        let out = repo.commit("add");

        assert!(out.status.success(), "enabled={value}: {}", stderr_of(&out));
    }
    repo.set("thor.mediagate.enabled", "true");
    repo.write("late.mp4", b"x");
    repo.stage_all();
    assert_refused(&repo.commit("gate back on"));
}

#[test]
fn the_repository_own_pre_commit_still_runs_after_the_gate_passes() {
    let repo = GateRepo::new();
    let marker = repo.root.path().join("own-hook-ran");
    repo.own_pre_commit(&format!("#!/bin/sh\necho ran > \"{}\"\nexit 0\n", slashes(&marker)));
    repo.write("fine.txt", b"fine");
    repo.stage_all();

    let out = repo.commit("add");

    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(marker.exists(), "the gate swallowed the repository's own pre-commit");
}

#[test]
fn the_repository_own_pre_commit_can_still_refuse_after_the_gate_passes() {
    let repo = GateRepo::new();
    repo.own_pre_commit("#!/bin/sh\necho 'own hook says no' >&2\nexit 1\n");
    repo.write("fine.txt", b"fine");
    repo.stage_all();

    let out = repo.commit("add");

    assert!(!out.status.success());
    assert!(stderr_of(&out).contains("own hook says no"), "{}", stderr_of(&out));
}

#[test]
fn the_refusal_comes_before_the_repository_own_pre_commit() {
    let repo = GateRepo::new();
    let marker = repo.root.path().join("own-hook-ran");
    repo.own_pre_commit(&format!("#!/bin/sh\necho ran > \"{}\"\nexit 0\n", slashes(&marker)));
    repo.write("clip.mp4", b"x");
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    assert!(!marker.exists(), "a refused commit should not get as far as the repository's hook");
}

#[test]
fn the_list_of_video_types_can_be_changed_and_emptied() {
    let repo = GateRepo::new();
    repo.set("thor.mediagate.extensions", ".MP3 *.flac");
    repo.write("song.mp3", b"x");
    repo.write("clip.mp4", b"x");
    repo.stage_all();
    let out = repo.commit("add");
    assert_refused(&out);
    assert!(stderr_of(&out).contains("song.mp3"));
    assert!(!stderr_of(&out).contains("clip.mp4"), "mp4 is not on this repository's list: {}", stderr_of(&out));

    repo.set("thor.mediagate.extensions", "");
    let emptied = repo.commit("add");
    assert!(emptied.status.success(), "an empty list stops no type: {}", stderr_of(&emptied));
}

#[test]
fn removing_a_video_that_is_already_in_the_repository_is_never_refused() {
    let repo = GateRepo::new();
    repo.write("old.mp4", b"x");
    repo.stage_all();
    let added = repo.git(&["-c", "thor.mediagate.enabled=false", "commit", "--quiet", "-m", "old"]);
    assert!(added.status.success(), "{}", stderr_of(&added));

    repo.git_ok(&["rm", "--quiet", "old.mp4"]);
    let out = repo.commit("remove it");

    assert!(out.status.success(), "{}", stderr_of(&out));
}

/// The incident behind the gate: `git commit -a` stages a tracked file the
/// command never names, so only the index shows what the commit holds.
#[test]
fn commit_dash_a_sees_a_tracked_file_that_grew_past_the_limit() {
    let repo = GateRepo::new();
    repo.set("thor.mediagate.maxbytes", "100");
    repo.write("notes.txt", b"small");
    repo.stage_all();
    assert!(repo.commit("small").status.success());

    repo.write("notes.txt", &[b'x'; 500]);
    let out = repo.git(&["commit", "--quiet", "-a", "-m", "everything"]);

    assert_refused(&out);
    assert!(stderr_of(&out).contains("notes.txt"), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("git restore --staged \"notes.txt\""), "{}", stderr_of(&out));
}

#[test]
fn a_commit_that_finishes_a_merge_is_not_refused_for_what_the_other_side_brought() {
    let repo = GateRepo::new();
    repo.write("base.txt", b"base");
    repo.stage_all();
    assert!(repo.commit("base").status.success());

    repo.git_ok(&["checkout", "--quiet", "-b", "other"]);
    repo.write("clip.mp4", b"x");
    repo.stage_all();
    let video = repo.git(&["-c", "thor.mediagate.enabled=false", "commit", "--quiet", "-m", "video"]);
    assert!(video.status.success(), "{}", stderr_of(&video));
    repo.git_ok(&["checkout", "--quiet", "-"]);
    repo.write("mine.txt", b"mine");
    repo.stage_all();
    assert!(repo.commit("mine").status.success());

    repo.git_ok(&["merge", "--quiet", "--no-commit", "--no-ff", "other"]);
    let out = repo.commit("merge other");

    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("merge"), "the skip should be said aloud: {}", stderr_of(&out));
}

#[test]
fn a_big_video_is_refused_for_both_reasons() {
    let repo = GateRepo::new();
    repo.set("thor.mediagate.maxbytes", "100");
    repo.write("clip.mp4", &[b'x'; 200]);
    repo.stage_all();

    let out = repo.commit("add");

    assert_refused(&out);
    let said = stderr_of(&out);
    assert!(said.contains("this is a video file"), "{said}");
    assert!(said.contains("this file is 0.0 MB (200 bytes)"), "{said}");
}

#[test]
fn a_name_with_accents_is_printed_as_it_is_and_can_be_allowed() {
    let repo = GateRepo::new();
    repo.write("films/été vidéo.mp4", b"x");
    repo.stage_all();
    let out = repo.commit("add");
    assert_refused(&out);
    assert!(stderr_of(&out).contains("films/été vidéo.mp4"), "{}", stderr_of(&out));

    repo.write(".gitattributes", "\"films/été vidéo.mp4\" thor-media-ok\n".as_bytes());
    repo.stage_all();
    let allowed = repo.commit("add");
    assert!(allowed.status.success(), "{}", stderr_of(&allowed));
}

#[test]
fn a_submodule_entry_is_not_a_file_and_is_skipped() {
    let repo = GateRepo::new();
    let sha = "1234567890123456789012345678901234567890";
    repo.git_ok(&["update-index", "--add", "--cacheinfo", &format!("160000,{sha},vendor.mp4")]);

    let out = repo.commit("add");

    assert!(out.status.success(), "{}", stderr_of(&out));
}

#[test]
fn a_park_folder_in_the_config_is_named_in_the_advice() {
    let repo = GateRepo::new();
    repo.write("clip.mp4", b"x");
    repo.stage_all();
    let plain = repo.commit("add");
    assert_refused(&plain);
    assert!(!stderr_of(&plain).contains("STATUS.txt"), "no park folder is configured: {}", stderr_of(&plain));

    repo.set("thor.mediagate.parkdir", "D:/parked");
    let out = repo.commit("add");

    assert_refused(&out);
    let said = stderr_of(&out);
    assert!(said.contains("D:/parked/"), "{said}");
    assert!(said.contains("STATUS.txt"), "{said}");
    assert!(said.contains("<subject>"), "{said}");
}

#[test]
fn a_limit_that_is_not_a_usable_number_falls_back_to_the_default_and_says_so() {
    let repo = GateRepo::new();
    for (round, value) in ["50m", "0", "-5", "12345678901234567890"].iter().enumerate() {
        repo.set("thor.mediagate.maxbytes", value);
        repo.write(&format!("small{round}.txt"), b"x");
        repo.stage_all();

        let out = repo.commit("add");

        assert!(out.status.success(), "maxbytes={value}: {}", stderr_of(&out));
        assert!(stderr_of(&out).contains("thor.mediagate.maxbytes"), "maxbytes={value}: {}", stderr_of(&out));
    }
}
