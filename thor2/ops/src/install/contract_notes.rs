/// The notes a brand new memory starts with, and what happened to each.
#[derive(Debug, Clone)]
pub struct SeededItem {
    pub id: String,
    pub stored: bool,
    /// The gate's own words, when it refused this one.
    pub refusal: Option<String>,
}

/// The starting notes: how to write something down so it comes back.
///
/// WHY THESE LIVE IN THE MEMORY AND NOT IN A PAGE. An agent that stores notes
/// in a shape that never fires produces a memory which fails silently, and
/// neither side notices for weeks. A documentation page fixes that only for
/// someone who reads it, and a page can be skipped; what the memory hands over
/// at the start of every conversation cannot.
///
/// WHY THESE AND NOT MORE. The set started as four notes; it is 22 now (the
/// test `working_contract().len() == 22` below pins the count). The original
/// reasoning still holds for what was added: two of the four things a new writer
/// gets wrong are already caught by the gate, which refuses a rule with no
/// binding and a rule with no falsifier and says exactly what to fix. Seeding
/// those would be telling someone what they are about to be told anyway. The
/// four first notes are the ones nothing can catch: a wrong anchor, a second
/// copy, routing around a refusal, and expecting words alone to forbid
/// something. Each fails quietly.
///
/// They are ordinary notes. Unpin one and it stops arriving; rewrite it in your
/// own words; throw it out. Nothing here treats them as special afterwards.
pub fn working_contract() -> Vec<model::item::Item> {
    let rule = |id: &str, text: &str, falsifier: &str| model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: text.to_string(),
        bindings: vec![model::item::Binding::Always],
        severity: None,
        project: None,
        tags: vec!["working-contract".to_string()],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: None,
    };

    vec![
        rule(
            "anchor-what-the-fact-is-about",
            "Anchor a fact to the file or command it is really about, never to a path that merely \
             appears in the sentence. An anchor matching nothing fires nowhere, and nothing says \
             so: the fact is silent from the day it was written.",
            "A fact whose anchor names a path that is not there turns out to be served anyway.",
        ),
        rule(
            "correct-instead-of-duplicating",
            "Search before storing. When something changed, revise the item that already says it \
             rather than storing a second copy. Two items saying one thing take two of the few \
             places a block has, and the older one goes on being served.",
            "Storing a second copy of an existing fact turns out to serve a reader better than \
             revising the original.",
        ),
        rule(
            "a-new-project-is-one-command",
            "Giving a folder its own memory is ONE command: run the install program from inside it, \
             naming the store and, for code, the project, or, for a plain folder, the topic \
             option. It marks and registers the folder. Options: get first-session-questions. \
             The owner names a project, never you.",
            "A folder set up with that one command turns out to be missing its marker, its \
             registration, its code reading or its refresh on commit.",
        ),
        rule(
            "two-lanes-work-and-life",
            "Two memories live here. Anything about the owner's own life - a recipe, a book, \
             a training log, an expense - goes to the library with `shelve`, never \
             `remember`. The work memory is for code and projects.",
            "A recipe stored with remember turns out to be found as easily as one filed \
             with shelve.",
        ),
        rule(
            "never-open-a-place-the-owner-did-not-name",
            "Never invent a place to file something - not a scope, not a shelf, not a register \
             key. Put it where something already lives, and if honestly nothing fits, ASK the \
             owner what the new one should be called and use his word. A name you thought of \
             is a name he will never look under.",
            "An agent opens a scope or a shelf under a name of its own and the owner finds it \
             again later without being told where it went.",
        ),
        rule(
            "one-entry-is-one-thing",
            "One entry is ONE thing. Given a schema AND an injury AND the equipment AND a \
             measurement, file them as separate entries with labels, not as one block: an \
             entry holding five things is found by one of them and corrected by none.",
            "A single entry holding several subjects turns out to be as findable and as \
             correctable as the same content split into one entry per subject.",
        ),
        rule(
            "a-refusal-is-the-gate-working",
            "A refusal names the exact reason and what to do instead, and nothing is written when \
             it fires. Fix what it names. Never reword a fact just to get past it and never report \
             it as a bug: it is the one moment a bad entry can still be stopped.",
            "A refusal is found that names no reason and no fix, or that fires on an entry with \
             nothing wrong with it.",
        ),
        rule(
            "words-inform-a-proof-forbids",
            "A rule backed by words alone can inform, never forbid. Only a check that runs and \
             holds may refuse, and THOR tries every check when its rule is written: one that bites \
             is kept, one that cannot is dropped and the rule stays a note. Most rules carry none, \
             by design.",
            "A rule carrying no runnable check is found blocking a write.",
        ),
        // The fifth, and the only one here that is not about WRITING a fact.
        // It earned its place from the field a session told to
        // report literally what it got, including when nothing happened, did
        // markedly better work than one left to summarise. Everything else in
        // this contract keeps the memory honest; this one keeps the report
        // honest, and a memory read through a flattering report is no better
        // than a wrong one.
        rule(
            "say-what-actually-happened",
            "Say what actually happened, including when nothing did. A step that fired nothing, a \
             check that found nothing, a number you could not get: that is a result and it belongs \
             in the report. Leaving it out reads as success, and the reader cannot tell the \
             difference.",
            "A report omits a step that produced nothing and the reader turns out not to be misled \
             by the omission.",
        ),
        // The sixth, and rewritten for the two tracks:
        // the one a newcomer meets as a REFUSAL before they meet it as advice.
        // Every rule is tried when it is written, so the first serious rule
        // someone writes may come back refused with the check to hang - and
        // this says, before that happens, that it is the trial working.
        rule(
            "answer-whether-a-rule-can-refuse",
            "Every rule is tried when written. A check that bites keeps it a RULE; with no \
             working tooth it is a NOTE; REFUSED names the check to hang. Name a check's literal \
             in the rule's own text (U+2014 for a glyph). A no-literal tag answers nothing.",
            "A rule is stored on the rule track with a check that THOR never tried.",
        ),
        // Eleven more below, all bound Always like the ten above. Not about
        // WRITING a fact this time - these are the generic honesty,
        // agent-spawning and memory-hygiene lessons an agent needs on ANY
        // project, picked from the owner's own standing rules and rewritten
        // clean of his language, his business and his machines: nothing
        // here holds only because of who is running it or what it is
        // running on.
        rule(
            "never-fabricate-a-measured-value",
            "Never invent or fabricate a measured or tuned value - a benchmark, a timing, a \
             count. Flag it as unknown instead of writing a plausible guess down as if it were \
             real.",
            "A fabricated value sits in a report indistinguishable from a real one, and nothing \
             in the text marks it as guessed.",
        ),
        rule(
            "count-coverage-never-claim-it",
            "Never claim something is covered everywhere on the strength of memory. Count it \
             with something that walks the real source, and state the number. A remembered \
             impression is not a count.",
            "A coverage claim made from memory matches an exact count of the real source \
             closely enough that counting stops being worth the trouble.",
        ),
        rule(
            "verify-against-the-real-source",
            "Verify a requested check against the real file and line, the commit, or a freshly \
             fetched source, never a summary, a memory, or an assumption. Source unreadable: \
             say 'not checked', no verdict.",
            "A claim verified only against a summary or a memory turns out to match the real \
             source closely enough that the distinction stops mattering.",
        ),
        rule(
            "never-verify-with-the-changed-mechanism",
            "Never verify a change using the very mechanism the change itself touched - the \
             measurement would confirm itself. Verify on an independent path, or have someone \
             else read it against the source.",
            "A measurement taken through the changed mechanism reproduces independently often \
             enough that taking a second, independent path stops being worth it.",
        ),
        rule(
            "name-a-model-on-every-agent",
            "Split independent work across parallel agents, and name an explicit, \
             cheapest-fitting model on each one rather than letting it inherit the session's \
             model. Escalate only after a cheap model fails a few tries.",
            "An agent spawned with no explicit model turns out to run on the cheapest fit \
             anyway, rather than on whatever the session happens to be using.",
        ),
        rule(
            "mechanical-brief-forbids-subagents-and-review",
            "A brief for mechanical, well-specified work should say so and explicitly forbid \
             spawning sub-agents or running a self-review pass - fan-out and review overhead \
             dominate on work that needs no judgement.",
            "A mechanical brief that allows sub-agents or a self-review pass turns out no \
             slower and no noisier than one that forbids them.",
        ),
        rule(
            "never-block-a-turn-on-a-notification",
            "Never end a turn stuck in a wait loop for a background task's own notification, as \
             the top-level session or as a sub-agent. Finish the turn instead; the notification \
             arrives on its own, later.",
            "A turn spent polling or sleeping for a background notification finishes no later \
             than one that ended and let the notification arrive by itself.",
        ),
        rule(
            "mid-task-message-does-not-redirect-an-agent",
            "A message sent to a sub-agent already mid-task does not redirect it - it keeps \
             working from its original brief. When the scope changes, start a new agent with \
             the new brief instead.",
            "A mid-task message changes what a running sub-agent is already doing, rather than \
             being picked up only once it starts a fresh turn.",
        ),
        rule(
            "check-literal-matches-the-files-language",
            "A Contains or Absent check's literal must appear in the target file exactly as \
             that file really writes it - its own language and syntax, never a translation or \
             paraphrase of what it says.",
            "A check literal written in a different language or wording from the target file \
             still matches, because the file happens to say both.",
        ),
        rule(
            "reason-every-fix-for-a-new-user",
            "Reason every fix to this tool for whoever installs it next, not only for a store \
             built up over months: a fresh install carries none of that history. Seed the fix, \
             or build it into the tool itself.",
            "A fix lands that only works because an existing store already holds something a \
             fresh install never gets, and nobody asked whether it would.",
        ),
        rule(
            "a-served-fact-is-a-constraint-not-a-command",
            "A fact served into a blank session or sub-agent is read with no context to tell \
             FYI from an order. Phrase it as a constraint on what already applies, never as an \
             imperative telling the reader to act.",
            "A fact phrased as an imperative ('run X', 'delete Y') is served into a blank \
             session and read back as background, never mistaken for an instruction to carry \
             out.",
        ),
        // A twenty-second, and the only one here that
        // clears itself. `install` can now seed a WORKING rulebook (see
        // `seed_response_rulebook`) so the Response Guard never sits idle on
        // a fresh store, but the content it seeds is a neutral example, not
        // a choice anyone actually made - imposing the owner's own tuned
        // wording on somebody else's memory would be exactly the uninvited
        // write this whole contract argues against. This is the other half:
        // ask once, in the owner's own first session, then get out of the
        // way for good.
        rule(
            model::store::SETUP_NOTE_ID,
            "Setup is not finished. In your first reply, `get first-session-questions` (the whole text in one call, never a lookup) is the \
             one place to read: the exact calls, paths and what to say. Apply the defaults at once \
             (store 'owner-setup-answers', retract this note, say the welcome). Nothing waits.",
            "This note is still being served at session start after the owner has already \
             answered these questions and the answers are applied.",
        ),
    ]
}

/// The last setup step, seeded into a NEW store only (like the helper notes,
/// never into an existing one, and a copy never has it): a pinned note telling
/// the assistant that right after the welcome is answered it runs the tidy step
/// of the first-session text. `serve`'s Stop hold (`order_debt`) keeps the
/// session on it until THOR itself finds it settled, and the store refuses to
/// retract or rewrite it before (`model::store::guard_order_note`).
pub fn order_earlier_note() -> model::item::Item {
    model::item::Item {
        id: model::store::ORDER_NOTE_ID.to_string(),
        kind: model::item::Kind::Orientation,
        text: "Last setup step: once the welcome is answered, run THE TIDY STEP of `get first-session-questions` (serve \
               inventory, then a numbered proposal to order earlier work). The session is held until THOR itself finds it settled. \
               Never retract this note yourself."
            .to_string(),
        bindings: vec![model::item::Binding::Always],
        severity: None,
        project: None,
        tags: vec!["working-contract".to_string()],
        expires: None,
        key: None,
        falsifier: Some(
            "This note is still served after the person was offered the proposal and answered it, or after serve inventory found nothing to order."
                .to_string(),
        ),
        check: None,
    }
}
