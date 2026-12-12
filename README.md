# HiResHoard

Personal desktop image manager. Tauri v2 (React + TypeScript frontend, Rust backend).

Status: workshop starter kit. No features yet.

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
