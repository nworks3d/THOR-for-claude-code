use super::*;

/// Turn the three flat MCP fields (moments, targets, always) into the
/// `Binding` list `model::item::Item` actually stores. The one place both
/// `remember` and `revise` build a binding list, so the two tools can never
/// disagree about what a moment/target name means.
///
/// Append the scopes that exist to the one refusal that needs them.
///
/// THE FRICTION THIS REMOVES. The gate is handed an item and never the store,
/// so a write with no scope could only be told the rule - leaving a fresh
/// agent to write, be refused, look the scopes up, and write again. Three
/// calls for one fact, and the write gate has been reworded repeatedly to
/// avoid exactly that. With the list attached the second call is the last one.
///
/// Matched on `gate::NO_SCOPE_PROBLEM` rather than on a phrase, so rewording
/// the refusal can never quietly unhook this.
pub(crate) fn with_scope_menu(refusal: String, store: &thor_core::event_store::EventStore) -> String {
    if !refusal.contains(model::gate::NO_SCOPE_PROBLEM) {
        return refusal;
    }
    format!("{refusal}\n{}", serve::lookup::scope_menu(store))
}

/// The collection a write would be filed under: a register announces it
/// through the first word of its key, exactly as `serve::lookup::catalog`
/// reads it, and everything else through its project. `None` means the item
/// joins no collection at all, which grounds 19 and 21 already govern.
pub(crate) fn filed_under(item: &model::item::Item) -> Option<String> {
    if item.kind == Kind::Lookup {
        return item
            .key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .and_then(|k| k.split_whitespace().next())
            .map(str::to_string);
    }
    item.project.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string)
}

/// The project key this checkout answers to, as `install --project` wrote it.
/// A new scope by that name is the owner naming his own repository, not an
/// agent inventing a collection, so it is the one new name this door allows.
pub(crate) fn checkout_project(root: Option<&std::path::Path>) -> Option<String> {
    let text = std::fs::read_to_string(root?.join(".thor-project")).ok()?;
    text.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
}

/// REFUSE OPENING A NEW COLLECTION. The owner names collections; an agent
/// picks from the ones that exist or asks.
///
/// Why: measured twice in two days on the owner's own
/// store. A register holding his personal profile was written with a
/// collection nobody had ever named, without a single question, and the next
/// session proposed a second one beside it - both times material about his own
/// life, both times in the work lane rather than in the library, and both
/// times the only thing standing in the way was a sentence in a tool
/// description. This workspace's own doctrine says exactly what that is worth:
/// a reminder was measured not to change behaviour and a gate was, which is
/// why `library::add` refuses an unknown shelf outright. The work lane had no
/// equivalent, so the one door with no question on it was the one an agent
/// reached for.
///
/// Deliberately an EXISTENCE check and never a judgement about the text: this
/// door cannot tell a recipe from a deploy rule, and a heuristic that tried
/// would be the substring rulebook that has twice failed to generalise here.
/// What it can tell, exactly, is whether this collection has ever been named
/// before - and that is the question the agent was skipping.
///
/// The refusal names BOTH lanes, because "which scope" is the wrong question
/// when the honest answer is "this is not work knowledge at all". A door that
/// only listed scopes would push everyday knowledge deeper into the lane it
/// does not belong in.
///
/// ONE ID IS EXEMPT OUTRIGHT: `model::store::OWNER_SETUP_ANSWERS_ID`, the
/// same id `model::gate::declare`'s own ground 21 never asks for a scope -
/// see that ground's doc comment for the defect (a brand-new store cannot
/// name a collection to satisfy the very write setup is waiting on). Checked
/// here, first, rather than left to fall out of `filed_under` returning
/// `None` for a project-less item: that fallthrough is real today, but it is
/// an accident of `filed_under`'s own definition, not a promise about this
/// id, and this door must never ask for a `new_collection_named_by_owner` on
/// it regardless of how `filed_under` is written tomorrow.
pub(crate) fn refuse_a_new_collection(
    item: &model::item::Item,
    store: &thor_core::event_store::EventStore,
    library: Option<&std::path::Path>,
    root: Option<&std::path::Path>,
    named_by_owner: Option<&str>,
) -> Result<(), String> {
    if item.id == model::store::OWNER_SETUP_ANSWERS_ID || item.id == model::store::ORDER_ANSWER_ID {
        return Ok(());
    }
    let Some(wanted) = filed_under(item) else { return Ok(()) };
    let known = serve::lookup::catalog(store);
    // Judged by the items an assistant can move: a spelling only THOR's own
    // records use, beside a real one, is not an existing project.
    let resolvable = model::store::resolvable_scope_counts(store);
    let all_scopes = store.project_scope_counts();
    let only_thors_own = |scope: &str| {
        !resolvable.iter().any(|(s, _)| s == scope) && all_scopes.iter().any(|(s, _)| s == scope)
    };
    if known.scopes.iter().any(|s| s.scope.eq_ignore_ascii_case(&wanted) && !only_thors_own(&s.scope)) {
        return Ok(());
    }
    if checkout_project(root).is_some_and(|p| p.eq_ignore_ascii_case(&wanted)) {
        return Ok(());
    }
    // THE WAY THROUGH, and the only one: the owner was asked and answered.
    // Deliberately his NAME repeated back rather than a yes/no flag - a
    // boolean is a box any caller can tick without a conversation ever having
    // happened, while a name that has to match the one being written is a
    // thing you can only fill in if you were told it. It is not proof, and it
    // is not meant to be: it is the difference between a door that can be
    // walked through absent-mindedly and one you have to mean.
    if named_by_owner.map(str::trim).is_some_and(|n| n.eq_ignore_ascii_case(&wanted)) {
        return Ok(());
    }
    // THE SAME NAME WRITTEN ANOTHER WAY (case, spaces, hyphens): not a new
    // collection but a second spelling of one that exists, and filing under it
    // would split the project in two ('Acme tool tracking' and
    // 'Acme-tool-tracking' both existed). Refused with the spelling to use.
    // Nothing stored is renamed or merged by this.
    let scopes: Vec<(String, i64)> = known
        .scopes
        .iter()
        .filter(|s| !only_thors_own(&s.scope))
        .map(|s| (s.scope.clone(), (s.documents + s.fireable) as i64))
        .collect();
    if let Some(existing) = serve::project::existing_scope_for(&scopes, &wanted) {
        return Err(format!(
            "REFUSED: '{wanted}' is not a new collection, it is another spelling of '{existing}', which already exists. Filing \
             under '{wanted}' would split one project in two, so what is filed under one would not be found under the other. \
             Write the same item again with project: '{existing}'. Nothing was written."
        ));
    }
    if let Some(mismatch) = named_by_owner.map(str::trim).filter(|n| !n.is_empty()) {
        return Err(format!(
            "REFUSED: this write says the owner named a new collection '{mismatch}', but it files the item \
             under '{wanted}'. Those have to be the same word - write it where he said, or ask him again \
             which of the two he meant."
        ));
    }
    // A checkout with no marker is the "new project" case, and the way to fix
    // it is one command the agent has no other way of learning about.
    //
    // The hint must not send the owner to `install
    // --project {wanted}`, back when the plain command indexed nothing at all
    // without that flag. `install` (see `ops/src/bin/install/register.rs`) now reads a
    // checkout's code under its own resolved name whether or not `--project`
    // is given, and records that name in this very store
    // (`ops::install::record_project_opened`) the moment the read succeeds -
    // so the flag is no longer what opens the scope, and telling the owner to
    // pass it was pointing at a step that no longer does the job.
    let unscoped_here = root.is_some() && checkout_project(root).is_none();
    // The printed command names this very store (`--db`, F7): without it the
    // install would open the project in a default memory, which may not be
    // the one this server writes to.
    let how = if unscoped_here {
        format!(
            "\nThis folder has no memory of its own yet: if it is meant to be THIS project, the owner \
             gives it one in a single command, run from inside this repository - `{}` - which reads \
             this project's code, records it under {wanted}, and makes every later write land under that \
             name.",
            model::store::install_command_for(store.path().as_deref())
        )
    } else {
        String::new()
    };
    // THE CONFUSION THIS CLARIFIES. For every other kind `wanted` comes from
    // `item.project`, a field the writer set directly - but for a Lookup it
    // comes from the KEY's own first word instead (see `filed_under`), and
    // nothing below said so. an agent read this refusal
    // for a Lookup, could not tell what field it was even about, and
    // abandoned the write rather than rename the key. Wording only - the
    // rule itself, and `wanted`'s own source, are unchanged.
    let place = if item.kind == Kind::Lookup {
        " - a Lookup's key IS the place it opens (its own first word), never a project field"
    } else {
        ""
    };
    Err(format!(
        "REFUSED: nothing is filed under '{wanted}' yet{place}, so this write would open a new place in \
         the memory, and only the owner names one. Nothing was written.{how} Do exactly ONE of these two, \
         in this order:\n\
         1. DOES IT FIT SOMEWHERE THAT ALREADY EXISTS? Then file it there. Both lanes are listed \
         below: the work memory (scopes) for the projects, the library (shelves) for anything about \
         his own life - a recipe, a book, a training log, an expense. Growth inside a place goes into \
         labels, never into another place.\n\
         2. DOES IT HONESTLY FIT NONE OF THEM? Then STOP and ASK HIM what this new one should be \
         called, and put the word he answers with in 'new_collection_named_by_owner' on your next \
         call. That is the only way a new place is ever opened.\n\
         What you may not do is pick the nearest place to be done with it. A fact in the wrong place \
         is worse than a question: he will not find it, and nobody will notice it is there.\n{}\n{}",
        serve::lookup::scope_menu(store),
        shelf_menu(library)
    ))
}
