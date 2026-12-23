import { describe, expect, it } from "vitest";
import { findLeaks, formatNotices } from "./release.mjs";

const home = ["X:", "People", "Zoë"].join("\\");

describe("findLeaks", () => {
  it.each([
    ["UTF-8", Buffer.from(`\x01${home}\\.cargo\0`, "utf8")],
    ["UTF-16", Buffer.concat([Buffer.from([1]), Buffer.from(`${home}\\app`, "utf16le")])],
    ["other slashes and case", Buffer.from("x:/people/Zoë/app", "utf8")],
  ])("finds a path stored as %s", (_name, bytes) => {
    expect(findLeaks(bytes, [home])).toEqual([home]);
  });

  it("accepts a binary without the path", () => {
    expect(findLeaks(Buffer.from("src\\.cargo\\registry"), [home])).toEqual([]);
  });
});

describe("formatNotices", () => {
  const pkg = (name, texts) => ({ name, version: "1.0.0", license: "MIT", authors: "A. Writer", url: `https://example.com/${name}`, texts });

  it("prints a shared text once and names every package", () => {
    const out = formatNotices([pkg("one", ["Same text"]), pkg("two", ["Same text\r\n"])]);
    expect(out.match(/Same text/g)).toHaveLength(1);
    expect(out).toContain("one 1.0.0 (MIT)");
    expect(out).toContain("two 1.0.0 (MIT)");
  });

  it("names the license and authors when a package ships no text", () => {
    expect(formatNotices([pkg("bare", [])])).toContain("License: MIT. Authors: A. Writer.");
  });
});
