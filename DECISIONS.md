# Decisions

Short records of choices that would otherwise surprise a future reader. Newest at the bottom.

## ADR-001: Tier 1 personal desktop app on Tauri v2

**Decision:** HiResHoard is a Tier 1 personal desktop app built with Tauri v2: React + TypeScript frontend, Rust backend.
**Why:** It needs local filesystem access, image conversion and HTTP fetching, which belong in a native backend, with a small installer and a web-tech UI.
**Consequence:** The stack is fixed. Changing it is a Stop & Ask Owner gate.

## ADR-002: Skip Google Stitch; use a lightweight tokens file

**Decision:** No Stitch design sprint. The visual contract is `DESIGN.md` plus `src/theme/tokens.css`.
**Why:** Tier 1 personal utility. A small set of semantic tokens (light/dark colors, spacing, type, three button styles) is enough.
**Consequence:** UI code uses tokens only. No UI component library without owner approval.

## ADR-003: Local output folder, collision-safe writes, originals untouched

**Decision:** Output goes to a user-chosen local folder. If a filename already exists, the new file gets a numeric suffix (`name_2.jpg`, `name_3.jpg`). Source files are never modified, moved or deleted.
**Why:** A tool that hoards images must never lose one.
**Consequence:** Every write path goes through one collision-safe writer in Rust. No overwrite option in v1.0.

## ADR-004: WebP and AVIF conversion to JPG/PNG is in P0

**Decision:** Converting WebP and AVIF images to JPG or PNG ships in the first version.
**Why:** Those formats are what the web serves and what other tools often cannot open; conversion is the point of the app.
**Consequence:** Conversion runs in Rust. The crate to use is not chosen yet and needs owner approval when the feature starts.

## ADR-005: Auto-renaming rules deferred past v1.0

**Decision:** No pattern-based or automatic renaming in v1.0. Files keep their names apart from the collision suffix in ADR-003.
**Why:** Renaming rules are a large design surface and not needed to prove the core flow.
**Consequence:** Any renaming work before v1.0 is scope creep and a Stop & Ask Owner gate.

## ADR-006: `lint` is the TypeScript type-check

**Decision:** `npm run lint` runs `tsc --noEmit`. ESLint is not installed.
**Why:** Zero extra dependencies. The template's strict compiler settings already catch unused code and type errors.
**Consequence:** No style rules are enforced on the frontend. Adding ESLint later is a dependency decision for the owner.

## ADR-007: CI is one Windows job

**Decision:** GitHub Actions runs a single job on `windows-latest`: frontend checks, then Rust checks.
**Why:** The app targets Windows, and Tauri cannot compile until the frontend `dist/` folder exists, so the Rust steps must follow the frontend build. Windows needs no extra system packages.
**Consequence:** Linux and macOS builds are untested.
