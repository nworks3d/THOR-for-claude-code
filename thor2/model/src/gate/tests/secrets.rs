use super::*;

// ----------------------------------------- a real secret in a note

/// A token assembled in code, so no scanner sees a whole one in the source.
fn fake_token() -> String {
    format!("{}{}", ["gh", "p_"].concat(), "Qz".repeat(18))
}

/// A token is refused wherever a note keeps text, not only in its text and falsifier: a
/// command anchor, a tag, the key of a lookup and the literal of a check.
#[test]
fn a_token_in_an_anchor_a_tag_a_key_or_a_check_is_refused_too() {
    let token = fake_token();
    let mut in_anchor = bound(Kind::Rule);
    in_anchor.bindings = vec![Binding::Target { kind: TargetKind::Command, value: format!("curl -H {token}") }];
    let mut in_tag = bound(Kind::Rule);
    in_tag.tags = vec![format!("key:{token}")];
    let mut in_key = bound(Kind::Lookup);
    in_key.key = Some(format!("deploy {token}"));
    let mut in_check = bound(Kind::Rule);
    in_check.check = Some(Check::Forbidden { literals: vec![token.clone()] });
    for (item, field) in [(in_anchor, "anchor"), (in_tag, "tags"), (in_key, "key"), (in_check, "check")] {
        let whole = format!("{}", declare(&item).expect_err("a token in a note is refused"));
        assert!(whole.contains(&format!("the {field} holds a GitHub token")), "names the field: {whole}");
        assert!(!whole.contains(&token), "never echoes the value: {whole}");
    }
}

/// The log is append-only and the backup is that log pushed to a remote,
/// so a token written into a note can never be taken out again. It is
/// refused at the door, for every kind, and the refusal never says it back.
#[test]
fn a_note_carrying_a_known_token_is_refused_and_does_not_echo_it() {
    let token = fake_token();
    for kind in [Kind::Rule, Kind::Orientation, Kind::Report, Kind::Lookup, Kind::Chunk] {
        let mut in_text = bound(kind);
        in_text.key = Some("k".to_string());
        in_text.text = format!("the deploy script logs in with {token} from the vault");
        let mut in_falsifier = bound(kind);
        in_falsifier.key = Some("k".to_string());
        in_falsifier.falsifier = Some(format!("the login with {token} stops working"));
        for (item, field) in [(in_text, "text"), (in_falsifier, "falsifier")] {
            let refusal = declare(&item).expect_err("a token in a note is refused");
            let whole = format!("{refusal}");
            assert!(whole.contains(field), "names the field: {whole}");
            assert!(whole.contains("GitHub token"), "names the shape: {whole}");
            assert!(whole.contains("ghp_..., "), "shows the shape's own prefix and the length: {whole}");
            assert!(!whole.contains("ghp_Q"), "shows no character of the value: {whole}");
            assert!(!whole.contains(&token), "never echoes the value: {whole}");
            assert!(!whole.contains(&token[..token.len() - 4]), "never echoes most of it: {whole}");
            assert!(whole.contains("WHERE the secret lives") && whole.contains("rotate"), "{whole}");
        }
    }
}

#[test]
fn a_revise_that_writes_a_token_is_refused() {
    let existing = bound(Kind::Rule);
    let mut updated = existing.clone();
    updated.text = format!("log in with {}", fake_token());
    let refusal = revise(&existing, &updated).expect_err("a revise may not write a token");
    assert!(refusal.problem.contains("GitHub token"), "{}", refusal.problem);
}

/// History cannot be cleaned, but a note that already carries one must not
/// become impossible to maintain: only a field THIS write changes is
/// scanned, so a re-stamp or a tag edit still goes through, and writing the
/// token again is still refused.
#[test]
fn a_note_that_already_carries_a_token_stays_correctable_in_other_fields() {
    let mut existing = bound(Kind::Rule);
    existing.text = format!("log in with {}", fake_token());
    let mut retagged = existing.clone();
    retagged.tags = vec!["housekeeping".to_string()];
    revise(&existing, &retagged).expect("an unchanged field is not scanned again");

    let mut reworded = existing.clone();
    reworded.text = format!("always log in with {}", fake_token());
    revise(&existing, &reworded).expect_err("a changed text that still holds the token is refused");

    let mut cleaned = existing.clone();
    cleaned.text = "log in with the token in the GH_TOKEN variable".to_string();
    revise(&existing, &cleaned).expect("taking the token out is exactly the fix");
}

#[test]
fn a_note_that_talks_about_secrets_is_not_refused() {
    for text in [
        "never pass --password on the command line",
        "primary key: id",
        "the fix landed in 4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        "a GitHub token starts with ghp_ and is checked by the push hook",
        "Stripe keys start with sk_live_ or sk_test_; keep them in the STRIPE_KEY variable",
        "never paste a PEM private key; it begins with a BEGIN line",
        "Never commit a file containing -----BEGIN OPENSSH PRIVATE KEY-----; the hook must keep refusing it",
    ] {
        let mut rule = bound(Kind::Rule);
        rule.text = text.to_string();
        rule.falsifier = Some(text.to_string());
        declare(&rule).unwrap_or_else(|r| panic!("'{text}' was refused: {r}"));
    }
}
