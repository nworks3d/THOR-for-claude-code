use super::*;

// --------------------------------------------------------- ground 7

#[test]
fn a_target_the_sentence_never_names_is_accepted() {
    // Ground 7 does not refuse this. Measured over 2962 real items it cost
    // 19% of them and every sampled case was correct, so the rule is gone.
    // This test pins its removal: a sentence delivered at a file need not
    // repeat that file's name.
    let mut item = base(Kind::Orientation);
    item.text = "put every import before the first test() call".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: "server/test/consumer-orders.test.js".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_target_named_in_text_case_and_separator_insensitively_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = r"see C:\Repo\Src\Server.rs for the handler".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "src/SERVER.rs".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_target_named_by_its_file_name_alone_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "swap-binary.ps1 forces the semantic build and prunes the backups to 3".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: r"C:\Users\someone\thor-sync\swap-binary.ps1".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

// --------------------------------------------------------- ground 8

#[test]
fn an_empty_target_value_is_refused() {
    let mut item = base(Kind::Orientation);
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "   ".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_glob_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "matches *.rs everywhere".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "*.rs".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_dot_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "applies to . in general".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: ".".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_bare_role_name_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "main.rs wires the cli".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "main.rs".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_revise_keeps_a_carried_bare_role_anchor_and_refuses_a_new_one() {
    let mut existing = base(Kind::Orientation);
    existing.text = "main.py wires the cli".to_string();
    existing.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "main.py".to_string() }];
    // A text-only change: the carried anchor is not judged again.
    let mut updated = existing.clone();
    updated.text = "main.py wires the cli and reads the config".to_string();
    assert!(revise(&existing, &updated).is_ok());
    // A newly added bare anchor is still refused.
    let mut added = updated.clone();
    added.bindings.push(Binding::Target { kind: TargetKind::Path, value: "lib.py".to_string() });
    assert!(revise(&existing, &added).is_err());
}

#[test]
fn a_directory_qualified_role_name_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the entry point is at cli/src/main.rs".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "cli/src/main.rs".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_bare_hostname_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "localhost is where the dev server listens".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: "localhost".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn an_all_interfaces_host_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "binds to 0.0.0.0 in the container".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: "0.0.0.0".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_qualified_hostname_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "quote.example.com serves the quote portal".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Host, value: "quote.example.com".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_root_route_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "applies to every route under /".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Route, value: "/".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_wildcard_route_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "catches every admin route".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Route, value: "/admin/*".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_specific_route_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "PATCH /admin/materials/:id updates one material".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Route, value: "PATCH /admin/materials/:id".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_route_with_a_query_string_is_accepted() {
    // '?' is ordinary route syntax (a query string), not a glob wildcard -
    // measured on the real data this migration parked: 2 of 55 http-route
    // items carry a literal '?' and neither is a wildcard.
    let mut item = base(Kind::Orientation);
    item.text = "PUT /admin/orders/:id?preview=1 previews the update".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Route,
        value: "PUT /admin/orders/:id?preview=1".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

// -------------------------------------------------------- ground 11

#[test]
fn a_line_number_reference_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "the check lives at line 93 in the gate".to_string();
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("line 93"), "names the exact reference: {}", err.problem);
}

#[test]
fn a_dutch_regel_reference_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "de controle staat op regel 93 in de poort".to_string();
    assert!(declare(&item).is_err());
}

#[test]
fn an_l_number_reference_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "see gate.rs L93 for the check".to_string();
    assert!(declare(&item).is_err());
}

#[test]
fn a_file_line_suffix_reference_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "the panic happened at guard.rs:610".to_string();
    assert!(declare(&item).is_err());
}

#[test]
fn a_version_number_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the release shipped as v0.9.108".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_percentage_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the cache hit rate is 93% under normal load".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_byte_count_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the payload is 610 bytes on the wire".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_date_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "this took effect on 2026-08-05".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_time_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the nightly job runs at 09:30 daily".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn an_ip_and_port_is_accepted() {
    // The trickiest case: an IP address has a '.' just like a filename
    // does, so the extension whitelist (letters only) is what keeps this
    // from being misread as "file.ext:line".
    let mut item = base(Kind::Orientation);
    item.text = "the service binds to 127.0.0.1:8080 in the container".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_hostname_and_port_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "quote.example.com:8080 serves the quote portal".to_string();
    assert!(declare(&item).is_ok());
}

#[test]
fn a_word_that_means_rule_before_a_date_or_version_is_not_a_line_number() {
    // "regel" is also the Dutch word for "rule", so "Harde regel
    // " names a date, not a line. Only a plain integer after the
    // word is a line number: nothing with '-', '.', '%' or ':' inside.
    for text in [
        "Harde regel 2026-08-23 van de eigenaar.",
        "regel 2026-10-04 aangescherpt",
        "line 1.0.124 shipped",
        "regel 50% sneller",
        "regel 09:30 dagelijks",
        "line 3.5 is the target",
    ] {
        assert_eq!(find_line_number_reference(text), None, "{text}");
    }
}

#[test]
fn a_plain_integer_after_a_line_word_is_still_a_line_number() {
    for (text, expected) in [
        ("zie regel 93", "regel 93"),
        ("see line 93", "line 93"),
        ("de check op regel 93: staat hier", "regel 93"),
        ("(line 93), then more", "line 93"),
        ("see gate.rs L93 now", "L93"),
        ("panic at file.rs:93", "file.rs:93"),
    ] {
        assert_eq!(find_line_number_reference(text).as_deref(), Some(expected), "{text}");
    }
}

#[test]
fn a_report_with_a_line_number_reference_is_accepted() {
    // A Report never reaches a gate (Kind::can_fire is false), so ground
    // 11 - like the char limit and the falsifier requirement - never
    // applies to one: a line number in an archived write-up is not the
    // same defect as one baked into a standing Rule or Orientation.
    let mut item = base(Kind::Report);
    item.text = "the crash happened at guard.rs:610".to_string();
    assert!(declare(&item).is_ok());
}

// ------------------------------------------------ ground 11 (continued)

#[test]
fn a_path_target_with_a_line_number_is_refused() {
    // The real defect this closes: a census of the store found an item
    // anchored to the target value "thor/src/courier.rs:716" - a line
    // number in the ANCHOR, not just the text. Worse than the text case,
    // because the anchor decides whether the item ever fires at all, and
    // this value can never match a real file path.
    let mut item = base(Kind::Orientation);
    item.text = "the courier retry backoff is documented here".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: "thor/src/courier.rs:716".to_string(),
    }];
    let err = declare(&item).unwrap_err();
    assert!(
        err.problem.contains("thor/src/courier.rs:716"),
        "names the offending anchor value: {}",
        err.problem
    );
}

#[test]
fn a_dir_target_with_a_line_number_is_refused() {
    // A Dir value need not carry a recognised file extension for this to
    // fire - the "line N" / Dutch "regel N" / "LN" forms the helper also
    // recognises do not depend on one, only the "file.ext:N" suffix form
    // does.
    let mut item = base(Kind::Orientation);
    item.text = "the retry helpers live under this directory".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Dir,
        value: "thor/src L716".to_string(),
    }];
    let err = declare(&item).unwrap_err();
    assert!(
        err.problem.contains("thor/src L716"),
        "names the offending anchor value: {}",
        err.problem
    );
}

#[test]
fn a_path_target_without_a_line_number_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the courier retry backoff is documented here".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: "thor/src/courier.rs".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_host_target_with_a_port_is_accepted() {
    // Same colon-and-digits shape as the census example, but on a Host
    // binding: the new check is gated to Path/Dir only, so a host:port
    // must still pass through untouched.
    let mut item = base(Kind::Orientation);
    item.text = "the quote portal listens here".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Host,
        value: "quote.example.com:8080".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_command_target_with_a_colon_and_digits_is_accepted() {
    // Adversarial: "sh" is a recognised source-file extension, so this
    // value WOULD match the line-number helper's "file.ext:N" form if
    // the new check were not gated to Path/Dir. It must still be
    // accepted, because the binding kind here is Command.
    let mut item = base(Kind::Orientation);
    item.text = "run the deploy script to restart the service".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Command,
        value: "scripts/deploy.sh:8080".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

// -------------------------------------------------------- ground 16
//
// Why: a census of the real store found 29 anchors
// that can never fire because their Target value has one of three
// shapes - a web route stored as a Path, a value that is not a path at
// all, or an unexpanded environment-variable template - and nothing
// told whoever wrote them; they stay silent forever. Each test below
// names the value in the refusal, per this module's own doctrine.

#[test]
fn an_env_template_path_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "the guard rulebook lives in the local app data folder".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: r"%LOCALAPPDATA%\thor\guard-rulebook.json".to_string(),
    }];
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("environment-variable"), "names what is wrong: {}", err.problem);
    assert!(err.problem.contains("LOCALAPPDATA"), "names the offending value: {}", err.problem);
}

#[test]
fn an_env_template_dir_target_is_refused() {
    // EnvTemplate carries no Dir exception - an unexpanded template is
    // exactly as wrong for a directory as it is for a file.
    let mut item = base(Kind::Orientation);
    item.text = "the cache directory lives under the local app data folder".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: r"%LOCALAPPDATA%\thor\cache".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_route_like_path_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "the admin panel lives behind this route".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "/admin".to_string() }];
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("web route"), "names what is wrong: {}", err.problem);
    assert!(err.fix.contains("Route"), "says to use Target kind Route instead: {}", err.fix);
}

#[test]
fn a_route_like_dir_target_is_refused() {
    // Route carries no Dir exception either - a single-leading-slash
    // route shape is exactly as wrong for a directory as for a file.
    let mut item = base(Kind::Orientation);
    item.text = "everything behind this route is off limits".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "/admin".to_string() }];
    assert!(declare(&item).is_err());
}

#[test]
fn a_bare_word_path_target_is_refused() {
    let mut item = base(Kind::Orientation);
    item.text = "the symbol gate decides every write-time refusal".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "gate".to_string() }];
    let err = declare(&item).unwrap_err();
    assert!(err.problem.contains("no path separator"), "names what is wrong: {}", err.problem);
}

#[test]
fn a_bare_word_dir_target_is_accepted() {
    // Why: a directory has no "file extension" to
    // begin with, so refusing a bare, unqualified directory name would
    // refuse the ORDINARY way this store already anchors a real rule
    // (see serve's own "frozen"/"node_modules"/".git" fixtures) - a
    // wrongly refused legitimate anchor, which this ground must never
    // produce.
    let mut item = base(Kind::Orientation);
    item.text = "frozen is a frozen archive and must never be written to".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "frozen".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_unc_path_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the shared site content lives on the vault share".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: r"\\fileserver\web\site\index.html".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_multi_segment_posix_absolute_path_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the nightly cron job is configured here".to_string();
    item.bindings = vec![Binding::Target { kind: TargetKind::Path, value: "/etc/crontab".to_string() }];
    assert!(declare(&item).is_ok());
}

#[test]
fn a_windows_absolute_path_target_is_accepted() {
    let mut item = base(Kind::Orientation);
    item.text = "the handler is defined on the other machine's checkout".to_string();
    item.bindings = vec![Binding::Target {
        kind: TargetKind::Path,
        value: r"C:\Users\other\dev\thor2\model\src\gate.rs".to_string(),
    }];
    assert!(declare(&item).is_ok());
}

#[test]
fn ground_16_is_gated_to_path_and_dir_only() {
    // A leading slash is ordinary syntax for a Route (it is SUPPOSED to
    // start with one), and a bare word is ordinary syntax for a
    // Command or Symbol - ground 16 must never fire for any kind but
    // Path/Dir, mirroring ground 11 (continued)'s own gating.
    let mut route_item = base(Kind::Orientation);
    route_item.text = "the admin route is documented here".to_string();
    route_item.bindings = vec![Binding::Target { kind: TargetKind::Route, value: "/admin".to_string() }];
    assert!(declare(&route_item).is_ok());

    let mut command_item = base(Kind::Orientation);
    command_item.text = "gate is the command that runs the write-time checks".to_string();
    command_item.bindings = vec![Binding::Target { kind: TargetKind::Command, value: "gate".to_string() }];
    assert!(declare(&command_item).is_ok());
}
