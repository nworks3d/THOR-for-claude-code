use super::*;

/// Past this many characters, a library entry is asked whether it is really
/// ONE thing.
///
/// Length alone cannot tell a pile from a long entry: on the owner's own
/// library 74 of 84 entries sit under 300 characters, four more under 600, and
/// the largest legitimate entry is a single pizza dough recipe at 1478, while a
/// pile of a training schema, an injury, the equipment, a body measurement and
/// a nutrition plan came to about 1400. So a hard cap would refuse the recipe
/// to catch the pile. This number is not a limit; it is where the question
/// starts.
pub(crate) const ASK_IF_LONGER_THAN: usize = 600;

/// The fewest words a reason needs to count as a sentence naming one thing, and not a tick.
const ONE_THING_REASON_MIN_WORDS: usize = 4;

/// Is this long body one thing, or several glued together?
///
/// Nothing here judges the text - it cannot, and a rulebook that judges
/// content does not generalise. What it does is refuse to let a long entry
/// through in silence: name the single thing it is, or split it. A question
/// that has to be answered changes what a cheap model does; prose in the tool
/// description does not (it filled the schema's escape hatch in on its first
/// try and filed the whole pile as one entry).
pub(crate) fn refuse_a_pile(args: &ShelveArgs, already_asked: bool) -> Result<(), String> {
    let body = args.body.trim();
    if body.chars().count() <= ASK_IF_LONGER_THAN {
        return Ok(());
    }
    let said = args.one_thing_because.as_deref().map(str::trim).unwrap_or("");
    // A real sentence, not a tick - and only from a caller that has already
    // been refused once. Answering before the question was asked is how a
    // five-part pile got in with a reason that listed all five parts.
    if already_asked && said.split_whitespace().count() >= ONE_THING_REASON_MIN_WORDS {
        return Ok(());
    }
    Err(format!(
        "REFUSED: this entry's body is {} characters, and at that size it is usually several things \
         glued together - a schema AND an injury AND the equipment AND a measurement. An entry that \
         holds five things cannot be found by four of them, and it cannot be corrected without \
         retiring the whole thing. Nothing was written. Do ONE of these two:\n\
         1. SPLIT IT. File each thing as its own entry on this same shelf, each with a title that \
         stands on its own and its own labels. That is what labels are for.\n\
         2. IT REALLY IS ONE THING? Send it AGAIN with 'one_thing_because' naming that one thing in \
         a real sentence - \"one pizza dough recipe\", \"one training day from warm-up to last set\". \
         A long recipe is one thing and goes in on that second call. A reason that lists several \
         things - the schema AND the food AND the injury - is not naming one thing, it is describing \
         a pile, and splitting is the answer. This question is always asked once, before any reason \
         counts.",
        body.chars().count()
    ))
}

/// What makes two shelve calls "the same pile": the shelf and the title, NOT
/// the body.
///
/// A model that answers the question tightens the text a little on each retry;
/// if the body were part of the key every retry would read as a new pile that
/// was never asked, and it would be asked again and again. Splitting changes
/// the title (that is what a split IS), so a split never inherits a question,
/// while "same thing, said better" lands on the second call as it should.
pub(crate) fn pile_key(args: &ShelveArgs) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    args.shelf.trim().to_lowercase().hash(&mut h);
    args.title.trim().to_lowercase().hash(&mut h);
    // A correction usually leaves the title empty to keep the one it has, so
    // without the number every long correction on a shelf would share one key
    // - and one refusal would wave the rest through.
    args.id.hash(&mut h);
    h.finish()
}

/// The shelves as "name (entries), ..." for a refusal that lists them.
fn shelf_list(shelves: &[::library::Shelf]) -> String {
    shelves.iter().map(|s| format!("{} ({})", s.name, s.entries)).collect::<Vec<_>>().join(", ")
}

/// The library's shelves, for a refusal that has to show both lanes. A missing
/// or unreadable library says so plainly rather than pretending there are no
/// shelves - "there are none" would read as permission to invent one.
pub(crate) fn shelf_menu(library: Option<&std::path::Path>) -> String {
    let Some(path) = library else {
        return "shelves in the library: no library is wired up on this machine, so ask the owner before \
                treating this as everyday knowledge"
            .to_string();
    };
    match ::library::Library::open(path).and_then(|lib| lib.shelves()) {
        Ok(shelves) if shelves.is_empty() => {
            "shelves in the library: none yet - ask the owner what the first one should be called".to_string()
        }
        Ok(shelves) => format!("shelves in the library: {}", shelf_list(&shelves)),
        Err(e) => format!("shelves in the library: could not be read ({e})"),
    }
}

/// Refuse filing onto a shelf that does not exist, unless the owner just named
/// it - the library lane's twin of `refuse_a_new_collection`. Same shape of
/// refusal (name what is missing, name the one way through, accept nothing but
/// the owner's own word repeated back), but this one actually OPENS the shelf
/// on a match: a shelf is a real row this crate controls
/// (`library::Library::create_shelf`), never merely whatever a live item's own
/// field happens to say, so there is something concrete to create.
///
/// An agent that found no fitting shelf has exactly one correct move, asking;
/// without this it had no way to act on the answer, and the owner would have
/// to leave the conversation and run a command himself. The rule does not
/// change - only the owner names a shelf - only who presses the button once he
/// has.
pub(crate) fn open_a_new_shelf_if_named_by_owner(
    lib: &::library::Library,
    shelf: &str,
    named_by_owner: Option<&str>,
) -> Result<(), String> {
    let shelf = shelf.trim();
    let shelves = lib.shelves()?;
    if shelves.iter().any(|s| s.name.eq_ignore_ascii_case(shelf)) {
        return Ok(());
    }
    if named_by_owner.map(str::trim).is_some_and(|n| n.eq_ignore_ascii_case(shelf)) {
        return lib.create_shelf(shelf, "").map_err(|refusal| format!("REFUSED: {refusal}"));
    }
    if let Some(mismatch) = named_by_owner.map(str::trim).filter(|n| !n.is_empty()) {
        return Err(format!(
            "REFUSED: this write says the owner named a new shelf '{mismatch}', but it files the entry on \
             '{shelf}'. Those have to be the same word - file it where he said, or ask him again which of \
             the two he meant."
        ));
    }
    let menu = if shelves.is_empty() {
        "there are none yet, so this would be the first".to_string()
    } else {
        shelf_list(&shelves)
    };
    Err(format!(
        "REFUSED: there is no shelf called '{shelf}' - nothing was filed. Put it on one of these: {menu}. \
         If none of them honestly fits, STOP and ASK the owner what the new shelf should be called, and \
         repeat his name in 'new_shelf_named_by_owner' on your next call - never invent one, and never file \
         it somewhere it does not belong just to get past this."
    ))
}
