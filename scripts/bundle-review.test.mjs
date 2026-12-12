// @vitest-environment node
import { expect, test } from "vitest";
import { asciiTree, fenceFor, scanSecrets, toMatcher } from "./bundle-review.mjs";

// Fixtures are built by concatenation so this file never contains a secret-shaped string.
const kinds = (text) => scanSecrets("f", text).map((w) => w.kind);

test("scanSecrets flags keys, emails and personal paths", () => {
  expect(kinds("key = " + "AKIA" + "ABCDEFGHIJKLMNOP")).toContain("AWS access key");
  expect(kinds("-----BEGIN RSA " + "PRIVATE KEY-----")).toContain("Private key block");
  expect(kinds("mail someone" + "@" + "example.com")).toContain("Email address");
  expect(kinds("C:" + "\\Users\\" + "someone\\file.txt")).toContain("User profile path");
  expect(kinds("/home" + "/someone/file.txt")).toContain("User profile path");
  expect(scanSecrets("f", "ok\n" + "ghp_" + "a".repeat(36))[0]).toEqual({ file: "f", line: 2, kind: "GitHub token" });
});

test("scanSecrets leaves ordinary code alone", () => {
  expect(kinds('"icons/128x128@2x.png"')).toEqual([]);
  expect(kinds("uses: actions/checkout@v7")).toEqual([]);
  expect(kinds('import { render } from "@testing-library/react";')).toEqual([]);
  expect(kinds("--color-accent: light-dark(#1d5fd1, #7aa7ff);")).toEqual([]);
});

test("fenceFor is longer than any backtick run", () => {
  expect(fenceFor("plain")).toBe("````");
  expect(fenceFor("a ```` b")).toBe("`````");
});

test("toMatcher handles folders, files and globs", () => {
  expect(toMatcher("src")("src/App.tsx")).toBe(true);
  expect(toMatcher("src")("src-tauri/build.rs")).toBe(false);
  expect(toMatcher("*.md")("docs/NOTES.md")).toBe(true);
  expect(toMatcher("src/**")("src/theme/tokens.css")).toBe(true);
  expect(toMatcher("src/**")("src-tauri/src/lib.rs")).toBe(false);
  expect(toMatcher("*.md")("src/App.tsx")).toBe(false);
});

test("asciiTree nests folders", () => {
  expect(asciiTree(["a/b.txt", "c.txt"])).toBe("|-- a\n|   `-- b.txt\n`-- c.txt");
});
