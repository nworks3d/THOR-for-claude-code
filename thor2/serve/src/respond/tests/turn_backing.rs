//! Tests of a claim backed by a tool call of the turn.

use super::*;

// A claim backed by a tool call of the turn

const CLAIM_RULEBOOK: &str = r#"[
      {"id":"checked-claim-needs-evidence","tier":"block",
       "any_of":["gecontroleerd:","checked:"],
       "none_of":[".sh:","commit ","niet gecheckt","not checked"],
       "none_of_patterns":["commit_sha","path_line"],
       "reminder":"You are claiming something was checked without evidence."}
    ]"#;

fn transcript_with_commands(commands: &[&str]) -> String {
    let mut lines = vec![r#"{"type":"user","message":{"role":"user","content":"Pas het script aan en controleer het."}}"#.to_string()];
    for c in commands {
        lines.push(format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{c}"}}}}]}}}}"#
        ));
    }
    lines.join("\n")
}

/// THE DEFECT: "Gecontroleerd: de syntaxcontrole is geslaagd" after a
/// real `sh -n` in the same turn was held for "no evidence".
#[test]
fn a_claim_backed_by_a_check_run_in_the_same_turn_passes() {
    let claim = "Gecontroleerd: de syntaxcontrole is geslaagd.";
    let bare = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), claim, "", false, None, &[]);
    assert!(bare.block_reason.is_some(), "no tool call, no named command: the claim still needs evidence");
    let commands = turn_commands(&transcript_with_commands(&["sh -n files/deploy.sh && echo SYNTAX_OK"]));
    assert_eq!(commands, vec!["sh -n files/deploy.sh && echo SYNTAX_OK".to_string()]);
    let backed = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), claim, "", false, None, &commands);
    assert!(backed.block_reason.is_none(), "{:?}", backed.block_reason);
    for command in ["node --test", "cargo test --release", "npm test", "git diff --stat", "bash -n x.sh", "python -m py_compile a.py"] {
        let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), claim, "", false, None, &[command.to_string()]);
        assert!(v.block_reason.is_none(), "{command}");
    }
}

#[test]
fn a_tool_call_that_checks_nothing_does_not_back_a_claim() {
    let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), "Gecontroleerd: alles werkt.", "", false, None, &["ls -la".to_string(), "cat a".to_string()]);
    assert!(v.block_reason.is_some());
}

/// Naming a check in the reply proves nothing: only a check command that ran this turn counts.
#[test]
fn an_answer_that_only_names_a_check_command_is_held() {
    for reply in ["Gecontroleerd: `sh -n` gaf geen fout.", "Checked: cargo test passes.", "Gecontroleerd: git diff bekeken."] {
        let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), reply, "", false, None, &[]);
        assert!(v.block_reason.is_some(), "nothing ran, so the claim is held: {reply}");
        let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), reply, "", false, None, &["ls -la".to_string()]);
        assert!(v.block_reason.is_some(), "a command that checks nothing does not help: {reply}");
    }
}

#[test]
fn a_test_command_that_ran_this_turn_backs_the_claim_whatever_it_said() {
    let claim = "Gecontroleerd: de tests zijn gedraaid.";
    for ran in ["cargo test -p serve", "cargo test -p serve 2>&1 | tail -3", "npm test", "pytest -x"] {
        let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), claim, "", false, None, &[ran.to_string()]);
        assert!(v.block_reason.is_none(), "{ran}: {:?}", v.block_reason);
    }
}

#[test]
fn a_git_diff_that_ran_is_a_real_look_and_backs_the_claim() {
    let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), "Gecontroleerd: de wijziging klopt.", "", false, None, &["git diff --stat".to_string()]);
    assert!(v.block_reason.is_none(), "{:?}", v.block_reason);
}

#[test]
fn only_the_current_turns_commands_are_read() {
    let transcript = [
        r#"{"type":"user","message":{"role":"user","content":"eerste vraag"}}"#,
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}]}}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"ok"}]}}"#,
        r#"{"type":"user","message":{"role":"user","content":"tweede vraag"}}"#,
        r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","name":"Read","input":{"file_path":"a"}},{"type":"tool_use","name":"Bash","input":{"command":"ls"}}]}}"#,
    ]
    .join("\n");
    // The earlier turn's `cargo test` is not read; this turn's Read shows as a marker.
    assert_eq!(turn_commands(&transcript), vec!["[tool] Read a".to_string(), "ls".to_string()]);
}

// The turn's own tool calls back a claim, for a rule that opts in
//
// THE FALSE BLOCK (owner): "Zelf nagekeken... ik heb de scripts van de
// admin-pagina zelf gecontroleerd: alle drie in orde. Ingelogd heb ik het niet gezien"
// was held for "no evidence" although the turn had run curl, git and a node check. The
// reminder asked for a path:line, which the owner's short-answer rule forbids. A rule
// with `backed_by_turn_tools` stands aside when the turn looked at something itself.

const BACKED_RULEBOOK: &str = r#"[
      {"id":"checked","tier":"block","backed_by_turn_tools":true,
       "any_of":["gecontroleerd:","nagekeken"],"none_of":["niet gecontroleerd"],
       "reminder":"You are claiming something was checked without evidence."}
    ]"#;

fn transcript_with_tool_calls(calls: &[(&str, &str)]) -> String {
    let mut lines = vec![r#"{"type":"user","message":{"role":"user","content":"Kijk na of de admin werkt."}}"#.to_string()];
    for (name, input) in calls {
        lines.push(format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","name":"{name}","input":{input}}}]}}}}"#
        ));
    }
    lines.join("\n")
}

/// The turn is what follows the owner's LAST prompt: earlier turns, lines that
/// do not parse and a truncated last line do not change it, and a transcript
/// with no prompt at all is one turn from its first line.
#[test]
fn the_turn_is_everything_after_the_last_owner_prompt() {
    let call = |c: &str| format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{c}"}}}}]}}}}"#);
    let prompt = |t: &str| format!(r#"{{"type":"user","message":{{"content":"{t}"}}}}"#);
    let transcript = [call("old"), prompt("one"), call("older"), prompt("two"), "not json".to_string(), call("new"), call("newer")].join("\n");
    assert_eq!(turn_commands(&transcript), vec!["new", "newer"]);
    assert_eq!(turn_commands(&format!("{transcript}\n{{\"type\":\"assistant\",\"mess")), vec!["new", "newer"]);
    assert_eq!(turn_commands(&[call("a"), call("b")].join("\n")), vec!["a", "b"]);
    assert!(turn_commands("").is_empty());
}

#[test]
fn the_turn_lists_the_tools_that_look_and_not_the_ones_that_only_launch_or_write() {
    let transcript = transcript_with_tool_calls(&[
        ("Read", r#"{"file_path":"a.html"}"#),
        ("Grep", r#"{"pattern":"x"}"#),
        ("Agent", r#"{"prompt":"do the work"}"#),
        ("Edit", r#"{"file_path":"a.html"}"#),
        ("mcp__thor__remember", r#"{"id":"x"}"#),
        ("mcp__thor__lookup", r#"{"query":"x"}"#),
        ("mcp__Claude_Browser__get_page_text", r#"{}"#),
        ("WebFetch", r#"{"url":"https://example.com"}"#),
    ]);
    assert_eq!(
        turn_commands(&transcript),
        vec![
            "[tool] Read a.html",
            "[tool] Grep x",
            "[tool] mcp__Claude_Browser__get_page_text",
            "[tool] WebFetch https://example.com"
        ]
    );
}

#[test]
fn a_rule_that_opts_in_is_backed_by_a_read_or_a_command_of_the_same_turn() {
    let claim = "Zelf nagekeken. Ik heb de pagina admin.html zelf gecontroleerd: alle drie in orde.";
    let bare = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &[]);
    assert!(bare.block_reason.is_some(), "no tool call in the turn: the claim stays held");
    for calls in [
        vec![("Read", r#"{"file_path":"server/public/admin.html"}"#)],
        vec![("Grep", r#"{"pattern":"admin"}"#)],
        vec![("Bash", r#"{"command":"curl -s http://dev/admin"}"#)],
        vec![("PowerShell", r#"{"command":"Get-Content admin.html"}"#)],
        vec![("Bash", r#"{"command":"node check.mjs","description":"Syntax check of the admin page"}"#)],
    ] {
        let commands = turn_commands(&transcript_with_tool_calls(&calls));
        let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &commands);
        assert!(v.block_reason.is_none(), "{calls:?}: {:?}", v.block_reason);
    }
}

/// Any look in the turn must not back any claim of checking. A
/// look at something the claim does not name - another file, a listing, a
/// folder - does not.
#[test]
fn a_look_at_something_the_claim_does_not_name_does_not_back_it() {
    let claim = "Zelf nagekeken. Ik heb de pagina admin.html zelf gecontroleerd: alle drie in orde.";
    for calls in [
        vec![("Read", r#"{"file_path":"server/notes.md"}"#)],
        vec![("Grep", r#"{"pattern":"TODO","path":"C:\\Users\\me\\dev\\proj"}"#)],
        vec![("Bash", r#"{"command":"ls -la"}"#)],
        vec![("Bash", r#"{"command":"git -C C:/Users/me/dev/proj status -sb"}"#)],
        vec![("WebFetch", r#"{"url":"https://example.com/pricing"}"#)],
    ] {
        let commands = turn_commands(&transcript_with_tool_calls(&calls));
        assert!(!commands.is_empty(), "fixture sanity, the turn did look: {calls:?}");
        let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &commands);
        assert!(v.block_reason.is_some(), "{calls:?} named nothing of the claim, so the claim stays held");
    }
}

/// The words the rule itself triggers on name nothing, and a file's folders
/// are not its name: only the file, the command words and the address count.
#[test]
fn the_trigger_words_and_the_folders_of_a_path_tie_nothing() {
    let claim = "Gecontroleerd: de pagina is in orde.";
    let commands = turn_commands(&transcript_with_tool_calls(&[("Bash", r#"{"command":"echo gecontroleerd"}"#)]));
    let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &commands);
    assert!(v.block_reason.is_some(), "the word the rule fires on is no tie");
    let claim = "Gecontroleerd: de dev-omgeving draait.";
    let commands = turn_commands(&transcript_with_tool_calls(&[("Read", r#"{"file_path":"C:\\Users\\me\\dev\\proj\\README.md"}"#)]));
    let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &commands);
    assert!(v.block_reason.is_some(), "a folder called dev is not the dev environment");
}

// ------------------------------------------- collect 17c: a quoted mention is no use

const QUOTES_RULEBOOK: &str = r#"[
      {"id":"no-still-to-check","tier":"warn","own_claims_only":true,"quotes_exempt":true,
       "any_of":["nog te controleren"],"none_of":[],"reminder":"Check it now."}
    ]"#;

#[test]
fn a_quoted_mention_of_the_phrase_in_a_first_person_sentence_is_no_use_of_it() {
    let mention = "Dat was precies het soort ding dat ik eerder zou hebben opgeschreven als \"nog te controleren\".";
    let v = guard_verdict_in_turn(Some(QUOTES_RULEBOOK), mention, "", false, None, &[]);
    assert!(v.warn_reason.is_none() && v.block_reason.is_none(), "{:?}", v.warn_reason);
    let code = "Ik noemde het vroeger `nog te controleren`, maar dat doe ik niet meer.";
    let v = guard_verdict_in_turn(Some(QUOTES_RULEBOOK), code, "", false, None, &[]);
    assert!(v.warn_reason.is_none(), "{:?}", v.warn_reason);
    // The phrase used for real, next to a quote, still fires; so does a rule that does not opt in.
    let used = "Het script is nog te controleren. Eerder schreef ik \"nog te controleren\" op.";
    let v = guard_verdict_in_turn(Some(QUOTES_RULEBOOK), used, "", false, None, &[]);
    assert!(v.warn_reason.is_some());
    let plain = QUOTES_RULEBOOK.replace("\"quotes_exempt\":true,", "");
    let v = guard_verdict_in_turn(Some(&plain), mention, "", false, None, &[]);
    assert!(v.warn_reason.is_some(), "without the field a first-person quote is still the agent's own");
}

const FENCED_RULEBOOK: &str = r#"[
      {"id":"word-in-fence","tier":"warn","fenced_only_exempt":true,
       "any_of":["codeword"],"none_of":[],"reminder":"Put the word in a fenced block."}
    ]"#;

#[test]
fn fenced_only_exempt_fires_inline_and_in_inline_code_but_not_alone_in_a_fence() {
    let fires = |reply: &str| guard_verdict_in_turn(Some(FENCED_RULEBOOK), reply, "", false, None, &[]).warn_reason.is_some();
    assert!(fires("Please type codeword to continue."), "inline in a sentence");
    assert!(fires("Please type `codeword` to continue."), "inline code is not a fence");
    assert!(!fires("Please type this:\n```\ncodeword\n```\nThanks."), "alone in a fence");
    assert!(fires("Type codeword.\n```\ncodeword\n```\n"), "in a fence and inline");
}

#[test]
fn launching_an_agent_or_writing_a_note_does_not_back_a_claim() {
    let claim = "Gecontroleerd: alle drie in orde.";
    let transcript = transcript_with_tool_calls(&[
        ("Agent", r#"{"prompt":"check it"}"#),
        ("mcp__thor__remember", r#"{"id":"x"}"#),
        ("Edit", r#"{"file_path":"a"}"#),
    ]);
    let commands = turn_commands(&transcript);
    assert!(commands.is_empty(), "{commands:?}");
    let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), claim, "", false, None, &commands);
    assert!(v.block_reason.is_some(), "a claim relayed from an agent, with nothing looked at, stays held");
}

#[test]
fn a_rule_that_does_not_opt_in_is_not_backed_by_a_read() {
    let v = guard_verdict_in_turn(Some(CLAIM_RULEBOOK), "Gecontroleerd: alles werkt.", "", false, None, &["[tool] Read".to_string()]);
    assert!(v.block_reason.is_some());
}

#[test]
fn an_honest_exit_still_passes_without_any_tool() {
    let v = guard_verdict_in_turn(Some(BACKED_RULEBOOK), "Niet gecontroleerd: ik zag het niet.", "", false, None, &[]);
    assert!(v.block_reason.is_none());
}
