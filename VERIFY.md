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

## P0 features (2026-12-12)

All four P0 features: output folder and collision-safe writer, page scraper, grid/list selector, WebP/AVIF converter.

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 3 test files, 17 tests passed |
| `npm run build` | repo root | exit 0 |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test` | `src-tauri/` | exit 0. 25 passed, 1 ignored (the live test) |
| `cargo test -- --ignored` | `src-tauri/` | exit 0. Live test passed: scanned a real Wikipedia article, downloaded and saved images to a temp folder, and a `localhost` image address was refused |

### [verified] in the real app window

The dev build was driven by a script through the WebView2 debugging port (real window, real backend, real network):

- A local test page with one AVIF image: found 1 image, preview shown, saved as `sample.jpg` (a real JPEG).
- Saving the same image again produced `sample_2.jpg`; the first file was not touched.
- A direct WebP address: 550 × 368 preview shown, saved as `1.png` (a real PNG) with "PNG" chosen.
- A real Wikipedia article: 52 images listed largest first, all 52 previews loaded, grid and list views both rendered. A JPEG was saved byte for byte (same size as downloaded).
- A `file://` address was refused with a clear message.
- Links that turned out to be web pages (37 on that article) were skipped without being counted as failures.

### [verified] release build and install

- `npm run tauri build -- --bundles nsis` on a clean tree: exit 0, produced `HiResHoard_0.1.0_x64-setup.exe` (3.2 MB).
- The same scripted run as above passed against the release build (AVIF to JPG, WebP to PNG, 52 images with previews from a real article, `_2` suffix, `file://` refused).
- The installer was run silently from a normal terminal with a chosen install folder: the app and its uninstaller were installed there, Start Menu and desktop shortcuts and an uninstall entry were created, and the installed app started.

### [asserted]

- Private-network blocking covers redirects and host names that resolve to local addresses (the DNS filter is unit-tested with `localhost` and the direct case was run live; a real redirect to a local address was not staged).
- The 1 GB memory budget stops a hostile page (unit-tested with a small budget, never hit for real).
- AVIF files with 10-bit or 12-bit colour convert with correct brightness (only an 8-bit file was tested).

### [verified] CI

GitHub Actions run for commit `4d914d3` on `main` (2026-12-12): completed with `success`, every step passed with all four features in place.

## UI glow-up (2026-12-12)

One polish pass against `DESIGN.md`: sticky save bar, one-row output folder, messages next to their action, button states, selection tint, clamped file names, empty-result guidance, progress bar.

### [verified]

- `npm run lint` exit 0; `npm test` exit 0 (19 tests); `npm run build` exit 0; the three Rust checks exit 0.
- Screenshots of the real dev window after a live scan, read by eye: dark grid, light grid, light list, dark list, and a 560 px wide window. Layout held in all five; the save bar stayed pinned and read "Save 2 images" with two tiles ticked.
- No raw colours, `px` values or inline styles in `src/` outside `tokens.css`.

### [asserted]

- Text contrast meets 4.5:1 in both themes (computed by hand from the token values, not measured by a tool).
- The last tweak (file names break anywhere before wrapping) was not re-screenshotted.

## Never tested

- The CI workflow on a pull request (only the push trigger has run).
- The native "Choose folder" window (the script set the folder directly).
- Keyboard-only use and screen-reader output.
- Networks that require a proxy (proxies are deliberately not used).
- Pages that need a login, block unknown apps, or build their images with JavaScript.
- Very large pages (hundreds of images) and very large images.
- Animated WebP/AVIF, and AVIF with transparency.
- Linux and macOS.
