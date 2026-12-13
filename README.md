# HiResHoard

Personal desktop image manager. Tauri v2 (React + TypeScript frontend, Rust backend).

What it does:

1. Choose an output folder.
2. Paste a web page address and scan it. The app lists every image it finds, largest first, as a grid or a list.
3. Tick the ones you want and save. WebP and AVIF are converted to JPG or PNG; everything else is saved untouched. Existing files are never overwritten (`photo.jpg`, `photo_2.jpg`, ...).

Pages that build their images with JavaScript after loading will show few or no results.

## Run it

```
npm install
npm run tauri dev
```

## Check it

```
npm run lint
npm test
npm run build
cd src-tauri
cargo fmt --check
cargo clippy -- -D warnings
cargo test
```

Project rules live in `CLAUDE.md`, the visual contract in `DESIGN.md`, decisions in `DECISIONS.md`, and what has actually been tested in `VERIFY.md`.
