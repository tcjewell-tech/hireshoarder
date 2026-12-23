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

## Folder source (2026-12-13)

The source can be a folder on this PC instead of a web page. The screen asks for the source first, the output folder second (ADR-012).

### [verified]

- `npm run lint` exit 0; `npm test` exit 0 (22 tests); `npm run build` exit 0; `cargo fmt --check`, `cargo clippy -- -D warnings` exit 0; `cargo test` exit 0 (27 passed, 1 ignored).
- `npm run tauri build -- --bundles nsis` exit 0.
- A scripted run against that release build, 14 checks, all passed:
  - Headings read "1. Source" then "2. Output folder".
  - The real Windows folder window opened from "Choose source folder…" and its answer was used.
  - A folder holding a WebP, an AVIF, a JPG, a text file, a fake `.png` (HTML inside) and a subfolder with a PNG: "Found 3 images.", three previews drawn, tiles named after the files.
  - Saving all three with JPG chosen wrote three JPEG files; the JPG was copied byte for byte; every file in the source folder was unchanged afterwards.
  - Asking the backend for the subfolder's PNG, which the scan did not return, was refused.
  - Switching back to Website cleared the results, and a real Wikipedia article still scanned (52 images).
- Two screenshots of that run read by eye (start, and folder scanned and saved, dark theme): layout held, nothing overlapped.
- The installer from that build was run silently over the installed copy: exit 0, and the installed program is the tested file except for the three-byte bundle-type marker the bundler writes. The installed copy was not started afterwards.

### [asserted]

- A source folder larger than the 1 GB budget loads, because only previews are kept in memory (follows from the code; the largest folder tried held three small files).
- Output folder equal to the source folder is safe (unit-tested for one WebP; not run in the app).
- Light theme and a narrow window look right with the new Source panel (same classes as before; not re-screenshotted).

## Select by type (2026-12-15)

Whole file types can be picked at once, and everything selected is saved in the chosen format (ADR-013).

### [verified]

- All seven checks exit 0: 24 frontend tests, 29 Rust tests. The internet test also passed.
- `npm run tauri build -- --bundles nsis` exit 0.
- A scripted run against that release build, 16 checks, all passed. New in it: one button per type with its count; picking JPG showed and ticked only the JPG; an AVIF, a JPG and a WebP saved with PNG chosen gave three real PNG files; the source folder was unchanged; on a real Wikipedia article, picking JPG ticked all 37 of 37.
- Unit tests: a photo with a "turn me" tag comes out upright with its colour profile; an animated GIF is copied as is; JPG to JPG and PNG to PNG are byte for byte.
- Two screenshots read by eye (one type picked, all types picked; dark theme, default window size).

### [asserted]

- Real phone photos convert correctly (the test used a generated image with the same tags).
- The type buttons wrap properly in a narrow window and look right in the light theme.

## Originals to the Recycle Bin (2026-12-15)

With a folder source, converted WebP and AVIF originals can be moved to the Recycle Bin (ADR-014).

### [verified]

- All seven checks exit 0: 26 frontend tests, 32 Rust tests. Both skipped-by-default tests also passed when run by hand.
- `npm run tauri build -- --bundles nsis` exit 0.
- A scripted run against that release build, 20 checks, all passed. New in it: the checkbox starts unticked; with it ticked, saving a WebP, an AVIF and a JPG as PNG wrote three PNG files and removed only the WebP and AVIF from the source folder; the other files there were unchanged; the moved images left the list; a website source has no checkbox. Both originals were then found in the Recycle Bin.
- On a network path, Windows erased a dummy file for good with no error and no confirmation box, with or without its warning flag. With the app's drive check in place the same file was kept.
- Unit tests: a JPG original, a download and an animated WebP are never moved.
- Two screenshots read by eye (before and after saving; dark theme, default window size).

### [asserted]

- A USB stick is refused like a network path (Windows reports a different drive type for it; no file was deleted on one).
- Animated AVIF is recognised (tested with a hand-made file header, not a real file).

## High-resolution URL upgrading and fallbacks (2026-12-19)

Upgraded `scrape.rs`, `images.rs`, and `lib.rs` to prefer full-resolution originals and fall back server-side to intermediate/original HTML URLs (ADR-016). No new dependencies and no frontend UI changes.

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 3 test files, 29 tests passed |
| `npm run build` | repo root | exit 0. 21 modules transformed |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test` | `src-tauri/` | exit 0. 46 passed, 2 ignored |
| `cargo test -- --ignored --nocapture` | `src-tauri/` | exit 0. 2 passed (Recycle Bin test and live Wikipedia scan: 89 image URLs found, images downloaded and saved) |

### [verified] behaviour

- Unit tests cover Shopify query-param stripping and `src`-wider-than-`srcset` ordering, Shopify legacy filename suffixes (plus non-matching camera names), Shopify `{width}` templates, `http://`/`https://` `og:image` deduplication, `data:` placeholder `srcset` fallthrough to `data-srcset`, explicit high-res `data-*` attributes, `<link rel="preload" as="image">`, WordPress `-WxH` and `-scaled` chains, Wikimedia raster `/thumb/` upgrades (skipping non-raster originals), Next.js `/_next/image`, Cloudflare `/cdn-cgi/image/`, Wix, Cloudinary (skipping signed URLs and effects), Squarespace, Twitter/X, and generic resize query params (skipping signed URLs, non-numeric values, and non-image scripts).
- Loopback HTTP test exercises all 5 fallback paths in `fetch_best_web_candidate`: primary 200 PNG (no fallback hit), primary 404 → fallback 200 PNG (primary key kept, stem from fallback), primary 200 HTML soft-404 → fallback 200 PNG, primary 404 + fallback 200 HTML (`Ok(None)`), and both 404 (`Err`).
- Live one-off verification (temporary test file deleted afterwards) against the reported storefront product page loaded 23 of 23 deduplicated candidates on their upgraded primary URLs (0 skipped, 0 failed): logo PNG 6250×1562 (up from 240×59), portrait product photos 1331×2048 (up from 1296×1994), gallery/slider photos 700×1077 uncropped (up from 540×831 / 700×700), large PNG 3200×4267 (up from 3000×4000).

### [asserted]

- WordPress, Next.js, Cloudflare, Wix, Cloudinary, Squarespace, and Twitter/X upgrade rules work on live sites (unit-tested against synthetic URLs, not run live against each host).
- Full-resolution downloading inside the packaged desktop window behaves identically to the backend library verification (the frontend code was not changed).

### [verified] release build and install

- `npm run tauri build -- --bundles nsis`: exit 0, produced `HiResHoard_0.1.0_x64-setup.exe` (3.20 MiB).
- Ran the NSIS installer silently over the installed copy: exit 0, updated `hireshoard.exe` to the newly built release binary (10,413,568 bytes).

## Codebase review hardening (2026-12-21)

Hardened URL upgrading, cache generation safety, direct-image scanning, network/CSP boundaries, Windows Recycle Bin checks, AVIF animation detection, and frontend budget/save-race handling. No new dependencies.

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 3 test files, 32 tests passed |
| `npm run build` | repo root | exit 0. 21 modules transformed |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test` | `src-tauri/` | exit 0. 50 passed, 2 ignored |

### [verified] behaviour

- Unit tests cover colliding Shopify named-size variants staying distinct, 2-digit print sizes and unbounded numeric query params left untouched, Cloudflare double-slash relative paths, Cloudinary non-numeric folders, Imgix hex signatures, descriptor-less `srcset` placeholders and uppercase descriptors, atomic `ImageCache` `scan_id` enforcement and recycled-entry eviction, `net::all_private_addrs` rejecting mixed public+private DNS answers, `fetch_page` 100 MB image vs 10 MB page caps, direct-image prefetch reuse, fallback error preservation after primary soft-404 HTML, Windows `has_recycle_bin` via `GetVolumePathNameW`, AVIF `ftyp` `size == 0`/`1` and `minor_version` skipping, Windows `CON .foo` sanitization, and frontend memory-budget halting, `toggleType` vs `hideSmall`, and save-in-flight source locking.
- Hygiene scan across all tracked text files: 0 secret/PII warnings; 0 raw hex/`px`/inline style violations outside `src/theme/tokens.css`.

### [asserted]

- Tauri CSP (`default-src 'self'; img-src 'self' blob:; style-src 'self'`) renders previews and blocks unintended external loads in the live WebView2 window (validated at build/compile time; not interactively launched).

## Rename to HiResHoarder (2026-12-22)

Renamed active references from `HiResHoard` / `hireshoard` to `HiResHoarder` / `hireshoarder` across the frontend UI and test, CSS token comment, npm manifests, Tauri config (`productName`, `identifier`, window `title`), Rust crate/lib names (`Cargo.toml`, `Cargo.lock`, `main.rs`), HTTP `User-Agent` (`net.rs`), test temp paths (`lib.rs`, `recycle.rs`), and active docs (`README.md`, `CLAUDE.md`, `DESIGN.md`, `DECISIONS.md`). Earlier dated sections above were left as historical records.

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 3 test files, 29 tests passed |
| `npm run build` | repo root | exit 0. 21 modules transformed |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test --locked` | `src-tauri/` | exit 0. 46 passed, 2 ignored |
| `cargo test -- --ignored live_scan_download_convert_and_save --nocapture` | `src-tauri/` | exit 0. 1 passed (`found 91 image URLs`, downloaded and saved images) |
| `git grep -inE "hireshoard([^e]\|e[^r]\|$)"` | repo root | 5 matches, all in historical sections of `VERIFY.md` (lines 30, 31, 72, 190, 191); zero active references |

### [asserted]

- The Recycle Bin ignored test (`moves_a_file_out_of_its_folder`) was not re-run because runtime Recycle Bin logic did not change.
- Packaging and installing a renamed `HiResHoarder` NSIS installer was not run in this change.

## Dragon app icon (2026-12-22)

### [verified]

- Lint, 29 frontend tests, frontend build, `cargo fmt --check`, clippy and 46 Rust tests (2 skipped by default) all pass.
- `icon.ico` holds 16, 24, 32, 48, 64 and 256 px versions with transparent corners. The concept was viewed at 16 to 64 px on light and dark backgrounds and stays readable.
- `npx tauri build --debug --no-bundle`: exit 0. The icon read back out of the built `hireshoard.exe` is the dragon.
- `npm run tauri build -- --bundles nsis`: exit 0, 3.26 MiB installer. Installed silently over the old copy: exit 0. The installed exe matches the build except for the 3-byte bundle-type tag Tauri writes.
- The picture Windows returns for the desktop shortcut is the dragon.

### [verified] together with the rename

- After merging the rename: lint, 29 frontend tests, frontend build, `cargo fmt --check`, clippy and 46 Rust tests (2 skipped by default) all pass.
- `npm run tauri build -- --bundles nsis`: exit 0, `HiResHoarder_0.1.0_x64-setup.exe` (3.33 MiB). The setup file has the dragon icon (`installerIcon`).
- The release exe was run on a hidden Windows desktop. The window title, page title and main heading all read "HiResHoarder", and the window's own icon is the dragon.
- Silent install into a new folder: exit 0. It sits beside the old `HiResHoard` install, with its own desktop and Start menu shortcuts.

### [asserted]

- The taskbar button shows the same icon, because Windows takes it from the window or the exe. Not checked on screen.

## Contact-sheet look (2026-12-22)

Restyled the whole window (ADR-018). No new dependencies.

### [verified] checks

| Command | Where | Result |
|---|---|---|
| `npm run lint` | repo root | exit 0 |
| `npm test` | repo root | exit 0. 3 test files, 30 tests passed |
| `npm run build` | repo root | exit 0. 23 modules transformed |
| `cargo fmt --check` | `src-tauri/` | exit 0 |
| `cargo clippy -- -D warnings` | `src-tauri/` | exit 0 |
| `cargo test` | `src-tauri/` | exit 0. 46 passed, 2 ignored |

### [verified] behaviour

- Looked at screenshots from headless Edge with a fake backend and stock photos: empty screen, grid, list, one type picked, loading, scan error, nothing found, no output folder, and a save with originals moved. Light or dark varied by state; grid and empty screen in both. Sizes: 1100 x 728, 1920 x 1040, and the 560 x 480 minimum. No sideways scroll.
- The production build shows the same grid as the dev server.

### [verified] together with the hardening, the rename and the dragon icon

- After merging all three: lint, 33 frontend tests, frontend build (23 modules), `cargo fmt --check`, clippy and 50 Rust tests (2 skipped by default) all pass.
- The save locks from the hardening work in the new layout: the source switch and "Scan page" are disabled during a save.
- The production build, served to headless Edge with the CSP from `tauri.conf.json`, shows previews, the pencil line and the film strip. No CSP errors in the console.

### [verified] release installer

- `cargo test -- --ignored --nocapture`: exit 0, 2 passed on the merged code (Recycle Bin test, and the live Wikipedia scan: 91 image URLs found, images downloaded, converted and saved).
- `npm run tauri build -- --bundles nsis`: exit 0, `HiResHoarder_0.1.0_x64-setup.exe` (3.34 MiB). The packaged exe matches the build except for the 3-byte bundle-type tag Tauri writes.
- The exe unpacked from the installer was started on a hidden Windows desktop. The window title, page title and heading read "HiResHoarder", a screenshot shows the empty screen in the new look, and the console has no messages.
- The owner looked at the app window and approved the look.
- The installer itself was not run.

### [asserted]

- The grid and list in the release build look the same as headless Edge (WebView2 uses the same engine; only the empty screen was captured there).
- Previews of 480 pixels do not slow down large folders.

## Installer for sharing (2026-12-22)

`npm run release` builds the installer without personal paths and adds the license texts of the libraries. No new dependencies.

### [verified]

- `npm run release`: exit 0, 3.38 MiB installer. The exe of the normal build held the builder's user folder path 438 times. This one holds it 0 times (user name, PC name and path searched as 8-bit and 16-bit text, in the unpacked installer).
- `LICENSE.txt` (AGPL-3.0, ADR-019) and `THIRD-PARTY-LICENSES.txt` are in the installer. The second one links to the source and lists 307 packages. Packages that ship no license text are listed with their license, authors and link.
- The exe unpacked from the installer was started on a hidden Windows desktop: right title and heading, no console messages.
- Lint, 39 frontend tests, `npm run bundle` (0 warnings), `cargo fmt --check`, clippy and 50 Rust tests (2 skipped by default) all pass.
- Before the repo went public, every file version on the pushed branches, all commit messages, pull request texts and check logs were searched for keys, email addresses, user folder paths and the PC name: none found.

### Open

- The installer is not signed, so Windows warns people who download it.
- The installer itself was not run.

## Installer built on GitHub (2026-12-23)

`.github/workflows/installer.yml` runs `npm run release` on GitHub's machines, because SignPath signs only files built there.

### [verified]

- Pull request run: passed in 11 minutes, 3.38 MiB installer. The SHA-256 that GitHub shows equals the one of the downloaded file.
- The exe unpacked from it holds no build-machine or user folder path. `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` (307 packages) are inside.
- That exe was started on a hidden Windows desktop: right title and heading, no console messages.

### [asserted]

- A version tag and the "Run workflow" button start the same build (only the pull request trigger has run).

## Never tested

- The CI workflow on a pull request (only the push trigger has run).
- The native folder window operated by hand with mouse and keyboard (the folder-source run answered it with window messages).
- Whether typing works straight after the folder window closes (a run with real keystrokes was started and stopped before that step).
- A source folder with thousands of files, or one on a network share.
- Keyboard-only use and screen-reader output.
- Networks that require a proxy (proxies are deliberately not used).
- Pages that need a login, block unknown apps, or build their images with JavaScript.
- Very large pages (hundreds of images) and very large images.
- Animated WebP/AVIF, and AVIF with transparency.
- Linux and macOS.
