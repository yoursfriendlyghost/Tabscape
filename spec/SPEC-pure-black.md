# Spec: Pure Black theme — V1 (TODO item 3)

Status: implemented

## Objective
A true #000 theme for OLED screens. The existing "AMOLED" theme already has a #000 panel, but its tiles and cells are slightly see-through white (dark grey). Decision (2026-12-13): keep AMOLED unchanged and add a separate **Pure Black** after it.

## Success Criteria
- `src/themes.rs` PRESETS has "Pure Black" right after AMOLED. Its panel, tiles, cells and window are all 0xFF000000. Borders, hover, the current desktop and pills are faint white, so things stay distinguishable.
- It appears in Settings → Look's theme list (from `themes::choices()`), and saving it persists `"Theme": "Pure Black"`.
- Nobody using another theme sees a change. The minimal build stays Matrix-only (its theme is fixed).

## Tasks
- [x] Add the preset + a unit test (`pure_black_is_black`).
- [x] README theme list.
- Verify: cargo test, cargo check (both builds), manual: pick it in Settings, Save, open the overview.
