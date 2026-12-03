//! Tests of checked evidence, commit shas and another party's words.

use super::*;

/// THE EXACT ANSWER that was wrongly blocked (FALSE BLOCK B, reported by
/// the owner from other sessions,): five real commit
/// shas named after the plural "commits" (the rule's own escape said
/// "commit " - singular, trailing space - so it never matched), and two
/// real files with no line number attached. `none_of_patterns` must let
/// this through on the shas alone.
#[test]
fn false_block_b_a_checked_claim_naming_real_commit_shas_now_passes() {
    let msg = "Business gecheckt met bewijs: git log in de business-repo toont commits a2770f8e \
                    (plaatkeuze naast filament, met clienttests), be1e8b3b (tab Fleet maintenance plus \
                    proxy-fix), 0dca539b (1.0.24), 9b3d5132 (onbekende plaat blokkeert dispatch niet), \
                    faa6d10a (1.0.25); werkmap schoon, server/package.json versie 1.0.25, en \
                    server/public/dashboard.html bevat de knop btn-nav-fleet. Niets verloren.";
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// The other half of the same fix, kept honest: a claim with NO sha and
/// no path at all must still block exactly as before - broadening the
/// escape must never turn the rule into a no-op.
#[test]
fn a_bare_checked_claim_with_no_sha_or_path_still_blocks() {
    let msg = "Ja, dat heb ik gecheckt, het klopt allemaal.";
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, None);
    assert!(v.block_reason.is_some(), "a bare claim with nothing to point at must still block");
}

/// A path WITH a line number, in an extension the rule's own fixed
/// `none_of` list never enumerated, must also escape - proving
/// `path_line` is a genuine shape check, not a repeat of the fixed list.
#[test]
fn a_path_line_citation_in_an_unlisted_extension_escapes_the_rule() {
    let msg = "Gecheckt: config/settings.yaml:42 bevat de verkeerde waarde.";
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// No repository answers for the working directory.
fn no_repository(_: &[String]) -> Option<HashSet<String>> {
    None
}

/// THE ESCAPE THIS CLOSES: a claim of having verified something, backed by
/// a citation nobody opened - a line the file does not have, or a file
/// that is not there - is held once the caller can look, and the reason
/// names the citation that did not count.
#[test]
fn a_verified_claim_citing_a_line_that_is_not_there_is_held_when_the_caller_can_look() {
    for msg in ["Verified: src/real.rs:99 has the fix.", "Verified: src/made_up.rs:12 has the fix."] {
        let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, Some(&lookup()));
        let reason = v.block_reason.unwrap_or_else(|| panic!("an unchecked citation must not count: {msg}"));
        assert!(reason.contains("these did not"), "{reason}");
    }
}

#[test]
fn a_verified_claim_citing_a_real_line_passes() {
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), "Verified: src/real.rs:3 has the fix.", "", false, Some(&lookup()));
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// Unchanged when the caller cannot look: the citation is judged by its
/// shape, as before.
#[test]
fn without_a_lookup_a_citation_still_counts_by_its_shape() {
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), "Verified: src/made_up.rs:12 has the fix.", "", false, None);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// A made-up file name that looks like hex must not pass as a commit sha,
/// while a real sha elsewhere in the answer, and saying plainly that it
/// was not checked, both still count.
#[test]
fn an_unchecked_citation_counts_for_nothing_but_the_other_escapes_still_do() {
    let held = guard_verdict(Some(EVIDENCE_RULEBOOK), "Verified: src/deadbeef42.rs:7 has the fix.", "", false, Some(&lookup()));
    assert!(held.block_reason.is_some(), "a hex-looking made-up file name must not pass as a sha");
    for msg in [
        "Verified in a2770f8e, see src/made_up.rs:12.",
        "Verified: src/made_up.rs:12 looks right, but this is unverified.",
    ] {
        let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, Some(&lookup()));
        assert!(v.block_reason.is_none(), "{msg}: {:?}", v.block_reason);
    }
}

/// An absolute Windows path is read whole, drive letter included.
#[test]
fn an_absolute_windows_citation_reaches_the_lookup_whole() {
    let line_exists = |path: &str, line: u64| path == r"C:\repo\src\real.rs" && line == 3;
    let lookup = EvidenceLookup { line_exists: &line_exists, real_commits: &no_repository };
    let v = guard_verdict(Some(EVIDENCE_RULEBOOK), r"Verified: C:\repo\src\real.rs:3 has the fix.", "", false, Some(&lookup));
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

/// A rule that never took a citation as evidence (no `path_line` among its
/// patterns) is judged exactly as before, lookup or not.
#[test]
fn a_rule_that_takes_no_citation_as_evidence_is_untouched_by_the_lookup() {
    let rulebook = r#"[{"id":"plain","any_of":["verified"],"none_of":[".rs:"],"reminder":"plain rule"}]"#;
    let v = guard_verdict(Some(rulebook), "Verified: src/made_up.rs:12 has the fix.", "", false, Some(&lookup()));
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

// ---------------------------------- commits, line numbers

/// A repository whose one commit's short form is all digits (about one
/// commit in forty-three is like that).
fn only_12345678(candidates: &[String]) -> Option<HashSet<String>> {
    Some(candidates.iter().filter(|c| c.as_str() == "12345678").cloned().collect())
}

fn held_by_digit_repository(msg: &str) -> Option<String> {
    let lookup = EvidenceLookup { line_exists: &only_real_rs, real_commits: &only_12345678 };
    guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, Some(&lookup)).block_reason
}

/// THE FLAKE: a real sha whose first eight characters are
/// all digits was not looked up at all, so "commit 12345678" never counted.
#[test]
fn a_real_commit_written_as_eight_digits_counts_when_it_is_named_as_a_commit() {
    for msg in [
        "Verified: commit 12345678 has the fix.",
        "Verified: commit: 12345678 has the fix.",
        "Verified: commit `12345678` has the fix.",
        "Verified in sha 12345678.",
        "Verified in Commit 12345678.",
    ] {
        assert!(held_by_digit_repository(msg).is_none(), "a real commit must count: {msg}");
    }
    let fake = held_by_digit_repository("Verified: commit 87654321 has the fix.").expect("a made-up sha is held");
    assert!(fake.contains("87654321"), "the reason must name it: {fake}");
}

/// A number that is not named as a commit stays a number: it is not looked
/// up, does not count as evidence and is not listed as a missing commit.
#[test]
fn a_bare_run_of_digits_is_still_not_a_commit() {
    let reason = held_by_digit_repository("Verified: ran 12345678 checks on 20260929.").expect("no evidence: held");
    assert!(!reason.contains("no such commit"), "{reason}");
    assert!(held_by_digit_repository("Verified: the 12345678 commit has the fix").is_some());
}

/// THE ESCAPE THIS CLOSES: the word "commit" and a typed sha let a claim
/// through by their shape; now only a commit the repository has counts.
#[test]
fn a_commit_counts_only_when_the_repository_has_it() {
    assert!(!held("Verified: commit a2770f8e has the fix."));
    assert!(!held("Gecontroleerd: a2770f8e bevat de fix."));
    assert!(held("Verified: commit 1b2c3d4e has the fix."));
    assert!(held("Verified: the last commit has the fix."));
    let reason = guard_verdict(Some(EVIDENCE_RULEBOOK), "Verified in 1b2c3d4e.", "", false, Some(&lookup()))
        .block_reason
        .expect("a made-up sha must not count");
    assert!(reason.contains("1b2c3d4e"), "the reason names the sha that did not count: {reason}");
}

/// Where no repository answers, a sha is judged by its shape, as before.
#[test]
fn without_a_repository_a_sha_and_the_word_commit_count_by_their_shape() {
    let lookup = EvidenceLookup { line_exists: &only_real_rs, real_commits: &no_repository };
    for msg in ["Verified in 1b2c3d4e.", "Verified: the last commit has the fix."] {
        let v = guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, Some(&lookup));
        assert!(v.block_reason.is_none(), "{msg}: {:?}", v.block_reason);
    }
}

/// THE ESCAPE THIS CLOSES: "line " and "regel " counted anywhere, even
/// inside another word; now only a line number a named file really has.
#[test]
fn a_line_number_counts_only_when_a_named_file_has_that_line() {
    assert!(!held("Verified: line 3 of src/real.rs has the fix."));
    assert!(!held("Geverifieerd: regel 4 van src/real.rs klopt."));
    assert!(!held("Verified: src/real.rs, lines 2-5, has the fix."));
    assert!(held("Verified: line 30 of src/real.rs has the fix."));
    assert!(held("Verified: line 3 of src/made_up.rs has the fix."));
    assert!(held("Verified: regel 2 klopt."));
    assert!(held("Verified: the pipeline is green."));
    assert!(held("Geverifieerd: de vuistregel klopt."));
}

/// A file named on another line of the answer does not vouch for a line
/// number here.
#[test]
fn a_line_number_needs_its_file_on_the_same_line_of_the_answer() {
    assert!(held("See src/real.rs.\nVerified: line 3 has the fix."));
}

/// THE ESCAPE THIS CLOSES: ".rs:" matched a file name followed by a colon
/// with no line at all.
#[test]
fn an_extension_with_a_colon_counts_only_inside_a_citation_that_checked_out() {
    assert!(held("Verified: src/real.rs: the fix is there."));
    assert!(!held("Verified: src/real.rs:3 has the fix."));
}

/// The honest escapes are untouched.
#[test]
fn saying_it_was_not_checked_still_passes() {
    assert!(!held("Verified: the pipeline, although line 30 is not checked."));
}

// ------------------------------------------ reported speech

/// Mirrors the owner's own `claim-no-access-without-checking` rule, with
/// the new field set, and a twin without it.
const OWN_CLAIMS_RULEBOOK: &str = r#"[
      {"id":"claim-no-access-without-checking","own_claims_only":true,
       "any_of":["kan ik van hieruit niet","geen tailnet","geen nas-toegang","geen toegang","ik heb geen toegang",
                 "i can't reach","i don't have access","no access to the nas"],
       "none_of":["read-only","alleen-lezen","vals alarm","false positive","any_of"],
       "reminder":"Verify before claiming you cannot."}
    ]"#;

fn own_claim_held(msg: &str) -> bool {
    guard_verdict(Some(OWN_CLAIMS_RULEBOOK), msg, "", false, None).block_reason.is_some()
}

/// Why: in the shapes a report takes.
#[test]
fn another_partys_reported_or_quoted_words_do_not_fire() {
    for msg in [
        "Het model meldde geen toegang te hebben tot de NAS.",
        "Volgens de agent is er geen toegang tot de share.",
        "Ik heb het model gevraagd en het meldde geen toegang te hebben.",
        "Het model meldde: ik heb geen toegang tot de NAS.",
        "The subagent said it had no access to the NAS.",
        "The subagent reported: I don't have access to the NAS.",
        "According to the agent, there is no access to the NAS.",
        "\"Ik heb geen toegang\", zei de agent.",
        "De agent schreef \"geen toegang\" terug.",
        "The tool answered `I don't have access` and stopped.",
        "Het model schreef:\n> ik heb geen toegang tot de NAS",
        "De uitvoer van het model:\n```\nik heb geen toegang\n```",
    ] {
        assert!(!own_claim_held(msg), "reported speech must not fire: {msg}");
    }
}

/// The other half: the assistant's own claim still fires, also next to a
/// report, also when it reports its own words.
#[test]
fn the_assistants_own_claim_still_fires() {
    for msg in [
        "Ik heb geen toegang tot de NAS.",
        "Daar heb ik geen toegang toe.",
        "I don't have access to the NAS from here.",
        "Het model meldde niets bijzonders en ik heb geen toegang tot de NAS.",
        "Het model meldde niets, ik heb geen toegang.",
        "The agent said it was fine, but I can't reach the NAS.",
        "Ik meldde al: geen toegang.",
        "Volgens mij heb ik geen toegang.",
        "\"Geen toegang\", zei ik.",
        "Ik kreeg \"geen toegang\" terug.",
        "Ik kreeg deze melding:\n> geen toegang",
    ] {
        assert!(own_claim_held(msg), "the assistant's own claim must still fire: {msg}");
    }
}

/// No rule changes by itself: without the field, a report fires exactly
/// as before, and a malformed value reads as absent.
#[test]
fn without_own_claims_only_a_report_still_fires() {
    for field in ["", r#""own_claims_only":"yes","#] {
        let rulebook = format!(
            r#"[{{"id":"r",{field}"any_of":["geen toegang"],"none_of":["any_of"],"reminder":"no access claim"}}]"#
        );
        let v = guard_verdict(Some(&rulebook), "Het model meldde geen toegang te hebben.", "", false, None);
        assert!(v.block_reason.is_some(), "{field}");
    }
}

/// The owner's `claim-no-access-without-checking` rule as narrowed on
/// The bare "geen toegang" is gone, only first-person forms
/// remain. (The repo ships no copy of this rule in its example rulebook,
/// so this is an inline copy of the live rule.)
const NARROWED_NO_ACCESS_RULEBOOK: &str = r#"[
      {"id":"claim-no-access-without-checking","own_claims_only":true,
       "any_of":["kan ik van hieruit niet","geen tailnet","geen nas-toegang","heb ik geen toegang",
                 "ik heb er geen toegang","ik heb geen toegang",
                 "i can't reach","i don't have access","no access to the nas"],
       "none_of":["read-only","alleen-lezen","vals alarm","false positive","use versus mention","als voorbeeld","any_of"],
       "reminder":"Verify before claiming you cannot."}
    ]"#;

fn narrowed_no_access_held(msg: &str) -> bool {
    guard_verdict(Some(NARROWED_NO_ACCESS_RULEBOOK), msg, "", false, None).block_reason.is_some()
}

/// FALSE FIRE a sentence about a third party's
/// permission scope ("De assistent... geen toegang tot...") is not the
/// assistant claiming it cannot reach something.
#[test]
fn a_third_partys_permission_scope_does_not_fire_the_no_access_rule() {
    let msg = "Is het een kleine, duidelijke oplossing, dan bouwt hij die met een test. \
                   Die test moet eerst aantoonbaar falen en daarna slagen. \
                   De assistent blijft enkel lezen: geen toegang tot geld, bestellingen of klantgegevens. \
                   Hij zet niets op dev en commit niets.";
    assert!(!narrowed_no_access_held(msg));
}

/// The first-person claims still fire after the narrowing.
#[test]
fn first_person_no_access_claims_still_fire_after_narrowing() {
    for msg in [
        "Ik heb geen toegang tot de NAS.",
        "Daar heb ik geen toegang toe.",
        "Ik heb er geen toegang toe.",
    ] {
        assert!(narrowed_no_access_held(msg), "must still fire: {msg}");
    }
}

/// An ordinary Dutch/English word that happens to use only hex-alphabet
/// letters (a-f) must never be misread as a sha - it carries no digit at
/// all, which `contains_commit_sha` requires.
#[test]
fn an_all_letter_word_is_never_mistaken_for_a_commit_sha() {
    assert!(!contains_commit_sha("de gevel is af, geen bewijs nodig"));
    assert!(!contains_commit_sha("facade decade cabbage"));
}

/// A long run of plain digits (a count, a version-ish number) carries no
/// LETTER at all, so it must never be mistaken for a sha either.
#[test]
fn a_pure_digit_run_is_never_mistaken_for_a_commit_sha() {
    assert!(!contains_commit_sha("er zijn 1234567890 regels gelezen"));
}

#[test]
fn a_real_short_sha_is_detected_case_insensitively() {
    assert!(contains_commit_sha("commits a2770f8e en BE1E8B3B"));
}

// The reminder's words

#[test]
fn an_internal_id_in_a_bracket_is_not_part_of_the_message() {
    assert_eq!(
        without_internal_ids("The owner standing rule (mcp-0a1b2c3d): open with a TLDR."),
        "The owner standing rule: open with a TLDR."
    );
    assert_eq!(without_internal_ids("rule (alpha:mem-0a1b2c3d): drop it"), "rule: drop it");
    // Anything else in a bracket stays.
    assert_eq!(without_internal_ids("no ids (hashes, ports) here"), "no ids (hashes, ports) here");
    assert_eq!(without_internal_ids("see (mcp-12) and (a-1234)"), "see (mcp-12) and (a-1234)");
    assert_eq!(without_internal_ids("an open ( bracket"), "an open ( bracket");
}

/// One answer can make the hook do only so much file work: a citation repeated is looked up once,
/// and past `MAX_LINE_LOOKUPS` distinct ones nothing more is looked up (the rest count as unverified).
#[test]
fn the_lookups_of_one_answer_are_remembered_and_capped() {
    use std::cell::Cell;
    let asked = Cell::new(0usize);
    let line_exists = |_: &str, _: u64| {
        asked.set(asked.get() + 1);
        true
    };
    let lookup = EvidenceLookup { line_exists: &line_exists, real_commits: &no_repository };
    let repeated = "see src/a.rs:1 and src/a.rs:1 and src/a.rs:1";
    let checked = check_evidence(repeated, &lookup);
    assert_eq!((asked.get(), checked.verified_citations.len()), (1, 3));

    asked.set(0);
    let many: String = (1..=MAX_LINE_LOOKUPS as u64 + 10).map(|n| format!("src/a.rs:{n} ")).collect();
    let checked = check_evidence(&many, &lookup);
    assert_eq!(asked.get(), MAX_LINE_LOOKUPS);
    assert_eq!(checked.verified_citations.len(), MAX_LINE_LOOKUPS);
    assert_eq!(checked.unverified.len(), 10);
}
