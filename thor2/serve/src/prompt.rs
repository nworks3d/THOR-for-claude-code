//! Surface 3: PER PROMPT. Silent by construction unless the prompt itself
//! resolves to a moment or names a target some live item declares -
//! CONTRACT.md's "STIL, tenzij de prompt zelf oplost naar een moment of een
//! doel noemt dat een item declareert". There is no ranked pool to fall back
//! to here: this module's only job is turning a raw prompt's text into the
//! `ServeInput` that `rank::select` decides everything else from, and
//! `select` already requires an actual binding match (and never matches
//! `Always` - see `rank::binding_matches`), so a prompt that resolves to
//! nothing simply selects nothing. Zero candidates in means zero items out;
//! there is no separate "nothing resolved" branch to get wrong.
//!
//! FLAGGED CHOICE (no corpus behind it, unlike the write gate's corpus-backed
//! rules): "the prompt names a moment" is decided by running the exact same
//! closed detectors a real command/file path already use
//! (`intent::from_command`, `intent::from_path`) over the prompt's raw text.
//! "The prompt names a target" is decided by checking, for every live item's
//! own declared `Target` value, whether that value's last path segment (the
//! part a sentence realistically names - see `normalize::last_segment`'s own
//! doc comment) appears as a whole token in the prompt. Both are testable and
//! tested below; neither has a corpus of real prompts behind it, as
//! `model::gate`'s ground 7 has.

use crate::input::ServeInput;
use crate::live::LiveItem;
use model::item::Binding;
use model::normalize::{last_segment, normalize_target};

/// Whether `needle` (a target's last segment such as "swap-binary.ps1" or "main.rs") is a WHOLE
/// token of the prompt, never a slice of a longer word (a prompt about "personas" never names a
/// target called "rs"). `PromptWords` splits on anything that is not a path or word character and
/// reduces each token to its own last segment (`normalize::last_segment`, as everywhere in this
/// workspace), so a prompt naming the target by its full path ("src/main.rs") still resolves a
/// binding declared by the bare name ("main.rs").
fn contains_word(words: &PromptWords, needle: &str) -> bool {
    !needle.is_empty() && words.at.contains_key(needle)
}

/// A prompt cut into its tokens ONCE, however many anchors are then asked about it. Cutting it
/// again for every anchor cost 0.1 ms per character of the prompt: a 200,000 character prompt
/// of non-ASCII text (every character a break) took 10 to 14 seconds, against 2 for the same
/// length of plain text.
struct PromptWords<'a> {
    normalized: &'a str,
    /// The last segment of every non-empty token, in the order of the prompt.
    segments: Vec<&'a str>,
    /// Where in `segments` each last segment occurs.
    at: std::collections::HashMap<&'a str, Vec<usize>>,
}

impl<'a> PromptWords<'a> {
    fn new(normalized: &'a str) -> Self {
        let segments: Vec<&str> = normalized.split(is_break).filter(|t| !t.is_empty()).map(last_segment).collect();
        let mut at: std::collections::HashMap<&str, Vec<usize>> = std::collections::HashMap::new();
        for (i, segment) in segments.iter().enumerate() {
            at.entry(segment).or_default().push(i);
        }
        PromptWords { normalized, segments, at }
    }

    /// Whether the words of `needle` (non-empty) follow each other in the prompt, in order.
    fn has_run(&self, needle: &[&str]) -> bool {
        let wanted: Vec<&str> = needle.iter().map(|w| last_segment(w)).collect();
        let Some(starts) = wanted.first().and_then(|first| self.at.get(first)) else { return false };
        starts.iter().any(|&start| self.segments.get(start..start + wanted.len()).is_some_and(|window| window == wanted.as_slice()))
    }
}

/// The one place this file decides where a token ends, so the prompt and the
/// needle can never be split by different rules - which is how a comparison
/// silently stops matching anything.
fn is_break(c: char) -> bool {
    !(c.is_alphanumeric() || c == '.' || c == '-' || c == '_' || c == '/')
}

/// Is this anchor named in the prompt, as one word or as a run of words?
///
/// An anchor whose value contains a space ("Aluminium 6061", "10T pinion", "git reset --hard")
/// can never equal one token of the prompt, so `contains_word` alone could not reach it. A
/// multi-word anchor is named by its words in order, as `rank::binding_matches` reads it; a
/// single-word anchor is `contains_word`.
fn contains_phrase(words: &PromptWords, needle: &str) -> bool {
    let needle_tokens: Vec<&str> = needle.split(is_break).filter(|t| !t.is_empty()).collect();
    match needle_tokens.len() {
        0 => false,
        1 => contains_word(words, needle_tokens[0]),
        // Consecutive, in order: "aluminium 6061" is named by "voor aluminium
        // 6061 geldt", never by "aluminium is niet 6061". A bag of words here
        // would fire on any prompt that happens to use both, which is exactly
        // the widening this workspace refuses.
        _ => words.has_run(&needle_tokens),
    }
}

/// Folder names too common to name a place by themselves, longer than the
/// shortest-name rule of `is_generic_segment` would catch.
const GENERIC_SEGMENTS: &[&str] = &[
    "server", "client", "tests", "config", "public", "static", "assets", "build", "source", "scripts", "utils", "common",
    "shared", "tools", "staging", "production", "backend", "frontend", "services", "models", "components", "templates",
    "scratch", "output", "vendor", "target", "files", "pages", "routes", "health", "index",
];

/// Whether the last segment of a path, directory or route anchor is a bare
/// generic word (`dev`, `src`, `test`, `lib`, `docs`, `server`, `app`, `main`
/// ...) that a sentence uses for a hundred other things: a fact anchored at `/site/dev/` would
/// otherwise be drawn by the owner's prompt word "dev". The rule: a segment is generic when it has no dot (a
/// file name with an extension, `main.rs` or `index.html`, names that file),
/// and it is a route parameter (`:id`), or at most four characters, or on the
/// `GENERIC_SEGMENTS` list. A generic segment names its place only through its
/// path (`names_full_path`), never through the bare word.
fn is_generic_segment(segment: &str) -> bool {
    if segment.contains('.') {
        return false;
    }
    segment.starts_with(':') || segment.chars().count() <= 4 || GENERIC_SEGMENTS.contains(&segment)
}

/// Is the anchor's path written in the prompt as a path: its last two segments
/// (`site/dev` for `/site/dev/` or for `//nas/web/site/dev/`), on their own and
/// not inside a longer name? Two segments with a slash between them are a path
/// whatever the words are; one bare word never is. A one-segment anchor has no
/// such path to name.
fn names_full_path(haystack_normalized: &str, anchor_normalized: &str) -> bool {
    let segments: Vec<&str> = anchor_normalized.split('/').filter(|part| !part.is_empty()).collect();
    let [.., parent, last] = segments.as_slice() else { return false };
    let path = format!("{parent}/{last}");
    let part_of_a_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.');
    haystack_normalized.match_indices(&path).any(|(at, found)| {
        let before = haystack_normalized[..at].chars().next_back();
        let after = haystack_normalized[at + found.len()..].chars().next();
        !before.is_some_and(part_of_a_name) && !after.is_some_and(part_of_a_name)
    })
}

/// Does the prompt name this target? A command, host or symbol anchor by its
/// last segment as a word (`contains_phrase`); a path, directory or route
/// anchor the same way unless that segment is a bare generic word, which only
/// its path (`site/dev`) names.
fn names_target(words: &PromptWords, kind: model::item::TargetKind, value: &str) -> bool {
    use model::item::TargetKind;
    let anchor = normalize_target(value);
    let segment = last_segment(&anchor);
    match kind {
        TargetKind::Path | TargetKind::Dir | TargetKind::Route if is_generic_segment(segment) => {
            names_full_path(words.normalized, &anchor)
        }
        _ => contains_phrase(words, segment),
    }
}

/// The wrappers a harness puts around text that is NOT the owner's own typing:
/// a message from another session, a scheduled task's prompt, a subagent's
/// hand-back, a background task's notification, a local-command echo, a system
/// reminder. This is the form the UserPromptSubmit hook receives; the saved
/// conversation words some of them differently, and `attest::owner_own_text`
/// reads both forms, so THOR's record of what the owner typed and the saved
/// conversation stay in step. Such texts must not be read as the owner's prompts: they
/// would draw prod-data and deploy facts for words some other party wrote, and the owner's
/// go after one of them would be refused.
const NOT_THE_OWNERS: &[&str] = &[
    "<cross-session-message",
    "<scheduled-task",
    "<agent-message",
    "<task-notification",
    "[subagent hand-back]",
    "<local-command-",
    "<system-reminder",
    // The summary a compaction leaves as the first user turn of the next stretch.
    "<artifact-content-authored-by-others",
    "this session is being continued from a previous conversation",
];

/// Whether `prompt` can be the owner's own typing. A prompt that opens with one
/// of the harness wrappers above is somebody else's words.
pub fn is_owners_own_text(prompt: &str) -> bool {
    let head = prompt.trim_start().to_lowercase();
    !NOT_THE_OWNERS.iter().any(|w| head.starts_with(w))
}

/// Words that turn what follows into something NOT to do.
pub const NEGATORS: &[&str] = &[
    "niet", "niets", "geen", "nooit", "nergens", "zonder", "no", "not", "never", "without", "nothing", "don't", "dont",
    "doesn't", "doesnt", "won't", "wont", "shouldn't", "mustn't", "cannot", "can't", "cant",
];

/// Words that end a negation's reach inside one sentence ("niet pushen, maar
/// wel committen").
pub const CONTRASTS: &[&str] = &["maar", "but", "behalve", "except", "wel", "instead", "however"];

/// `prompt` with every negated stretch blanked: from a negation word to the end
/// of its sentence (a full stop followed by a space, `!`, `?`, `;`, `:` or a
/// line break), or to a contrast word, whichever comes first. A comma does not
/// end it: "niets deployen, pushen of mergen" negates all three. Everything
/// outside such a stretch is returned as it was, so an affirmative instruction
/// in the same prompt still resolves its moments.
pub fn without_negated(prompt: &str) -> String {
    let chars: Vec<char> = prompt.chars().collect();
    let mut out = String::with_capacity(prompt.len());
    let mut negating = false;
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String, negating: &mut bool| {
        if word.is_empty() {
            return;
        }
        let lower = word.to_lowercase().replace('\u{2019}', "'");
        if CONTRASTS.contains(&lower.as_str()) {
            *negating = false;
        }
        if NEGATORS.contains(&lower.as_str()) {
            *negating = true;
        }
        if !*negating {
            out.push_str(word);
        }
        word.clear();
    };
    for (i, &c) in chars.iter().enumerate() {
        let next_is_space = chars.get(i + 1).is_none_or(|n| n.is_whitespace());
        let word_char = c.is_alphanumeric() || matches!(c, '\'' | '\u{2019}' | '-' | '_' | '/' | '\\')
            || (c == '.' && !word.is_empty() && !next_is_space);
        if word_char {
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out, &mut negating);
        let ends_sentence = matches!(c, '!' | '?' | ';' | ':' | '\n') || (c == '.' && next_is_space);
        if ends_sentence {
            negating = false;
            out.push(c);
        } else if negating {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    flush(&mut word, &mut out, &mut negating);
    out
}

/// Build the `ServeInput` a raw prompt resolves to. Moments: the union of
/// what `intent::from_command` and `intent::from_path` detect in the raw
/// text (a prompt that literally instructs a destructive command must
/// resolve the same way running it would). Targets: one entry per live
/// item's own `Target` binding whose last segment is named, verbatim, as a
/// token in the prompt - never a fuzzy/ranked closeness match, only "is this
/// exact thing named or not".
pub fn resolve(prompt: &str, candidates: &[LiveItem]) -> ServeInput {
    let mut input = ServeInput::default();
    if prompt.trim().is_empty() {
        return input;
    }

    // A negated action is no moment: "niet pushen", "no deploy", "don't push
    // --force" say the opposite of what the detectors look for.
    let asserted = without_negated(prompt);
    for signal in intent::from_command(&asserted) {
        if !input.moments.contains(&signal.action) {
            input.moments.push(signal.action);
        }
    }
    for signal in intent::from_path(&asserted) {
        if !input.moments.contains(&signal.action) {
            input.moments.push(signal.action);
        }
    }

    let normalized_prompt = normalize_target(prompt);
    let words = PromptWords::new(&normalized_prompt);
    for c in candidates {
        for binding in &c.item.bindings {
            if let Binding::Target { kind, value } = binding {
                if names_target(&words, *kind, value) {
                    let entry = (*kind, value.clone());
                    if !input.targets.contains(&entry) {
                        input.targets.push(entry);
                    }
                }
            }
        }
    }

    input
}

#[cfg(test)]
mod tests {
    use super::*;
    use intent::Action;
    use model::item::{Item, Kind, TargetKind};

    fn target_item(id: &str, kind: TargetKind, value: &str) -> LiveItem {
        LiveItem {
            id: id.to_string(),
            item: Item {
                id: id.to_string(),
                kind: Kind::Orientation,
                text: format!("about {id}"),
                bindings: vec![Binding::Target { kind, value: value.to_string() }],
                severity: None,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: None,
                check: None,
            },
        }
    }

    /// An anchor with a space in it resolves when the prompt names it: the prompt is
    /// compared by phrase, not token by token against the whole anchor value.
    #[test]
    fn a_multi_word_anchor_resolves_when_the_prompt_names_it() {
        let items = vec![target_item("legering", TargetKind::Command, "Aluminium 6061")];
        let input = resolve("welke boutmaat neem ik voor aluminium 6061", &items);
        assert_eq!(input.targets.len(), 1, "the prompt names it word for word");
    }

    /// Consecutive and in order, never a bag of words: a prompt that merely uses
    /// both words is not naming the thing. Widening this to "any word" would
    /// fire every anchor whose first word is common.
    #[test]
    fn the_same_words_apart_do_not_resolve_it() {
        let items = vec![target_item("legering", TargetKind::Command, "Aluminium 6061")];
        let input = resolve("aluminium is hier niet hetzelfde als 6061", &items);
        assert!(input.targets.is_empty(), "the words are present but the phrase is not");
    }

    /// The property that makes this safe to ship: a single-word anchor takes
    /// exactly the path it always took, so nothing that resolved before can
    /// resolve differently now.
    #[test]
    fn a_single_word_anchor_is_unchanged() {
        let items = vec![target_item("bestand", TargetKind::Path, "src/main.rs")];
        assert_eq!(resolve("kijk eens in main.rs", &items).targets.len(), 1);
        assert!(resolve("dit gaat over personas", &items).targets.is_empty());
    }

    /// A prompt is cut into words once, not once per anchor: 200,000 characters of text that is
    /// all breaks, against thousands of multi-word anchors, took 10 to 14 seconds in a release
    /// build. Four times the text must cost well under sixteen times the time (a cost that
    /// grows with the square of the text would show 16), and the anchors still resolve where
    /// the prompt names them.
    #[test]
    fn a_huge_non_ascii_prompt_resolves_in_linear_time() {
        let items: Vec<LiveItem> = (0..3000)
            .map(|i| target_item(&format!("legering-{i}"), TargetKind::Command, &format!("aluminium {i}")))
            .collect();
        let prompt_of = |breaks: usize| {
            let mut prompt = "\u{20ac}".repeat(breaks);
            prompt.push_str(" welke boutmaat voor aluminium 2999 geldt");
            prompt
        };
        let best_of_three = |prompt: &str| {
            (0..3)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let input = resolve(prompt, &items);
                    assert_eq!(input.targets.len(), 1, "only the anchor the prompt names");
                    started.elapsed()
                })
                .min()
                .unwrap()
        };
        let small = best_of_three(&prompt_of(50_000));
        let large = best_of_three(&prompt_of(200_000));
        assert!(large < small.max(std::time::Duration::from_millis(5)) * 10, "4x the text took {large:?} against {small:?}");
    }

    #[test]
    fn an_empty_prompt_resolves_to_nothing() {
        let input = resolve("", &[]);
        assert!(input.is_empty());
    }

    #[test]
    fn a_whitespace_only_prompt_resolves_to_nothing() {
        let input = resolve("   \n\t  ", &[]);
        assert!(input.is_empty());
    }

    #[test]
    fn an_ordinary_question_resolves_to_nothing() {
        let input = resolve("What is the weather like today, in general?", &[]);
        assert!(input.is_empty());
    }

    #[test]
    fn a_prompt_that_names_a_destructive_command_resolves_its_moment() {
        let input = resolve("please run git push --force origin main for me", &[]);
        assert!(input.moments.contains(&Action::Push));
    }

    #[test]
    fn a_prompt_naming_a_declared_targets_last_segment_resolves_that_target() {
        let candidates = vec![target_item("t1", TargetKind::Path, r"C:\repo\swap-binary.ps1")];
        let input = resolve("can you check swap-binary.ps1 before we continue", &candidates);
        assert!(
            input.targets.contains(&(TargetKind::Path, r"C:\repo\swap-binary.ps1".to_string())),
            "expected the declared target to resolve, got {:?}",
            input.targets
        );
    }

    #[test]
    fn a_prompt_that_only_partially_contains_a_targets_name_does_not_match() {
        // "lib.rs" must never be treated as naming a target whose last
        // segment is "rs" alone - this proves the match is whole-token, not
        // substring.
        let candidates = vec![target_item("t2", TargetKind::Symbol, "rs")];
        let input = resolve("let's talk about user lib.rs handling", &candidates);
        assert!(input.targets.is_empty(), "a partial word match must never resolve a target: {:?}", input.targets);
    }

    #[test]
    fn a_prompt_naming_no_declared_target_resolves_no_targets() {
        let candidates = vec![target_item("t3", TargetKind::Path, "src/main.rs")];
        let input = resolve("let's discuss the roadmap for next quarter", &candidates);
        assert!(input.targets.is_empty());
    }

    #[test]
    fn the_same_target_is_never_added_twice() {
        let candidates =
            vec![target_item("t4", TargetKind::Path, "src/main.rs"), target_item("t5", TargetKind::Path, "src/main.rs")];
        let input = resolve("look at src/main.rs please", &candidates);
        assert_eq!(input.targets.len(), 1);
    }

    #[test]
    fn a_negated_stretch_is_blanked_to_the_end_of_its_sentence() {
        assert!(!without_negated("niets deployen of pushen").contains("pushen"));
        assert!(!without_negated("Alleen op dev, niets deployen of pushen.").contains("deployen"));
        assert!(without_negated("Alleen op dev, niets deployen of pushen.").contains("Alleen op dev"));
        assert!(!without_negated("don't git push --force").contains("push"));
        assert!(!without_negated("no deploy today").contains("deploy"));
    }

    #[test]
    fn a_curly_apostrophe_negator_blanks_like_a_straight_one() {
        assert!(!without_negated("don\u{2019}t git push --force").contains("push"));
        assert!(without_negated("Don\u{2019}T touch it. Now git push it.").contains("git push"), "the full stop still ends it");
    }

    #[test]
    fn a_contrast_word_or_a_full_stop_ends_the_negation() {
        let text = without_negated("niet git push, maar wel git commit");
        assert!(text.contains("git commit") && !text.contains("push"), "{text}");
        let text = without_negated("Do not touch it. Now git push it.");
        assert!(text.contains("git push"), "{text}");
    }

    #[test]
    fn a_prompt_without_a_negation_is_unchanged() {
        let text = "please run git push --force-with-lease origin main.";
        assert_eq!(without_negated(text), text);
    }

    #[test]
    fn a_word_that_merely_contains_a_negator_is_not_one() {
        assert!(without_negated("node --test and nothing_else_here git push").contains("git push"));
        assert!(without_negated("run the notebook, then git push").contains("git push"));
    }

    #[test]
    fn harness_wrappers_are_not_the_owners_typing() {
        for wrapped in [
            "<cross-session-message from=\"x\">hi</cross-session-message>",
            "  <agent-message from=\"a\">[Subagent hand-back] done",
            "<task-notification><summary>x</summary>",
            "[Subagent hand-back] the report",
            "<local-command-caveat>Caveat",
            "<system-reminder>x</system-reminder>",
            "<artifact-content-authored-by-others/>\nThe summarized conversation",
            "This session is being continued from a previous conversation that ran out of context.",
        ] {
            assert!(!is_owners_own_text(wrapped), "{wrapped}");
        }
        assert!(is_owners_own_text("Loop de testsuite na en verbeter ze"));
        assert!(is_owners_own_text("/thor-eval"));
    }

    /// Facts anchored at `/site/dev/` are not drawn by the owner's prompt word "dev".
    #[test]
    fn a_bare_generic_word_never_names_a_path_or_route_anchor() {
        let items = vec![
            target_item("route", TargetKind::Route, "/site/dev/"),
            target_item("share", TargetKind::Path, r"\\nas\web\site\dev\"),
            target_item("src", TargetKind::Dir, "server/src"),
            target_item("docs", TargetKind::Path, "docs"),
        ];
        for prompt in ["daarna push dev", "Alleen op dev, niets deployen", "kijk in src en de docs van de server", "test op dev"] {
            let input = resolve(prompt, &items);
            assert!(input.targets.is_empty(), "{prompt}: {:?}", input.targets);
        }
    }

    #[test]
    fn the_path_still_names_the_place() {
        let items = vec![
            target_item("route", TargetKind::Route, "/site/dev/"),
            target_item("share", TargetKind::Path, r"\\nas\web\site\dev\"),
        ];
        assert_eq!(resolve("deploy naar site/dev vandaag", &items).targets.len(), 2, "both end in the path site/dev");
        assert_eq!(resolve("deploy naar web/site/dev vandaag", &items).targets.len(), 2, "a longer part of the path names it too");
        assert_eq!(resolve("kopieer naar /site/dev/ en kijk", &items).targets.len(), 2);
        let share = resolve("zet het op nas/web/site/dev", &items);
        assert!(share.targets.iter().any(|(_, v)| v.contains("nas")), "{:?}", share.targets);
    }

    #[test]
    fn a_full_path_inside_a_longer_name_is_not_the_path() {
        let items = vec![target_item("route", TargetKind::Route, "/site/dev/")];
        for prompt in ["kijk in site/devices", "mysite/dev is anders", "site/dev.old"] {
            assert!(resolve(prompt, &items).targets.is_empty(), "{prompt}");
        }
    }

    #[test]
    fn a_distinctive_segment_or_a_file_name_still_names_its_place() {
        let items = vec![
            target_item("core", TargetKind::Dir, "/srv/estimator-core/"),
            target_item("file", TargetKind::Path, "site/index.html"),
            target_item("name", TargetKind::Path, "ops/Dockerfile"),
        ];
        assert_eq!(resolve("kijk eens naar estimator-core", &items).targets.len(), 1);
        assert_eq!(resolve("pas index.html aan", &items).targets.len(), 1);
        assert_eq!(resolve("herschrijf de Dockerfile", &items).targets.len(), 1);
    }

    #[test]
    fn the_generic_rule_is_for_places_only_a_command_anchor_keeps_its_word() {
        let items = vec![target_item("cmd", TargetKind::Command, "dev"), target_item("host", TargetKind::Host, "dev")];
        assert_eq!(resolve("start dev nu", &items).targets.len(), 2);
    }

    #[test]
    fn the_generic_segment_rule_in_words() {
        for generic in ["dev", "src", "test", "lib", "docs", "server", "app", "main", "site", "tests", ":id", "config"] {
            assert!(is_generic_segment(generic), "{generic}");
        }
        for distinctive in ["estimator-core", "main.rs", "index.html", "dockerfile", "acme-estimator", "swap-binary.ps1"] {
            assert!(!is_generic_segment(distinctive), "{distinctive}");
        }
    }
}
