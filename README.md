# HiResHoarder

Personal desktop image manager. Tauri v2 (React + TypeScript frontend, Rust backend).

What it does:

1. Choose a source: paste a web page address and scan it, or choose a folder on this PC. The app lists every image it finds, largest first, as a grid or a list.
2. Choose an output folder.
3. Tick the ones you want, or pick whole file types under "Select by type", and save them as JPG or PNG. Images already in that format, and animated GIFs, are copied untouched. With a folder source, you can also have the WebP and AVIF originals moved to the Recycle Bin once they are converted. Existing files are never overwritten (`photo.jpg`, `photo_2.jpg`, ...).

Pages that build their images with JavaScript after loading will show few or no results.

## Run it

```
npm install
npm run tauri dev
```

## Build an installer to share

```
npm run release
```

This leaves your user folder path out of the app and adds the license texts. The installer is written to `src-tauri/target/release/bundle/nsis/`.

GitHub runs the same command for every version tag (such as `v0.2.0`), or when you select **Run workflow** on the [Installer page](https://github.com/tcjewell-tech/hireshoarder/actions/workflows/installer.yml). Download the installer from the finished run. It is not published by itself.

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

## Code signing policy

Releases are not signed yet. The [code signing policy](CODE_SIGNING.md) lists the team roles, the privacy policy and how to uninstall.

## License

Copyright (C) 2026 tcjewell-tech. HiResHoarder is free software under the [GNU Affero General Public License, version 3](LICENSE) only. It comes with no warranty. If you share a changed version, share its source code under the same license.
