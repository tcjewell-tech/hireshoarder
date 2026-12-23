# Decisions

Short records of choices that would otherwise surprise a future reader. Newest at the bottom.

## ADR-001: Tier 1 personal desktop app on Tauri v2

**Decision:** HiResHoarder is a Tier 1 personal desktop app built with Tauri v2: React + TypeScript frontend, Rust backend.
**Why:** It needs local filesystem access, image conversion and HTTP fetching, which belong in a native backend, with a small installer and a web-tech UI.
**Consequence:** The stack is fixed. Changing it is a Stop & Ask Owner gate.

## ADR-002: Skip Google Stitch; use a lightweight tokens file

**Decision:** No Stitch design sprint. The visual contract is `DESIGN.md` plus `src/theme/tokens.css`.
**Why:** Tier 1 personal utility. A small set of semantic tokens (light/dark colors, spacing, type, three button styles) is enough.
**Consequence:** UI code uses tokens only. No UI component library without owner approval.

## ADR-003: Local output folder, collision-safe writes, originals untouched

*ADR-014 adds one opt-in exception to "never deleted".*

**Decision:** Output goes to a user-chosen local folder. If a filename already exists, the new file gets a numeric suffix (`name_2.jpg`, `name_3.jpg`). Source files are never modified, moved or deleted.
**Why:** A tool that hoards images must never lose one.
**Consequence:** Every write path goes through one collision-safe writer in Rust. No overwrite option in v1.0.

## ADR-004: WebP and AVIF conversion to JPG/PNG is in P0

**Decision:** Converting WebP and AVIF images to JPG or PNG ships in the first version.
**Why:** Those formats are what the web serves and what other tools often cannot open; conversion is the point of the app.
**Consequence:** Conversion runs in Rust. Crates and conversion rules: ADR-008 and ADR-011.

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

## ADR-008: Rust crates for the P0 features

**Decision:** Owner-approved on 2026-12-12: `tauri-plugin-dialog` (folder picker, used from Rust only), `reqwest` (HTTP), `scraper` (HTML parsing), `image` (JPEG, PNG, GIF, WebP, BMP, TIFF only) and `zenavif` (AVIF decoding). The unused template plugin `tauri-plugin-opener` was removed.
**Why these options:** `reqwest` uses the `native-tls` feature because its default TLS stack needs CMake and NASM to build. `zenavif` is pure Rust; the two alternatives tried or considered (`avif-decode`, and `image`'s `avif-native`) need NASM or a C library installed on every build machine, including CI.
**Consequence:** A clean checkout builds with only Rust and Node installed. `zenavif` is a young crate (0.1.x); if it misreads real-world AVIF files, the fallback is `avif-decode` plus a NASM install.

## ADR-009: Network rules

**Decision:** Only `http` and `https`. Pages are capped at 10 MB and images at 100 MB. An address the user types may be local (a NAS, a dev server). An image URL found in a public page may not point at this PC or the local network, and a public site may not redirect to a local address.
**Why:** A web page is untrusted input. Without this, a page could make the app send requests to a router or another device on the home network.
**How:** Two HTTP clients. Anything that starts on the public internet uses a public-only client whose DNS lookup drops local addresses from every answer and whose redirect rule refuses local IP addresses, so the rule holds across redirects and cannot be dodged by a DNS answer that changes between check and connect. A page the user typed that is itself local uses an open client. Images are downloaded only if the current scan returned their address.
**Consequence:** Scanning a page on the local network works, including its local images. System proxies are not used (a proxy would do the DNS lookup instead of the app), so the app does not work on networks that require one.

## ADR-010: Images are held in memory, previews are made in Rust

*Preview format and transfer were updated by ADR-015.*

**Decision:** Each scan downloads its images once into memory (1 GB budget per scan, cleared by the next scan). Rust makes a small PNG preview of each and hands the bytes to the UI.
**Why:** The UI must not touch the network, so it cannot simply show the remote URL. Downloading once means the saved file is exactly the file that was previewed.
**Consequence:** A page with more than 1 GB of images stops loading at the budget with a clear message. Moving originals to temp files is the upgrade if that becomes common.

## ADR-011: Conversion rules

*Which formats are converted was changed by ADR-013. The rest still holds.*

**Decision:** Only WebP and AVIF are converted, to JPG (quality 92) or PNG as the user chooses. Every other format is written byte for byte. For JPG, transparent pixels are blended onto white. The saved extension follows the real file format, not the URL.
**Why:** JPG has no transparency, and re-encoding a JPEG or PNG would lose quality or change the original for no benefit.
**Consequence:** An animated WebP or AVIF is saved as its first frame only. SVG links are skipped at scan time.

## ADR-012: A folder on this PC can be the source

**Decision:** Owner-requested on 2026-12-13: the source is either a web page or a local folder, chosen first; the output folder is chosen second. A folder source lists the image files directly inside it (by file extension, subfolders not searched) and follows the same rules as a page for conversion (ADR-013) and safe names (ADR-003).
**Why:** Converting WebP/AVIF files that are already on disk is the same job as converting ones from a page.
**How:** For a folder, only the previews are kept in memory; each original is read again from disk when it is saved, so the 1 GB budget (ADR-010) does not limit folder size. A file is read only if the current folder scan returned its path. No new dependency.
**Consequence:** If the output folder is the source folder, a converted `a.webp` lands next to it as `a.jpg`, and a selected JPG saved as JPG is copied as `name_2.jpg`. An image file with a wrong or missing extension is not listed. A file changed on disk between preview and save is saved as it is at save time.

## ADR-013: Select by type, and everything selected is saved in the chosen format

**Decision:** Owner-requested on 2026-12-15: images can be picked by file type, and every selected image is converted to the format under "Save as" (JPG or PNG). This replaces the "only WebP and AVIF" rule of ADR-011.
**Exceptions, written byte for byte:** an original already in the chosen format, and an animated GIF (a still would lose the animation).
**How:** Picking a type shows only the picked types and ticks all their images; unpicking unticks them. Types cannot be picked while images are still loading, because late ones would miss the tick. Because camera photos are now re-encoded, a photo's "turn me" tag is applied to the pixels and its RGB colour profile is carried over.
**Consequence:** Saving PNG, GIF, BMP or TIFF as JPG loses some quality and all transparency; choose PNG to avoid that. To get JPG and PNG originals untouched, save each type in its own format. Converted files do not keep other metadata (date taken, camera, location).

## ADR-014: Converted WebP and AVIF originals can go to the Recycle Bin

**Decision:** Owner-requested on 2026-12-15: with a folder source, a checkbox in the save bar moves each WebP or AVIF original to the Recycle Bin once its converted copy is written. Off until ticked, then remembered.
**Why the Recycle Bin:** conversion loses quality, transparency (JPG) and metadata, so a mistake must be reversible.
**Kept, with the reason shown:** animated files (only their first frame is converted), and files on a network folder or USB stick. Those have no Recycle Bin, and Windows erases files there for good without an error, so the app checks the drive type first. JPG, PNG and other originals are never moved.
**How:** `recycle.rs` calls the Windows function directly, which needs no new dependency. It holds the app's only `unsafe` code.
**Consequence:** If the owner has turned the Recycle Bin off for a drive in Windows, files there are erased for good.

## ADR-015: Single-call binary previews, JPEG for opaque thumbnails, Windows-only bundle cleanup

**Decision:** Owner-approved on 2026-12-15: `load_image` returns metadata and preview bytes in one binary `tauri::ipc::Response` frame (removing the separate `thumbnail` command), opaque previews are encoded as JPEG (quality 82) while transparent previews stay PNG, previews are not retained in Rust's `ImageCache`, unused direct dependency `serde_json` is removed from `Cargo.toml`, unused template icons are deleted, and `bundle.targets` is narrowed to `["nsis"]`.
**Why:** Cuts per-image IPC round-trips in half, shrinks photo previews roughly 5–10× and eliminates duplicate preview memory in Rust while keeping transparent icons crisp in light and dark themes; aligns bundled icons and targets with Windows-only ADR-007.
**Consequence:** Only one preview copy lives in the browser as a blob URL (revoked on recycle, reset, and unmount). Folder scans hold negligible RAM in `ImageCache`. `serde_json` remains available transitively via `tauri` if needed later.

## ADR-016: High-resolution URL upgrading and server-side fallback chains

**Decision:** When scanning a web page, `scrape.rs` prefers explicit high-resolution attributes, compares `src` width parameters against `srcset`, expands `{width}` lazy templates, reads `<link rel="preload" as="image">`, and upgrades known resized CDN/CMS URLs (Shopify query params and legacy filename suffixes, WordPress, Wikimedia raster thumbs, Next.js `/_next/image`, Cloudflare `/cdn-cgi/image/`, Wix, Cloudinary, Squarespace, Twitter/X, and generic numeric resize query params) to their full-resolution originals. Each primary URL carries up to 6 fallback URLs (intermediate unwraps and unmodified HTML URLs) inside Rust's `ImageCache`, and `load_image` tries them in order before giving up.
**Why:** Sites such as Shopify often emit `srcset` entries smaller than `src`, crop/resize parameters on every URL, and duplicate `og:image` (`http://`) against `og:image:secure_url` (`https://`). Server-side fallbacks let HiResHoarder try the full original without failing scans when a site restricts unresized URLs or serves a soft-404 HTML page.
**How:** Pure string/URL rules with zero new dependencies. Signed query URLs, non-numeric dimension values, non-image script endpoints, and Wikimedia non-raster thumbs (SVG/PDF/DJVU/video) are left untouched. All fallback fetches still run through `net::Http` with the scan's `allow_private` setting (ADR-009), and only candidates produced by the current scan are permitted. When a fallback succeeds, `ImageInfo.url` stays the primary scan key so UI preview maps and save lookups stay aligned while `file_stem` comes from the fallback URL.
**Consequence:** Scans pull full uncropped originals automatically with no frontend UI changes. Page-wide deduplication collapses `http://` and `https://` copies into one `https://` entry. If an upgraded URL returns 404 or HTML, one extra HTTP request is spent falling back to the original page URL.

## ADR-017: Dragon app icon, one master image for every size

**Decision:** The app icon is a gold dragon curled around a photo on a blue tile. The master is `src-tauri/icons/app-icon.png` (1024 px); the four bundled icon files are generated from it.
**Why:** It replaces the stock Tauri logo and shows the name: a dragon guarding a hoard of images. The blue is the app's accent family. It stays readable at 16 px, so no separate small drawing is needed.
**How:** The art was made with an AI image tool, then cropped to a rounded tile with transparent corners. To regenerate: `npx tauri icon src-tauri/icons/app-icon.png -o <temp folder>`, then copy only `32x32.png`, `128x128.png`, `128x128@2x.png` and `icon.ico` into `src-tauri/icons/`. Without `-o` the command also writes macOS, iOS, Android and Store files this Windows-only app does not use.
**Consequence:** The master is a picture, not vector art, so it cannot be enlarged past 1024 px without losing sharpness.

## ADR-018: Contact-sheet look, with output next to the save button

*Changes the page layout of ADR-012. The order of use (source, then output folder) is the same.*

**Decision:** Owner-requested restyle on 2026-12-22. The numbered panels are gone. The window is a top bar (source), a scrolling middle (images) and a bottom bar (output folder, format, save). The grid shows whole images in rows of equal height. The one accent colour is grease-pencil yellow; every grey is neutral.
**Why:** The old screen gave most of its first view to forms and boxed each image twice. Neutral grey keeps photo colours true. Saving fails without an output folder, so the two controls sit together.
**How:** The grid is CSS only: tiles read their shape from a `data-shape` attribute through typed `attr()`, which keeps the "no inline styles" rule. That needs a Chromium 133 or newer WebView2, which Windows updates by itself. Fonts are Segoe UI Variable and Bahnschrift, both part of Windows, so there is no font file and no new dependency. Previews went from 320 to 480 pixels on the longest side (ADR-010, ADR-015), because tiles are now wider.
**Consequence:** On an older WebView2 every tile falls back to a square. Previews use about twice the memory they did. The dragon icon (ADR-017) keeps its blue tile, although blue is no longer the accent colour.

## ADR-019: The app is open source under AGPL-3.0-only

**Decision:** Owner-approved on 2026-12-22: the repo is public and the whole app is licensed AGPL-3.0-only. There is no second license.
**Why:** `zenavif` and `rav1d-safe`, which read AVIF images, are AGPL-3.0-only or paid commercial, so an app that is shared with them inside must offer its source under the AGPL. MIT for the app's own code was considered. It would be allowed, but the finished app would still be under the AGPL, so it would only confuse people.
**How:** `npm run release` puts `LICENSE.txt` and `THIRD-PARTY-LICENSES.txt` (with the link to this repo) next to the app.
**Consequence:** Every shared installer needs its matching source in this repo. A closed or MIT-only app would first need another AVIF library or a commercial key.
