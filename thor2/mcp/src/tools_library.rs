use super::*;

#[tool_router(router = library_tools, vis = "pub(crate)")]
impl ThorMcpServer {
    #[tool(description = "Library lane: reads the owner's everyday knowledge - recipes, books, a training log, expenses - kept apart from the code lane; nothing here is ever injected, ranked against a rule, or counted toward any cap. Use shelve to write instead. No arguments lists the shelves and how much each holds; shelf lists that shelf's live entries (label narrows it); id returns one entry whole, retired or not, marked '(retired)' if so; query searches live entries, optionally within one shelf. Read-only. A search never answers 'nothing' - it hands back the shelf, or the shelf list, to read instead, since the words asked with are rarely the words written. Replies with the requested listing or entry, or that fallback.", annotations(title = "Read the library", read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false))]
    pub(crate) async fn library(&self, Parameters(args): Parameters<LibraryArgs>) -> String {
        const SHOWN: usize = 50;
        let Some(path) = self.library.clone() else {
            return "no library is configured for this server, so nothing can be read from it. This is not the same as an empty library - tell the owner the library path is not wired up.".to_string();
        };
        let lib = match ::library::Library::open(path.as_path()) {
            Ok(lib) => lib,
            Err(e) => return e,
        };
        if let Some(id) = args.id {
            return match lib.get(id) {
                Ok(Some(entry)) => ::library::render_entry(&entry),
                Ok(None) => format!("no entry {id} in the library"),
                Err(e) => e,
            };
        }
        if let Some(query) = args.query.as_deref().filter(|q| !q.trim().is_empty()) {
            return match lib.search(query, args.shelf.as_deref()) {
                Ok(found) => ::library::render_found(&found, SHOWN),
                Err(e) => e,
            };
        }
        match args.shelf.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(shelf) => match lib.entries(shelf, args.label.as_deref()) {
                // The size of the SHELF, never of the narrowed list: a count
                // that shrinks with the filter reads as "that is all there is".
                Ok(entries) => {
                    let total = lib.entries(shelf, None).map(|all| all.len()).unwrap_or(entries.len());
                    ::library::render_shelf(shelf, &entries, SHOWN, total)
                }
                Err(e) => e,
            },
            None => match lib.shelves() {
                Ok(shelves) => ::library::render_shelves(&shelves),
                Err(e) => e,
            },
        }
    }

    #[tool(description = "Library lane: files one new entry on an existing shelf, or corrects or retires one by id - never the code lane. Use remember instead for code or how to work, never the owner's own life. On a replica this queues instead of writing ('queued for the main machine' is not an error). Refused, naming the shelves that exist, when none fits, unless new_shelf_named_by_owner repeats the owner's new name - then it is created (refused at the ceiling) and the entry filed on it in one call. Refused on a near-duplicate already there, pointing at it; refused past roughly 600 characters unless one_thing_because names the single thing the entry is. retire (id alone) removes it from the listing and search; library still shows it by number, refused without id, with a title/body/label change, or without retire_because. Replies 'filed <id>', 'revised <id>' or 'retired <id>', or the refusal text.", annotations(title = "Shelve a library entry", read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false))]
    pub(crate) async fn shelve(&self, Parameters(args): Parameters<ShelveArgs>) -> String {
        if let Some(queued) = self.capture("shelve", &args) {
            return queued;
        }
        if args.retire && args.id.is_none() {
            return "REFUSED: retire needs an id - name the entry to retire, exactly as the shelf listing \
                     shows it. Nothing was changed."
                .to_string();
        }
        {
            let key = pile_key(&args);
            let mut asked = self.asked_piles.lock().unwrap();
            let already = asked.contains(&key);
            if let Err(why) = refuse_a_pile(&args, already) {
                asked.insert(key);
                return why;
            }
        }
        let Some(path) = self.library.clone() else {
            return "no library is configured for this server, so nothing can be filed. Tell the owner the library path is not wired up - do not fall back to remember for everyday knowledge.".to_string();
        };
        let lib = match ::library::Library::open(path.as_path()) {
            Ok(lib) => lib,
            Err(e) => return e,
        };
        if let Some(id) = args.id {
            // THE SILENT MOVE THIS PREVENTS: `revise` works on the number
            // alone, so naming another shelf must not be ignored and answered
            // with "revised" - an agent that thought it moved an entry got a
            // success and the entry never went anywhere. Retire reuses the
            // same guard: it is exactly as wrong to retire entry 4 while
            // believing it lives on 'sport' when it is really on 'eten'.
            match lib.get(id) {
                Ok(Some(entry)) if !entry.shelf.eq_ignore_ascii_case(args.shelf.trim()) => {
                    return format!(
                        "REFUSED: entry {id} is on shelf '{}', not on '{}'. Correcting works on the entry where                          it is. If it is on the wrong shelf, say so to the owner - moving an entry is his own                          command, and it keeps the number and the history. Name its own shelf to correct it.",
                        entry.shelf,
                        args.shelf.trim()
                    );
                }
                Ok(None) => return format!("REFUSED: there is no entry {id} - check the number in the shelf listing"),
                Err(e) => return e,
                _ => {}
            }
            if args.retire {
                // ONE THING PER CALL. A retire that also snuck in a body
                // change would leave no way to tell, later, whether the new
                // wording was ever actually read before the entry vanished
                // from the shelf - retire it, or correct it, never in the
                // same breath.
                let body_change =
                    !args.title.trim().is_empty() || !args.body.trim().is_empty() || !args.labels.is_empty();
                if body_change {
                    return "REFUSED: retire cannot share a call with a title, body or label change - one \
                             thing per call. Retire this entry on its own; if it also needs correcting, do \
                             that as a separate call, before or after."
                        .to_string();
                }
                let why = args.retire_because.as_deref().unwrap_or("");
                return match lib.retire(id, why) {
                    Ok(()) => format!(
                        "retired {id} - it is out of the shelf listing and out of search, and stays fully \
                         readable whole by its own number"
                    ),
                    Err(refusal) => format!("REFUSED: {refusal}"),
                };
            }
            let labels = if args.labels.is_empty() { None } else { Some(args.labels.as_slice()) };
            let body = if args.body.trim().is_empty() { None } else { Some(args.body.as_str()) };
            let title = if args.title.trim().is_empty() { None } else { Some(args.title.as_str()) };
            return match lib.revise(id, title, body, labels) {
                Ok(()) => format!(
                    "revised {id} - what it said before stays readable, and its number did not change"
                ),
                Err(refusal) => format!("REFUSED: {refusal}"),
            };
        }
        if let Err(why) =
            open_a_new_shelf_if_named_by_owner(&lib, &args.shelf, args.new_shelf_named_by_owner.as_deref())
        {
            return why;
        }
        match lib.add(&args.shelf, &args.title, &args.body, &args.labels) {
            Ok(id) => format!("filed {id} on shelf {}", args.shelf.trim()),
            Err(refusal) => format!("REFUSED: {refusal}"),
        }
    }
}
