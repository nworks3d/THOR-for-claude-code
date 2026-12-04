//! The numbered first-session questionnaire: everything the install arranges,
//! each item in plain words with its WHY, rendered from ONE catalogue
//! (`ops::questionnaire`) into the lookup item the seeded setup note points at
//! and into the page in AGENTS.md. These tests are that agreement.

mod common;
#[path = "common/sandbox.rs"]
mod sandbox;

use ops::questionnaire::{self, questions, BEGIN_MARKER, END_MARKER};
use sandbox::Sandbox;
use serve::plan::{Detection, Plan};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn agents_md() -> String {
    std::fs::read_to_string(repo_root().join("AGENTS.md")).expect("AGENTS.md")
}

const EVERYTHING_THE_INSTALL_ARRANGES: &[&str] =
    &["plan", "hooks", "git-hooks", "weekly-check", "work-rules", "helper-agents", "bug-reports", "replies", "topic-folders", "backups", "recording", "changelog"];

/// The page a person (or an agent) reads holds exactly what the catalogue
/// renders. Run with THOR_UPDATE_GOLDEN=1 to rewrite the block after editing
/// the catalogue.
#[test]
fn the_page_in_agents_md_is_the_catalogue_rendered() {
    let agents = agents_md();
    let begin = agents.find(BEGIN_MARKER).expect("AGENTS.md lost the questionnaire begin marker");
    let end = agents.find(END_MARKER).expect("AGENTS.md lost the questionnaire end marker") + END_MARKER.len();
    let want = questionnaire::agents_md_block();
    if std::env::var("THOR_UPDATE_GOLDEN").is_ok() {
        let rewritten = format!("{}{}{}", &agents[..begin], want, &agents[end..]);
        std::fs::write(repo_root().join("AGENTS.md"), rewritten).unwrap();
        return;
    }
    assert!(
        agents[begin..end] == want,
        "AGENTS.md is out of date with ops/src/questionnaire.rs: run this test with THOR_UPDATE_GOLDEN=1 to rewrite the block"
    );
}

#[test]
fn every_item_the_install_arranges_is_on_the_list_in_order() {
    let ids: Vec<&str> = questions().iter().map(|q| q.id).collect();
    assert_eq!(ids, EVERYTHING_THE_INSTALL_ARRANGES);
    for (i, q) in questions().iter().enumerate() {
        assert_eq!(q.n, i + 1, "numbered 1.. in order");
    }
}

#[test]
fn each_item_carries_what_why_default_and_how_to_say_no() {
    for q in questions() {
        for (label, text) in [("what", q.what.as_str()), ("why", q.why), ("say_no", q.say_no.as_str())] {
            assert!(text.chars().count() > 12, "item {} ({}) has no {label}", q.n, q.id);
        }
        assert!(!q.default.trim().is_empty(), "item {} ({}) has no default", q.n, q.id);
        assert!(!q.line.trim().is_empty() && !q.line.contains('\n'),"item {} ({}): the line is ONE line", q.n, q.id);
        assert!(!q.why.contains(". "), "item {} ({}): the why is ONE sentence: {}", q.n, q.id, q.why);
        assert!(q.why.ends_with('.'), "item {}: {}", q.n, q.why);
    }
}

#[test]
fn the_text_is_plain_ascii_without_dashes_curly_quotes_or_ellipsis_glyphs() {
    let text = questionnaire::lookup_text(None);
    for c in text.chars() {
        assert!(c.is_ascii(), "non-ASCII character {c:?} in the questionnaire");
    }
}

#[test]
fn the_plan_item_is_recorded_never_asked_and_gives_the_reason_for_each_case() {
    let plan = &questions()[0];
    assert!(plan.why.contains("usage limit") && plan.why.contains("once a week"), "{}", plan.why);
    let max = questionnaire::lookup_text(Some(Detection { plan: Plan::Max, tier_found: true }));
    assert!(max.contains("The settings say: Max, so record max."), "{max}");
    let small = questionnaire::lookup_text(Some(Detection { plan: Plan::Small, tier_found: true }));
    assert!(small.contains("The settings say: Pro or smaller, so record small."), "{small}");
    let missing = questionnaire::lookup_text(Some(Detection { plan: Plan::Small, tier_found: false }));
    assert!(missing.contains("The settings do not say, so record small."), "a missing key is small, never asked: {missing}");
    assert!(max.contains(plan.why) && missing.contains(plan.why), "the reason rides with the item in every case, in the detail");
    assert!(questionnaire::ASSISTANT_RULES.contains("NEVER ask about the plan"));
    for text in [&max, &small, &missing] {
        assert!(!text.contains("Is that right?\" - or") && !text.contains("which is it: Max"), "no plan question is left: {text}");
    }
    // The line the user sees on the full list says what was noticed, never asks.
    let shown = |d| questionnaire::render_list(Some(d)).lines().find(|l| l.starts_with("1. ")).unwrap().to_string();
    assert!(shown(Detection { plan: Plan::Max, tier_found: true }).contains("Max, as Claude's settings say"));
    assert!(shown(Detection { plan: Plan::Small, tier_found: true }).contains("Pro or smaller, as Claude's settings say"));
    assert!(!shown(Detection { plan: Plan::Small, tier_found: false }).contains('?'));
}

/// The first reply is a short welcome, not the numbered list: what the person
/// sees has the three examples and the two questions, and none of the words a
/// beginner cannot place.
#[test]
fn the_welcome_is_short_plain_and_carries_every_point() {
    let w = questionnaire::render_welcome();
    for must in [
        "Your memory helper THOR is set up. From now on I remember what you tell me about your work.",
        "I bring it back by myself when you need it, also in a new conversation next week.",
        "You do not have to learn anything. Just talk to me as you always do.",
        "\"Remember that the contractor is called Jan and comes on Tuesdays.\"",
        "\"What do you know about the kitchen?\"",
        "\"That is no longer right: the tiles now come from another shop.\"",
        "This is what I will set up for you:",
        "1. Once a day, a safety copy of everything I remember, on this computer.",
        "2. I talk to you in <language>.",
        "3. Everything for this work goes in the folder <folder>. That is where we work together.",
        "Shall I set it up like this? Just say \"yes\".",
        "Want something different? Tell me the number and what you want, for example \"2 English\" or \"3 figure it out yourself\".",
        "\"what is switched on?\"",
    ] {
        assert!(w.contains(must), "the welcome lacks '{must}':\n{w}");
    }
    let numbered: Vec<&str> = w.lines().filter(|l| l.len() > 3 && l.as_bytes()[0].is_ascii_digit() && l[1..].starts_with(". ")).collect();
    assert_eq!(numbered.len(), 3, "exactly three numbered proposals:
{w}");
    assert_eq!(w.matches("Shall I set it up like this?").count(), 1, "exactly one question");
    let lowered = w.to_lowercase();
    for banned in ["git", "hook", "plan", "helper assistant", "weekly", "changelog", "index", "repository", "commit"] {
        assert!(!lowered.contains(banned), "the welcome mentions '{banned}':\n{w}");
    }
    assert!(w.is_ascii() && w.chars().count() < 1000, "{} characters", w.chars().count());
    let text = questionnaire::lookup_text(None);
    assert!(text.contains(&w), "the served text carries the welcome exactly");
    let welcome_at = text.find("SAY FIRST").unwrap();
    let list_at = text.find("THE FULL LIST").unwrap();
    assert!(welcome_at < list_at, "the welcome comes before the list, which is shown only on request");
}

/// The first reply must not be held by the reply rules (length, summary first).
#[test]
fn the_welcome_is_not_held_by_the_reply_rules() {
    let rulebook = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../guard-response-rulebook.example.json")).unwrap();
    let reply = questionnaire::render_welcome().replace("<language>", "English").replace("<folder>", "C:/Users/x/Documents/Kitchen");
    let verdict = serve::respond::guard_verdict(Some(&rulebook), &reply, "hello", false, None);
    assert!(verdict.block_reason.is_none(), "{:?}", verdict.block_reason);
}

/// The lines of the full list are for someone who has never seen a terminal.
#[test]
fn the_full_list_lines_hold_no_jargon_a_beginner_cannot_place() {
    for q in questions() {
        let lowered = q.line.to_lowercase();
        for banned in ["hook", "index", "repository", "pretooluse", "tool call", "commit", "agents", "session start"] {
            assert!(!lowered.contains(banned), "item {} line mentions '{banned}': {}", q.n, q.line);
        }
    }
}

#[test]
fn the_assistant_sets_language_by_itself_asks_two_questions_and_hides_the_technical_items() {
    let rules = questionnaire::ASSISTANT_RULES;
    for must in [
        "Proposal 2 (the language)",
        "install --set-language <code> --db <store>",
        "install --set-backup local --db <store>",
        "NEVER mention in the first reply",
        "In a folder that is not a git repository create no CHANGELOG.md and never mention one",
        "ONLY when he asks what is switched on",
        "numbers 1 to 12 are stable",
        "ONE question over three numbered proposals",
        "Apply nothing of proposals 1 to 3 before he answers",
        "a plain \"yes\"",
        "Proposal 3 (the folder)",
        "name <folder> by its real name on this computer",
        "call a session \"a conversation\"",
        "never the home folder, the Documents, Desktop or Downloads folder itself, a drive root, or anything under AppData or Program Files",
        "install --topic --db <store>",
        "figure it out yourself",
        "they never open or pick a folder",
        "mcp__ccd_directory__request_directory",
        "check the working folder",
        "to click the card",
        "Never mention git, topic markers, scopes or registration to the person",
    ] {
        assert!(rules.contains(must), "the assistant rules lack '{must}'");
    }
}

/// The owner found a ten-item list with four parts each overwhelming. What the
/// user sees is now a short intro, one line per item and the way to answer; the
/// Why and the way to say no are kept for the assistant and shown only when the
/// user asks about a number or refuses one.
#[test]
fn the_list_the_user_sees_is_an_intro_of_three_lines_at_most_then_one_line_per_item() {
    let shown = questionnaire::render_list(None);
    assert!(!shown.contains("Why it exists") && !shown.contains("To say no") && !shown.contains("What I chose"), "no four-part items:\n{shown}");
    let lines: Vec<&str> = shown.lines().filter(|l| !l.trim().is_empty()).collect();
    let first_item = lines.iter().position(|l| l.starts_with("1. ")).expect("item 1");
    assert!(first_item <= 3, "the intro is at most 3 lines, it is {first_item}:\n{shown}");
    let items = &lines[first_item..lines.len() - 1];
    assert_eq!(items.len(), questions().len(), "one line per item:\n{shown}");
    for (i, line) in items.iter().enumerate() {
        assert!(line.starts_with(&format!("{}. ", i + 1)), "{line}");
        assert!(line.chars().count() <= 280, "item {} is not short: {} characters", i + 1, line.chars().count());
        assert!(line.contains("Now:") && !line.contains("Default"), "each line says how it is now, in plain words: {line}");
        for sentence in line.split(". ") {
            assert!(sentence.split_whitespace().count() <= 25, "item {} has a long sentence: {sentence}", i + 1);
        }
    }
    let closing = lines.last().unwrap();
    assert!(closing.contains("by number") && closing.contains("defaults"), "the way to answer ends the list: {closing}");
}

#[test]
fn the_why_and_the_way_to_say_no_sit_in_the_appendix_for_the_assistant() {
    let text = questionnaire::lookup_text(None);
    let appendix = &text[text.find("DETAIL PER ITEM").expect("the appendix is there")..];
    assert!(appendix.contains("only when he asks about a number or refuses it"), "{appendix}");
    for q in questions() {
        let at = appendix.find(&format!("\n{}. {}\n", q.n, q.title)).unwrap_or_else(|| panic!("item {} has no detail", q.n));
        let block = &appendix[at..];
        let block = &block[..block.find("\n\n").unwrap_or(block.len())];
        for part in [q.why, q.default] {
            assert!(block.contains(part), "item {} detail lacks '{part}'", q.n);
        }
        assert!(block.contains(&questionnaire::fill(&q.say_no, &questionnaire::Paths::default())), "item {} detail lacks how to say no", q.n);
    }
    let rules = questionnaire::ASSISTANT_RULES.to_lowercase();
    assert!(rules.contains("short list") && rules.contains("only when he asks about a number") && rules.contains("why once"), "{rules}");
}

/// The media gate is something the install switches on, so item 3 names it:
/// the short line says what it is and the default, the detail says why it
/// exists and how to turn off only the gate versus all the git hooks.
#[test]
fn the_git_hooks_item_names_the_media_gate_and_both_ways_to_switch_things_off() {
    let q = questions().into_iter().find(|q| q.id == "git-hooks").unwrap();
    assert!(q.line.contains("video files") && q.line.contains("25 MB") && q.line.ends_with("Now: on."), "{}", q.line);
    assert!(q.line.chars().count() <= 200, "the short line stays short and plain: {}", q.line);
    assert!(q.what.contains("thor.mediagate.maxbytes") && q.what.contains("thor-media-ok"), "{}", q.what);
    assert!(q.what.contains("whole machine or for one repository"), "{}", q.what);
    assert!(q.why.contains("26.7 MB 4K video") && q.why.contains("typed commands"), "{}", q.why);
    assert!(q.why.contains("83 percent"), "the original reason stays: {}", q.why);
    assert!(q.say_no.contains("install --set-git-hooks off --db <store>") && q.say_no.contains("install --set-git-hooks on --db <store>"), "{}", q.say_no);
    assert!(q.say_no.contains("git config --global thor.mediagate.enabled false"), "{}", q.say_no);
    assert!(
        questionnaire::ASSISTANT_RULES.contains("thor.mediagate.enabled false"),
        "the assistant knows how to turn off only the gate"
    );
}

#[test]
fn the_backup_item_tells_the_truth_that_nothing_is_backed_up_until_the_user_answers() {
    let q = questions().into_iter().find(|q| q.id == "backups").unwrap();
    for must in ["NOTHING is backed up until you choose", "a copy on this machine", "a place you name", "none"] {
        assert!(q.line.contains(must), "the one line lacks '{must}': {}", q.line);
    }
    for liar in ["daily copy", "About once a day"] {
        assert!(!q.what.contains(liar) && !q.default.contains(liar), "a fresh install wires no backup, so the item must not say '{liar}'");
    }
    assert!(q.default.contains("nothing is backed up until you answer"), "{}", q.default);
    assert_eq!(q.why, "The memory is a single file, and if the disk dies everything it learned dies with it.");
    assert!(q.what.contains("not against the disk dying"), "the honest limit of a local copy: {}", q.what);
    assert!(q.say_no.contains("--set-backup off"), "{}", q.say_no);
    assert!(questionnaire::ASSISTANT_RULES.contains("--set-backup local"), "the assistant knows the command");
}

#[test]
fn the_recording_item_says_what_is_kept_where_why_and_how_to_switch_it_off() {
    let q = questions().into_iter().find(|q| q.id == "recording").unwrap();
    for must in ["30 days", "this machine", "blanked", "wrongly block"] {
        assert!(q.line.contains(must) || q.what.contains(must), "recording item lacks '{must}': {} / {}", q.line, q.what);
    }
    assert!(q.say_no.contains("--set-recording off") && q.say_no.contains("no data"), "{}", q.say_no);
    assert!(questionnaire::ASSISTANT_RULES.contains("--set-recording on|off"));
}

#[test]
fn the_changelog_item_is_asked_once_per_code_project_with_its_reasons_and_never_blocks() {
    let q = questions().into_iter().find(|q| q.id == "changelog").unwrap();
    // The user's line is a statement of what happens, never a question.
    assert!(!q.line.contains('?'), "item 12 is a statement, not a question: {}", q.line);
    assert!(q.line.contains("a yes or no") && q.line.contains("each code project"), "{}", q.line);
    // First session: proposal 4 of the welcome, accepted by the plain yes, refused by "4 no".
    assert!(q.what.contains("proposal 4 of the welcome") && q.what.contains("\"4 no\""), "{}", q.what);
    let rules_text = questionnaire::ASSISTANT_RULES;
    assert!(rules_text.contains("Proposal 4 (a changelog and version numbers, ONLY when the project this session runs in is a git repository"), "{rules_text}");
    let first = questionnaire::lookup_text(None);
    assert!(
        first.contains("4. I keep a changelog and version numbers for this project, so a fault is found faster and I read less to find it."),
        "the welcome text carries proposal 4"
    );
    assert!(!questionnaire::render_welcome().contains("changelog"), "the plain welcome stays free of it; proposal 4 is added only in a git project");
    assert!(q.what.contains("a fault is found much faster") && q.what.contains("saves effort and cost"), "{}", q.what);
    assert!(q.why.contains("a fault is found much faster") && q.why.contains("saves effort and cost"), "{}", q.why.to_lowercase());
    assert!(q.say_no.contains("install --set-changelog-flow off --db <store>") && q.say_no.contains("never a hard stop"), "{}", q.say_no);
    assert!(q.what.contains("A folder that is not a code project is never asked"), "{}", q.what);
    let rules = questionnaire::ASSISTANT_RULES;
    for must in ["--set-changelog-flow on --db <store>", "--set-changelog-flow off --db <store>", "CHANGELOG.md", "0.1.0", "ask it ONCE", "Never a hard stop"] {
        assert!(rules.contains(must), "the assistant rules lack '{must}'");
    }
}

/// Every command the list tells the assistant to run must exist in the
/// installer, or the list promises something the install cannot do.
#[test]
fn every_install_flag_the_list_names_exists_in_the_installer() {
    let help = Sandbox::new().command(env!("CARGO_BIN_EXE_install")).arg("--help").output().unwrap();
    let help = String::from_utf8_lossy(&help.stdout).to_string();
    let text = questionnaire::lookup_text(None);
    let mut named = 0;
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) {
        if word.starts_with("--set-") {
            named += 1;
            assert!(help.contains(word), "the list names {word}, which the installer does not have");
        }
    }
    assert!(named >= 6, "the list names its commands: {named}");
}

/// A lookup cuts the first-session text after about a third, so every note and
/// page that sends the assistant to it says `get`, and the text itself says so first.
#[test]
fn everything_sends_the_assistant_to_get_the_whole_first_session_text() {
    let rules = questionnaire::lookup_text(None);
    let head: String = rules.chars().take(1200).collect();
    assert!(head.contains("read it whole with the get tool") && head.contains("never with a lookup"), "{head}");
    for note in ops::install::working_contract().into_iter().chain([ops::install::order_earlier_note()]) {
        assert!(!note.text.contains("lookup with key first-session-questions"), "{}: {}", note.id, note.text);
    }
    let agents = agents_md();
    assert!(!agents.contains("`lookup first-session-questions`") && !agents.contains("(`lookup` with that key)"), "AGENTS.md still points at lookup");
}

/// A person who refuses every work rule has one switch for all of them (item 5),
/// and the list says exactly which notes it touches and which it leaves.
#[test]
fn item_five_has_one_switch_for_all_the_work_rules() {
    let q = questionnaire::questions().into_iter().find(|q| q.n == 5).unwrap();
    assert!(q.say_no.contains("install --set-starter-rules off --db <store>"), "{}", q.say_no);
    assert!(q.say_no.contains("install --set-starter-rules on --db <store>"), "{}", q.say_no);
    for id in ops::install::STARTER_HABIT_CONTRACT_NOTES {
        assert!(q.say_no.contains(id), "item 5 must name the habit note {id}");
    }
    assert!(q.say_no.contains("the notes THOR itself needs") && q.say_no.contains("the helper notes"), "{}", q.say_no);
    assert!(questionnaire::ASSISTANT_RULES.contains("install --set-starter-rules off --db <store>"));
    // Every note the switch touches exists, and none of them is a note of another switch.
    for note in ops::install::starter_rule_notes() {
        assert!(!questionnaire::HELPER_MODE_NOTES.contains(&note.id.as_str()) && !questionnaire::HELPER_CONTRACT_NOTES.contains(&note.id.as_str()), "{}", note.id);
    }
}

#[test]
fn helper_agent_mode_is_off_by_default_and_states_the_measurement_the_free_chat_and_the_costs() {
    let q = questions().into_iter().find(|q| q.id == "helper-agents").unwrap();
    assert!(q.line.contains("Now: on") && q.line.contains("helpers off"), "the one line the user sees says it is on and how to stop: {}", q.line);
    assert_eq!(q.default, "On.");
    assert!(q.why.contains("12 to 62 percent cheaper"), "{}", q.why);
    assert!(q.why.contains("chat stays free"), "{}", q.why);
    // The honest side: the reasons somebody may not want it, and when no helper is used.
    for must in [
        "do not see the work happen",
        "cannot steer a helper halfway",
        "fixed context cost",
        "small tasks cost more",
        "knows nothing of the conversation beyond its brief",
        "collide in the same files",
        "extra turn",
        "No helper is used for a question",
    ] {
        assert!(q.what.contains(must), "item 6 lacks '{must}': {}", q.what);
    }
    // The way to switch it on, and back off.
    assert!(q.what.contains("install --set-helpers off --db <store>") && q.what.contains("on in a new memory"), "{}", q.what);
    assert!(q.say_no.contains("install --set-helpers off --db <store>"), "{}", q.say_no);
    assert!(questionnaire::ASSISTANT_RULES.contains("--set-helpers on|off"), "the assistant knows the command");
    // The two notes live outside the pack, and the questionnaire names exactly them.
    let helper_ids: Vec<String> = ops::install::helper_mode_notes().into_iter().map(|n| n.id).collect();
    assert_eq!(helper_ids, questionnaire::HELPER_MODE_NOTES.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    for id in questionnaire::HELPER_MODE_NOTES {
        assert!(q.what.contains(id) && q.say_no.contains(id), "item 6 must name the note {id}");
        assert!(!ops::install::workflow_starter_pack().iter().any(|n| n.id == *id), "{id} is seeded by default again");
    }
}

#[test]
fn the_work_rules_item_lists_every_other_starter_note_and_none_twice() {
    let pack: Vec<String> = ops::install::workflow_starter_pack().into_iter().map(|n| n.id).collect();
    let rules = questionnaire::work_rule_ids();
    assert_eq!(rules, pack, "item 5 lists the whole starter pack, which holds no helper-mode note");
    assert!(rules.iter().all(|id| !questionnaire::HELPER_MODE_NOTES.contains(&id.as_str())));
    let item = questions().into_iter().find(|q| q.id == "work-rules").unwrap();
    for id in &rules {
        assert!(item.say_no.contains(id.as_str()), "{id} cannot be named for removal");
        assert!(item.what.contains(&questionnaire::plain_name(id)), "{id} is missing from the one-line list");
    }
    assert!(item.what.contains(&format!("A set of {} general work habits", rules.len())));
}

#[test]
fn the_bug_report_item_reassures_in_plain_words() {
    let q = questions().into_iter().find(|q| q.id == "bug-reports").unwrap();
    for must in ["exact full text", "nothing is sent without your yes", "saying no costs nothing"] {
        assert!(q.what.contains(must), "the reassurance lacks '{must}': {}", q.what);
    }
    for removed in ["file paths", "project and folder names", "computer and user names", "addresses", "keys and passwords"] {
        assert!(q.what.contains(removed), "it must say plainly that {removed} are removed");
    }
}

#[test]
fn the_reply_item_counts_the_rules_the_shipped_rulebook_really_has() {
    let rulebook = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../guard-response-rulebook.example.json")).unwrap();
    let entries = serde_json::from_str::<serde_json::Value>(&rulebook).unwrap().as_array().unwrap().len();
    let words = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    let q = questions().into_iter().find(|q| q.id == "replies").unwrap();
    assert_eq!(ops::install::response_rulebook_rule_count(), entries);
    assert!(q.what.contains(&format!("holds {} reply rules", words[entries])), "{}", q.what);
    assert!(q.line.contains(&format!("{} reply rules", words[entries])), "{}", q.line);
}

#[test]
fn a_fresh_store_holds_the_list_under_its_key_and_the_setup_note_points_at_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    let claude = dir.path().join("claude.json");
    std::fs::write(&claude, r#"{"oauthAccount":{"organizationRateLimitTier":"default_claude_max_20x"}}"#).unwrap();
    ops::install::ensure_store(&db).unwrap();
    let paths = ops::questionnaire::Paths { db: Some(db.clone()), ..Default::default() };
    let seeded = ops::install::seed_working_contract_at(&db, Some(&claude), &paths).unwrap();
    assert!(seeded.iter().all(|s| s.stored), "refused: {:?}", seeded.iter().filter(|s| !s.stored).collect::<Vec<_>>());

    let store = thor_core::event_store::EventStore::open_read_only(&db).unwrap();
    let item = model::store::show(&store, questionnaire::LOOKUP_ID).expect("the list is in the memory");
    assert_eq!(item.key.as_deref(), Some(questionnaire::LOOKUP_ID), "lookup by key finds it");
    for n in 1..=questions().len() {
        assert!(item.text.contains(&format!("\n{n}. ")), "item {n} missing");
    }
    assert!(item.text.contains("The settings say: Max, so record max."), "the detected plan rides in the list");
    assert!(item.text.contains("FOR THE ASSISTANT"), "and so does what to do with the answers");

    let note = model::store::show(&store, model::store::SETUP_NOTE_ID).unwrap();
    assert!(note.text.contains(questionnaire::LOOKUP_ID), "the setup note must name the key: {}", note.text);
    assert!(note.text.to_lowercase().contains("nothing waits"), "{}", note.text);
    assert!(note.text.chars().count() <= 300, "{} characters", note.text.chars().count());
}

#[test]
fn the_assistant_rules_never_block_and_never_ask_twice() {
    let rules = questionnaire::ASSISTANT_RULES;
    let lowered = rules.to_lowercase();
    for must in ["without waiting", "now", "once", "final word", "never block", "never ask the same question twice", "revise 'owner-setup-answers'"] {
        assert!(lowered.contains(must), "the assistant rules lack '{must}'");
    }
}

fn real_paths() -> questionnaire::Paths {
    questionnaire::Paths {
        installer: Some(PathBuf::from("C:/Users/x/thor2/install.exe")),
        db: Some(PathBuf::from("C:/Users/x/AppData/Local/thor2/thor.db")),
        settings: Some(PathBuf::from("C:/Users/x/.claude/settings.json")),
        tool_server_file: Some(PathBuf::from("C:/Users/x/.claude.json")),
    }
}

/// A blind test (an assistant with ONLY the served text, no AGENTS.md) had to
/// guess the two calls, where the installer lives and which settings file to
/// edit. The lookup now carries them, with the real paths of this install.
#[test]
fn the_lookup_alone_carries_the_two_calls_and_the_real_paths() {
    let text = questionnaire::lookup_text_with(Some(Detection { plan: Plan::Small, tier_found: true }), &real_paths());
    // The two calls, exactly.
    assert!(text.contains("remember(\n  id:   \"owner-setup-answers\",\n  kind: \"report\",\n  text: \"Setup finished with the defaults, nothing asked first. Plan: Pro or smaller"), "{text}");
    assert!(text.contains("retract(id: \"walk-through-the-answer-guard-once\", reason: \"Setup finished: the owner's answers are on record as owner-setup-answers.\")"), "{text}");
    assert!(text.contains("NO project"), "the report takes no project");
    // The real paths, quoted, in their own section and where the commands use them.
    let paths = &text[text.find("PATHS ON THIS MACHINE").expect("a paths section")..];
    for want in [
        "\"C:/Users/x/thor2/install.exe\"",
        "\"C:/Users/x/AppData/Local/thor2/thor.db\"",
        "\"C:/Users/x/.claude/settings.json\"",
        "\"C:/Users/x/.claude.json\"",
    ] {
        assert!(paths.contains(want), "the paths section lacks {want}");
    }
    assert!(text.contains("install --set-helpers on --db \"C:/Users/x/AppData/Local/thor2/thor.db\""), "<store> is filled in: {text}");
    assert!(!text.contains("<store>"), "no placeholder is left when the store is known");
    // The tool server stays when connections go off.
    let hooks_item = &text[text.find("\n2. The connections to Claude Code").unwrap()..];
    let hooks_item = &hooks_item[..hooks_item.find("\n\n").unwrap()];
    assert!(hooks_item.contains("only THOR's four hook entries") && hooks_item.contains("from \"C:/Users/x/.claude/settings.json\""), "{hooks_item}");
    assert!(hooks_item.contains("tool server in \"C:/Users/x/.claude.json\" stays"), "{hooks_item}");
    assert!(hooks_item.contains("after you restart Claude Code"), "{hooks_item}");
    assert!(text.contains("SAY FIRST") && text.contains("THREE MORE FACTS") && text.contains("Lanes.") && text.contains("Project names.") && text.contains("theirs to correct"), "{text}");
}

#[test]
fn without_known_paths_the_text_describes_each_one_instead_of_leaving_a_hole() {
    let text = questionnaire::lookup_text(None);
    let paths = &text[text.find("PATHS ON THIS MACHINE").unwrap()..];
    assert!(paths.contains("install program in the thor2 folder") && paths.contains("~/.claude/settings.json") && paths.contains("~/.claude.json"), "{paths}");
    assert!(!text.contains("<as detected>"), "no placeholder is left in the page for any user");
    assert!(text.contains("Plan: the one the installer recorded from Claude Code's settings"), "the page for any user says where the plan was recorded");
}

#[test]
fn an_unknown_anchor_is_stored_pinned_and_offered_once() {
    let rules = questionnaire::ASSISTANT_RULES;
    assert!(rules.contains("whose anchor you do not know") && rules.contains("never invent a hostname"), "{rules}");
    assert!(rules.contains("bound to its project") && rules.contains("Never pin it yourself") && rules.contains("offer once"), "{rules}");
    assert!(rules.contains("revise that note with the target"), "{rules}");
}

#[test]
fn the_seeded_store_carries_the_installs_real_paths_and_the_setup_note_names_the_one_place_to_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ops::install::ensure_store(&db).unwrap();
    let paths = real_paths();
    let seeded = ops::install::seed_working_contract_at(&db, None, &paths).unwrap();
    assert!(seeded.iter().all(|s| s.stored), "refused: {:?}", seeded.iter().filter(|s| !s.stored).collect::<Vec<_>>());
    let store = thor_core::event_store::EventStore::open_read_only(&db).unwrap();
    let item = model::store::show(&store, questionnaire::LOOKUP_ID).unwrap();
    assert!(item.text.contains("\"C:/Users/x/thor2/install.exe\"") && item.text.contains("\"C:/Users/x/.claude/settings.json\""), "{}", item.text);
    let note = model::store::show(&store, model::store::SETUP_NOTE_ID).unwrap();
    assert!(note.text.contains("`get first-session-questions`") && note.text.contains("one place to read"), "{}", note.text);
}

/// Blind test Pro and any plan below Max are "small", Max is "max",
/// and a plan the settings do not name is small until the user says otherwise.
#[test]
fn the_plan_item_says_plainly_what_counts_as_small_and_what_is_the_default() {
    let plan = &questions()[0];
    assert!(plan.what.contains("Pro and any plan below Max count as \"small\" (install --set-plan small)"), "{}", plan.what);
    assert!(plan.what.contains("Max counts as \"max\" (install --set-plan max)"), "{}", plan.what);
    assert!(plan.default.contains("small") && plan.default.contains("until you say otherwise"), "{}", plan.default);
    let rules = questionnaire::ASSISTANT_RULES;
    assert!(rules.contains("Pro and any plan below Max count as small, and Max counts as max"), "{rules}");
    assert!(rules.contains("a plan the settings did not name is small"), "{rules}");
    assert!(rules.contains("install --set-plan max|small"), "{rules}");
}

/// Blind test after item 2 goes off, the way back on was nowhere.
#[test]
fn the_assistant_rules_say_how_to_put_the_connections_back_on() {
    let text = questionnaire::lookup_text_with(None, &real_paths());
    let off = "2 install --set-connections off --db \"C:/Users/x/AppData/Local/thor2/thor.db\"";
    assert!(text.contains(off), "{text}");
    let on = "to switch them back on: install --set-connections on --db \"C:/Users/x/AppData/Local/thor2/thor.db\"";
    assert!(text.contains(on), "{text}");
    let rules = questionnaire::ASSISTANT_RULES;
    assert!(rules.contains("never edit the settings file by hand") && rules.contains("a restart of Claude Code is needed again"), "{rules}");
    // It sits beside the "no" instruction for item 2.
    let at_no = rules.find("2 install --set-connections off").unwrap();
    let at_on = rules.find("to switch them back on").unwrap();
    assert!(at_on > at_no && at_on - at_no < 700, "the way back on is beside the way off");
}

/// Items 4 and 7 run through the connections of item 2.
#[test]
fn the_weekly_check_and_the_bug_offers_say_they_depend_on_the_connections() {
    for id in ["weekly-check", "bug-reports"] {
        let q = questions().into_iter().find(|q| q.id == id).unwrap();
        assert!(q.what.contains("runs through the connections of item 2, so it only happens while those are on"), "{id}: {}", q.what);
    }
}

/// The 12-item list is what the first reply MUST show. Its length is far over
/// the length rule's 1000 characters and the user did not ask for an overview,
/// so the reply is recognised by shape and the style rules stand aside - in
/// the shipped rulebook, with a translated list too - while an ordinary long
/// reply is still held.
mod first_reply_is_not_held {
    use super::*;
    use serve::respond;

    fn rulebook() -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../guard-response-rulebook.example.json")).unwrap()
    }

    /// Whether the length rule fires on the reply: it holds the turn, or (the shipped rule) is
    /// said once at the next prompt. Either way the rule counted the reply as too long.
    fn held(reply: &str, prompt: &str) -> bool {
        let verdict = respond::guard_verdict(Some(&rulebook()), reply, prompt, false, None);
        verdict.block_reason.is_some() || verdict.next_prompt_reason.is_some()
    }

    fn first_reply(list: &str) -> String {
        format!(
            "This remembers what you tell me about your work, so you never have to repeat it. It brings the right thing back at the right moment.\n\n{list}\nHelper agents are off until you say \"helpers on\". Nothing is backed up yet: say \"backup local\" to start."
        )
    }

    #[test]
    fn the_real_list_is_far_over_the_length_rule_and_is_recognised() {
        let reply = first_reply(&questionnaire::render_list(None));
        assert!(reply.chars().count() > 2000, "the list is long: {}", reply.chars().count());
        assert!(respond::is_setup_list_reply(&respond::haystack(&reply)));
        assert!(!held(&reply, "hallo"), "the very first reply must not be held");
    }

    #[test]
    fn a_list_in_another_language_is_recognised_too() {
        let mut list = String::new();
        for q in questions() {
            // Translated prose, but the command and the file name stay as they are.
            let line = match q.id {
                "weekly-check" => "Wekelijkse controle: ongeveer eens per week ruimt THOR het geheugen op (je kunt ook /thor-eval typen). Standaard: aan.".to_string(),
                "changelog" => "Changelog: als dit project er geen heeft maak ik CHANGELOG.md aan. Standaard: ja, als het project er geen heeft.".to_string(),
                _ => format!("Onderdeel {} dat THOR voor je heeft geregeld, in gewone woorden, zodat er niets stilletjes gebeurt. Standaard: aan.", q.id),
            };
            list.push_str(&format!("{}. {}\n", q.n, line));
        }
        let reply = first_reply(&list);
        assert!(reply.chars().count() > 1000);
        assert!(respond::is_setup_list_reply(&respond::haystack(&reply)));
        assert!(!held(&reply, "hallo"));
    }

    #[test]
    fn a_plain_long_reply_in_a_later_turn_is_still_held() {
        let reply = "The build ran and the change is in. ".repeat(42);
        assert!(reply.chars().count() > 1400 && reply.chars().count() < 1700);
        assert!(!respond::is_setup_list_reply(&respond::haystack(&reply)));
        assert!(held(&reply, "did it work?"));
    }

    #[test]
    fn mentioning_the_command_and_the_file_without_the_list_does_not_exempt() {
        let reply = format!("You can type /thor-eval any time, and CHANGELOG.md is kept. {}", "More words about it. ".repeat(70));
        assert!(!respond::is_setup_list_reply(&respond::haystack(&reply)));
        assert!(held(&reply, "did it work?"));
    }

    #[test]
    fn the_list_inside_an_essay_is_not_the_list_reply() {
        let reply = first_reply(&questionnaire::render_list(None)) + &"Extra prose that goes on. ".repeat(200);
        assert!(reply.chars().count() > respond::SETUP_LIST_MAX_CHARS);
        assert!(!respond::is_setup_list_reply(&respond::haystack(&reply)));
    }
}

/// A missing THOR program (an antivirus quarantine) is the assistant's to
/// explain and to OFFER a Defender exclusion for - consented, never unasked.
/// It is an assistant rule, not a new item on the user's numbered list.
#[test]
fn the_assistant_rules_carry_the_consented_defender_exclusion_and_the_list_stays_twelve() {
    let rules = questionnaire::ASSISTANT_RULES;
    for must in [
        "THOR program is missing",
        "OFFER, once and never unasked",
        "Defender stops scanning every file in that folder",
        "one administrator prompt",
        "saying no is fine",
        "Only after his clear yes",
        "Start-Process powershell -Verb RunAs -WindowStyle Hidden",
        "Add-MpPreference -ExclusionPath",
        "(Get-MpPreference).ExclusionPath",
        "Never change any other Windows security setting",
    ] {
        assert!(rules.contains(must), "the assistant rules lost '{must}'");
    }
    assert_eq!(questions().len(), 12, "the exclusion is an assistant rule, not a thirteenth item");
    assert!(!questionnaire::render_list(None).contains("Add-MpPreference"), "the short list the user sees stays clean");
}

/// Off-topic work gets its own session: a short pinned note in the starter
/// pack, and the desktop-app tools that do it named in the assistant rules.
#[test]
fn off_topic_work_gets_its_own_session_by_a_short_pinned_note_and_named_tools() {
    let note = ops::install::workflow_starter_pack()
        .into_iter()
        .find(|n| n.id == ops::install::OFF_TOPIC_NOTE_ID)
        .expect("the starter pack carries the off-topic note");
    assert_eq!(note.kind, model::item::Kind::Orientation);
    assert_eq!(note.bindings, vec![model::item::Binding::Always], "pinned");
    assert!(note.falsifier.is_some() && note.text.is_ascii() && note.text.chars().count() < 300, "{}", note.text.chars().count());
    for must in ["does not fit this conversation's work or folder", "one sentence", "install --topic", "move and rename this one", "Documents folder (real local name)", "They type nothing"] {
        assert!(note.text.contains(must), "the note lacks '{must}': {}", note.text);
    }
    let rules = questionnaire::ASSISTANT_RULES;
    for must in [
        "mcp__ccd_directory__change_directory",
        "mcp__ccd_session_mgmt__set_session_title",
        "mcp__ccd_session__spawn_task",
        "otherwise give plain click steps",
    ] {
        // The rules say it as "When you do not have these tools, give plain click steps".
        let ok = rules.contains(must) || (must.starts_with("otherwise") && rules.contains("When you do not have these tools, give plain click steps"));
        assert!(ok, "the assistant rules lack '{must}'");
    }
    assert!(!note.text.contains("mcp__"), "the tool names stay out of the short note");
}

/// When THOR holds or refuses, the assistant tells the person in plain words.
#[test]
fn the_assistant_rules_say_how_to_tell_the_person_about_a_hold_or_refusal() {
    let rules = questionnaire::ASSISTANT_RULES;
    assert!(rules.contains("When THOR holds or refuses") && rules.contains("one short plain sentence") && rules.contains("nothing is needed from them"));
}
