use super::*;

/// How many rules and orientations carry a machine-runnable proof, not just
/// prose - the number that decides how much of this memory can ever stop a
/// wrong write.
///
/// Only a rule whose check runs and holds may block; prose can inform but never forbid. This
/// line counts how much of the store that actually applies to, because falsifier coverage
/// alone reads as healthy even when almost no item carries a check that can block.
pub fn proof_line(db: &Path, full: bool) -> String {
    let store = match open_store(db) {
        Ok(s) => s,
        Err(_) => return "provable rules: memory store not available - nothing to count".to_string(),
    };
    let items = match live_items_of(&store, db) {
        Ok(items) => items,
        Err(why) => return not_checked("provable rules", &why),
    };
    let fireable: Vec<_> = items
        .iter()
        .filter(|i| matches!(i.item.kind, model::item::Kind::Rule | model::item::Kind::Orientation))
        .collect();
    if fireable.is_empty() {
        return "provable rules: no rules or orientations declared yet".to_string();
    }
    let with_check = fireable.iter().filter(|i| i.item.check.is_some()).count();

    // The number is broken down because "carries a check" does not mean "can block". What a
    // check can do depends entirely on its FORM:
    //   Absent / AbsentAll - refuse a write that INTRODUCES the literal into
    //     the file the check names. The strongest form.
    //   Forbidden - the same, with no file at all - but ONLY on an item bound
    //     Always. `serve::absent_guard::find_forbidden_violation` is fed the
    //     Always pool and nothing else, so a Forbidden check on a moment- or
    //     target-bound item passes the write gate, looks like the strongest
    //     form, and can never block. It is counted as blocking nothing.
    //   Contains - refuses only a write to that same file that REMOVES the
    //     literal (`absent_guard::find_missing_required`). Real, but narrow:
    //     it protects a line, it never tests whether the rule's claim is true.
    //   PathExists - blocks nothing ON ITS OWN, but it is exactly what the
    //     LOCATION arm blocks with: Irreversible severity plus a Path/Dir
    //     binding equal to the check's own path makes the whole location out
    //     of bounds (`absent_guard::location_anchor`). Counted separately,
    //     because it refuses a write for WHERE it lands, not what it carries.
    //
    // Reporting one figure let a store full of Contains checks read as if it
    // were enforced. Counting by FORM rather than by capability then let a
    // Forbidden-without-Always read as the strongest thing in the store. Both
    // corrections came from a review reading the arms rather than the checks.
    let (mut forbidding, mut protecting, mut location, mut blocks_nothing) = (0usize, 0usize, 0usize, 0usize);
    for i in &fireable {
        // One definition, shared with `teeth_line` via `can_refuse`, so the
        // two lines can never disagree about what "can refuse" means.
        let refuses = can_refuse(&i.item);
        // A `Forbidden` check reaches wherever its BINDING says, and there are
        // exactly two bindings that carry a reach it can honour: Always (every
        // file write, via `absent_guard::find_forbidden_violation`) and Command
        // (that one command, via `find_command_violation`). Anything else -
        // a moment, a path, a directory - passes the write gate, looks like the
        // strongest form, and can never fire.
        match &i.item.check {
            Some(model::item::Check::Absent { .. })
            | Some(model::item::Check::AbsentAll { .. })
            | Some(model::item::Check::Forbidden { .. })
                if refuses =>
            {
                forbidding += 1
            }
            Some(model::item::Check::Absent { .. })
            | Some(model::item::Check::AbsentAll { .. })
            | Some(model::item::Check::Forbidden { .. }) => blocks_nothing += 1,
            // A conditional check refuses a CALL that forgot something. Its
            // reach is the Always binding, like Forbidden's, and it is the
            // one form whose requirement is an absence rather than a word
            // to catch - so it counts as teeth exactly when it can fire.
            Some(model::item::Check::Requires { .. }) if refuses => forbidding += 1,
            Some(model::item::Check::Requires { .. }) => blocks_nothing += 1,
            Some(model::item::Check::Contains { .. }) => protecting += 1,
            Some(model::item::Check::PathExists { path }) => {
                let bar = i.item.severity == Some(model::item::Severity::Irreversible)
                    && i.item.bindings.iter().any(|b| {
                        matches!(
                            b,
                            model::item::Binding::Target { kind: model::item::TargetKind::Path | model::item::TargetKind::Dir, value }
                                if value == path
                        )
                    });
                if bar {
                    location += 1;
                } else {
                    blocks_nothing += 1;
                }
            }
            None => {}
        }
    }
    // The other population, and nothing counted it: the rules
    // that were ASKED whether they could refuse and answered no. That answer is
    // the one exit from the gate nothing can verify, so the only honest thing
    // to do with it is show how much of the store rests on it - and how much of
    // that was taken on a bare word, before the reason was required. Bare ones
    // are grandfathered by `gate::revise`, never re-asked by the backlog burn,
    // and would otherwise be invisible forever.
    // NAMED, not just counted, since this is the second half of the same gap
    // `judgement_debt_named` already closed for the debt list below: a bare
    // `no-literal` is grandfathered by `gate::revise` and never re-asked by
    // any backlog burn (see `TeethAnswer::Bare`'s own doc comment), so
    // nothing else in this system will ever surface it again on its own.
    // Sorted OLDEST first - by `first_seq`, the earliest event this store
    // holds for the id, since no event carries a wall-clock timestamp to
    // sort by more precisely - because this is exactly the population nothing
    // ever revisits automatically: the longer one of these has sat bare, the
    // less likely anyone still remembers why, and the more it is the one
    // worth a second look before the next 20 push it off the list.
    let (mut answered_no, mut without_reason) = (0usize, 0usize);
    let mut bare: Vec<(i64, Rot)> = Vec::new();
    for i in &fireable {
        match i.item.tags.iter().find_map(|t| model::store::teeth_answer(t)) {
            Some(model::store::TeethAnswer::Bare) => {
                answered_no += 1;
                without_reason += 1;
                bare.push((
                    first_seq(&store, &i.id),
                    Rot {
                        id: i.id.clone(),
                        project: i.item.project.clone().unwrap_or_else(|| "global".to_string()),
                        what: format!("{:?}, tagged '{}' with no reason", i.item.severity, model::store::NO_LITERAL_TAG),
                    },
                ));
            }
            Some(model::store::TeethAnswer::Reasoned(_)) => answered_no += 1,
            None => {}
        }
    }
    bare.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let bare: Vec<Rot> = bare.into_iter().map(|(_, r)| r).collect();
    // The command-anchored population: the gate asks a heavy Command-anchored
    // fact the SHARPER question
    // (`model::gate::command_teeth_answer`) instead of the plain one just
    // above (`model::store::teeth_answer`): how many answered it with
    // `no-catch-on-command:<why>`. Counted separately, never folded into
    // `answered_no` above - the two loops read two different tags, on
    // purpose, the same way the gate itself now reads only one of them
    // depending on the item's own shape.
    let mut command_answered_no = 0usize;
    for i in &fireable {
        let heavy = matches!(
            i.item.severity,
            Some(model::item::Severity::Irreversible) | Some(model::item::Severity::Costly)
        );
        let command_bound = i.item.bindings.iter().any(|b| {
            matches!(b, model::item::Binding::Target { kind: model::item::TargetKind::Command, .. })
        });
        if heavy
            && command_bound
            && i.item.check.is_none()
            && i.item.tags.iter().find_map(|t| model::gate::command_teeth_answer(t)).is_some()
        {
            command_answered_no += 1;
        }
    }
    let mut out = vec![format!(
        "provable rules: {} of {} rule(s)/orientation(s) carry a runnable check ({:.1}%) - of those, \
         {forbidding} can refuse a write that introduces something forbidden, {location} can refuse a \
         write for landing in a place that is out of bounds, {protecting} can only refuse one that \
         removes a required line from their own file, and {blocks_nothing} block nothing at all; \
         {answered_no} other rule(s) were asked and answered that nothing can catch them, {without_reason} \
         of those without saying why (a bare answer nothing will ask about again), and \
         {command_answered_no} of those anchored to a command answered with the sharper \
         no-catch-on-command tag instead",
        with_check,
        fireable.len(),
        100.0 * with_check as f64 / fireable.len() as f64
    )];
    out.extend(name_rot("bare no-catch", &bare, full));
    out.join("\n")
}

/// The `seq` of the earliest event on record for `id` - the closest thing to
/// an age this store can answer, since no event carries a wall-clock
/// timestamp of its own (`thor_core::event_store::Event`'s own fields).
/// `get_events_by_entity` orders its rows `ORDER BY seq`, oldest first (the
/// same fact `model::served::last_trigger`'s own doc comment already relies
/// on), so the first row back is the item's own declaration - the point this
/// function exists to find, without adding a timestamp column nothing else
/// in this store has ever needed.
///
/// Fails open to `i64::MAX` on anything that goes wrong (a broken log, an id
/// with no events on record) - the same fail-open reasoning `model::served::
/// served_count` already gives for the identical query: the only thing this
/// number ever feeds is the ORDER of an advisory list, never a refusal, and
/// sorting a lookup failure to the very end is safer than guessing it is the
/// oldest thing in the store.
pub(crate) fn first_seq(store: &EventStore, id: &str) -> i64 {
    store.get_events_by_entity(id).ok().and_then(|events| events.first().map(|e| e.seq)).unwrap_or(i64::MAX)
}

/// The one definition of "this check can refuse something", shared by
/// `proof_line` and `teeth_line` so the two can never disagree about it.
pub(crate) fn can_refuse(item: &model::item::Item) -> bool {
    let always = item.bindings.iter().any(|b| matches!(b, model::item::Binding::Always));
    let command = item
        .bindings
        .iter()
        .any(|b| matches!(b, model::item::Binding::Target { kind: model::item::TargetKind::Command, .. }));
    match &item.check {
        Some(model::item::Check::Absent { .. }) | Some(model::item::Check::AbsentAll { .. }) => true,
        Some(model::item::Check::Forbidden { .. }) => always || command,
        // A `requires` check reaches wherever its Command target says (see
        // `absent_guard::find_requires_violation`) - never through Always,
        // which the gate refuses outright for this check kind:
        // there is no content match left to narrow it with, so an
        // Always-bound one would either never fire or fire on everything,
        // and neither is a shape the store can hold any more. `command`
        // alone decides it here.
        Some(model::item::Check::Requires { .. }) => command,
        _ => false,
    }
}
