use super::*;

/// THE LEAK THIS CLOSES (D1): `serve hook --actor teeth-eval` stamped
/// every event it recorded with a name only THOR may use. Refused now
/// with the store's sentence; the hook's own default and an ordinary
/// probe name still pass.
#[test]
fn a_reserved_actor_is_refused_before_the_hook_runs() {
    for name in ["teeth-eval", "eval-machine", "installer", "attester", "teeth-write"] {
        assert_eq!(
            hook_actor(Some(name.to_string())),
            Err(format!("the actor name {name} is reserved for THOR itself - write without --actor, or with your own name"))
        );
    }
    assert_eq!(hook_actor(Some("hook".to_string())), Ok("hook".to_string()));
    assert_eq!(hook_actor(None), Ok("hook".to_string()));
    assert_eq!(hook_actor(Some("probe".to_string())), Ok("probe".to_string()));
    assert!(hook_actor(Some("Hook".to_string())).unwrap_err().starts_with("--actor must be"));
}

#[test]
fn an_empty_label_is_rejected() {
    assert!(!valid_actor_label(""));
}

#[test]
fn a_33_character_label_is_rejected() {
    assert!(!valid_actor_label(&"a".repeat(33)));
}

#[test]
fn a_32_character_label_is_accepted() {
    assert!(valid_actor_label(&"a".repeat(32)));
}

#[test]
fn an_uppercase_letter_is_rejected() {
    assert!(!valid_actor_label("Hook"));
}

#[test]
fn a_space_is_rejected() {
    assert!(!valid_actor_label("local model"));
}

#[test]
fn a_slash_is_rejected() {
    assert!(!valid_actor_label("local/model"));
}

#[test]
fn a_good_label_is_accepted() {
    assert!(valid_actor_label("local-model_v2"));
}
