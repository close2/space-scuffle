//! Text edits of the shipped `catalog/media_style.ron` for tests that load a changed copy.
//!
//! Tests that check how the loader treats an override replace one section's `overrides`
//! map with their own, and tests that bake fixture clips not shot on the matte key declare
//! them `Opaque` in the `matte` section's `per_clip` map. The shipped data may hold overrides of its own (batch 1 added some
//! for one identity), so the edit replaces the whole map, whatever it holds, instead of
//! looking for an empty `overrides: {}`.
//!
//! Invariant relied on: the shipped style holds no brace inside a string, because its
//! `placeholder_markers` forbid `{` and `}` in every text. Counting braces therefore finds
//! the end of a map exactly.

/// Returns `text` with the `overrides` map of the section that starts at the first
/// occurrence of `section` (for example `"    framing: ("`) replaced by `replacement`, the
/// RON text of the new map (for example `"{}"` or `"{ \"slug\": CenterCrop }"`).
///
/// Panics with a message naming the section when it, or its `overrides` map, is missing
/// or unbalanced: the shipped file changed shape and the test must be updated.
pub fn with_section_overrides(text: &str, section: &str, replacement: &str) -> String {
    with_section_map(text, section, "overrides: ", replacement)
}

/// Returns `text` with the `matte` section's `per_clip` map replaced by one that declares each
/// of `names` (an atlas name or a clip stem) `Opaque`: those clips bake without a matte, as a
/// test of framing, seams or hand-ins needs for fixture clips that are not shot on the key
/// (plan `2026-11-30-unit-matte-v2-and-glass-landing.md` D-2).
pub fn with_opaque_clips(text: &str, names: &[&str]) -> String {
    let entries: Vec<String> = names
        .iter()
        .map(|name| format!("\"{name}\": Opaque"))
        .collect();
    let map = format!("{{ {} }}", entries.join(", "));
    with_section_map(text, "    matte: (", "per_clip: ", &map)
}

/// [`with_section_overrides`] for the map at `key` (with its trailing space, for example
/// `"per_clip: "`) of the section at `section`.
pub fn with_section_map(text: &str, section: &str, key: &str, replacement: &str) -> String {
    let start = text
        .find(section)
        .unwrap_or_else(|| panic!("the shipped style has no section {section:?}"));
    let at = start
        + text[start..]
            .find(&format!("{key}{{"))
            .unwrap_or_else(|| panic!("section {section:?} has no {key:?} map"));
    let open = at + key.len();
    let mut depth = 0_usize;
    for (offset, byte) in text.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let close = open + offset + 1;
                    return format!("{}{key}{replacement}{}", &text[..at], &text[close..]);
                }
            }
            _ => {}
        }
    }
    panic!("the {key:?} map of section {section:?} is not closed")
}
