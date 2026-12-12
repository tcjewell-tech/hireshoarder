# Verification register

What has actually been checked, and what has only been claimed.

- `[verified]`: the command was run and the result was read.
- `[asserted]`: read or inferred, not run.

## Phase 4 starter kit (2026-12-12)

Environment: Windows 10, Node 26.13.0, npm 12.2.3, Rust 1.98.1 (stable, MSVC).

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 2 test files, 6 tests passed |
| `npm run build` | repo root | exit 0. 17 modules transformed |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test` | `src-tauri/` | exit 0. 1 passed (`tests::greet_includes_name`) |
| `node scripts/bundle-review.mjs --out <temp file>` | repo root | exit 0. 29 files bundled, "Secret/PII warnings: 0". Temp file deleted afterwards |

### [verified] CI

GitHub Actions run for commit `07630ab` on `main` (2026-12-12, `windows-latest`): completed with `success`. Every step passed: `npm ci` from a clean checkout on the current Node LTS, `npm run lint`, `npm test`, `npm run build`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`. The action versions in the workflow all resolved.

### [verified] behaviour

- `npm run tauri dev` compiled and opened a window titled "HiResHoard" that was responding. The process was then stopped.
- The frontend at the dev URL rendered the heading "HiResHoard — Workshop Ready", the status line and three buttons in dark mode, with no console errors (checked in a Chromium browser, not inside the app window).
- Hygiene scan of every file that would be committed (47 files): zero matches for the machine user name, owner name, email, user-profile paths or drive paths.
- No hex colors, `px` values or inline styles in `src/` outside `src/theme/tokens.css`.
- `.gitignore`: `sample.png`, `photos/x.webp` and `.env.local` are ignored; the 16 files in `src-tauri/icons/` are kept; `node_modules`, `dist`, `src-tauri/target` and `src-tauri/gen` are not in the commit list.
- `bundle-review.mjs` options: `--only`, `--ignore` and `--max-bytes` on this repo; `--diff` on a throwaway repo with one commit (changed files plus the diff were bundled); `--diff` with no commits exits 1 with a clear message.

### [asserted]

- The four test packages are the only dependencies added to the template (read from `package.json`; no Rust crates added).
- The CI workflow runs the same seven commands as the table above (read from `.github/workflows/ci.yml`).
- Color contrast of the token pairs is adequate (judged by eye, not measured).

## Never tested

- The CI workflow on a pull request (only the push trigger has run).
- `npm run tauri build` (the release build and installer).
- Light mode rendering.
- How the screen looks inside the real app window (only that it opened).
- Keyboard focus ring and screen-reader output.
- Linux and macOS.
