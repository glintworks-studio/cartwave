# Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the repo root, created only when a term or a
decision is actually resolved. Neither exists yet. If they're missing, proceed silently.

## Before exploring, read these

1. **`VISION.md`** first. It overrides every other document, this file and the skills included.
2. `CLAUDE.md`, then what it names for the area: `UX.md`, `ENGINE.md`, `PERF.md`, `DESIGN.md`,
   `PIANOROLL.md`, `docs/EXPORT.md`, `docs/ASSETS.md`.
3. `GLOSSARY.md` and any `docs/adr/` entry for the area, if they exist.

VISION.md and `docs/RUNLOG.md` hold most decisions today; don't restate them as ADRs. An ADR is for
a technical decision they don't record.

## Use the project's vocabulary

Studio track, track on a channel ("hardware-locked track" before T45: no locks since), hardware target, channel budget, Main track, voice, macro,
frame tick, register log, game export: use these as VISION.md and ENGINE.md do. Names of products
that are only references (the workflow reference) never enter the product or the code.

## Where a skill conflicts with this project, the project wins

- **VISION.md** over any skill, spec or ticket. A conflict stops the work until the owner decides.
- **Bit-identical gates.** A refactor changes no rendered sample and no saved byte. A golden or a
  migration hash is never re-baselined without the owner's sign-off.
- **The performance gate** (ENGINE.md §7b) decides whether a change is slower, not opinion. "Cleaner"
  doesn't excuse a cost over its limit.
- **The lime rule**: lime only for toggle on-states and the centre display. The audit stays at 0.
- **Nothing pretends to work** (VISION.md principle 3): no stubs, placeholders or dead controls in
  the app, even behind a tracer-bullet slice.
- **The audio thread** never allocates or locks, whatever a seam would look nicer with.
- **Who merges** is decided by the internal factory process. A skill's own "ready" or "approved"
  wording never replaces the owner's sign-off.
- **Every specified behaviour has a test.** Tests that pin a behaviour are kept through a refactor;
  they may be moved, not weakened.
