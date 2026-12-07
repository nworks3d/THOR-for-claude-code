use super::*;

mod basics;
mod dropped_rules;
mod evidence_and_speech;
mod owner_request;
mod own_words;
mod turn_backing;
mod language_rule;
mod prompt_gating_and_lists;
mod last_prompt_and_scope;

const RULEBOOK: &str = r#"[
      {"id":"tldr","any_of":["md5","commit ","gepusht","fsck","exit=0"],
       "none_of":["tldr","kort:","any_of"],"min_chars":600,
       "reminder":"This reads like results but has no TLDR - open with one."},
      {"id":"amnesia","any_of":["kun je checken","can you check","ik heb geen toegang"],
       "none_of":["any_of"],
       "reminder":"Check whether you can reach it yourself before asking."}
    ]"#;

fn long(marker: &str) -> String {
    format!("{marker} {}", "x".repeat(700))
}

// ------------------------------------------------- checked claims need evidence
//
// Mirrors the live `checked-claim-needs-evidence` rule closely enough to
// be a faithful regression test, without depending on the owner's own
// installed rulebook (this crate's tests must stand on their own - same
// stance as every other rulebook constant in this file).
const EVIDENCE_RULEBOOK: &str = r#"[
      {"id":"checked-claim-needs-evidence","tier":"block",
       "any_of":["gecheckt","gecontroleerd","geverifieerd","nagekeken","verified","confirmed","checked against","gevalideerd"],
       "none_of":[".py:",".mjs:",".cfg:",".md:",".js:",".json:",".rs:",".ts:",".sh:",".ps1:","commit ","regel ","line ","niet gecheckt","not checked","niet geverifieerd","not verified","niet nagekeken","not looked up","niet gecontroleerd","niet gevalideerd","nog niet gecheckt","niet bevestigd","not confirmed","unverified"],
       "none_of_patterns":["commit_sha","path_line"],
       "reminder":"Je beweert dat iets gecheckt of geverifieerd is zonder bewijs. Noem het bestand met regelnummer (pad:regel) of de commit, of zeg letterlijk 'niet gecheckt'."}
    ]"#;

// ------------------------------------------ checked citations

/// The caller's lookup, stood in for: only `src/real.rs` exists, and it
/// has ten lines.
fn only_real_rs(path: &str, line: u64) -> bool {
    path == "src/real.rs" && (1..=10).contains(&line)
}

/// The repository, stood in for: `a2770f8e` is its one commit.
fn only_a2770f8e(candidates: &[String]) -> Option<HashSet<String>> {
    Some(candidates.iter().filter(|c| c.as_str() == "a2770f8e").cloned().collect())
}

fn lookup() -> EvidenceLookup<'static> {
    EvidenceLookup { line_exists: &only_real_rs, real_commits: &only_a2770f8e }
}

fn held(msg: &str) -> bool {
    guard_verdict(Some(EVIDENCE_RULEBOOK), msg, "", false, Some(&lookup())).block_reason.is_some()
}

fn blocks(rulebook: &str, msg: &str) -> bool {
    guard_verdict(Some(rulebook), msg, "", false, None).block_reason.is_some()
}
