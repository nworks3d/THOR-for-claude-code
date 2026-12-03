use super::*;

/// THE BLIND SPOT THIS REPORTS. A pinned item is skipped by decay outright
/// and, was skipped by the judgement debt outright too -
/// both on the reasoning that pinning is itself a verdict. It is also
/// served in full at every session start. Measured on the real store,
/// that made 31 items 48.9% of every serving ever made, with 23 of them
/// never examined by anything. The judgement debt now gives each
/// never-judged pin exactly one verdict (see `judgement_debt`'s own doc
/// comment in `bin/serve.rs`), which narrows this line's own count over
/// time as pins get their first look - it does not change what this line
/// measures, only how fast the number it reports should shrink.
#[test]
fn the_pinned_line_counts_what_no_maintenance_loop_ever_looks_at() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        store::declare(&mut s, "s", "l", "a", &rule("pinned-one")).unwrap();

        let mut anchored = rule("anchored-one");
        anchored.text = "a webhook retry backs off before it gives up entirely".to_string();
        anchored.bindings = vec![model::item::Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "docs/NOTES.md".to_string(),
        }];
        anchored.project = Some("fixture-project".to_string());
        store::declare(&mut s, "s", "l", "a", &anchored).unwrap();

        for i in 0..3 {
            serve::deliver::record_delivery(&mut s, &serve::deliver::nth_session("s", i), "s", "t", "2026-08-08T00:00:00Z", &["pinned-one".to_string()]);
        }
        serve::deliver::record_delivery(&mut s, "s", "s", "t", "2026-08-08T00:00:00Z", &["anchored-one".to_string()]);
    }
    let line = pinned_line(&db);
    assert!(line.contains("1 item(s)"), "{line}");
    assert!(line.contains("1 never examined"), "{line}");
    assert!(line.contains("75%"), "three of four servings came from the pin: {line}");
}

#[test]
fn the_pinned_block_line_shows_bytes_used_and_the_largest_three_per_project() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    assert!(pinned_block_lines(&db).iter().all(|l| l.contains("could not be checked")), "no store: said so, not silent");
    {
        let mut s = EventStore::new(&db).unwrap();
        for (id, extra) in [("pin-a", 10usize), ("pin-b", 250), ("pin-c", 100), ("pin-d", 200)] {
            let mut item = rule(id);
            item.text = format!("a pinned note that is {}", "x".repeat(extra));
            item.project = Some("fixture-project".to_string());
            store::declare(&mut s, "s", "l", "a", &item).unwrap();
        }
    }
    let lines = pinned_block_lines(&db);
    let line = lines.iter().find(|l| l.contains("'fixture-project'")).expect("one line for the project");
    assert!(line.starts_with("pinned: start block of project 'fixture-project': "), "{line}");
    assert!(line.contains("by 4 pinned note(s)") && line.contains(&format!("of {} bytes", model::item::STANDING_BLOCK_LIMIT_BYTES)), "{line}");
    let at = |id: &str| line.find(id).unwrap_or(usize::MAX);
    assert!(at("pin-b") < at("pin-d") && at("pin-d") < at("pin-c"), "biggest first: {line}");
    assert!(!line.contains("pin-a"), "only the three largest: {line}");
}

#[test]
fn doctor_names_the_overflow_pins_per_project_and_lists_the_pins_kept_as_exceptions() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    {
        let mut s = EventStore::new(&db).unwrap();
        let mut inblock = rule("in-block");
        inblock.text = "Keep every answer short and plain.".to_string();
        inblock.project = Some("fixture-project".to_string());
        store::declare(&mut s, "s", "l", "a", &inblock).unwrap();
        let mut overflow = rule("over-1");
        overflow.text = "Answer in the language the owner writes in.".to_string();
        overflow.project = Some("fixture-project".to_string());
        overflow.tags = vec![model::store::OVERFLOW_PIN_TAG.to_string()];
        store::declare(&mut s, "s", "l", "a", &overflow).unwrap();
        let mut place = rule("place-1");
        place.text = "Quote the ticket number in every commit message.".to_string();
        place.project = Some("fixture-project".to_string());
        place.tags = vec![model::store::PIN_PLACE_REASON_TAG.to_string()];
        store::declare(&mut s, "s", "l", "a", &place).unwrap();
    }
    let lines = pinned_block_lines(&db);
    let line = lines.iter().find(|l| l.contains("'fixture-project'")).expect("a line for the project");
    assert!(line.contains("by 2 pinned note(s)"), "the overflow pin is not counted in the block: {line}");
    assert!(line.contains("overflow pins (not in the block, delivered whole at the first prompt): over-1 ("), "{line}");
    let kept = pin_exception_lines(&db).join("\n");
    assert!(kept.contains("1 pin(s) bound to a place were kept with a reason") && kept.contains("place-1 [fixture-project]"), "{kept}");
    assert!(kept.contains("1 overflow pin(s) written on the owner's own go") && kept.contains("over-1 [fixture-project]"), "{kept}");
    let none = dir.path().join("empty.db");
    drop(EventStore::new(&none).unwrap());
    assert!(pin_exception_lines(&none).is_empty(), "silent when there are none");
}
