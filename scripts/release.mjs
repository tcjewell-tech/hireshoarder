#!/usr/bin/env node
// Builds the installer for sharing: no personal paths in the exe, license texts included. Zero dependencies.
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const LICENSE_FILE = /^(licen[sc]e|copying|notice|unlicense|copyright)/i;
const NOTICES = "THIRD-PARTY-LICENSES.txt";
const SOURCE_URL = "https://github.com/tcjewell-tech/hireshoarder";

/** Returns the needles found in a binary, in any letter case, with either slash, as UTF-8 or UTF-16. */
export function findLeaks(bytes, needles) {
  const normal = (text) => text.replaceAll("\\", "/").toLowerCase();
  // latin1 keeps one character per byte; dropping the NULs turns UTF-16 text into plain text.
  const raw = normal(bytes.toString("latin1"));
  const wide = raw.replaceAll("\0", "");
  return needles.filter((needle) => {
    const wanted = normal(Buffer.from(needle, "utf8").toString("latin1"));
    return raw.includes(wanted) || wide.includes(normal(needle)) || wide.includes(wanted);
  });
}

/** One text block per distinct license text, headed by every package that uses it. */
export function formatNotices(packages) {
  const byText = new Map();
  for (const pkg of packages) {
    const text = pkg.texts.join("\n\n").replaceAll("\r\n", "\n").trim() ||
      `This package ships no license text. License: ${pkg.license}. Authors: ${pkg.authors || "see its source"}.`;
    byText.set(text, [...(byText.get(text) ?? []), pkg]);
  }
  const blocks = [...byText].map(([text, users]) =>
    `${users.map((p) => `${p.name} ${p.version} (${p.license})\n  ${p.url}`).join("\n")}\n\n${text}\n`);
  return `HiResHoarder is free software under the GNU AGPL, version 3. See LICENSE.txt.\nIts source code: ${SOURCE_URL}\n\nIt includes the software listed below.\nThe source code of each package is at its link.\n\n${blocks.join(`\n${"=".repeat(78)}\n\n`)}`;
}

function licenseTexts(dir) {
  return readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENSE_FILE.test(entry.name))
    .map((entry) => readFileSync(join(dir, entry.name), "utf8"));
}

function rustPackages(root) {
  const cargo = (...args) =>
    execFileSync("cargo", args, { cwd: join(root, "src-tauri"), encoding: "utf8", maxBuffer: 1 << 28 });
  const target = execFileSync("rustc", ["--print", "host-tuple"], { encoding: "utf8" }).trim();
  const used = new Set(
    cargo("tree", "--locked", "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}")
      .split("\n").map((line) => line.split(" ").slice(0, 2).join(" ").trim()),
  );
  return JSON.parse(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", target)).packages
    .filter((p) => p.source && used.has(`${p.name} v${p.version}`))
    .map((p) => ({
      name: p.name, version: p.version, license: p.license ?? "see text", authors: p.authors.join(", "),
      url: `https://crates.io/crates/${p.name}/${p.version}`, texts: licenseTexts(dirname(p.manifest_path)),
    }));
}

function npmPackages(root) {
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  return Object.entries(lock.packages)
    .filter(([path, p]) => path && !p.dev && !p.devOptional && !p.optional)
    .map(([path, p]) => {
      const name = path.split("node_modules/").pop();
      return {
        name, version: p.version, license: p.license ?? "see text", authors: "",
        url: `https://www.npmjs.com/package/${name}/v/${p.version}`, texts: licenseTexts(join(root, path)),
      };
    });
}

function main() {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const packages = [...rustPackages(root), ...npmPackages(root)];
  const outDir = join(root, "src-tauri", "target", "notices");
  mkdirSync(outDir, { recursive: true });
  writeFileSync(join(outDir, NOTICES), formatNotices(packages));
  console.log(`License texts: ${packages.length} packages.`);

  const personal = [process.env.CARGO_HOME, homedir(), root].filter(Boolean);
  execFileSync(
    process.execPath,
    [join(root, "node_modules/@tauri-apps/cli/tauri.js"), "build", "--bundles", "nsis", "--config",
      JSON.stringify({ bundle: { resources: { [`target/notices/${NOTICES}`]: NOTICES, "../LICENSE": "LICENSE.txt" } } })],
    {
      cwd: root,
      stdio: "inherit",
      // The compiler writes library source paths into panic messages. Replace the personal part.
      env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: personal.map((p) => `--remap-path-prefix=${p}=src`).join("\x1f") },
    },
  );

  // The installer is compressed, so look in the exe that goes into it.
  const exe = readFileSync(join(root, "src-tauri/target/release/hireshoarder.exe"));
  if (findLeaks(exe, personal).length) {
    console.error("Do not share this build: a personal path is still in the exe.");
    process.exit(1);
  }
  console.log("No personal paths in the exe.");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
