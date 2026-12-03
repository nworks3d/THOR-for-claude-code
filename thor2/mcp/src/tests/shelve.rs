use super::*;
use crate::shelf::ASK_IF_LONGER_THAN;

/// A body just past the point where an entry is asked whether it is one thing.
fn long_body() -> String {
    "x".repeat(ASK_IF_LONGER_THAN + 300)
}

/// The agent door can correct what it filed: without that the only way to fix a typo is a
/// second entry saying the same thing better, which is how a shelf stops being worth reading.
#[tokio::test]
async fn shelve_with_a_number_corrects_that_entry_instead_of_filing_a_second_one() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let filed = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Spareribs met kersenhout".to_string(),
            body: "Twee uur op 120 graden.".to_string(),
            labels: vec!["bbq".to_string()],
            one_thing_because: None,
            ..Default::default()
        }))
        .await;
    assert!(filed.starts_with("filed"), "{filed}");
    let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

    let fixed = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: Some(id),
            shelf: "eten".to_string(),
            title: "Spareribs met appelhout".to_string(),
            body: String::new(),
            labels: vec![],
            one_thing_because: None,
            ..Default::default()
        }))
        .await;
    assert!(fixed.starts_with("revised"), "{fixed}");

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert_eq!(lib.entries("eten", None).unwrap().len(), 1, "one entry, not two");
    let now = lib.get(id).unwrap().unwrap();
    assert!(now.title.contains("appelhout"));
    assert!(now.body.contains("120 graden"), "a field you did not mention keeps its value");
    assert_eq!(lib.history(id).unwrap().len(), 1, "and the old version is kept");
}

/// A long body with no answer is refused, and the refusal says to split it: a schema, an
/// injury, the equipment, a measurement and a nutrition plan must not arrive as one entry.
#[tokio::test]
async fn a_long_body_with_no_answer_is_refused_and_says_to_split_it() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: None,
            shelf: "fitness".to_string(),
            title: "Alles over mijn training".to_string(),
            body: long_body(),
            labels: vec![],
            one_thing_because: None,
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("SPLIT IT"), "the first way out is splitting: {reply}");
    assert!(reply.contains("one_thing_because"), "and the second is naming the one thing: {reply}");
}

/// A reason given on the first call, before the question was asked, does not count: a model
/// that fills in the escape hatch up front would otherwise land a pile with a reason that
/// lists four things while claiming to name one.
#[tokio::test]
async fn an_answer_given_before_the_question_was_asked_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("fitness", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: None,
            shelf: "fitness".to_string(),
            title: "Bovenlichaamtraining na 8 maanden pauze".to_string(),
            body: long_body(),
            labels: vec![],
            one_thing_because: Some(
                "Dit is een trainingsplan met schema, gewichten, voeding en preventie".to_string(),
            ),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "the pile must stop at the question: {reply}");
}

/// A long entry that is one thing goes in: refusing a long pizza dough recipe to catch a
/// pile would be the cure being worse.
#[tokio::test]
async fn a_long_body_that_names_the_one_thing_it_is_lands() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let args = || ShelveArgs {
        id: None,
        shelf: "eten".to_string(),
        title: "Pizzadeeg voor de Kamado".to_string(),
        body: long_body(),
        labels: vec![],
        one_thing_because: Some("dit is een recept voor pizzadeeg".to_string()),
        ..Default::default()
    };
    // The first call is refused even with the reason: answering a question that was never
    // asked is what would let a five-part pile in.
    let first = srv.shelve(RawArgs::default(), Parameters(args())).await;
    assert!(first.contains("REFUSED"), "the question comes first: {first}");
    let second = srv.shelve(RawArgs::default(), Parameters(args())).await;
    assert!(second.starts_with("filed"), "and the same call after it lands: {second}");
}

/// A tick is not an answer. If four words is too much to write, the honest
/// reading is that it was not one thing.
#[tokio::test]
async fn a_one_word_excuse_does_not_get_a_pile_past_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let args = || ShelveArgs {
        id: None,
        shelf: "eten".to_string(),
        title: "Van alles".to_string(),
        body: long_body(),
        labels: vec![],
        one_thing_because: Some("ja".to_string()),
        ..Default::default()
    };
    assert!(srv.shelve(RawArgs::default(), Parameters(args())).await.contains("REFUSED"));
    let again = srv.shelve(RawArgs::default(), Parameters(args())).await;
    assert!(again.contains("REFUSED"), "a tick is not an answer, however often it is sent: {again}");
}

/// The ordinary entry is never asked anything.
#[tokio::test]
async fn a_normal_sized_entry_is_never_asked_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: None,
            shelf: "eten".to_string(),
            title: "Spareribs op de Kamado".to_string(),
            body: "Twee uur op 120 graden met kersenhout, dan 30 minuten in folie.".to_string(),
            labels: vec!["bbq".to_string()],
            one_thing_because: None,
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("filed"), "{reply}");
}

/// Creating a shelf is reachable from the agent door, so the refusal names the field that
/// finishes the job once the owner has answered; without it asking would be a dead end.
#[tokio::test]
async fn filing_onto_an_unknown_shelf_is_refused_and_names_the_field_to_answer_with() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "sport".to_string(),
            title: "Push pull legs".to_string(),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("eten"), "the shelves that exist: {reply}");
    assert!(reply.contains("ASK the owner"), "asking beats inventing: {reply}");
    assert!(
        reply.contains("new_shelf_named_by_owner"),
        "and it has to say how to finish once he answers: {reply}"
    );

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert_eq!(lib.shelves().unwrap().len(), 1, "nothing was created by the refused attempt");
}

/// The way through when nothing fits: the agent asked, the owner named
/// it, and the name he gave comes back on the next call - which now
/// actually creates the shelf, rather than refusing a second time.
#[tokio::test]
async fn a_shelf_the_owner_named_himself_is_created_and_the_entry_filed_in_one_call() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "sport".to_string(),
            title: "Push pull legs".to_string(),
            new_shelf_named_by_owner: Some("sport".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.starts_with("filed"), "{reply}");

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    let shelves = lib.shelves().unwrap();
    assert!(shelves.iter().any(|s| s.name == "sport"), "{shelves:?}");
    assert_eq!(lib.entries("sport", None).unwrap().len(), 1, "and the entry landed on it");
}

/// The name has to be the one being filed, or the field is just a box
/// that was ticked - the same enforcement `new_collection_named_by_owner`
/// already gets on the code lane.
#[tokio::test]
async fn a_new_shelf_name_that_does_not_match_what_is_being_filed_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "sport".to_string(),
            title: "Push pull legs".to_string(),
            new_shelf_named_by_owner: Some("hardlopen".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("have to be the same word"), "{reply}");

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert_eq!(lib.shelves().unwrap().len(), 1, "no shelf was created on a mismatch");
}

/// The ceiling has to hold even when the owner himself named the shelf -
/// the whole point is that something gets merged first, not that the
/// field is a way around the limit.
#[tokio::test]
async fn a_new_shelf_past_the_ceiling_is_refused_even_when_the_owner_named_it() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    let seed = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    for i in 0..::library::MAX_SHELVES {
        seed.create_shelf(&format!("plank{i}"), "").unwrap();
    }

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "nog-een".to_string(),
            title: "iets".to_string(),
            new_shelf_named_by_owner: Some("nog-een".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("ceiling"), "{reply}");
    assert_eq!(seed.shelves().unwrap().len(), ::library::MAX_SHELVES, "still at the ceiling, not past it");
}

/// Nothing is ever deleted: a retired entry disappears from the shelf listing and from
/// search, and `library` still returns it whole, by number, marked retired.
#[tokio::test]
async fn retiring_an_entry_through_shelve_hides_it_from_listing_and_search_but_not_from_get() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let keep = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "eten".to_string(),
            title: "Pizzadeeg voor de Kamado".to_string(),
            ..Default::default()
        }))
        .await;
    assert!(keep.starts_with("filed"), "{keep}");

    let filed = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "eten".to_string(),
            title: "Mislukt experiment met bier in het deeg".to_string(),
            ..Default::default()
        }))
        .await;
    assert!(filed.starts_with("filed"), "{filed}");
    let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

    let retired = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: Some(id),
            shelf: "eten".to_string(),
            retire: true,
            retire_because: Some("smaakte nergens naar".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(retired.starts_with("retired"), "{retired}");

    let listing = srv
        .library(Parameters(LibraryArgs { shelf: Some("eten".to_string()), query: None, label: None, id: None }))
        .await;
    assert!(!listing.contains("Mislukt experiment"), "gone from the listing: {listing}");
    assert!(listing.contains("Pizzadeeg"), "the survivor stays: {listing}");

    let searched = srv
        .library(Parameters(LibraryArgs {
            shelf: None,
            query: Some("Mislukt experiment".to_string()),
            label: None,
            id: None,
        }))
        .await;
    assert!(!searched.contains("Mislukt experiment"), "gone from search too: {searched}");

    let whole =
        srv.library(Parameters(LibraryArgs { shelf: None, query: None, label: None, id: Some(id) })).await;
    assert!(whole.contains("Mislukt experiment"), "still readable whole by number: {whole}");
    assert!(whole.contains("retired"), "and marked as such: {whole}");
}

#[tokio::test]
async fn retire_without_an_id_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "eten".to_string(),
            retire: true,
            retire_because: Some("omdat".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("needs an id"), "{reply}");
}

/// One thing per call: retire may not carry a correction beside it, or nobody could later
/// tell whether the new wording was ever read before the entry left the shelf.
#[tokio::test]
async fn retire_together_with_a_body_change_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let filed = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "eten".to_string(),
            title: "Spareribs op de Kamado".to_string(),
            ..Default::default()
        }))
        .await;
    let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            id: Some(id),
            shelf: "eten".to_string(),
            body: "een nieuwe tekst".to_string(),
            retire: true,
            retire_because: Some("omdat".to_string()),
            ..Default::default()
        }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("one thing per call"), "{reply}");

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
}

/// The same requirement `retract` makes on the code lane, reused here:
/// without a reason nobody can tell a decision from an accident later.
#[tokio::test]
async fn retire_without_a_reason_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap())
        .with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();

    let filed = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs {
            shelf: "eten".to_string(),
            title: "Spareribs op de Kamado".to_string(),
            ..Default::default()
        }))
        .await;
    let id: i64 = filed.split_whitespace().nth(1).unwrap().parse().unwrap();

    let reply = srv
        .shelve(RawArgs::default(), Parameters(ShelveArgs { id: Some(id), shelf: "eten".to_string(), retire: true, ..Default::default() }))
        .await;
    assert!(reply.contains("REFUSED"), "{reply}");
    assert!(reply.contains("reason"), "{reply}");

    let lib = ::library::Library::open(&dir.path().join("library.db")).unwrap();
    assert!(!lib.get(id).unwrap().unwrap().retired, "nothing must have happened at all");
}

/// The question starts past `ASK_IF_LONGER_THAN` characters: a body of exactly that length
/// is filed, one character more is asked.
#[tokio::test]
async fn the_question_starts_one_character_past_the_threshold() {
    let dir = tempfile::tempdir().unwrap();
    let srv = ThorMcpServer::new(EventStore::in_memory().unwrap()).with_library(dir.path().join("library.db"));
    ::library::Library::open(&dir.path().join("library.db")).unwrap().create_shelf("eten", "").unwrap();
    let file = |title: &str, length: usize| {
        srv.shelve(
            RawArgs::default(),
            Parameters(ShelveArgs { shelf: "eten".to_string(), title: title.to_string(), body: "x".repeat(length), ..Default::default() }),
        )
    };

    let at = file("Precies op de grens", ASK_IF_LONGER_THAN).await;
    assert!(at.starts_with("filed"), "{at}");
    let past = file("Een teken voorbij de grens", ASK_IF_LONGER_THAN + 1).await;
    assert!(past.contains("REFUSED") && past.contains("one_thing_because"), "{past}");
}
