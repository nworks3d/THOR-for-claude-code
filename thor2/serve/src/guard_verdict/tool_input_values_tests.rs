use super::*;

/// A `serde_json::Value` nested `depth` arrays deep, with `leaf` as the
/// innermost value - built so `MAX_TOOL_INPUT_WALK_DEPTH`'s own tests
/// below can pick an exact depth relative to the cap, rather than
/// guessing at a real payload's shape.
fn nested(depth: usize, leaf: &str) -> Value {
    let mut v = serde_json::json!(leaf);
    for _ in 0..depth {
        v = serde_json::json!([v]);
    }
    v
}

#[test]
fn nested_values_are_flattened_regardless_of_shape() {
    let input = serde_json::json!({
        "a": "one",
        "b": {"c": "two", "d": ["three", "four"]},
        "e": 5,
        "f": true,
        "g": null,
    });
    let flat = tool_input_values(&input);
    for expected in ["one", "two", "three", "four", "5", "true"] {
        assert!(flat.contains(expected), "missing {expected:?} in {flat:?}");
    }
    assert!(!flat.contains("null"), "Null must contribute nothing: {flat:?}");
}

#[test]
fn a_value_exactly_at_the_depth_cap_is_still_reached() {
    let input = nested(MAX_TOOL_INPUT_WALK_DEPTH, "reachable");
    assert!(tool_input_values(&input).contains("reachable"));
}

/// THE CRASH THIS PREVENTS: `input` is the model's own tool call, not a
/// shape this project controls, so an unbounded recursive walk over one
/// nested deep enough is a stack overflow waiting to happen. Proven at
/// the exact boundary rather than at some very large depth: constructing
/// (and later dropping) a `serde_json::Value` nested tens of thousands of
/// levels deep is itself a known way to overflow the stack, in the
/// ordinary recursive `Drop` every such tree type gets - a risk that has
/// nothing to do with `tool_input_values` and would make a "very deep"
/// version of this test dangerous in exactly the way this fix exists to
/// avoid. One level past the cap is enough to prove the walk stops
/// there, without going anywhere near that unrelated risk.
#[test]
fn a_value_one_level_past_the_depth_cap_is_left_out_rather_than_reached() {
    let input = nested(MAX_TOOL_INPUT_WALK_DEPTH + 1, "too-deep");
    assert!(
        !tool_input_values(&input).contains("too-deep"),
        "a value past the cap must be left out, not walked into"
    );
}

fn tokens(input: &Value) -> Vec<String> {
    tool_call_fields(input).lines().map(str::to_string).collect()
}

#[test]
fn every_short_top_level_scalar_field_gets_a_token_and_the_values_stay_as_they_were() {
    let input = serde_json::json!({ "model": "fable", "n": 3, "background": true, "gone": null });
    assert!(!tool_input_values(&input).contains("model="), "the values carry no field name");
    let mut got = tokens(&input);
    got.sort();
    assert_eq!(got, ["background=true", "model=fable", "n=3"]);
}

#[test]
fn prose_long_values_nested_fields_and_odd_keys_get_no_token() {
    let long = "x".repeat(MAX_FIELD_TOKEN_VALUE + 1);
    let exactly = "y".repeat(MAX_FIELD_TOKEN_VALUE);
    let input = serde_json::json!({
        "prompt": "Sonnet wrote the first draft",
        "long": long,
        "edge": exactly,
        "empty": "",
        "nested": { "model": "fable" },
        "list": ["a"],
        "bad key": "v",
        "a=b": "v",
    });
    assert_eq!(tokens(&input), [format!("edge={exactly}")]);
}

#[test]
fn a_call_that_is_not_an_object_has_no_tokens() {
    assert!(tokens(&serde_json::json!("fable")).is_empty());
    assert!(tokens(&serde_json::json!(["a"])).is_empty());
}
