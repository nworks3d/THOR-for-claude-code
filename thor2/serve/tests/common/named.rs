//! A rule written for a fixture, made acceptable to the write gate.

use model::item::Item;

/// `item` with every check literal its text does not name appended to the
/// text (in `U+XXXX` form for a glyph): the write gate refuses a check whose
/// literal the rule's own words never name, and these fixtures are about the
/// code under test, not about naming.
pub fn named(item: &Item) -> Item {
    let mut out = item.clone();
    let unnamed = model::gate::unnamed_literals(&out);
    if !unnamed.is_empty() {
        let shown: Vec<String> = unnamed.iter().map(|l| format!("'{}'", model::gate::shown_literal(l))).collect();
        out.text = format!("{} (names {})", out.text, shown.join(" "));
    }
    out
}
