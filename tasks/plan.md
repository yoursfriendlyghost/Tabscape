# Plan: Tabscape 1.0 review fixes, then release

Follows the review of the uncommitted 1.0 changes (base 005e93e). Fix the four Required findings, verify on screen, then release.

## Dependency graph

```
T1 daily-workspace desktop reuse ─┐
T2 recent files off UI thread ────┤
T3 window typo threshold ─────────┼─► T5 on-screen verification ─► T6 release v1.0.0
T4 stack-limit test ──────────────┘
```

T1–T4 don't depend on each other. Each one is a single, complete change and can be done in any order. T5 needs all of them. T6 needs T5 and the user's go-ahead.

## Risks

- **T1:** desktop names come from winvd's undocumented Windows interfaces. If reading or setting a name fails, fall back to creating a desktop, as today, and log it.
- **T2:** the cache can be stale for one open (it was read when the overview last opened). That's acceptable for "recent".
- **T5:** this sends keys and needs the user's go-ahead. Check that VALORANT isn't running first.

## Checkpoints

- After T1–T4: `cargo test` passes and `cargo check --features minimal` passes.
- After T5: every line of the T5 checklist passes on screen.
- T6 only after the user says to release.
