# Spec: Ghost text + fuzzy app ranking — V1 (TODO item 5)

Status: implemented

## Objective
Typing half an app's name should be enough: show the rest of it, and find apps by initials or by loose spelling.

## Behaviour
- **Ghost text**: when the top app's name starts with what you typed (case ignored), the rest shows greyed after the text in the search capsule. It doesn't show with keywords (`kill`, `ws`…) or a `>` / `/` prefix.
- **Accepting** (decided 2026-12-13: "ghost first, then as now"): with ghost text showing, Tab or → fills in the name and puts the cursor at the end. With nothing to fill in, they do exactly what they did before (Tab: next section; →: windows / actions menu). Shift+Tab, Ctrl+→ and keys inside an open menu are unchanged.
- **Fuzzy ranking** in `apps::rank`, below all existing levels so current results keep their order: 3 = the words' first letters ("vsc" → Visual Studio Code), 4 = its letters in order (only with 3+ typed, to avoid noise).
- **How often you open each app**: already a tiebreak within each level (`app_uses`). Kept as is.

## Success Criteria
- `apps::tests::fuzzy` passes for every level and rejects the loose cases.
- Manual: "vsc" lists Visual Studio Code; "chr" shows "ome" greyed, and Tab gives "chrome" with the cursor at the end; the next Tab jumps sections as before.

## Boundaries
Files search is unchanged (only app names use `rank`; `ws` gets the fuzzy levels too, harmlessly).
