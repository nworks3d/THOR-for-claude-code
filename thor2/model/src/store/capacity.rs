use super::*;

/// What the capacity check concluded about a new item's chances of ever
/// being shown.
#[derive(Debug)]
pub enum Capacity {
    /// At least one of its bindings has room, or it outranks enough rivals.
    Fine,
    /// Every binding is already full of rivals it can never outrank. The item
    /// would be stored, fire nowhere, and nothing would say so.
    DeadOnArrival(Refusal),
    /// A Path, Dir or Command binding - a place `pool_rivals` can count
    /// completely - already holds `item::MAX_ITEMS` live rivals, AT ANY
    /// WEIGHT. Distinct from `DeadOnArrival`: that variant means the item can
    /// never reach ANY block on ANY binding it carries; this one means ONE
    /// binding it names is already spoken for, regardless of what its other
    /// bindings might do. Both refuse the write the same way - see
    /// `full_reliable_anchor` for why counting every rival, not only the
    /// equal-or-heavier ones, is what closes the silent-displacement gap.
    Full(Refusal),
    /// A binding is full of rivals at the same weight or heavier. Whether
    /// this item is seen then depends on closeness at some future moment,
    /// which nobody can decide now - so it is said, not enforced.
    Crowded(String),
    /// Every binding on this item is a DIRECTORY (`is_all_dir_binding_set`) -
    /// the note is about BREADTH (this reaches every file under a whole
    /// tree, read after anything anchored at the exact file touched), never
    /// about a rival pool being full. Split out from `Crowded`
    /// the two do not share one shape, and `crowding_debt` (`bin/serve/crowding.rs`)
    /// read either one as "stored onto a place that is already full" and
    /// nagged the writer to fold, re-anchor or tag it crowded-on-purpose.
    /// Measured the same day: `claude-app-sandbox-echte-schijf-via-wmi` and
    /// `nas-naar-prullenbak-via-rename-naar-recycle`, both bound to
    /// directories only, were nagged at Stop although `serve why --file` on
    /// a file under the anchor answered "1 item(s) apply; the block would
    /// show 1" - the place was never full, so treating the advisory as a
    /// displacement was simply wrong. `Broad` carries the identical wording
    /// `Crowded` carries for this case (nothing about the note itself was
    /// wrong, only what read it), so every surface that already shows a
    /// `Crowded` note to the writer of a remember/revise shows this one the
    /// same way; only `crowding_debt`'s own displacement nag is narrowed to
    /// `Crowded` alone.
    Broad(String),
}

/// Which live items would compete with `item` at the moment `binding` stands
/// for.
///
/// `Always` is deliberately not a pool here: session start ranks nothing, so a
/// pin never takes another pin's place by rank (CONTRACT: the five surfaces
/// never share a candidate pool). What it CAN run out of is bytes: the block
/// holds `HOOK_OUTPUT_LIMIT_BYTES`, and that place is counted separately
/// (`standing_overflow_refusal`, `standing_overflow_place`).
///
/// Scope follows what actually gets served: a project item competes with its
/// own project and with the global tier that reaches every project. A GLOBAL
/// item is compared only against other globals, because the projects it will
/// land in are not knowable at write time and guessing them would refuse
/// writes for crowding that may never happen.
/// A DIRECTORY rival is deliberately NOT counted against a file inside it,
/// and this note exists because the opposite was tried for a few hours on
/// And was wrong.
///
/// The reasoning that failed held that a file touch offers its parent
/// directory as a second target beside the path, putting a directory anchor in
/// the pool every time a file under it is touched. It does not.
/// `ServeInput::add_file` adds
/// a Path target only, and `normalize::target_matches` refuses a kind
/// mismatch, so that pool is never assembled anywhere.
///
/// Why that mattered rather than being a harmless extra: this count decides a
/// REFUSAL. Over-counting refuses an honest write for rivals it will never
/// meet, and the comment justifying it claimed the safe direction while doing
/// the unsafe one. Two independent reviews found it the same evening, both by
/// reading `input.rs` instead of the comment.
///
/// What is true about a Dir binding is said where it belongs, in `capacity`:
/// it reaches no automatic serving surface at all.
pub(super) fn pool_rivals<'a>(
    candidates: &'a [(String, Item)],
    item: &Item,
    binding: &Binding,
) -> Vec<&'a (String, Item)> {
    // A Command anchor is read once, as the call the runtime would see it
    // when this very command is typed (see `command_covers`).
    let new_command = match binding {
        Binding::Target { kind: crate::item::TargetKind::Command, value } => {
            Some(crate::shell::segments(value, crate::shell::Dialect::PowerShell))
        }
        _ => None,
    };
    // The files and hosts that command names are targets of the same call
    // (`ServeInput::add_command`): a fact bound to one of them is in the same
    // block, so it is an occupant of the place too. One implementation, the
    // one `serve why` reads (`normalize::paths_in_command`).
    let named_in_command: Vec<(crate::item::TargetKind, String)> = match binding {
        Binding::Target { kind: crate::item::TargetKind::Command, value } => crate::normalize::paths_in_command(value)
            .into_iter()
            .map(|p| (crate::item::TargetKind::Path, p))
            .chain(crate::normalize::hosts_in_command(value).into_iter().map(|h| (crate::item::TargetKind::Host, h)))
            .collect(),
        _ => Vec::new(),
    };
    // Path and Dir anchors are compared the way delivery compares them: a relative anchor is read
    // against the project's working copy (`normalize::same_place`), so "README.md" and
    // "docs/README.md" are two places here as they are when a file is touched.
    let root = crate::normalize::match_root();
    type KindMatch<'a> = &'a dyn Fn(&Item, &Binding) -> bool;
    let Some(kind_match): Option<KindMatch> = (match binding {
        Binding::Always => None,
        Binding::Moment(_) => {
            Some(&|_: &Item, b: &Binding| matches!((b, binding), (Binding::Moment(x), Binding::Moment(y)) if x == y))
        }
        Binding::Target { .. } => Some(&|other: &Item, b: &Binding| match (b, binding) {
            (Binding::Target { kind: bk, value: bv }, Binding::Target { kind, value }) => {
                let project = other.project.as_deref();
                crate::normalize::same_place(project, *bk, bv, *kind, value, root.as_deref())
                    || new_command.as_ref().is_some_and(|segments| {
                        *bk == crate::item::TargetKind::Command && crate::shell::reaches_any(bv, segments)
                    })
                    || named_in_command.iter().any(|(k, v)| k == bk && crate::normalize::same_place(project, *bk, bv, *k, v, root.as_deref()))
            }
            _ => false,
        }),
    }) else {
        return Vec::new();
    };

    candidates
        .iter()
        .filter(|(id, other)| shares_a_pool_with(item, id, other))
        .filter(|(_, other)| other.bindings.iter().any(|b| kind_match(other, b)))
        .collect()
}

/// Whether `other` (stored as `id`) can sit in a pool `item` is in: a live
/// firing kind of its own project or of the global tier (scope: see
/// `pool_rivals`).
pub(super) fn shares_a_pool_with(item: &Item, id: &str, other: &Item) -> bool {
    if id == item.id || !other.kind.can_fire() {
        return false;
    }
    match (item.project.as_deref(), other.project.as_deref()) {
        (None, None) => true,
        (None, Some(_)) => false,
        (Some(_), None) => true,
        (Some(mine), Some(theirs)) => mine == theirs,
    }
}

/// Whether the Command anchor `broad` fires on every call the Command anchor
/// `narrow` fires on - the runtime's own word-prefix reading
/// (`shell::reaches_any`: the anchor's words are a prefix of the call's), asked
/// of `narrow` read as a call. `normalize::target_matches` cannot answer this:
/// it compares paths (equality or a path-segment suffix), so `node
/// tools/push.mjs` never counted as a rival of `node tools/push.mjs 10.0.0.5`
/// while at runtime it reaches every call the longer anchor was written for.
/// Both anchors are read in the PowerShell dialect, the one an anchor itself is
/// parsed in (a backslash is literal).
pub(super) fn command_covers(broad: &str, narrow: &str) -> bool {
    crate::shell::reaches_any(broad, &crate::shell::segments(narrow, crate::shell::Dialect::PowerShell))
}

/// The live items that fire together on the BUSIEST call a narrower rival
/// anchor stands for, when the NEW Command `binding` is a word prefix of that
/// anchor: the new item fires on that call too, so those items and the new one
/// all compete for its block. Empty for any other kind of binding, or when no
/// live anchor is narrower than the new one.
///
/// Counted by the write gate's capacity refusal only (`full_reliable_anchor`),
/// never by `pool_rivals`. Not every narrower anchor counts: `ssh`, written
/// when a dozen different `ssh <host>` anchors exist, is not crowded by them,
/// because no single call reaches all twelve. A call is the unit that
/// competes, so this takes the one call (a narrower anchor read as a call)
/// where the most live items fire at once - the displacement the refusal can
/// actually promise.
pub(super) fn busiest_narrower_call<'a>(
    candidates: &'a [(String, Item)],
    item: &Item,
    binding: &Binding,
) -> Vec<&'a (String, Item)> {
    let Binding::Target { kind: crate::item::TargetKind::Command, value } = binding else {
        return Vec::new();
    };
    let in_scope: Vec<&(String, Item)> =
        candidates.iter().filter(|(id, other)| shares_a_pool_with(item, id, other)).collect();
    let commands = |other: &Item| -> Vec<String> {
        other
            .bindings
            .iter()
            .filter_map(|b| match b {
                Binding::Target { kind: crate::item::TargetKind::Command, value } => Some(value.clone()),
                _ => None,
            })
            .collect()
    };
    let mut narrower: Vec<String> = in_scope
        .iter()
        .flat_map(|(_, other)| commands(other))
        .filter(|ov| ov != value && command_covers(value, ov))
        .collect();
    narrower.sort();
    narrower.dedup();

    let mut busiest: Vec<&(String, Item)> = Vec::new();
    for call in &narrower {
        let firing: Vec<&(String, Item)> = in_scope
            .iter()
            .copied()
            .filter(|(_, other)| commands(other).iter().any(|ov| command_covers(ov, call)))
            .collect();
        if firing.len() > busiest.len() {
            busiest = firing;
        }
    }
    busiest
}

/// Would this item ever reach a block, and if not, is that provable?
///
/// WHY THIS EXISTS AND WHY IT IS NOT A KNOB. CONTRACT R1 names "anchors on a
/// full target" as a refusal class and nothing ever implemented it, so by
/// R1's own last line that refusal did not exist. Version 1 had one, counted
/// per anchor; that unit is wrong here. of the 38 items
/// competing at the worst target, only 5 were anchored there and 33 were
/// bound to a MOMENT, so a per-anchor gate would have let every one of them
/// through. The unit that competes is the pool `rank::select` assembles.
///
/// TWO ANSWERS, ALONG THE LINE THE DOCTRINE ALREADY DRAWS. A refusal has to
/// be provable, so it fires only when EVERY binding the item carries is
/// already full of rivals of STRICTLY heavier severity. Severity is compared
/// before closeness, so no context at any future moment can lift this item
/// into the block: it is dead on arrival, and storing it would be cover that
/// looks real and never fires. Anything less is a warning, because whether a
/// same-weight rival wins depends on closeness to something that has not
/// happened yet, and refusing on a guess is how a gate teaches people to
/// route around it.
///
/// No new constant: the line is `item::MAX_ITEMS`, the number of places a
/// block actually has. A configurable capacity would be exactly the
/// compensating knob CONTRACT R9 calls a reported design failure.
///
/// A THIRD ANSWER SITS BETWEEN THOSE TWO, since a crowding tightening made
/// 2026-09: a Path/Dir/Command binding's sitting rivals are a place
/// `pool_rivals` counts completely (see `full_reliable_anchor`), so a write
/// that would put this item on one already holding `item::MAX_ITEMS` of them
/// - at ANY weight, not only equal-or-heavier - is refused too, before the
///   two answers above are even asked. A Moment binding still only ever gets
///   the warning: the facts that would truly collide with it live at whatever
///   file or command the moment next fires on, a set this function cannot
///   enumerate before that happens, and refusing on a guess is how a gate
///   teaches people to route around it.
pub fn capacity(store: &EventStore, item: &Item) -> anyhow::Result<Capacity> {
    let _root = crate::normalize::scoped_match_root(project_root_for(store, item.project.as_deref()));
    let mut bindings: Vec<&Binding> =
        item.bindings.iter().filter(|b| !matches!(b, Binding::Always)).collect();
    // In a folder for a subject (a plain folder with its own marker and no git) a note
    // bound to its own project is not shown by place: it is found by matching the
    // person's prompt (`serve::other_project::narrow_to_prompt`), so there is no
    // block to be crowded out of, however many such notes there are.
    if is_topic_project(store, item.project.as_deref()) {
        bindings.retain(|b| !is_own_project_binding(b, item.project.as_deref()));
    }
    if (bindings.is_empty() && !is_standing(item)) || !item.kind.can_fire() {
        return Ok(Capacity::Fine);
    }
    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store)?
    } else {
        live_items_from_fold(store)?
    };

    // THE ALWAYS PLACE IS A PLACE TOO: the session start block holds what fits
    // in `HOOK_OUTPUT_LIMIT_BYTES`, and a pin that no longer fits would push a
    // standing rule out of it. Refused like a full file or command place.
    // (The place-bound pin rule is the tool server's: `pin_block`, settled in `mcp`. It is not here,
    // because the installer seeds starter notes straight through this gate.)
    if let Some(refusal) = standing_overflow_refusal(&candidates, item) {
        return Ok(Capacity::Full(refusal));
    }
    if bindings.is_empty() {
        return Ok(Capacity::Fine);
    }

    if let Some(refusal) = full_reliable_anchor(&candidates, item, &bindings) {
        return Ok(Capacity::Full(refusal));
    }

    // A Dir target reaches NO automatic serving surface. `ServeInput::add_file`
    // adds a Path target only, and `normalize::target_matches` refuses a kind
    // mismatch, so `rank::select` drops a Dir-bound item before it compares a
    // single path. Such an item can still REFUSE - the guard's location and
    // dir-content arms narrow their own pool by kind and decide containment
    // themselves - but it will never appear as advice at a file touch.
    //
    // Said out loud rather than refused, because "only ever refuses" is a
    // legitimate thing for a rule to be. But it has to be SAID, because this
    // is exactly the case the crowding count below cannot see: a directory
    // pool holding three items reads as roomy while being unreachable.
    // `bindings` above already dropped every Always, so this has to ask the
    // ITEM, not the filtered list. A pinned item is served in full at every
    // session start, so "never shown as advice" would be a flat lie about an
    // [Always, Dir] pair - and both reviews caught exactly that wording.
    if is_all_dir_binding_set(item, &bindings) {
        // Note, not a refusal: a directory anchor DOES reach
        // the files inside it (`normalize::target_matches`), so this is about
        // breadth, not about silence. It must not say such an item could never
        // be shown at all, which was true of the matcher as it stood and is
        // the defect that fix closes.
        //
        // `Broad`, not `Crowded`, - see `Capacity::Broad`'s
        // own doc comment for why a note about reaching every file under a
        // tree must never be read as a rival pool being full.
        return Ok(Capacity::Broad(
            "every binding on this item is a DIRECTORY, so it reaches every file inside that \
             directory. That is broad on purpose and it is read AFTER anything anchored at the \
             exact file being touched. If this fact is really about one file or one command, bind \
             it there and it will be read first."
                .to_string(),
        ));
    }

    let mine = crate::item::severity_rank(item.severity);
    let mut every_binding_is_hopeless = true;

    for binding in &bindings {
        let rivals = pool_rivals(&candidates, item, binding);
        let heavier = rivals.iter().filter(|(_, o)| crate::item::severity_rank(o.severity) < mine).count();
        if heavier < crate::item::MAX_ITEMS {
            every_binding_is_hopeless = false;
        }
    }
    // The note half (never a refusal) is its own function - see
    // `crowded_binding_note`'s own doc comment for why: `capacity_for_revise`
    // needs to ask this exact question again, against the same candidates, to
    // measure a REVISE's own crowding note. Before it also had to
    // ask `is_all_dir_binding_set` a second time here, to tell that note
    // apart from the different, unconditional directory note just above -
    // both shared the one `Crowded` shape. Now they do not: the directory
    // note is `Capacity::Broad`, so `capacity_for_revise` only ever sees a
    // `Crowded` value here in the first place, nothing left to tell apart.
    let crowded = crowded_binding_note(&candidates, item, &bindings).map(|(note, _, _)| note);

    if every_binding_is_hopeless {
        let worst = bindings
            .iter()
            .map(|b| (describe(b), pool_rivals(&candidates, item, b)))
            .max_by_key(|(_, r)| r.len())
            .map(|(d, r)| {
                let ids: Vec<&str> = r.iter().take(3).map(|(id, _)| id.as_str()).collect();
                format!("{d} is held by {} heavier item(s), among them {}", r.len(), ids.join(", "))
            })
            .unwrap_or_default();
        return Ok(Capacity::DeadOnArrival(Refusal {
            kind: Default::default(),
            problem: format!(
                "every binding on this item is already full of heavier rivals, so it can never \
                 reach a block: {worst}"
            ),
            fix: "give it a binding that is actually free - the exact file or command it is about \
                  rather than a broad moment - or fold the constraint into the item that already \
                  holds that ground. Do not raise its severity to win the place: that pushes a \
                  heavier warning out to show a lighter one. Storing it as it stands would be \
                  cover that looks real and never fires."
                .to_string(),
        }));
    }
    Ok(match crowded {
        Some(note) => Capacity::Crowded(note),
        None => Capacity::Fine,
    })
}

/// Whether `project` is registered at a folder for a subject: a plain folder with its
/// own `.thor-project` marker and no git repository above it. Read from the
/// registration alone, like every other registered-folder question.
pub fn is_topic_project(store: &EventStore, project: Option<&str>) -> bool {
    let Some(project) = project else { return false };
    let Some((root, _)) = registered_root_raw(store, project) else { return false };
    crate::checkout::plain_root(&root).as_deref() == Some(root.as_path())
}

/// The folder `project` is registered at, when there is one (what the write gate
/// resolves a bare file name against).
pub fn project_root_for(store: &EventStore, project: Option<&str>) -> Option<PathBuf> {
    registered_root_raw(store, project?).map(|(root, _)| root)
}

/// A project binding that names the item's own project.
pub(super) fn is_own_project_binding(binding: &Binding, project: Option<&str>) -> bool {
    matches!(
        binding,
        Binding::Target { kind: crate::item::TargetKind::Project, value }
            if project.is_some_and(|p| crate::checkout::same_project_name(value, p))
    )
}

/// The place a crowded note stands on and the notes that already hold it (up to
/// three ids, the same ones `capacity`'s warning names), or `None` when the note
/// is not crowded. For the hold at the end of a turn.
pub fn crowded_place(store: &EventStore, item: &Item) -> Option<(String, Vec<String>)> {
    let bindings: Vec<&Binding> = item.bindings.iter().filter(|b| !matches!(b, Binding::Always)).collect();
    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store).ok()?
    } else {
        live_items_from_fold(store).ok()?
    };
    let _root = crate::normalize::scoped_match_root(project_root_for(store, item.project.as_deref()));
    let (_, binding, _) = crowded_binding_note(&candidates, item, &bindings)?;
    Some((describe(binding), crowding_names(&candidates, item, binding)))
}

/// Up to three ids of the notes already on `binding`'s place, heaviest first.
pub(super) fn crowding_names(candidates: &[(String, Item)], item: &Item, binding: &Binding) -> Vec<String> {
    let mine = crate::item::severity_rank(item.severity);
    let mut rivals: Vec<&(String, Item)> = pool_rivals(candidates, item, binding)
        .into_iter()
        .filter(|(_, o)| crate::item::severity_rank(o.severity) <= mine)
        .collect();
    rivals.sort_by_key(|(id, o)| (crate::item::severity_rank(o.severity), id.clone()));
    rivals.iter().take(3).map(|(id, _)| id.clone()).collect()
}

/// Every binding this item carries (besides `Always`, already dropped by
/// `capacity`'s own caller) is a DIRECTORY - the one case `capacity` reports
/// unconditionally, before it ever asks `pool_rivals` a single question. A
/// pinned item is exempt: `Always` next to a `Dir` still means "everywhere",
/// not "this one broad place" - see `capacity`'s own comment on why the
/// filtered `bindings` list is not enough to decide this alone.
pub(super) fn is_all_dir_binding_set(item: &Item, bindings: &[&Binding]) -> bool {
    let pinned = item.bindings.iter().any(|b| matches!(b, Binding::Always));
    !pinned && bindings.iter().all(|b| matches!(b, Binding::Target { kind: crate::item::TargetKind::Dir, .. }))
}

/// The first binding (in order) already holding `item::MAX_ITEMS` live rivals
/// of the same weight or heavier, the note `capacity`'s own `Crowded` case
/// builds from it, and the count the note quotes - factored out of
/// `capacity`'s own loop so `capacity_for_revise` can ask the identical
/// question, against the same candidates, without re-deriving the wording and
/// risking a second copy that silently drifts from the first.
///
/// Returns the earliest binding whose rivals reach the cap, not every one
/// that does - exactly what `capacity`'s own `crowded.is_none()` guard kept
/// before this was its own function: a note names ONE place to fix, not an
/// exhaustive report of every full pool this item touches.
pub(super) fn crowded_binding_note<'a>(
    candidates: &[(String, Item)],
    item: &Item,
    bindings: &[&'a Binding],
) -> Option<(String, &'a Binding, usize)> {
    let mine = crate::item::severity_rank(item.severity);
    for binding in bindings {
        let rivals = pool_rivals(candidates, item, binding);
        let at_least_equal = rivals.iter().filter(|(_, o)| crate::item::severity_rank(o.severity) <= mine).count();
        if at_least_equal >= crate::item::MAX_ITEMS {
            let names = crowding_names(candidates, item, binding);
            let note = format!(
                "{} already holds {at_least_equal} note(s) of the same weight or heavier ({}), and a block shows only {} - \
                 this one may well never be shown there. Move it to the exact file or command it is about, or fold it into one of those notes.",
                describe(binding),
                names.join(", "),
                crate::item::MAX_ITEMS
            );
            return Some((note, binding, at_least_equal));
        }
    }
    None
}

/// `capacity`, sharpened for a REVISE that leaves every binding exactly as it
/// was.
///
/// MEASURED, NOT PREDICTED, AND HERE IS WHY THAT DIFFERENCE IS SOUND. A
/// revise that keeps its bindings does not move into a place and wonder if it
/// will be seen there - it is already the live occupant of every binding it
/// carries (`full_reliable_anchor`'s own doc comment: a write never refuses
/// the binding an item already stands on), and has been since some earlier
/// write. So "will this be shown at that binding" is not a question about the
/// future the way it is for a brand new `declare` or a revise that just
/// changed WHERE the item sits - the store's own `item_served` log already
/// answered it, every time a gate actually reached this item and chose to
/// show it or not.
///
/// THE DAY THIS WAS MEASURED. A revise that changed only an item's falsifier
/// text, bindings untouched, got the ordinary "may well never be shown there"
/// prediction - while that same item had been served 55 times at that exact
/// binding since its last verdict, and doctor's own crowding line counted
/// nothing outranked in the project. The note guessed at a future the log had
/// already settled.
///
/// WHY A CHANGED BINDING OR A BRAND NEW `declare` DOES NOT GET THIS. Either
/// one is a real unknown again: a new binding has no service history AT THAT
/// BINDING to read (the item's OLD servings happened somewhere else, and
/// counting them here would measure the wrong place), and a `declare` has no
/// `existing` at all to compare against. Both keep the ordinary prediction
/// from `capacity` untouched.
///
/// `now` is an ISO-8601 UTC timestamp (`served_at`'s own shape) - threaded in
/// by the caller rather than read from the clock in here, so this stays as
/// testable against a fixed instant as everything else this crate proves
/// against a temp store.
pub fn capacity_for_revise(
    store: &EventStore,
    existing: &Item,
    updated: &Item,
    now: &str,
) -> anyhow::Result<Capacity> {
    let _root = crate::normalize::scoped_match_root(project_root_for(store, updated.project.as_deref()));
    let cap = capacity(store, updated)?;
    if existing.bindings != updated.bindings {
        return Ok(cap);
    }
    // THE SAME RULE FOR "CAN NEVER REACH A BLOCK". The estimate
    // said an item standing on dashboard.html was held by 6 heavier rivals
    // and "can never reach a block", while the log showed it served 1028
    // times in 30 days, 432 of them at that very file. For an item that
    // already stands on every binding it keeps, the log's servings answer
    // both estimates the same way: shown, so not crowded out.
    if let Capacity::DeadOnArrival(_) = &cap {
        let served = crate::served::served_count(store, &updated.id, now, crate::served::SERVED_WINDOW_DAYS)?;
        if served == 0 {
            return Ok(cap);
        }
        let place = updated
            .bindings
            .iter()
            .find(|b| !matches!(b, Binding::Always))
            .map(describe)
            .unwrap_or_else(|| "its bindings".to_string());
        return Ok(Capacity::Crowded(format!(
            "shown {served} time(s) in the last {} days at {place} - not crowded out",
            crate::served::SERVED_WINDOW_DAYS
        )));
    }
    // The one note this function knows how to measure is the per-binding
    // one `crowded_binding_note` builds (`Capacity::Crowded`). The
    // all-directory note `capacity` returns unconditionally, before ever
    // reaching that computation, says something about BREADTH, not about a
    // rival pool - there is nothing here for a servings count to confirm or
    // replace. Before the two shared one shape, so telling them
    // apart took a second `is_all_dir_binding_set` call, against the same
    // candidates `capacity` had already asked it against. Now the directory
    // note is its own variant (`Capacity::Broad` - see its own doc comment),
    // so this guard alone already excludes it: a `Broad` value can never
    // match `Crowded(_)` in the first place.
    if !matches!(cap, Capacity::Crowded(_)) {
        return Ok(cap);
    }
    let bindings: Vec<&Binding> =
        updated.bindings.iter().filter(|b| !matches!(b, Binding::Always)).collect();
    let candidates = if store.heads_projection_current() {
        live_items_from_projection(store)?
    } else {
        live_items_from_fold(store)?
    };
    let Some((_, binding, _)) = crowded_binding_note(&candidates, updated, &bindings) else {
        return Ok(cap);
    };
    let served = crate::served::served_count(store, &updated.id, now, crate::served::SERVED_WINDOW_DAYS)?;
    if served == 0 {
        return Ok(cap);
    }
    Ok(Capacity::Crowded(format!(
        "shown {served} time(s) in the last {} days at {} - not crowded out",
        crate::served::SERVED_WINDOW_DAYS,
        describe(binding)
    )))
}

/// Whether `item` is served at every session start: a firing kind bound
/// `Always` (the filter `serve::session_start::select` applies).
pub(super) fn is_standing(item: &Item) -> bool {
    item.kind.can_fire() && item.bindings.iter().any(|b| matches!(b, Binding::Always))
}

/// The standing items the session start block of `project` (`None`: a block
/// with global items only) holds: the live ones that apply there, with
/// `replacing` standing in for its own earlier version, or added when it is new.
/// Counts the stale ones `serve::decay` would drop too, so it errs towards
/// refusing, never towards a silent cut.
pub(super) fn standing_in_block<'a>(
    candidates: &'a [(String, Item)],
    project: Option<&str>,
    replacing: Option<&'a Item>,
) -> Vec<(&'a str, &'a Item)> {
    let mut block: Vec<(&str, &Item)> = candidates
        .iter()
        .filter(|(_, other)| is_standing(other) && !is_overflow_pin(other) && project_applies_to(other.project.as_deref(), project))
        .filter(|(id, _)| replacing.is_none_or(|r| r.id != *id))
        .map(|(id, other)| (id.as_str(), other))
        .collect();
    if let Some(new) = replacing {
        if is_standing(new) && !is_overflow_pin(new) && project_applies_to(new.project.as_deref(), project) {
            block.push((new.id.as_str(), new));
        }
    }
    block
}
