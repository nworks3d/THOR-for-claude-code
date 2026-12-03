use super::*;

#[tool_router(router = library_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Library lane: reads the owner's everyday knowledge - recipes, books, a training log, expenses - kept apart from the code lane; nothing here is ever injected, ranked against a rule, or counted toward any cap. Use shelve to write instead. No arguments lists the shelves and how much each holds; shelf lists that shelf's live entries (label narrows it); id returns one entry whole, retired or not, marked '(retired)' if so; query searches live entries, optionally within one shelf. Read-only. A search never answers 'nothing' - it hands back the shelf, or the shelf list, to read instead, since the words asked with are rarely the words written. Replies with the requested listing or entry, or that fallback.", annotations(title = "Read the library", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn library(&self, Parameters(args): Parameters<LibraryArgs>) -> String {
        let Some(path) = self.library.clone() else {
            return failed(
                "no library is configured for this server, so nothing can be read from it. This is not the same as an empty library - tell the owner the library path is not wired up.".to_string(),
            );
        };
        off_runtime(move || read_library(&path, args)).await
    }

    #[tool(description = "Library lane: files one new entry on an existing shelf, or corrects or retires one by id - never the code lane. Use remember instead for code or how to work, never the owner's own life. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, naming the shelves that exist, when none fits, unless new_shelf_named_by_owner repeats the owner's new name - then it is created (refused at the ceiling) and the entry filed on it in one call. Refused on a near-duplicate already there, pointing at it; refused past roughly 600 characters unless one_thing_because names the single thing the entry is. retire (id alone) removes it from the listing and search; library still shows it by number, refused without id, with a title/body/label change, or without retire_because. Replies 'filed <id>', 'revised <id>' or 'retired <id>', or the refusal text.", annotations(title = "Shelve a library entry", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn shelve(&self, raw: RawArgs, Parameters(args): Parameters<ShelveArgs>) -> String {
        refuse_a_secret!(raw);
        if let Some(captured) = self.capture("shelve", &args) {
            return captured.unwrap_or_else(failed);
        }
        let path = self.library.clone();
        let asked_piles = self.asked_piles.clone();
        off_runtime(move || file_in_library(path.as_deref().map(|p| p.as_path()), &asked_piles, args)).await
    }
}

/// How many lines of a shelf or of search results the library tool shows; the rest is counted.
const LIBRARY_LINES_SHOWN: usize = 50;

/// The `library` tool's answer: one entry, a search, a shelf or the list of shelves.
fn read_library(path: &Path, args: LibraryArgs) -> Result<String, String> {
    let lib = ::library::Library::open(path)?;
    if let Some(id) = args.id {
        return Ok(match lib.get(id)? {
            Some(entry) => ::library::render_entry(&entry),
            None => format!("no entry {id} in the library"),
        });
    }
    if let Some(query) = args.query.as_deref().filter(|q| !q.trim().is_empty()) {
        let found = lib.search(query, args.shelf.as_deref())?;
        return Ok(::library::render_found(&found, LIBRARY_LINES_SHOWN));
    }
    match args.shelf.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(shelf) => {
            let entries = lib.entries(shelf, args.label.as_deref())?;
            // The size of the SHELF, never of the narrowed list: a count
            // that shrinks with the filter reads as "that is all there is".
            let total = lib.entries(shelf, None)?.len();
            Ok(::library::render_shelf(shelf, &entries, LIBRARY_LINES_SHOWN, total))
        }
        None => Ok(::library::render_shelves(&lib.shelves()?)),
    }
}

/// The `shelve` tool's work: ask about a long entry, then file, correct or retire. `Err` is a
/// refusal or a failure, with the reason in the text.
fn file_in_library(
    path: Option<&Path>,
    asked_piles: &Mutex<std::collections::HashSet<u64>>,
    args: ShelveArgs,
) -> Result<String, String> {
    if args.retire && args.id.is_none() {
        return Err("REFUSED: retire needs an id - name the entry to retire, exactly as the shelf listing \
            shows it. Nothing was changed."
            .to_string());
    }
    {
        let key = pile_key(&args);
        let mut asked = asked_piles.lock().unwrap_or_else(|p| p.into_inner());
        let already = asked.contains(&key);
        if let Err(why) = refuse_a_pile(&args, already) {
            asked.insert(key);
            return Err(why);
        }
    }
    let Some(path) = path else {
        return Err("no library is configured for this server, so nothing can be filed. Tell the owner the library path is not wired up - do not fall back to remember for everyday knowledge.".to_string());
    };
    let lib = ::library::Library::open(path)?;
    let Some(id) = args.id else {
        open_a_new_shelf_if_named_by_owner(&lib, &args.shelf, args.new_shelf_named_by_owner.as_deref())?;
        let id = lib.add(&args.shelf, &args.title, &args.body, &args.labels).map_err(|refusal| format!("REFUSED: {refusal}"))?;
        return Ok(format!("filed {id} on shelf {}", args.shelf.trim()));
    };
    // `revise` works on the number alone, so naming another shelf must not be
    // ignored and answered with "revised": a caller that thought it moved an
    // entry would get a success and the entry would not go anywhere. Retire
    // reuses the same guard: it is as wrong to retire entry 4 while believing
    // it lives on 'sport' when it is really on 'eten'.
    match lib.get(id)? {
        Some(entry) if !entry.shelf.eq_ignore_ascii_case(args.shelf.trim()) => {
            return Err(format!(
                "REFUSED: entry {id} is on shelf '{}', not on '{}'. Correcting works on the entry where \
                    it is. If it is on the wrong shelf, say so to the owner - moving an entry is his own \
                    command, and it keeps the number and the history. Name its own shelf to correct it.",
                entry.shelf,
                args.shelf.trim()
            ));
        }
        None => return Err(format!("REFUSED: there is no entry {id} - check the number in the shelf listing")),
        Some(_) => {}
    }
    if args.retire {
        // One thing per call: a retire that also changed the body would leave
        // no way to tell later whether the new wording was ever read before
        // the entry vanished from the shelf.
        let body_change = !args.title.trim().is_empty() || !args.body.trim().is_empty() || !args.labels.is_empty();
        if body_change {
            return Err("REFUSED: retire cannot share a call with a title, body or label change - one \
                thing per call. Retire this entry on its own; if it also needs correcting, do \
                that as a separate call, before or after."
                .to_string());
        }
        let why = args.retire_because.as_deref().unwrap_or("");
        lib.retire(id, why).map_err(|refusal| format!("REFUSED: {refusal}"))?;
        return Ok(format!(
            "retired {id} - it is out of the shelf listing and out of search, and stays fully \
                readable whole by its own number"
        ));
    }
    let labels = if args.labels.is_empty() { None } else { Some(args.labels.as_slice()) };
    let body = if args.body.trim().is_empty() { None } else { Some(args.body.as_str()) };
    let title = if args.title.trim().is_empty() { None } else { Some(args.title.as_str()) };
    lib.revise(id, title, body, labels).map_err(|refusal| format!("REFUSED: {refusal}"))?;
    Ok(format!("revised {id} - what it said before stays readable, and its number did not change"))
}
