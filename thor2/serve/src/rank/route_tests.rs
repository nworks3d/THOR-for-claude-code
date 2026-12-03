use super::*;
use crate::script_routes::RouteTargets;

fn fact(id: &str, binding: Binding) -> LiveItem {
    LiveItem {
        id: id.to_string(),
        item: Item {
            id: id.to_string(),
            kind: Kind::Orientation,
            text: format!("fact {id}"),
            bindings: vec![binding],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        },
    }
}

fn host(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Host, value: value.to_string() }
}

fn command(value: &str) -> Binding {
    Binding::Target { kind: TargetKind::Command, value: value.to_string() }
}

fn script_call(hosts: &[&str], words: &[&str]) -> ServeInput {
    let mut input = ServeInput::default();
    input.add_command("powershell -File run.ps1");
    input.routes = vec![RouteTargets {
        script: "run.ps1".to_string(),
        hosts: hosts.iter().map(|h| h.to_string()).collect(),
        words: words.iter().map(|w| w.to_string()).collect(),
    }];
    input
}

#[test]
fn a_host_binding_is_reached_by_a_route_host_and_by_host_and_port_exactly() {
    let candidates = vec![
        fact("bare", host("127.0.0.1")),
        fact("port", host("127.0.0.1:27182")),
        fact("other-port", host("127.0.0.1:9999")),
        fact("elsewhere", host("10.1.1.1")),
    ];
    let hits = select(&candidates, &script_call(&["127.0.0.1", "127.0.0.1:27182"], &[]));
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["bare", "port"], "{ids:?}");
    assert!(hits.iter().all(|h| h.via.is_some()));
    assert_eq!(hits[0].via.as_deref(), Some("run.ps1 names 127.0.0.1"));
    assert_eq!(hits[1].via.as_deref(), Some("run.ps1 names 127.0.0.1:27182"), "a port binding is equalled only by the same host and port");
}

#[test]
fn a_tool_binding_is_reached_by_the_tool_suffix_and_by_no_shorter_one() {
    // `short` ends in `execute`, a word with no underscore: a tool name has no suffix to be
    // reached by unless it holds one, so the script's plain word `execute` does not reach it.
    let candidates = vec![
        fact("fusion", command("mcp__Autodesk_Fusion__fusion_mcp_execute")),
        fact("short", command("mcp__Autodesk_Fusion__execute")),
        fact("other", command("mcp__Autodesk_Fusion__fusion_mcp_other")),
    ];
    let hits = select(&candidates, &script_call(&[], &["fusion_mcp_execute", "execute"]));
    let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["fusion"], "{ids:?}");
    assert_eq!(hits[0].via.as_deref(), Some("run.ps1 names fusion_mcp_execute"));
}

#[test]
fn a_direct_hit_has_no_via_and_comes_before_a_route_only_fact() {
    let mut direct = fact("direct", host("127.0.0.1:27182"));
    direct.item.bindings.push(Binding::Moment(intent::Action::Configure));
    let mut heavy = fact("heavy-route", host("127.0.0.1:27182"));
    heavy.item.severity = Some(Severity::Irreversible);
    let mut input = script_call(&["127.0.0.1:27182"], &[]);
    input.moments.push(intent::Action::Configure);
    let hits = select(&[heavy, direct], &input);
    assert_eq!(hits[0].id, "direct");
    assert_eq!(hits[0].via, None);
    assert_eq!(hits[1].id, "heavy-route", "an irreversible route fact still comes after a direct fact");
    assert!(hits[1].via.is_some());
}

#[test]
fn without_routes_nothing_changes() {
    let candidates = vec![fact("port", host("127.0.0.1:27182"))];
    let mut input = ServeInput::default();
    input.add_command("powershell -File run.ps1");
    assert!(select(&candidates, &input).is_empty());
}

#[test]
fn a_route_place_is_named_for_a_mark_and_read_back_from_its_trigger() {
    let item = fact("port", host("127.0.0.1:27182")).item;
    let input = script_call(&["127.0.0.1:27182"], &[]);
    assert_eq!(matched_places(&item, &input), vec![binding_place(&item.bindings[0]).unwrap()]);
    let trigger = route_trigger("powershell -File run.ps1", "run.ps1 names 127.0.0.1:27182");
    assert_eq!(trigger, "powershell -File run.ps1 (via run.ps1, names 127.0.0.1:27182)");
    assert_eq!(places_of_trigger(&item, &trigger), vec![binding_place(&item.bindings[0]).unwrap()]);
    assert!(resolve_place(&item, "127.0.0.1:27182").is_ok(), "a mark can name the host place");
    let tool = fact("tool", command("mcp__A__fusion_mcp_execute")).item;
    let trigger = route_trigger("bash x.sh", "x.sh names fusion_mcp_execute");
    assert_eq!(places_of_trigger(&tool, &trigger), vec![binding_place(&tool.bindings[0]).unwrap()]);
}

#[test]
fn a_long_command_never_cuts_the_route_off_a_recorded_trigger() {
    let long = format!("bash {}", "x".repeat(900));
    let trigger = route_trigger(&long, "x.sh names 10.0.0.1:80");
    assert!(trigger.chars().count() < crate::deliver::TRIGGER_LIMIT, "{}", trigger.chars().count());
    assert!(trigger.ends_with("(via x.sh, names 10.0.0.1:80)"));
}

/// A call that names no host never makes the host rules candidates, unless the
/// pool asks for the Host kind because a script holds one.
#[test]
fn the_candidate_pool_asks_for_hosts_when_only_a_script_holds_one() {
    let mut input = ServeInput::default();
    input.add_command("powershell -File run.ps1");
    let (_, without) = crate::live::candidate_pool_key(&input);
    assert!(!without.iter().any(|k| k == "host"), "{without:?}");
    input.routes = vec![RouteTargets { script: "run.ps1".to_string(), hosts: vec!["127.0.0.1:27182".to_string()], words: vec![] }];
    let (_, with) = crate::live::candidate_pool_key(&input);
    assert!(with.iter().any(|k| k == "host"), "{with:?}");
}
