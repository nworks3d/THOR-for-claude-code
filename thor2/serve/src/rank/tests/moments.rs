use super::*;

#[test]
fn a_report_can_never_reach_a_gate_even_bypassing_the_write_gate() {
    // The write gate already refuses a Report with a binding at declare
    // time; this constructs one directly (as if that check had never
    // run), WITH a binding that genuinely matches the input, to prove
    // SELECT is a second, independent lock on the door by KIND - not
    // merely a side effect of the binding never matching either.
    let mut c = base("r1", Kind::Report);
    c.item.bindings = vec![Binding::Moment(Action::Configure)];
    let hits = select(&[c], &input_matching_base());
    assert!(hits.is_empty(), "a Report must never be selected, gate or no gate");
}

#[test]
fn a_chunk_can_never_reach_a_gate_even_bypassing_the_write_gate() {
    // Same guarantee as `a_report_can_never_reach_a_gate_even_bypassing_the_write_gate`,
    // for the new archive kind: the write gate already refuses a Chunk
    // with a binding, but this constructs one directly (as if that check
    // had never run), with a binding that genuinely matches, to prove
    // SELECT is a second, independent lock on the door by KIND.
    let mut c = base("k1", Kind::Chunk);
    c.item.bindings = vec![Binding::Moment(Action::Configure)];
    let hits = select(&[c], &input_matching_base());
    assert!(hits.is_empty(), "a Chunk must never be selected, gate or no gate");
}

#[test]
fn a_lookup_answers_only_its_own_key_never_a_moment_or_target() {
    let mut c = base("l1", Kind::Lookup);
    c.item.key = Some("k".to_string());
    c.item.bindings = vec![Binding::Moment(Action::Configure)];
    let hits = select(&[c], &input_matching_base());
    assert!(hits.is_empty(), "a Lookup must not be reachable through moment/target selection");
}

#[test]
fn an_item_bound_only_to_always_is_never_selected_by_moment_or_prompt_select() {
    // The defect this test names: `Always` must not fire on ANY input
    // here (session start serves such items),
    // which meant the "moment of action" and "session start" surfaces
    // silently served the same items - exactly the overlap CONTRACT.md's
    // five-surfaces rule forbids. `Always` is exclusively surface 1's now
    // (see `crate::session_start`); this input DOES match the item's
    // kind/eligibility, so if this test ever goes green for the wrong
    // reason, `an_item_bound_to_both_always_and_a_real_moment_still_fires_through_the_moment`
    // right below catches it (proves the same item DOES fire through a
    // real binding).
    let mut c = base("x1", Kind::Rule);
    c.item.bindings = vec![Binding::Always];
    let hits = select(&[c], &input_matching_base());
    assert!(hits.is_empty(), "an Always-only binding must never be selected outside session start");
}

#[test]
fn an_item_bound_to_both_always_and_a_real_moment_still_fires_through_the_moment() {
    // The other half of the guarantee above: excluding `Always` from
    // matching must not poison the REST of an item's bindings - an item
    // bound to both `Always` (for session start) and a real `Moment`
    // (for the moment/prompt surfaces) still resolves through that
    // second binding exactly as if `Always` were not there at all.
    let mut c = base("x1b", Kind::Rule);
    c.item.bindings = vec![Binding::Always, Binding::Moment(Action::Configure)];
    let hits = select(&[c], &input_matching_base());
    assert_eq!(hits.len(), 1, "the Moment binding must still resolve regardless of the Always sibling");
}

#[test]
fn a_moment_binding_only_fires_on_its_own_action() {
    let mut c = base("x2", Kind::Orientation);
    c.item.bindings = vec![Binding::Moment(Action::Push)];
    let miss = ServeInput {
        moments: vec![Action::Commit],
        targets: vec![],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert!(select(&[c.clone_for_test()], &miss).is_empty());
    let hit = ServeInput {
        moments: vec![Action::Push],
        targets: vec![],
        context: String::new(),
        project: None,
        command: None,
        file: None,
        root: None,
        shell_call: false,
        dialect: Default::default(),
        routes: vec![],
    };
    assert_eq!(select(&[c], &hit).len(), 1);
}
