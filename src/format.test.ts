import { expect, test } from "vitest";
import { formatBytes, formatDimensions, plural, tileShape } from "./format";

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

test("tileShape keeps normal photos exact and caps banners and strips", () => {
  expect(tileShape(3000, 2000)).toBe(1.5);
  expect(tileShape(2000, 3000)).toBeCloseTo(2 / 3);
  expect(tileShape(6000, 500)).toBe(2.5);
  expect(tileShape(100, 2000)).toBe(0.66);
});
