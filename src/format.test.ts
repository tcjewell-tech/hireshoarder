import { expect, test } from "vitest";
import { formatBytes, formatDimensions, plural } from "./format";

test("formatBytes picks a readable unit", () => {
  expect(formatBytes(0)).toBe("0 B");
  expect(formatBytes(1023)).toBe("1023 B");
  expect(formatBytes(1024)).toBe("1.0 KB");
  expect(formatBytes(1536)).toBe("1.5 KB");
  expect(formatBytes(5 * 1024 * 1024)).toBe("5.0 MB");
  expect(formatBytes(3 * 1024 ** 4)).toBe("3072.0 GB");
});

test("formatDimensions and plural", () => {
  expect(formatDimensions(1920, 1080)).toBe("1920 × 1080");
  expect(plural(1, "image")).toBe("1 image");
  expect(plural(0, "image")).toBe("0 images");
});
