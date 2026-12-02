use super::*;

/// One target binding as an MCP argument: a JSON-schema-friendly stand-in for
/// `model::item::Binding::Target`, since `TargetKind` itself has no direct
/// schema derive wired up for external callers.
#[derive(Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct TargetArg {
    /// One of: path, dir, symbol, command, project, route, host.
    pub kind: String,
    /// The exact value this binding must match - no globs, no bare role name
    /// (main.rs, index.js, ...), no bare host (localhost, 0.0.0.0). The
    /// write gate refuses anything that would match everything.
    pub value: String,
}

/// The shape `targets` must have, named in every error about it.
pub(crate) const TARGETS_SHAPE: &str =
    r#"targets: [{"kind": "path"|"dir"|"symbol"|"command"|"project"|"route"|"host", "value": "..."}]"#;

pub(crate) fn json_type_name(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "a boolean",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "a list",
        serde_json::Value::Object(_) => "an object",
    }
}

/// `targets` read from JSON, with an error that names the shape wanted
/// instead of serde's bare "invalid type: string".
pub(crate) fn parse_targets(v: serde_json::Value) -> Result<Vec<TargetArg>, String> {
    let serde_json::Value::Array(items) = v else {
        return Err(format!("targets was given {}, but it must be a list of objects: {TARGETS_SHAPE}", json_type_name(&v)));
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            if !item.is_object() {
                return Err(format!("targets[{i}] is {}, but every entry must be an object: {TARGETS_SHAPE}", json_type_name(&item)));
            }
            serde_json::from_value::<TargetArg>(item).map_err(|e| format!("targets[{i}] is not valid ({e}): {TARGETS_SHAPE}"))
        })
        .collect()
}

pub(crate) fn targets_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<TargetArg>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(Vec::new());
    }
    parse_targets(v).map_err(serde::de::Error::custom)
}

pub(crate) fn targets_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<TargetArg>>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(None);
    }
    parse_targets(v).map(Some).map_err(serde::de::Error::custom)
}

/// A list-of-strings argument (`moments`, `tags`, `check_literals`,
/// `legitimate_calls`, `may_change`, `accept_refusing`) read from JSON, with an
/// error that names the field and the shape wanted instead of serde's bare
/// "invalid type: string..., expected a sequence". The usual slip is one
/// string where a list belongs, so that case also shows the corrected spelling.
pub(crate) fn parse_string_list(field: &str, v: serde_json::Value) -> Result<Vec<String>, String> {
    let shape = format!("{field}: [\"...\", \"...\"]");
    let serde_json::Value::Array(items) = v else {
        let fix = match &v {
            serde_json::Value::String(one) => format!(" For one entry write {field}: [{one:?}]."),
            _ => String::new(),
        };
        return Err(format!("{field} was given {}, but it must be a list of strings: {shape}.{fix}", json_type_name(&v)));
    };
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| match item {
            serde_json::Value::String(text) => Ok(text),
            other => Err(format!("{field}[{i}] is {}, but every entry must be a string: {shape}", json_type_name(&other))),
        })
        .collect()
}

/// One deserializer per list field: `deserialize_with` takes no argument, so the field name is
/// baked into each function. `null` reads as no list. A field that can also be left out of a
/// revise (`None` keeps it, an empty list clears it) names a second reader after the first.
macro_rules! string_list_readers {
    ($($list:ident $(, $option:ident)? => $field:literal;)*) => {$(
        pub(crate) fn $list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
            let v = serde_json::Value::deserialize(d)?;
            if v.is_null() {
                return Ok(Vec::new());
            }
            parse_string_list($field, v).map_err(serde::de::Error::custom)
        }

        $(
            pub(crate) fn $option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
                let v = serde_json::Value::deserialize(d)?;
                if v.is_null() {
                    return Ok(None);
                }
                parse_string_list($field, v).map(Some).map_err(serde::de::Error::custom)
            }
        )?
    )*};
}

string_list_readers! {
    tags_list, tags_option => "tags";
    moments_list, moments_option => "moments";
    check_literals_list => "check_literals";
    check_exempt_list => "check_exempt";
    legitimate_calls_list => "legitimate_calls";
    may_change_list => "may_change";
    accept_refusing_list => "accept_refusing";
}

/// `always` read from JSON: a real boolean, or an error that shows the spelling
/// (a quoted "true" is the usual slip).
pub(crate) fn parse_always(v: serde_json::Value) -> Result<bool, String> {
    match v {
        serde_json::Value::Bool(b) => Ok(b),
        serde_json::Value::String(s) => Err(format!("always was given the string {s:?}, but it must be true or false without quotes: always: true")),
        other => Err(format!("always was given {}, but it must be true or false: always: true", json_type_name(&other))),
    }
}

pub(crate) fn always_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(false);
    }
    parse_always(v).map_err(serde::de::Error::custom)
}

pub(crate) fn always_option<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    if v.is_null() {
        return Ok(None);
    }
    parse_always(v).map(Some).map_err(serde::de::Error::custom)
}
