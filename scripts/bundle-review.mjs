#!/usr/bin/env node
// Bundles the repo into one markdown file for an outside reviewer. Zero dependencies.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { basename, extname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const USAGE = `Usage: node scripts/bundle-review.mjs [options]

  --out <file>       Output file (default: review-bundle.md)
  --root <dir>       Folder to bundle (default: current folder)
  --ignore <a,b>     Skip these paths or globs (repeatable)
  --only <a,b>       Include only these paths or globs (repeatable)
  --diff [ref]       Only files changed since <ref> (default: HEAD), plus the diff
  --max-bytes <n>    Truncate each file after n bytes (default: 200000)`;

const LANG = {
  ".rs": "rust", ".ts": "ts", ".tsx": "tsx", ".js": "js", ".mjs": "js", ".cjs": "js",
  ".jsx": "jsx", ".json": "json", ".toml": "toml", ".css": "css", ".html": "html",
  ".md": "markdown", ".yml": "yaml", ".yaml": "yaml", ".svg": "xml", ".sh": "bash",
  ".ps1": "powershell",
};

// Lockfiles and binary formats add noise, not review value.
const SKIP =
  /(^|\/)(package-lock\.json|Cargo\.lock)$|\.(png|jpe?g|gif|webp|avif|bmp|tiff?|heic|ico|icns|woff2?|ttf|pdf|zip|exe|dll)$/i;

const SECRET_PATTERNS = [
  ["AWS access key", /\bAKIA[0-9A-Z]{16}\b/],
  ["GitHub token", /\b(?:gh[pousr]_[A-Za-z0-9]{36,}|github_pat_\w{20,})/],
  ["API key (sk-...)", /\bsk-[A-Za-z0-9_-]{20,}/],
  ["Google API key", /\bAIza[\w-]{35}/],
  ["Slack token", /\bxox[baprs]-[A-Za-z0-9-]{10,}/],
  ["Private key block", /-----BEGIN [A-Z ]*PRIVATE KEY-----/],
  ["Hardcoded credential", /\b(?:api[_-]?key|secret|token|password|passwd)\b\s*[:=]\s*["'][^"'\s]{12,}["']/i],
  ["Email address", /[\w.+-]+@[a-z][\w-]*(?:\.[\w-]+)*\.[a-z]{2,}\b/i],
  ["User profile path", /[A-Za-z]:\\{1,2}Users\\{1,2}[^\\\s"']+|\/(?:home|Users)\/[a-z_][\w.-]*/],
  ["Absolute Windows path", /\b[A-Za-z]:\\{1,2}[\w.-]+\\/],
];

/** Returns one warning per (line, kind). Never echoes the matched value. */
export function scanSecrets(file, text) {
  const warnings = [];
  text.split("\n").forEach((line, i) => {
    for (const [kind, pattern] of SECRET_PATTERNS) {
      if (pattern.test(line)) warnings.push({ file, line: i + 1, kind });
    }
  });
  return warnings;
}

/** A fence longer than any backtick run in the text, and at least 4. */
export function fenceFor(text) {
  let longest = 0;
  for (const [run] of text.matchAll(/`+/g)) {
    if (run.length > longest) longest = run.length;
  }
  return "`".repeat(Math.max(4, longest + 1));
}

export function asciiTree(paths) {
  const root = {};
  for (const p of paths) p.split("/").reduce((node, part) => (node[part] ??= {}), root);
  const lines = [];
  const walk = (node, prefix) => {
    const names = Object.keys(node).sort();
    names.forEach((name, i) => {
      const last = i === names.length - 1;
      lines.push(prefix + (last ? "`-- " : "|-- ") + name);
      walk(node[name], prefix + (last ? "    " : "|   "));
    });
  };
  walk(root, "");
  return lines.join("\n");
}

/** "src" matches the folder or file; "*.md" and "src/**" are globs. */
export function toMatcher(pattern) {
  const pat = pattern.trim().replace(/\\/g, "/").replace(/\/$/, "");
  if (!pat.includes("*")) {
    return (p) => p === pat || p.startsWith(pat + "/") || p.endsWith("/" + pat);
  }
  const source = pat
    .replace(/[.+?^${}()|[\]\\]/g, "\\$&")
    .replace(/\*\*\/?/g, "\0")
    .replace(/\*/g, "[^/]*")
    .replace(/\0/g, ".*");
  // A glob with a slash is anchored at the root; a bare one ("*.md") matches in any folder.
  const re = new RegExp(`${pat.includes("/") ? "^" : "(^|/)"}${source}$`);
  return (p) => re.test(p);
}

function fail(message) {
  console.error(`bundle-review: ${message}\n\n${USAGE}`);
  process.exit(1);
}

function parseArgs(argv) {
  const opts = { out: "review-bundle.md", root: ".", ignore: [], only: [], diff: null, maxBytes: 200_000 };
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = () => {
      const v = argv[++i];
      if (v === undefined || v.startsWith("--")) fail(`${flag} needs a value`);
      return v;
    };
    if (flag === "--out") opts.out = value();
    else if (flag === "--root") opts.root = value();
    else if (flag === "--ignore") opts.ignore.push(...value().split(","));
    else if (flag === "--only") opts.only.push(...value().split(","));
    else if (flag === "--max-bytes") {
      opts.maxBytes = Number(value());
      if (!(opts.maxBytes > 0)) fail("--max-bytes must be a positive number");
    } else if (flag === "--diff") {
      const next = argv[i + 1];
      opts.diff = next && !next.startsWith("-") ? argv[++i] : "HEAD";
    } else if (flag === "--help" || flag === "-h") {
      console.log(USAGE);
      process.exit(0);
    } else fail(`Unknown option: ${flag}`);
  }
  return opts;
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  const root = resolve(opts.root);
  const git = (...args) => {
    try {
      return execFileSync("git", ["-c", "core.quotepath=off", ...args], {
        cwd: root,
        encoding: "utf8",
        maxBuffer: 64 * 1024 * 1024,
        stdio: ["ignore", "pipe", "ignore"],
      }).trimEnd();
    } catch {
      return null;
    }
  };
  const list = (...args) => (git(...args) ?? "").split("\n").filter(Boolean);

  if (git("rev-parse", "--is-inside-work-tree") !== "true") fail(`Not a git repository: ${opts.root}`);

  // Tracked files plus untracked ones that .gitignore does not exclude.
  let files = list("ls-files", "-co", "--exclude-standard");
  let diffText = null;
  if (opts.diff) {
    if (git("rev-parse", "--verify", "--quiet", `${opts.diff}^{commit}`) === null) {
      fail(`Not a valid git ref: ${opts.diff}`);
    }
    const changed = new Set([
      ...list("diff", "--name-only", "--relative", opts.diff, "--"),
      ...list("ls-files", "-o", "--exclude-standard"),
    ]);
    files = files.filter((f) => changed.has(f));
    diffText = git(
      "diff", "--relative", opts.diff, "--", ".",
      ":(exclude,glob)**/package-lock.json", ":(exclude,glob)**/Cargo.lock",
    ) ?? "";
  }

  const outPath = resolve(opts.out);
  const outRel = relative(root, outPath).replace(/\\/g, "/");
  const only = opts.only.map(toMatcher);
  const ignore = opts.ignore.map(toMatcher);
  files = files
    .filter((f) => f !== outRel && !SKIP.test(f))
    .filter((f) => (only.length === 0 || only.some((m) => m(f))) && !ignore.some((m) => m(f)))
    .sort();

  const sections = [];
  const bundled = [];
  const skipped = [];
  const warnings = [];
  for (const file of files) {
    let buf;
    try {
      buf = readFileSync(resolve(root, file));
    } catch {
      skipped.push(`${file} (unreadable or deleted)`);
      continue;
    }
    if (buf.subarray(0, 8000).includes(0)) {
      skipped.push(`${file} (binary)`);
      continue;
    }
    const text = buf.subarray(0, opts.maxBytes).toString("utf8");
    const fence = fenceFor(text);
    const note = buf.length > opts.maxBytes ? `\n> Truncated at ${opts.maxBytes} of ${buf.length} bytes.\n` : "";
    warnings.push(...scanSecrets(file, text));
    bundled.push(file);
    sections.push(
      `### ${file}\n\n${fence}${LANG[extname(file).toLowerCase()] ?? ""}\n${text.replace(/\n?$/, "\n")}${fence}\n${note}`,
    );
  }
  // Removed lines can hold a secret too, so the diff is scanned as well.
  if (diffText) warnings.push(...scanSecrets("(diff)", diffText));

  const head = git("rev-parse", "--short", "HEAD");
  const out = [
    `# Review bundle: ${basename(root)}`,
    "",
    `- Generated: ${new Date().toISOString()}`,
    `- Branch: ${git("branch", "--show-current") || "(detached)"}`,
    `- Commit: ${head ? `${head} ${git("log", "-1", "--format=%s")}` : "(no commits yet)"}`,
    `- Uncommitted changes: ${list("status", "--porcelain").length} file(s)`,
    `- Files bundled: ${bundled.length}${opts.diff ? ` (changed since ${opts.diff})` : ""}`,
    "- Lockfiles and binary files are left out.",
    "",
    "## Secret / PII scan",
    "",
    warnings.length === 0
      ? "No warnings."
      : warnings.map((w) => `- WARNING ${w.file}:${w.line} — ${w.kind}`).join("\n"),
    "",
    "## File tree",
    "",
    "````text",
    asciiTree(bundled),
    "````",
    "",
    ...(skipped.length ? ["Skipped: " + skipped.join(", "), ""] : []),
    "## Files",
    "",
    sections.join("\n"),
  ];
  if (diffText !== null) {
    const diff = diffText.slice(0, opts.maxBytes);
    const fence = fenceFor(diff);
    out.push(`## Diff since ${opts.diff}`, "", `${fence}diff`, diff, fence, "");
    if (diffText.length > opts.maxBytes) out.push(`> Diff truncated at ${opts.maxBytes} characters.`, "");
  }
  out.push(
    "## Review request",
    "",
    "Fill in each section. Cite file and line for every finding.",
    "",
    "### 1. Verdict",
    "_Ship / ship with fixes / do not ship, in one sentence._",
    "",
    "### 2. Correctness bugs",
    "_Wrong results, crashes, data loss. Most severe first._",
    "",
    "### 3. Security and privacy",
    "_Secrets, personal data, unsafe file or network handling._",
    "",
    "### 4. Rule violations",
    "_Against CLAUDE.md and DESIGN.md: I/O outside Rust, raw colors or sizes outside tokens.css, unapproved dependencies._",
    "",
    "### 5. Test gaps",
    "_Risky logic with no test._",
    "",
    "### 6. Needless complexity",
    "_Code that could be deleted or made simpler._",
    "",
    "### 7. Top three fixes",
    "_What to do first, in order._",
    "",
  );

  const body = out.join("\n");
  writeFileSync(outPath, body);
  console.log(`Wrote ${opts.out}: ${bundled.length} files, ${Buffer.byteLength(body)} bytes.`);
  console.log(`Secret/PII warnings: ${warnings.length}`);
  for (const w of warnings) console.warn(`  WARNING ${w.file}:${w.line} — ${w.kind}`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
