//! Work that belongs elsewhere gets its own session, prepared by the assistant.
//!
//! Two plain lines THOR hands the assistant, never the person:
//!
//! - `named_in_prompt` / `prompt_note`: the person's prompt names ANOTHER
//!   project or topic folder THOR knows (case, spaces and hyphens ignored, the
//!   same name resolution `model::checkout::same_project_name` uses), and that
//!   project has a registered folder. The assistant is told to propose
//!   continuing in a session there.
//! - `no_project_line`: a session opened in a folder that belongs to no project
//!   is told to propose a folder for this work and to move the session there.
//!
//! WHY WORDS, NOT SUBSTRINGS. The prompt is cut into words and a project only
//! matches when whole consecutive words (up to five) spell its name; a project
//! called `shop` would otherwise fire on "workshop". Names shorter than four
//! letters never match, for the same reason. Both lines only ever add text to
//! what the assistant reads: they never block anything and fail silent.
//!
//! NEVER ON AN ORDINARY WORD. A project called `Reizen` or `Budget` is also
//! an everyday word, and the line must not fire on every prompt that uses it. A project of
//! one plain word is named only by that word spelled exactly as the project
//! spells it, capital letter included (`PromptWords::names`); names of several
//! words, or with a digit, still match in any case. And the line is meant ONCE per
//! session per project (`once_key`), the way `folderless_line` already is.

use std::path::PathBuf;
use thor_core::event_store::EventStore;

/// Another project named in a prompt, with the folder it is kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherProject {
    pub project: String,
    pub folder: PathBuf,
}

/// A name with case, spaces, hyphens and underscores folded away.
fn fold(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').flat_map(char::to_lowercase).collect()
}

/// The longest run of consecutive prompt words a project name can span.
const MAX_NAME_WORDS: usize = 5;

/// The words of one prompt, in the two forms a project name is looked for in.
struct PromptWords {
    /// The words as typed (case kept).
    raw: Vec<String>,
    /// Every run of up to `MAX_NAME_WORDS` consecutive words, folded and joined.
    spans: Vec<String>,
}

impl PromptWords {
    fn of(prompt: &str) -> Self {
        let raw: Vec<String> = prompt.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
        let words: Vec<String> = raw.iter().map(|w| fold(w)).collect();
        let mut spans: Vec<String> = Vec::new();
        for start in 0..words.len() {
            let mut joined = String::new();
            for word in words.iter().skip(start).take(MAX_NAME_WORDS) {
                joined.push_str(word);
                spans.push(joined.clone());
            }
        }
        PromptWords { raw, spans }
    }

    /// Whether the prompt NAMES the project `name`.
    ///
    /// A name of several words ("Kitchen renovation"), or with a digit or a
    /// hyphen, is distinctive: the same words in any case name it. A name of ONE
    /// plain word ("Reizen", "Garden", "Budget") is an ordinary word as well, and
    /// "ik wil reizen naar Spanje" is not about the folder called Reizen. Such
    /// a name is named only when the prompt spells it exactly as the project
    /// does AND the project's own spelling has a capital letter: the way a
    /// subject is written when it is meant, not the way a verb is typed. A
    /// one-word name all in lower case is never matched this way: THOR has no
    /// dictionary to tell it from the word it also is, and a missed line costs
    /// less than a wrong one.
    fn names(&self, name: &str) -> bool {
        let key = fold(name);
        if key.chars().count() < 4 {
            return false;
        }
        let name_words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if let [word] = name_words.as_slice() {
            if word.chars().all(char::is_alphabetic) {
                return word.chars().any(char::is_uppercase) && self.raw.iter().any(|w| w == word);
            }
        }
        self.spans.contains(&key)
    }
}

/// The key under which the line about `other` is said once per session: the same
/// project in another spelling (case, spaces, hyphens) is the same key. The caller
/// that hands the line to the assistant says it only the first time per session.
pub fn once_key(other: &OtherProject) -> String {
    format!("other-project:{}", model::checkout::project_match_key(&other.project))
}

/// A known project (not this session's own) that the prompt names, whose
/// registered folder still exists. `None` when there is none. See
/// `PromptWords::names` for what "names" means.
pub fn named_in_prompt(store: &EventStore, prompt: &str, session_project: Option<&str>) -> Option<OtherProject> {
    let words = PromptWords::of(prompt);
    if words.raw.is_empty() {
        return None;
    }
    let mut best: Option<OtherProject> = None;
    for (name, _) in crate::project::scopes_of(store) {
        let key = fold(&name);
        if !words.names(&name) {
            continue;
        }
        if session_project.is_some_and(|own| model::checkout::same_project_name(own, &name)) {
            continue;
        }
        let Ok(folder) = model::checkout::registered_checkout(store, Some(&name)) else { continue };
        // The longest name wins: "kitchen renovation" over "kitchen".
        if best.as_ref().is_none_or(|b| fold(&b.project).chars().count() < key.chars().count()) {
            best = Some(OtherProject { project: name, folder });
        }
    }
    best
}

/// The one plain line for the assistant about such a prompt.
pub fn prompt_note(other: &OtherProject) -> String {
    format!(
        "[THOR] This message is about {}, which has its own folder: {}. It is not what this session works on. Say so in one plain sentence and propose continuing in a session in that folder; prepare it so the person only clicks, and let them type nothing.",
        other.project,
        other.folder.display()
    )
}

/// Is `item` a rule or note of `project` whose only binding is the project itself (a
/// target of kind project naming it)? This is how a subject's folder brings its notes
/// without pinning them: they come up at the prompts of that project that share a word
/// with them (`narrow_to_prompt`).
pub fn is_project_bound(item: &model::item::Item, project: &str) -> bool {
    use model::item::{Binding, TargetKind};
    item.kind.can_fire()
        && item.project.as_deref().is_some_and(|p| model::checkout::same_project_name(p, project))
        && !item.bindings.is_empty()
        && item.bindings.iter().all(|b| {
            matches!(b, Binding::Target { kind: TargetKind::Project, value } if model::checkout::same_project_name(value, project))
        })
}

/// The plain sentence a `remember` or `revise` reply carries when a note's only binding is
/// its project and the project is a code project (its registered folder is a git
/// repository): there that binding is read only when a message names the project, so the
/// note rarely comes back by itself. `None` for any other note, and for a topic folder,
/// where the project binding is the way a note comes back.
pub fn project_only_note(store: &thor_core::event_store::EventStore, item: &model::item::Item) -> Option<String> {
    let project = item.project.as_deref()?;
    if !is_project_bound(item, project) {
        return None;
    }
    let root = model::store::project_root_for(store, Some(project))?;
    if is_topic_folder(&root) || crate::project::git_root(&root).is_none() {
        return None;
    }
    Some(format!(
        "this note is bound only to the project '{project}', and in a code project that binding is read only when a message names the project, so the note will rarely come back by itself. Bind it to the file, command or moment it is about (for example the README or the file it concerns, or the moment commit or push); it then arrives right before that step."
    ))
}

/// Is the folder a session runs in a topic folder (a plain folder with its own marker, no git
/// repository)? The project binding is read at a prompt only in topic folders: in a big code
/// project most prompts share a word with at least one bound rule or note, so reading it there
/// would hand over notes at almost every prompt.
pub fn is_topic_folder(cwd: &std::path::Path) -> bool {
    model::checkout::plain_root(cwd).is_some()
}

/// The project-bound notes of `project` that this prompt reaches: a candidate stays only when
/// the prompt shares at least one distinctive word with it (`lookup::shares_a_word`), and when
/// one stays the project target is added to `input`, so the ordinary ranking shows it (four at
/// most, once per conversation like every other note). When the prompt already typed the
/// project's name, `resolve` has added that target itself and nothing is narrowed.
pub fn narrow_to_prompt(
    candidates: Vec<crate::live::LiveItem>,
    project: &str,
    prompt: &str,
    input: &mut crate::input::ServeInput,
) -> Vec<crate::live::LiveItem> {
    use model::item::{Binding, TargetKind};
    let named = input.targets.iter().any(|(kind, value)| *kind == TargetKind::Project && model::checkout::same_project_name(value, project));
    if named || !candidates.iter().any(|c| is_project_bound(&c.item, project)) {
        return candidates;
    }
    let words = crate::lookup::distinctive_words(prompt);
    let mut kept = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if is_project_bound(&candidate.item, project) {
            if !crate::lookup::shares_a_word(&candidate.item, &words) {
                continue;
            }
            for binding in &candidate.item.bindings {
                if let Binding::Target { kind: TargetKind::Project, value } = binding {
                    let entry = (TargetKind::Project, value.clone());
                    if !input.targets.contains(&entry) {
                        input.targets.push(entry);
                    }
                }
            }
        }
        kept.push(candidate);
    }
    kept
}

/// A project that holds live rules or notes but has no registered folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folderless {
    pub project: String,
    pub notes: usize,
}

/// Every project with at least one live rule or note (a kind that can fire) and no
/// registered folder that still resolves to it, most notes first, then by name.
/// The spellings of one name (case, spaces, hyphens) are counted as one project.
pub fn folderless_projects(store: &EventStore) -> anyhow::Result<Vec<Folderless>> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for live in crate::live::live_items(store)? {
        let (true, Some(project)) = (live.item.kind.can_fire(), live.item.project.as_deref()) else { continue };
        match counts.iter_mut().find(|(name, _)| model::checkout::same_project_name(name, project)) {
            Some((_, n)) => *n += 1,
            None => counts.push((project.to_string(), 1)),
        }
    }
    let mut out: Vec<Folderless> = counts
        .into_iter()
        .filter(|(name, _)| model::checkout::registered_checkout(store, Some(name)).is_err())
        .map(|(project, notes)| Folderless { project, notes })
        .collect();
    out.sort_by(|a, b| b.notes.cmp(&a.notes).then_with(|| a.project.cmp(&b.project)));
    Ok(out)
}

/// The folderless project the prompt names (the same whole-word matching as
/// `named_in_prompt`; never this session's own project; the longest name wins).
pub fn folderless_named_in_prompt(store: &EventStore, prompt: &str, session_project: Option<&str>) -> Option<Folderless> {
    let spans = PromptWords::of(prompt).spans;
    // Most prompts name no subject at all. Counting the notes of every subject reads every
    // note of the memory, so that is done only when the prompt holds the name of a known one
    // (the kept names, `project::scopes_of`): every subject with notes is among them. Unlike
    // `named_in_prompt`, a one-word name counts in any case: a subject that has notes and no
    // folder is only offered a folder, which costs one sentence if it was a plain word.
    let names_a_subject = crate::project::scopes_of(store).iter().any(|(name, _)| {
        let key = fold(name);
        key.chars().count() >= 4 && spans.contains(&key)
    });
    if !names_a_subject {
        return None;
    }
    // An unreadable memory names no subject here: the prompt's own read of the memory
    // (`serve_prompt`) is what says so.
    folderless_projects(store)
        .ok()?
        .into_iter()
        .filter(|f| {
            let key = fold(&f.project);
            key.chars().count() >= 4
                && spans.contains(&key)
                && !session_project.is_some_and(|own| model::checkout::same_project_name(own, &f.project))
        })
        .max_by_key(|f| fold(&f.project).chars().count())
}

/// The one plain line for the assistant about a subject that has notes and no folder.
pub fn folderless_line(project: &str, notes: usize) -> String {
    let (count, verb) = match notes {
        1 => ("1 note".to_string(), "it never comes up by itself"),
        n => (format!("{n} notes"), "they never come up by themselves"),
    };
    format!(
        "[THOR] '{project}' has {count} but no folder of its own, so {verb}. Tell the person so in one plain sentence and offer to give it a folder; they only answer yes or no. On yes: make a folder named '{project}' inside the person's Documents folder and run the installer with --topic from inside it."
    )
}

#[cfg(test)]
mod prompt_name_tests {
    use super::*;

    fn names(prompt: &str, project: &str) -> bool {
        PromptWords::of(prompt).names(project)
    }

    /// A project named like an ordinary word is not named by that word.
    #[test]
    fn a_project_named_like_an_ordinary_word_is_not_named_by_the_ordinary_word() {
        // "reizen" is the Dutch verb to travel; the project is the folder Reizen.
        assert!(!names("ik wil volgend jaar reizen naar Spanje", "Reizen"));
        assert!(!names("what is a good budget for the shed?", "Budget"));
        assert!(!names("please water the garden", "Garden"));
        // Typed the way the project is spelled, it is named.
        assert!(names("wat staat er in Reizen?", "Reizen"));
        assert!(names("open Budget again", "Budget"));
        // A one-word name all in lower case cannot be told from the word: never matched.
        assert!(!names("water the garden", "garden"));
    }

    #[test]
    fn a_name_of_several_words_or_with_a_digit_still_matches_in_any_case() {
        assert!(names("what did we decide about the Kitchen renovation budget?", "Kitchen-renovation"));
        assert!(names("Open KITCHEN-RENOVATION again", "Kitchen-renovation"));
        assert!(names("run thor2 again", "thor2"));
        assert!(names("check the demo shop tomorrow", "demo-shop"));
    }

    #[test]
    fn a_short_name_or_a_word_that_only_contains_the_name_never_matches() {
        assert!(!names("my Cv is old", "Cv"));
        assert!(!names("the Workshop is cold", "Shop"));
        assert!(!names("", "Reizen"));
    }

    #[test]
    fn the_line_is_keyed_by_the_project_not_by_its_spelling() {
        let at = |project: &str| once_key(&OtherProject { project: project.to_string(), folder: PathBuf::from("x") });
        assert_eq!(at("Kitchen-renovation"), at("kitchen renovation"));
        assert_ne!(at("Kitchen-renovation"), at("Garden"));
    }
}

#[cfg(test)]
mod folderless_line_tests {
    use super::folderless_line;

    #[test]
    fn the_line_agrees_with_its_count_and_names_where_the_folder_goes() {
        let one = folderless_line("Tuinhuis", 1);
        assert!(one.contains("has 1 note but") && one.contains("it never comes up by itself"), "{one}");
        let many = folderless_line("Tuinhuis", 3);
        assert!(many.contains("has 3 notes but") && many.contains("they never come up by themselves"), "{many}");
        for line in [one, many] {
            assert!(line.contains("make a folder named 'Tuinhuis' inside the person's Documents folder"), "{line}");
            assert!(!line.contains("it never comes up by themselves"), "{line}");
        }
    }
}

#[cfg(test)]
mod project_notice_tests {
    use super::*;
    use crate::input::ServeInput;
    use crate::live::LiveItem;
    use model::item::{Binding, Item, Kind, TargetKind};

    /// An orientation of `project` whose only binding is the project itself.
    fn project_note(id: &str, project: &str, text: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Orientation,
            text: text.to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Project, value: project.to_string() }],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the note turns out to be wrong".to_string()),
            check: None,
        }
    }

    struct Fx {
        dir: tempfile::TempDir,
        store: EventStore,
        notes: usize,
    }

    impl Fx {
        fn new() -> Fx {
            let dir = tempfile::tempdir().unwrap();
            let store = EventStore::new(&dir.path().join("thor.db")).unwrap();
            Fx { dir, store, notes: 0 }
        }

        /// A code project (a git checkout) with its folder registered and one project-bound note.
        fn code_project(&mut self, project: &str, text: &str) -> (PathBuf, Item) {
            let folder = crate::test_fixtures::committed_checkout(&self.dir.path().join(project), project, &[("README.md", "x\n")], true);
            crate::test_fixtures::register_raw(&mut self.store, project, "installer", &folder.to_string_lossy(), "2026-09-28T10:00:00Z");
            (folder, self.note(project, text))
        }

        /// A subject folder (a marker, no git) registered for `project`.
        fn topic_project(&mut self, project: &str, text: &str) -> (PathBuf, Item) {
            let folder = self.dir.path().join(project);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(crate::project::MARKER_FILE_NAME), format!("{project}\n")).unwrap();
            crate::test_fixtures::register_raw(&mut self.store, project, "installer", &folder.to_string_lossy(), "2026-09-28T10:00:00Z");
            (folder, self.note(project, text))
        }

        fn note(&mut self, project: &str, text: &str) -> Item {
            let id = if self.notes == 0 { format!("{}-note", project.to_lowercase()) } else { format!("{}-note-{}", project.to_lowercase(), self.notes) };
            self.notes += 1;
            let item = project_note(&id, project, text);
            model::store::declare(&mut self.store, "s", "l", "a", &item).unwrap();
            item
        }
    }

    #[test]
    fn a_known_project_named_in_a_prompt_is_found_with_its_folder_unless_it_is_the_sessions_own() {
        let mut fx = Fx::new();
        let (folder, _) = fx.code_project("Tuinhuis", "the shed key hangs behind the door");
        let found = named_in_prompt(&fx.store, "wat staat er in Tuinhuis?", None).expect("the project is named");
        assert_eq!((found.project.as_str(), found.folder.as_path()), ("Tuinhuis", folder.as_path()));
        assert_eq!(named_in_prompt(&fx.store, "wat staat er in Tuinhuis?", Some("tuinhuis")), None, "the session's own project is no other project");
        assert_eq!(named_in_prompt(&fx.store, "iets over de keuken", None), None);
        assert_eq!(named_in_prompt(&fx.store, "", None), None);
    }

    #[test]
    fn a_project_with_notes_and_no_folder_is_offered_a_folder_when_the_prompt_names_it() {
        let mut fx = Fx::new();
        fx.code_project("Tuinhuis", "the shed key hangs behind the door");
        fx.note("Zolder", "the attic ladder sticks in winter");
        fx.note("Zolder", "the attic window leaks when it rains from the east");
        let folderless = folderless_projects(&fx.store).unwrap();
        assert_eq!(folderless, vec![Folderless { project: "Zolder".to_string(), notes: 2 }], "the registered project is not folderless");
        let named = folderless_named_in_prompt(&fx.store, "wat weten we over de zolder?", None).expect("named by a plain word");
        assert_eq!(named.project, "Zolder");
        assert_eq!(folderless_named_in_prompt(&fx.store, "wat weten we over de zolder?", Some("Zolder")), None, "never the session's own");
        assert_eq!(folderless_named_in_prompt(&fx.store, "wat weten we over de tuin?", None), None);
    }

    #[test]
    fn a_note_bound_only_to_its_code_project_is_told_it_rarely_comes_back_and_a_topic_note_is_not() {
        let mut fx = Fx::new();
        let (_, code_note) = fx.code_project("Tuinhuis", "the shed key hangs behind the door");
        let (_, topic_note) = fx.topic_project("Reizen", "the hotel in Porto is booked");
        let said = project_only_note(&fx.store, &code_note).expect("a code project's note is told");
        assert!(said.contains("bound only to the project 'Tuinhuis'") && said.contains("Bind it to the file, command or moment"), "{said}");
        assert_eq!(project_only_note(&fx.store, &topic_note), None, "in a topic folder the project binding is how a note comes back");
        let bound_elsewhere = Item { bindings: vec![Binding::Always], ..code_note };
        assert_eq!(project_only_note(&fx.store, &bound_elsewhere), None, "a note with another binding is not told");
    }

    #[test]
    fn the_project_notes_a_prompt_does_not_reach_are_left_out_and_the_ones_it_reaches_bring_the_project_target() {
        let mut fx = Fx::new();
        let (_, shed) = fx.topic_project("Tuinhuis", "the shed key hangs behind the door");
        let attic = project_note("tuinhuis-attic", "Tuinhuis", "the attic ladder sticks in winter");
        let live = |item: &Item| LiveItem { id: item.id.clone(), item: item.clone() };
        let candidates = || vec![live(&shed), live(&attic)];

        let mut input = ServeInput::default();
        let kept = narrow_to_prompt(candidates(), "Tuinhuis", "what is hanging behind there", &mut input);
        assert_eq!(kept.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["tuinhuis-note"], "only the note sharing a word stays");
        assert!(input.targets.contains(&(TargetKind::Project, "Tuinhuis".to_string())), "the project target is added so the ranking shows it");

        let mut none = ServeInput::default();
        assert!(narrow_to_prompt(candidates(), "Tuinhuis", "completely unrelated question", &mut none).is_empty());
        assert!(none.targets.is_empty(), "nothing reached, nothing added");

        let mut named = ServeInput { targets: vec![(TargetKind::Project, "Tuinhuis".to_string())], ..Default::default() };
        assert_eq!(narrow_to_prompt(candidates(), "Tuinhuis", "completely unrelated question", &mut named).len(), 2, "a prompt that typed the name narrows nothing");
    }

    #[test]
    fn the_stop_hold_lists_the_known_folders_or_says_there_are_none() {
        let none = stop_hold_text(&[]);
        assert!(none.starts_with(HOLD_MARKER) && none.contains("No project folder is known yet."), "{none}");
        let known = |n: usize| KnownFolder { project: format!("P{n}"), folder: PathBuf::from(format!("C:\\work\\p{n}")) };
        let many: Vec<KnownFolder> = (0..KNOWN_FOLDERS_MAX + 3).map(known).collect();
        let listed = stop_hold_text(&many);
        assert!(listed.contains("P0 = C:/work/p0; P1 = C:/work/p1"), "{listed}");
        assert!(listed.contains(&format!("P{} = ", KNOWN_FOLDERS_MAX - 1)) && !listed.contains(&format!("P{} = ", KNOWN_FOLDERS_MAX)), "{listed}");
    }
}

/// How every no-project line begins: `session_start::fit_extras` never drops a
/// line that starts with it.
pub const NO_PROJECT_PREFIX: &str = "[THOR] This session runs in a folder that belongs to no project";

/// The words that start the hold at the end of a turn (`stop_hold_text`); the
/// plain sentence for the person is chosen by them.
pub const HOLD_MARKER: &str = "[THOR] This conversation runs in a temporary place of the app";

/// The most known project folders either text names.
pub const KNOWN_FOLDERS_MAX: usize = 10;

/// A project THOR knows on this machine, with the folder it is kept in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFolder {
    pub project: String,
    pub folder: PathBuf,
}

/// The file beside the store that holds the off switch of the two asks (`ask_is_off`).
pub const ASK_MODE_FILE: &str = "no-project-ask-mode.json";

/// THE OFF SWITCH of the two asks (the line at the first prompt and the hold at
/// Stop): `{"mode": "off"}` in `no-project-ask-mode.json` beside the store, in
/// the style of `stale-guard-mode.json`. Absent, unreadable or anything else
/// means on. The session start line is never switched off by it.
pub fn ask_is_off(db: &std::path::Path) -> bool {
    let file = thor_core::sidecar::beside(db, ASK_MODE_FILE);
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("mode").and_then(|m| m.as_str()).map(|m| m.trim().eq_ignore_ascii_case("off")))
        .unwrap_or(false)
}

/// The registered working copies and topic folders (a registered folder that
/// still exists and still resolves to its project, the very check doctor makes),
/// most recently registered first, at most `max`. THOR does not guess the
/// subject: the assistant picks from this short list.
pub fn known_folders(store: &EventStore, max: usize) -> Vec<KnownFolder> {
    let machine = model::machine::current_machine_id();
    let mut found: Vec<(Option<String>, KnownFolder)> = Vec::new();
    for (name, _) in crate::project::scopes_of(store) {
        let Ok(folder) = model::checkout::registered_checkout(store, Some(&name)) else { continue };
        let at = model::store::registrations_for_machine(store, &name, &machine).pop().and_then(|r| r.at);
        found.push((at, KnownFolder { project: name, folder }));
    }
    // Newest registration first; one without a date, and then the name, after.
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.project.cmp(&b.1.project)));
    found.into_iter().map(|(_, known)| known).take(max).collect()
}

fn entry(known: &KnownFolder) -> String {
    format!("{} = {}", known.project, known.folder.display().to_string().replace('\\', "/"))
}

/// The one plain line for a session that sits in a folder of no project, without
/// any known folder.
pub fn no_project_line() -> String {
    no_project_line_with(&[])
}

/// The same line with the known project folders it still has room for: never
/// longer than `model::item::NO_PROJECT_LINE_MAX_BYTES` (a session start keeps
/// that room for it before the standing rules are fitted), at most
/// `KNOWN_FOLDERS_MAX` folders, whole entries only.
pub fn no_project_line_with(folders: &[KnownFolder]) -> String {
    let base = format!("{NO_PROJECT_PREFIX}, so what is said here is not kept under a project. Pick the folder this work belongs to, or propose a new subject folder inside Documents, and ask the person one yes or no question. On yes, move this session there with request_directory, change_directory and set_session_title, or prepare a new one with spawn_task so the person only clicks.");
    let mut entries: Vec<String> = Vec::new();
    for known in folders.iter().take(KNOWN_FOLDERS_MAX) {
        entries.push(entry(known));
        if with_list(&base, &entries).len() > model::item::NO_PROJECT_LINE_MAX_BYTES {
            entries.pop();
            break;
        }
    }
    with_list(&base, &entries)
}

fn with_list(base: &str, entries: &[String]) -> String {
    if entries.is_empty() {
        return base.to_string();
    }
    format!("{base} Known folders: {}.", entries.join("; "))
}

/// The hold at the end of the first turn of a conversation in a folder of no
/// project (the app's temporary place) that was never moved.
pub fn stop_hold_text(folders: &[KnownFolder]) -> String {
    let list = if folders.is_empty() {
        "No project folder is known yet.".to_string()
    } else {
        let entries: Vec<String> = folders.iter().take(KNOWN_FOLDERS_MAX).map(entry).collect();
        format!("Known project folders, most recent first: {}.", entries.join("; "))
    };
    format!(
        "{HOLD_MARKER} and belongs to no project, so what is said here is not kept under a project and the weekly check cannot run for it. Before you finish: in one plain sentence propose ONE folder for this work and ask the person only yes or no. Pick the folder this conversation's work belongs to from the list, or, when none fits, a new subject folder inside Documents named after the subject (give a new folder its own memory as the setup text describes). {list} On yes, move this conversation there: call mcp__ccd_directory__request_directory and then mcp__ccd_directory__change_directory with the folder path, and rename it with mcp__ccd_session_mgmt__set_session_title; if the move does not happen, prepare a new conversation with mcp__ccd_session__spawn_task (cwd and title) and tell the person to click the card. On no, carry on. This is asked once; nothing is needed from the person but yes or no."
    )
}

/// What the transcript of a session says about moving it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TranscriptFacts {
    /// The session already called `change_directory`, `request_directory` or
    /// `spawn_task` (any tool whose name ends in one of them), in any turn.
    pub moved_or_prepared: bool,
    /// The session itself retracted the first-session setup note: it is the
    /// welcome conversation, whose proposal 3 already covers the folder.
    pub retracted_setup_note: bool,
}

/// Whether the first-session setup (the setup note, then the tidy step's note)
/// is still open: the welcome proposes the folder itself then, so no second
/// question about it is asked.
pub fn first_session_open(store: &EventStore) -> bool {
    model::store::show(store, model::store::SETUP_NOTE_ID).is_ok() || model::store::show(store, model::store::ORDER_NOTE_ID).is_ok()
}

/// Reads a transcript (Claude Code's JSONL) for `TranscriptFacts`. Lines that
/// are not JSON are skipped; nothing here does I/O.
pub fn transcript_facts(transcript_jsonl: &str) -> TranscriptFacts {
    let mut facts = TranscriptFacts::default();
    for line in transcript_jsonl.lines() {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
        if entry.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            continue;
        }
        let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(|c| c.as_array()) else { continue };
        for block in blocks.iter().filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("tool_use")) {
            let name = block.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if name.ends_with("retract") && block.get("input").is_some_and(|i| i.to_string().contains(model::store::SETUP_NOTE_ID)) {
                facts.retracted_setup_note = true;
            }
            if ["change_directory", "request_directory", "spawn_task"].iter().any(|moving| name.ends_with(moving)) {
                facts.moved_or_prepared = true;
            }
        }
    }
    facts
}

#[cfg(test)]
mod store_tests {
    use super::*;
    use crate::input::ServeInput;
    use crate::live::LiveItem;
    use crate::test_fixtures::{committed_checkout, register_raw};
    use model::item::{Binding, Item, Kind, TargetKind};
    use thor_core::event_store::EventKind;

    fn note(id: &str, project: &str, text: &str, bindings: Vec<Binding>) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Orientation,
            text: text.to_string(),
            bindings,
            severity: None,
            project: Some(project.to_string()),
            tags: Vec::new(),
            expires: None,
            key: None,
            falsifier: Some("the fixture says otherwise".to_string()),
            check: None,
        }
    }

    fn project_binding(project: &str) -> Binding {
        Binding::Target { kind: TargetKind::Project, value: project.to_string() }
    }

    fn put(store: &mut EventStore, item: &Item) {
        let body = model::store::canonical_body(item).unwrap();
        store.append_event("s", "l", "owner", EventKind::FactCreated, &item.id, None, &body).unwrap();
    }

    fn live(item: Item) -> LiveItem {
        LiveItem { id: item.id.clone(), item }
    }

    fn slashes(path: &std::path::Path) -> String {
        path.to_string_lossy().replace('\\', "/")
    }

    /// Registers `key` at a fresh git checkout under `dir` and returns its folder.
    fn registered_git_project(store: &mut EventStore, dir: &std::path::Path, key: &str) -> PathBuf {
        let root = committed_checkout(&dir.join(key), key, &[("README.md", "hello\n")], true);
        register_raw(store, key, "installer", &slashes(&root), "2026-09-28T10:00:00Z");
        root
    }

    #[test]
    fn only_a_rule_or_note_whose_every_binding_is_its_own_project_is_project_bound() {
        let only = note("a", "Reizen", "x", vec![project_binding("reizen")]);
        assert!(is_project_bound(&only, "Reizen"), "the spelling of the project does not matter");
        assert!(!is_project_bound(&only, "Garden"), "another project's binding is not this one's");
        let mut more = only.clone();
        more.bindings.push(Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() });
        assert!(!is_project_bound(&more, "Reizen"), "a second binding means it comes back by itself");
        let mut none = only.clone();
        none.bindings.clear();
        assert!(!is_project_bound(&none, "Reizen"));
        let mut report = only.clone();
        report.kind = Kind::Report;
        assert!(!is_project_bound(&report, "Reizen"), "a report never fires");
    }

    #[test]
    fn a_prompt_keeps_only_the_project_notes_that_share_a_word_with_it() {
        let tiles = live(note("tiles", "Keuken", "the tiles come from Tilehouse", vec![project_binding("Keuken")]));
        let tap = live(note("tap", "Keuken", "the tap is chrome", vec![project_binding("Keuken")]));
        let other = live(note("other", "Keuken", "unrelated rule", vec![Binding::Always]));
        let candidates = || vec![tiles.clone(), tap.clone(), other.clone()];

        let mut input = ServeInput::default();
        let kept = narrow_to_prompt(candidates(), "Keuken", "when do the tiles arrive?", &mut input);
        let ids: Vec<&str> = kept.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["tiles", "other"], "the note that shares no word is dropped, the unbound one stays");
        assert!(input.targets.contains(&(TargetKind::Project, "Keuken".to_string())), "the project target is added so ranking shows it");

        let mut input = ServeInput::default();
        let kept = narrow_to_prompt(candidates(), "Keuken", "good morning", &mut input);
        assert_eq!(kept.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["other"]);
        assert!(input.targets.is_empty(), "nothing is added when no bound note stays");

        let mut input = ServeInput::default();
        input.targets.push((TargetKind::Project, "keuken".to_string()));
        let kept = narrow_to_prompt(candidates(), "Keuken", "good morning", &mut input);
        assert_eq!(kept.len(), 3, "a prompt that named the project is not narrowed");
    }

    #[test]
    fn a_project_only_note_is_warned_about_in_a_code_project_and_not_in_a_topic_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::in_memory().unwrap();
        registered_git_project(&mut store, dir.path(), "codeproj");
        let topic = dir.path().join("Reizen");
        std::fs::create_dir_all(&topic).unwrap();
        std::fs::write(topic.join(crate::project::MARKER_FILE_NAME), "Reizen\n").unwrap();
        register_raw(&mut store, "Reizen", "installer", &slashes(&topic), "2026-09-28T10:00:00Z");

        let in_code = note("c", "codeproj", "x", vec![project_binding("codeproj")]);
        let warned = project_only_note(&store, &in_code).expect("a code project is warned");
        assert!(warned.contains("'codeproj'") && warned.contains("rarely come back"), "{warned}");

        let in_topic = note("t", "Reizen", "x", vec![project_binding("Reizen")]);
        assert_eq!(project_only_note(&store, &in_topic), None, "in a topic folder the binding is the way a note comes back");

        let mut bound_elsewhere = in_code.clone();
        bound_elsewhere.bindings.push(Binding::Target { kind: TargetKind::Path, value: "README.md".to_string() });
        assert_eq!(project_only_note(&store, &bound_elsewhere), None);
        let unregistered = note("u", "ghost", "x", vec![project_binding("ghost")]);
        assert_eq!(project_only_note(&store, &unregistered), None, "no folder, no code project to warn about");
    }

    #[test]
    fn a_subject_with_notes_and_no_folder_is_listed_and_named_by_a_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::in_memory().unwrap();
        registered_git_project(&mut store, dir.path(), "codeproj");
        for n in 0..2 {
            put(&mut store, &note(&format!("tuin-{n}"), "Tuinhuis", &format!("garden shed fact number {n}"), vec![project_binding("Tuinhuis")]));
        }
        put(&mut store, &note("reis-0", "Reizen", "travel fact", vec![project_binding("Reizen")]));
        put(&mut store, &note("code-0", "codeproj", "code fact", vec![project_binding("codeproj")]));

        let listed = folderless_projects(&store).unwrap();
        assert_eq!(
            listed,
            vec![Folderless { project: "Tuinhuis".to_string(), notes: 2 }, Folderless { project: "Reizen".to_string(), notes: 1 }],
            "most notes first, and the project that has a folder is left out"
        );

        let named = folderless_named_in_prompt(&store, "what is in Tuinhuis again?", None);
        assert_eq!(named, Some(Folderless { project: "Tuinhuis".to_string(), notes: 2 }));
        assert_eq!(folderless_named_in_prompt(&store, "what is in Tuinhuis again?", Some("tuinhuis")), None, "never the session's own project");
        assert_eq!(folderless_named_in_prompt(&store, "what is in codeproj again?", None), None, "a project with a folder is not offered one");
        assert_eq!(folderless_named_in_prompt(&store, "nothing to see here", None), None);
    }

    #[test]
    fn a_prompt_names_the_longest_known_project_that_has_a_folder_and_is_not_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = EventStore::in_memory().unwrap();
        let kitchen = registered_git_project(&mut store, dir.path(), "Kitchen");
        let renovation = registered_git_project(&mut store, dir.path(), "Kitchen-renovation");

        let named = named_in_prompt(&store, "what did we decide about the Kitchen renovation budget?", None).expect("a project is named");
        assert_eq!(named.project, "Kitchen-renovation", "the longest name wins");
        assert_eq!(slashes(&named.folder), slashes(&renovation));
        let own = named_in_prompt(&store, "what did we decide about the Kitchen renovation budget?", Some("Kitchen-renovation"));
        assert_eq!(own.map(|o| slashes(&o.folder)), Some(slashes(&kitchen)), "the session's own project is never named");
        assert_eq!(named_in_prompt(&store, "", None), None);
        assert_eq!(named_in_prompt(&store, "nothing to see here", None), None);
    }

    #[test]
    fn the_no_project_texts_list_the_known_folders_within_their_limits() {
        let known = |n: usize| KnownFolder { project: format!("project-{n}"), folder: PathBuf::from(format!("C:\\work\\p{n}")) };
        let none = stop_hold_text(&[]);
        assert!(none.starts_with(HOLD_MARKER) && none.contains("No project folder is known yet."), "{none}");

        let two = stop_hold_text(&[known(1), known(2)]);
        assert!(two.contains("project-1 = C:/work/p1; project-2 = C:/work/p2"), "{two}");

        let many: Vec<KnownFolder> = (0..KNOWN_FOLDERS_MAX + 5).map(known).collect();
        let hold = stop_hold_text(&many);
        assert!(hold.contains(&format!("project-{}", KNOWN_FOLDERS_MAX - 1)) && !hold.contains(&format!("project-{KNOWN_FOLDERS_MAX} ")), "{hold}");

        let long: Vec<KnownFolder> = (0..KNOWN_FOLDERS_MAX)
            .map(|n| KnownFolder { project: format!("project-{n}"), folder: PathBuf::from(format!("C:/work/{}", "deep/".repeat(10))) })
            .collect();
        let line = no_project_line_with(&long);
        assert!(line.starts_with(NO_PROJECT_PREFIX));
        assert!(line.len() <= model::item::NO_PROJECT_LINE_MAX_BYTES, "{} bytes", line.len());
        assert!(line.contains("project-0 = "), "at least the first whole entry fits: {line}");
        assert!(!line.contains(&format!("project-{} = ", KNOWN_FOLDERS_MAX - 1)), "the entries that do not fit are left out whole: {line}");
        assert_eq!(no_project_line(), no_project_line_with(&[]));
    }
}
