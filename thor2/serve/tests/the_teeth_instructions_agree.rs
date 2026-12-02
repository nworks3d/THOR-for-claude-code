//! Every place that tells an agent how a rule gets its teeth must describe
//! the same trial: AGENTS.md, the seeded working-contract notes, the
//! Stop hook's teeth question, the fields remember and revise really take,
//! and the receipts THOR's own trial writes.
//!
//! What this pins down: the routine
//! told an agent that a justified `no-literal` tag settles a heavy rule while
//! the Stop hook said it did not; an agent that followed one was held by the
//! other, and the cheapest way out of both was a label. THOR
//! tries every rule when it is written and a reason tag answers nothing, so
//! every text an agent reads must say that, name the three outcomes by the
//! words the trial writes, and name only arguments the door accepts.
//!
//! The evaluation routine
//! says the same: THOR tries the old rules itself, the agent handles only the
//! frozen batch and the frozen A4 list with the call the start note gives, a
//! reason settles nothing, and the report is filed with the THOR tool alone.
//!
//! Reads the repository's own files, the same technique
//! `a_comment_never_claims_what_the_code_does_not_do.rs` uses.

use std::path::{Path, PathBuf};

fn thor2() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("serve/ sits inside thor2/").to_path_buf()
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(thor2().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The text of the evaluation session module: `serve/src/eval_session.rs` and
/// every file directly beside it in `serve/src/eval_session/`, its unit tests
/// included but not the separate `pass_tests` group, joined in path order.
fn read_eval_session() -> String {
    let mut files = vec![thor2().join("serve/src/eval_session.rs")];
    let mut beside: Vec<PathBuf> = std::fs::read_dir(thor2().join("serve/src/eval_session"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "rs") && path.file_stem().is_some_and(|s| s != "pass_tests"))
        .collect();
    beside.sort();
    files.extend(beside);
    files.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n")
}

/// The text of every file of the store module (`model/src/store/`, its tests
/// included), joined in path order.
fn read_store() -> String {
    fn collect(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    collect(&thor2().join("model/src/store"), &mut files);
    files.sort();
    files.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n")
}

/// The text of the serve binary: its root file and every file of its module
/// folder (`serve/src/bin/serve/`, its tests included), joined in path order.
fn read_serve_bin() -> String {
    fn collect(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut files = vec![thor2().join("serve/src/bin/serve.rs")];
    collect(&thor2().join("serve/src/bin/serve"), &mut files);
    files.sort();
    files.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n")
}

/// The text of the trial's code: `serve/src/teeth.rs` and the files beside it in
/// `serve/src/teeth/` (its tests folder left out), joined in path order.
fn read_teeth() -> String {
    let mut files = vec![thor2().join("serve/src/teeth.rs")];
    let mut beside: Vec<PathBuf> = std::fs::read_dir(thor2().join("serve/src/teeth"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "rs"))
        .collect();
    beside.sort();
    files.extend(beside);
    files.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect::<Vec<_>>().join("\n")
}

/// The evaluation routine with one space for every run of whitespace, so a
/// line break in the prose never hides a phrase.
fn routine() -> String {
    read("eval-command.example.md").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// AGENTS.md's part on writing a note, from its teeth paragraph to the
/// answer-guard paragraph.
fn agents_teeth_section() -> String {
    let agents = std::fs::read_to_string(thor2().parent().expect("thor2/ sits in the repository").join("AGENTS.md"))
        .expect("AGENTS.md");
    let start = agents.find("**Every rule is tried the moment you write it.**").expect("AGENTS.md describes the trial");
    let end = start + agents[start..].find("**A rule about what you SAY").expect("the section ends at the answer guard");
    // One space for every run of whitespace, so a line break in the prose
    // never hides a phrase.
    agents[start..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The body of one `pub struct` in a source file, up to its closing brace.
fn struct_body<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source.find(&format!("pub struct {name} {{")).unwrap_or_else(|| panic!("{name} exists"));
    let end = start + source[start..].find("\n}\n").expect("the struct ends");
    &source[start..end]
}

/// The three outcomes AGENTS.md names are the words the trial writes.
#[test]
fn agents_md_names_the_three_outcomes_by_the_words_the_trial_writes() {
    let section = agents_teeth_section();
    let teeth = read_teeth();
    for (outcome, label) in [("**RULE**", "teeth: wired, not proven"), ("**RULE**", "teeth: proven guard"), ("**NOTE**", "teeth: note")] {
        assert!(section.contains(outcome), "AGENTS.md must name the outcome {outcome}");
        assert!(section.contains(&format!("`{label}`")), "AGENTS.md must quote the label '{label}'");
        assert!(teeth.contains(&format!("\"{label}")), "the trial must write the label '{label}' that AGENTS.md quotes");
    }
    assert!(section.contains("**REFUSED**"), "AGENTS.md must say a refusal writes nothing");
    assert!(
        section.contains("\"Hang it: check_kind forbidden, check_literals ['--force']\""),
        "AGENTS.md must quote the hang-it advice in the trial's own form"
    );
    assert!(
        teeth.contains("\"hang it\"") && teeth.contains("capitalise(&hang)"),
        "the trial's refusal must open its advice with 'Hang it'"
    );
    assert!(
        teeth.contains("format!(\"check_kind forbidden, check_literals {}\", list(literals))"),
        "the trial must spell a forbidden tooth the way AGENTS.md quotes it"
    );
}

/// The three arguments AGENTS.md teaches are real fields on both doors, and
/// the retired `trial_check` is on neither: a caller still sending it gets
/// the field list (`deny_unknown_fields`), never a silent pass.
#[test]
fn the_three_arguments_are_real_fields_on_both_doors_and_trial_check_is_gone() {
    let section = agents_teeth_section();
    let mcp = read("mcp/src/args.rs");
    for args in ["RememberArgs", "ReviseArgs"] {
        let body = struct_body(&mcp, args);
        for field in ["legitimate_calls", "may_change", "accept_refusing"] {
            assert!(body.contains(&format!("pub {field}: Vec<String>")), "{args} must take {field}");
        }
        assert!(!body.contains("trial_check"), "{args} must not take the retired trial_check");
        let before = &mcp[..mcp.find(&format!("pub struct {args} {{")).expect("the struct exists")];
        let attrs = &before[before.rfind("\n\n").unwrap_or(0)..];
        assert!(attrs.contains("deny_unknown_fields"), "{args} must name its fields to a caller sending an old one");
    }
    for field in ["legitimate_calls", "may_change", "accept_refusing"] {
        assert!(section.contains(&format!("`{field}: [")), "AGENTS.md must show {field} with an example");
    }
    assert!(!section.contains("trial_check"), "AGENTS.md must not send an agent to trial_check");
}

/// A reason tag answers nothing: AGENTS.md, the seeded note and the
/// evaluation's start note (where the rule upkeep is asked no
/// Stop holds a turn for it any more) all say so, and the start note sends an
/// agent to the trial instead of asking for a quoted call.
#[test]
fn a_reason_tag_answers_nothing_in_every_text_an_agent_reads() {
    let section = agents_teeth_section();
    let seeds = read("ops/src/install/contract_notes.rs");
    let note = read_eval_session();
    let hook = read_serve_bin();
    assert!(section.contains("A `no-literal:` tag answers nothing"), "AGENTS.md must say a reason answers nothing");
    assert!(seeds.contains("A no-literal tag answers nothing."), "the seeded note must say a reason answers nothing");
    assert!(
        note.contains("A tag, a reason or an open point settles nothing"),
        "the evaluation's start note must say a reason settles nothing"
    );
    assert!(
        note.contains("mcp__thor__revise(id: \\\"{id}\\\", <the change its line names>"),
        "and name the write tool's door to the trial"
    );
    assert!(!hook.contains("fn teeth_debt"), "no Stop asks about the rules the trial has not decided any more");
    assert!(!hook.contains("QUOTES the legitimate call"), "nothing may ask for a reason that answers nothing");
    assert!(seeds.contains("Every rule is tried when written."), "the seeded note must say every rule is tried");
}

/// AGENTS.md and the seeded note tell an agent to name a glyph by its code
/// point; the gate really accepts that spelling as naming the glyph.
#[test]
fn a_glyph_named_by_its_code_point_is_named_for_the_gate() {
    let section = agents_teeth_section();
    let seeds = read("ops/src/install/contract_notes.rs");
    assert!(section.contains("`U+2014` in the text for an em dash"), "AGENTS.md must say how to name a glyph");
    assert!(seeds.contains("(U+2014 for a glyph)"), "the seeded note must say how to name a glyph");
    assert!(model::gate::literal_is_named("Never write an em dash (U+2014) into any file.", "\u{2014}"));
    assert!(!model::gate::literal_is_named("Never write an em dash into any file.", "\u{2014}"));
}

/// The routine names the two list sizes in words; the filing gate holds a
/// report to the constants. Changing one without the other fails here.
#[test]
fn the_routine_names_the_list_sizes_the_filing_gate_holds_a_report_to() {
    let words = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
        "fourteen", "fifteen", "sixteen",
    ];
    let routine = routine();
    for (name, size) in [("batch", model::store::EVALUATION_TEETH_BATCH), ("A4 list", model::store::EVALUATION_A4_LIST)] {
        let word = words.get(size).unwrap_or_else(|| panic!("name a {name} of {size} in the routine and extend this list"));
        assert!(routine.contains(&format!("at most {word} rules")), "the routine must say the {name} holds at most {word} rules");
    }
}

/// The routine must spell the skip tag exactly as the filing gate parses it,
/// and say what the gate holds a report to: the judgement list is frozen when
/// the evaluation starts (in the log, never at filing), and a reason settles
/// nothing.
#[test]
fn the_routine_describes_the_judgement_list_and_the_skip_the_gate_accepts() {
    let routine = routine();
    let skip = format!("{}<id>:<reason>", model::store::NOT_JUDGEABLE_TAG_PREFIX);
    assert!(routine.contains(&skip), "the routine must name the skip tag as '{skip}'");
    assert!(routine.contains("frozen when the evaluation started"), "the routine must say the list is frozen at the start");
    assert!(routine.contains("THE EVALUATION STARTS IN THOR'S LOG"), "the routine must say where an evaluation starts");
    assert!(
        routine.contains("A tag, a reason, an open point or a refusal on record settles nothing"),
        "the routine must say a reason settles nothing, in the words the Stop hook uses"
    );
    assert!(!routine.contains("A reason counts only after a real try"), "the old no-literal rule is gone");
    assert!(
        routine.contains(&format!("at least {}", ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"][model::store::NOT_JUDGEABLE_REASON_MIN_CHARS])),
        "the routine must name the minimum reason length the gate holds a skip to"
    );
}

/// The routine names the three arguments the door really takes, and the tool
/// call it gives for a batch rule is the one the start note prints.
#[test]
fn the_routine_names_the_real_arguments_and_the_start_notes_call() {
    let routine = routine();
    let mcp = read("mcp/src/args.rs");
    for field in ["legitimate_calls", "may_change", "accept_refusing"] {
        assert!(routine.contains(&format!("`{field}`")), "the routine must name {field}");
        assert!(struct_body(&mcp, "ReviseArgs").contains(&format!("pub {field}: Vec<String>")), "revise must take {field}");
    }
    assert!(routine.contains("mcp__thor__revise(id: \"<id>\", ...)"), "the routine must give the call a batch rule gets");
    assert!(
        read_eval_session().contains("mcp__thor__revise(id: \\\"{id}\\\", <the change its line names>"),
        "the start note must print that call"
    );
}

/// AGENTS.md describes the evaluation with numbers; each one is the code's own
/// constant, so changing one without the page fails here.
#[test]
fn agents_md_gives_the_numbers_the_evaluation_really_uses() {
    let agents = std::fs::read_to_string(thor2().parent().expect("thor2/ sits in the repository").join("AGENTS.md"))
        .expect("AGENTS.md");
    let page = agents.split_whitespace().collect::<Vec<_>>().join(" ");
    let expected = [
        format!("at most {} that need a fix", model::store::EVALUATION_TEETH_BATCH),
        format!("at most {} that only have to name", model::store::EVALUATION_A4_LIST),
        format!("at least {} minutes of its own work", serve::usefulness::EVAL_OWN_WORK_MINUTES),
        format!("{} sessions or more without a verdict", model::store::JUDGEMENT_DEBT_AFTER),
        format!(
            "the most-served first, a quarter of what could be listed, at least {} and at most {} per evaluation",
            model::store::EVALUATION_JUDGEMENT_LIST_MIN,
            model::store::EVALUATION_JUDGEMENT_LIST_MAX
        ),
        format!("The note lists at most {} such places", model::store::EVALUATION_OUTRANKED_LIST),
        format!("holds {} or fewer", model::item::MAX_ITEMS),
        format!("at least {} characters", model::store::NOT_JUDGEABLE_REASON_MIN_CHARS),
        format!("covers the next {} days", serve::usefulness::EVAL_WEEKLY_DAYS),
        format!("covers the next {} hours", serve::usefulness::EVAL_ROT_RECHECK_HOURS),
        format!("last {} days", serve::usefulness::EVAL_FLOOR_DAYS),
        format!("more than {} of them", model::store::OPEN_POINTS_OWNER_BUDGET),
        format!("for up to {} seconds", serve::eval_session::MACHINE_PASS_BOX_SECS),
    ];
    for phrase in expected {
        assert!(page.contains(&phrase), "AGENTS.md must say '{phrase}'");
    }
    assert!(
        model::store::EVALUATION_IDLE_MINUTES == 30 && page.contains("was active in the last 30 minutes"),
        "AGENTS.md must give how long a running evaluation elsewhere holds a second one off"
    );
}

#[test]
fn neither_sends_an_agent_to_a_bulk_relabel() {
    let refusal = read("model/src/store/filing_report.rs");
    let start = refusal.find("fn check_evaluation_report_filing").expect("the filing gate exists");
    let end = start + refusal[start..].find("\n}\n").expect("the function ends");
    assert!(
        !refusal[start..end].contains("backfill_teeth"),
        "the filing refusal must send a writer to real work, never to a pass that labels in bulk"
    );
}

/// A dispute needs its reason (7 of 11 disputes one pass saved
/// were wrong). Both doors take `because`, and AGENTS.md, the routine and the
/// start note all say that the three arguments need it, with the same length
/// the door enforces.
#[test]
fn the_three_arguments_need_a_because_in_every_text_an_agent_reads() {
    let mcp = read("mcp/src/args.rs");
    for args in ["RememberArgs", "ReviseArgs"] {
        assert!(struct_body(&mcp, args).contains("pub because: Option<String>"), "{args} must take because");
    }
    assert_eq!(model::store::DISPUTE_REASON_MIN_CHARS, 20, "the texts below say twenty");
    let section = agents_teeth_section();
    assert!(section.contains("Every one of the three also needs `because`"), "AGENTS.md must say so");
    assert!(section.contains("at least 20 characters"), "AGENTS.md must name the length the door enforces");
    assert!(section.contains("Try the better path first"), "AGENTS.md must offer the better path first");
    let routine = routine();
    assert!(routine.contains("each one needs `because`") && routine.contains("at least twenty characters"), "the routine must say so");
    assert!(routine.contains("**The disputes to verify**"), "the routine must describe the dispute list");
    let note = read_eval_session();
    for phrase in ["c. DISPUTES TO VERIFY", "WHAT THIS MEANS:", "WHEN AN ITEM IS DONE:", "EXAMPLE:", "WHAT TO DO"] {
        assert!(note.contains(phrase), "the start note must carry '{phrase}'");
    }
}

/// The signals of the field audit (a DEMOTION line, the disputes to
/// verify, the refusal outcomes, THOR's health) are each described in the
/// routine in the words the start note and the machine section really print:
/// the two exits of a demotion with the retest command and the narrowing
/// revise (never a bare revise), the retract that also settles a dispute, the
/// restore of a retracted rule under a new id, the full machine section in the
/// filing reply, and a report revised after its filing. A signal the routine
/// leaves unexplained makes an agent guess.
#[test]
fn the_routine_explains_every_new_evaluation_signal_in_the_words_thor_prints() {
    let routine = routine();
    let note = read_eval_session();
    let model = read_store();
    for (phrase, why) in [
        ("A DEMOTION in the batch", "the demotion bullet"),
        ("`retest --id '<id>' --apply`", "exit (a), the retest command in the pre-approved form"),
        ("`check_kind: \"forbidden\"`", "exit (b), the narrowing revise"),
        ("A bare `mcp__thor__revise(id: \"<id>\")` is NOT an exit", "a bare revise is no exit"),
        ("the owner is not asked", "the agent decides a demotion"),
        ("or when you retract the rule with a reason", "a retract settles a dispute"),
        ("DISPUTES TO VERIFY", "the machine section's frozen dispute lines"),
        ("notes by dispute written in the window", "the window lists are told apart from item c"),
        ("`restored-from:<id>`", "a retracted rule is restored under a new id"),
        ("SIGNALS BEFORE YOU FILE", "section 3 of the start note"),
        ("in full", "the filing reply prints the machine section in full"),
        ("a text revise changes neither", "a revised report still counts"),
    ] {
        assert!(routine.contains(phrase), "the routine must explain {why} (missing '{phrase}')");
    }
    for (phrase, where_) in [
        ("3. SIGNALS BEFORE YOU FILE", &note),
        ("TWO EXITS", &note),
        ("one shorter than {min}", &note),
        ("characters is refused", &note),
        ("Retracting the rule with a reason also settles an item", &note),
        ("DISPUTES TO VERIFY (frozen at the start)", &model),
        ("verified by call 1", &model),
        ("verified by call 2", &model),
        ("probable false blocks, each with the call that was refused and what followed", &model),
    ] {
        assert!(where_.contains(phrase), "the code must print '{phrase}', which the routine describes");
    }
}

/// THE PINNED RE-READ AND THE DYNAMIC CAP: AGENTS.md, the routine,
/// the docs, the start note and the filing refusal all say the same things, with
/// the code's own numbers: at most `EVALUATION_REREAD_LIST` pinned notes, none
/// within `REREAD_MIN_DAYS` days, settled by a useful mark or a rewrite, never
/// by an unpin; and a list of a quarter of the backlog between the two bounds.
#[test]
fn the_texts_describe_the_pinned_reread_and_the_dynamic_cap_with_the_codes_numbers() {
    let squash = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let agents = squash(
        std::fs::read_to_string(thor2().parent().expect("thor2/ sits in the repository").join("AGENTS.md")).expect("AGENTS.md"),
    );
    let docs = squash(
        std::fs::read_to_string(thor2().parent().expect("thor2/ sits in the repository").join("docs/WHAT-THOR-DOES.md"))
            .expect("docs/WHAT-THOR-DOES.md"),
    );
    let routine = routine();
    assert_eq!((model::store::EVALUATION_REREAD_LIST, model::store::REREAD_MIN_DAYS), (3, 30), "the texts below say 3 and 30");
    assert!(
        agents.contains("lists at most 3 pinned notes") && agents.contains("none listed or confirmed in the last 30 days"),
        "AGENTS.md must give the re-read numbers"
    );
    assert!(routine.contains("it lists at most three pinned notes") && routine.contains("in the last 30 days"), "the routine must give them too");
    assert!(docs.contains("at most 3 pinned notes to re-read") && docs.contains("last 30 days"), "docs/WHAT-THOR-DOES.md must too");
    for (name, text, phrase) in [
        ("AGENTS.md", &agents, "an unpin is never asked for or counted"),
        ("the routine", &routine, "do NOT unpin it"),
        ("docs/WHAT-THOR-DOES.md", &docs, "An unpin is never asked for, suggested or counted"),
    ] {
        assert!(text.contains(phrase), "{name} must say a re-read never unpins: '{phrase}'");
    }
    // The start note and the filing refusal name the two calls and refuse the unpin.
    // Rust source spells a long string over several lines with a trailing backslash.
    let note = squash(read_eval_session().replace("\\\n", ""));
    assert!(
        note.contains("1b. PINNED NOTES TO RE-READ") && note.contains("do not unpin it, and do not mark it noise"),
        "the start note must say it"
    );
    let gate = squash(read_store().replace("\\\n", ""));
    assert!(
        gate.contains("it is re-read, never unpinned") && gate.contains("do not unpin it, and do not mark it noise"),
        "the filing refusal must say it"
    );
    // The cap.
    assert_eq!((model::store::EVALUATION_JUDGEMENT_LIST_MIN, model::store::EVALUATION_JUDGEMENT_LIST_MAX), (5, 15));
    assert!(routine.contains("at least 5 and at most 15"), "the routine must give the bounds of the list");
    assert!(docs.contains("at least 5 and at most 15"), "the docs must give the bounds of the list");
    // `mark`'s own description names the place and the pinned refusal.
    let mcp = read("mcp/src/tools_mark.rs");
    assert!(
        mcp.contains("A verdict is about a PLACE") && mcp.contains("a noise mark is refused with nothing written"),
        "mark's description must say it"
    );
}

/// THE OWNER'S RULE FOR UNPINNING: every text that tells an agent
/// about the unpin tool gives the same numbers the gate really uses.
#[test]
fn the_texts_describe_the_unpin_rule_with_the_gates_numbers() {
    use serve::unpin_gate::{BECAUSE_MIN_CHARS, REVISED_DAYS, USEFUL_DAYS};
    assert_eq!((BECAUSE_MIN_CHARS, USEFUL_DAYS, REVISED_DAYS), (20, 90, 30), "the texts below say 20, 90 and 30");
    let squash = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let repo = thor2().parent().expect("thor2/ sits in the repository").to_path_buf();
    let agents = squash(std::fs::read_to_string(repo.join("AGENTS.md")).expect("AGENTS.md"));
    let docs = squash(std::fs::read_to_string(repo.join("docs/WHAT-THOR-DOES.md")).expect("docs"));
    let routine = routine();
    let mcp = squash(read("mcp/src/tools_standing.rs"));
    for (name, text) in [("AGENTS.md", &agents), ("docs/WHAT-THOR-DOES.md", &docs), ("the routine", &routine), ("the unpin tool's description", &mcp)] {
        assert!(text.contains("last 90 days") && text.contains("last 30 days"), "{name} must give the 90 and 30 days");
        assert!(text.contains("at least 20 characters"), "{name} must give the length of the reason");
        assert!(text.contains("whole message"), "{name} must name the owner's own words");
    }
}

/// The routine, the short evaluation line and the filing refusal all name the
/// THOR-CHANGE line, and the routine and the refusal quote the same format and
/// the same example.
#[test]
fn the_routine_and_the_filing_message_quote_the_same_format() {
    let routine = routine();
    let short = read_eval_session();
    let filing = read("model/src/store/filing_report.rs");
    assert!(routine.contains(model::store::THOR_CHANGE_FORMAT), "the routine must quote the format");
    assert!(routine.contains(model::store::THOR_CHANGE_EXAMPLE), "the routine must quote the example the refusal quotes");
    assert!(routine.contains("`THOR-CHANGE: none`"), "the routine must name the line for nothing to change");
    assert!(routine.contains("What would you change about THOR, from what happened in this project?"), "the routine asks the question");
    assert!(short.contains("model::store::THOR_CHANGE_FORMAT"), "the short evaluation line must quote the format");
    assert!(
        filing.contains("{THOR_CHANGE_FORMAT}") && filing.contains("{THOR_CHANGE_EXAMPLE}") && filing.contains("THOR-CHANGE: none"),
        "the filing refusal must quote the format, the example and the line for nothing"
    );
    assert!(
        !routine.contains("name the one missing thing as \"a THOR code change\""),
        "the old way of reporting a THOR code change is replaced by the THOR-CHANGE line"
    );
}
