# Spec: Cleaner search — V1 (TODO item 2)

Status: implemented

## Objective
Less noise while searching: drop the "from Everything" label above FILES, and the match count ("1 window · 157 files") on the right of the search capsule.

## Success Criteria
- FILES heading note never says "from Everything". It still shows "searching…", "indexing…", and the paging position ("1-8 of 157") when the list scrolls, since that's position, not source.
- The search capsule shows only the search icon. Its width is the typed text + padding (no space kept for the count).
- "Nothing found" still shows when nothing matches. It's computed from the same counts, which stay in Rust.

## Plan / Tasks
- [x] src/overview.rs: remove the `source` label; replace `set_match_text` with nothing (the counts stay, for `nothing_found`).
- [x] ui/app.slint: remove the `match-text` property, the hidden `count` measuring Text, `count-w`, and the count Text in the capsule.
- Verify: cargo check (both builds); manual: search with Everything running → no label, no count.

## Boundaries
Only display changes: the Everything / index search itself stays as it is.
