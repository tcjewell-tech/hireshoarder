# HiResHoarder

Tier 1 personal desktop image manager. This repo may go public: treat every commit as public.

## Stack (fixed)

Tauri v2 + React + TypeScript (Vite) frontend, Rust backend in `src-tauri/`. Package manager: npm.

## Commands

Frontend, from the repo root:

| Task | Command |
|---|---|
| Run the app | `npm run tauri dev` |
| Lint (type-check) | `npm run lint` |
| Unit tests | `npm test` |
| Build frontend | `npm run build` |
| Review bundle | `npm run bundle` |
| Installer for sharing | `npm run release` |

Rust, from `src-tauri/` (run `npm run build` first: Tauri needs `dist/` to compile):

| Task | Command |
|---|---|
| Format check | `cargo fmt --check` |
| Lint | `cargo clippy -- -D warnings` |
| Unit tests | `cargo test` |

All seven checks must pass before a commit. CI runs the same seven.

Two extra tests are skipped by default: one needs the internet, one puts a tiny file in the Recycle Bin. Run them by hand after touching `net.rs`, `scrape.rs`, `recycle.rs` or the save path: `cargo test -- --ignored --nocapture`.

## Where things live

| File | Job |
|---|---|
| `src-tauri/src/lib.rs` | Tauri commands: `pick_folder`, `scan_page`, `scan_folder`, `load_image`, `save_images` |
| `src-tauri/src/net.rs` | All HTTP: URL checks, size caps, local-network block |
| `src-tauri/src/scrape.rs` | Pure: image URLs out of HTML |
| `src-tauri/src/folder.rs` | A folder on this PC as the source: list its image files, read one |
| `src-tauri/src/images.rs` | Pure: detect, decode, preview, convert; the in-memory image cache |
| `src-tauri/src/recycle.rs` | Moves a converted original to the Recycle Bin (the only `unsafe` code) |
| `src-tauri/src/output.rs` | Safe file names and collision-safe writes |
| `src/App.tsx`, `src/ImageBrowser.tsx` | The one screen and its grid/list |
| `src/Segmented.tsx`, `src/ContactSheet.tsx` | The switch control; the pencil line and the film on the empty screen |
| `src/format.ts` | Pure display helpers |

## Architecture rule: side effects live in Rust

These happen only in `src-tauri/src/`, exposed to the UI as Tauri commands:

- Filesystem I/O and folder/path operations
- Image conversion (WebP/AVIF to JPG/PNG)
- HTTP requests and scraping

The frontend renders state and calls commands. It never touches the filesystem or the network directly.

Keep parsing and formatting logic in pure functions (no I/O) and unit-test them: Rust helpers with `cargo test`, TypeScript helpers with Vitest.

## UI rule: tokens only

All colors, spacing, radii and type sizes come from `src/theme/tokens.css` via `var(--...)`. No hex colors, no off-scale pixel values, no inline styles outside that file. If a value is missing, add a token there first. Contract: `DESIGN.md`.

## Working rules

- One P0 feature per branch.
- After each feature change, give a 3-5 bullet plain-English summary.
- Tag claims `[verified]` (the command was run) or `[asserted]` (read or inferred), and record them in `VERIFY.md`.
- Record decisions that would surprise a future reader in `DECISIONS.md`.
- Never commit real names, machine IDs, local paths, secrets, or sample images.

## 3-Strikes Reset

After 2-3 failed attempts at the same bug: stop. Explain the root cause in plain English, then offer to revert the branch or bundle it (`npm run bundle`) for an outside audit.

## Stop & Ask Owner

Do not proceed without the owner's explicit approval on:

- Any change to the stack
- Any new dependency (npm package or Rust crate)
- Any paid account or API
- Scope creep, in particular auto-renaming rules (deferred past v1.0, see `DECISIONS.md`)
