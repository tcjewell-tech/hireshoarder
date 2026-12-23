import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import App, { decodeLoadedImage, deriveImageView } from "./App";
import type { ImageInfo } from "./types";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const BIG: ImageInfo = {
  url: "https://example.com/big.jpg",
  fileStem: "big",
  extension: "jpg",
  width: 4000,
  height: 3000,
  byteLen: 5 * 1024 * 1024,
};
const MEDIUM: ImageInfo = { ...BIG, url: "https://example.com/medium.png", fileStem: "medium", extension: "png", width: 800, height: 600 };
const ICON: ImageInfo = { ...BIG, url: "https://example.com/icon.png", fileStem: "icon", extension: "png", width: 32, height: 32 };

/** Routes each backend command to a canned answer. A thrown value becomes a rejection. */
function backend(answers: Record<string, (args: Record<string, unknown>) => unknown>) {
  invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (!(command in answers)) throw new Error(`unexpected command ${command}`);
    return answers[command](args);
  });
}

const NOT_AN_IMAGE = "https://example.com/wiki/File:page.jpg";
const UTF8_ENCODER = new TextEncoder();

/** Mirrors `encode_loaded_image` in src-tauri/src/images.rs for tests. */
function packLoadedImage(image: ImageInfo, preview = new Uint8Array(8), kind: 0 | 1 = 0): ArrayBuffer {
  const strings = [image.url, image.fileStem, image.extension].map((s) => UTF8_ENCODER.encode(s));
  const total = 17 + strings.reduce((sum, bytes) => sum + 4 + bytes.byteLength, 0) + preview.byteLength;
  const buf = new ArrayBuffer(total);
  const view = new DataView(buf);
  const out = new Uint8Array(buf);
  let offset = 0;
  view.setUint32(offset, image.width, true);
  offset += 4;
  view.setUint32(offset, image.height, true);
  offset += 4;
  view.setBigUint64(offset, BigInt(image.byteLen), true);
  offset += 8;
  view.setUint8(offset, kind);
  offset += 1;
  for (const bytes of strings) {
    view.setUint32(offset, bytes.byteLength, true);
    offset += 4;
    out.set(bytes, offset);
    offset += bytes.byteLength;
  }
  out.set(preview, offset);
  return buf;
}

function scanAnswers(images: ImageInfo[], broken: string[] = []) {
  return {
    scan_page: () => [...images.map((image) => image.url), NOT_AN_IMAGE, ...broken],
    load_image: ({ url }: Record<string, unknown>) => {
      if (url === NOT_AN_IMAGE) return new ArrayBuffer(0);
      const image = images.find((candidate) => candidate.url === url);
      if (!image) throw "Could not load: the site answered 404";
      return packLoadedImage(image);
    },
  };
}

function scan(address = "example.com/gallery") {
  fireEvent.change(screen.getByLabelText("Web page address"), { target: { value: address } });
  fireEvent.click(screen.getByRole("button", { name: "Scan page" }));
}

beforeEach(() => {
  invoke.mockReset();
  localStorage.clear();
  // jsdom has no blob URLs.
  URL.createObjectURL = vi.fn(() => "blob:preview");
  URL.revokeObjectURL = vi.fn();
});

test("starts with no output folder and no images", () => {
  render(<App />);

  expect(screen.getByRole("heading", { level: 1, name: "HiResHoarder" })).toBeInTheDocument();
  expect(screen.getByText("No folder chosen yet")).toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "Images" })).not.toBeInTheDocument();
});

test("goes from source to images to output, top to bottom", async () => {
  backend(scanAnswers([BIG]));
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  expect(screen.getAllByRole("region").map((region) => region.getAttribute("aria-label"))).toEqual([
    "Source",
    "Images",
    "Save",
  ]);
  expect(screen.getByRole("button", { name: "Website" })).toHaveAttribute("aria-pressed", "true");
});

test("a folder on this PC can be the source", async () => {
  const LOCAL: ImageInfo = { ...BIG, url: "Pics/In/cat.webp", fileStem: "cat", extension: "webp" };
  backend({
    pick_folder: () => "Pics/In",
    scan_folder: () => [LOCAL.url],
    load_image: () => packLoadedImage(LOCAL),
  });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Folder" }));
  expect(screen.getByText("Choose a folder to list its images")).toBeInTheDocument();
  expect(screen.queryByLabelText("Web page address")).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Choose source folder…" }));

  expect(await screen.findByText("Found 1 image.")).toBeInTheDocument();
  expect(invoke).toHaveBeenCalledWith("scan_folder", { folder: "Pics/In" });
  expect(screen.getByText("Pics/In")).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: /cat\.webp/ })).toBeInTheDocument();
  // The source folder is not the output folder.
  expect(screen.getByText("No folder chosen yet")).toBeInTheDocument();

  // Switching the source clears the results of the other one.
  fireEvent.click(screen.getByRole("button", { name: "Website" }));
  expect(screen.queryByRole("region", { name: "Images" })).not.toBeInTheDocument();
});

test("an empty source folder says what is listed", async () => {
  backend({ pick_folder: () => "Pics/Empty", scan_folder: () => [] });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Folder" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose source folder…" }));

  expect(await screen.findByText(/Found 0 images\. Only image files directly in the folder/)).toBeInTheDocument();
});

test("choosing a folder shows it and remembers it", async () => {
  backend({ pick_folder: () => "Pictures/Hoard" });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose output folder…" }));

  expect(await screen.findByText("Pictures/Hoard")).toBeInTheDocument();
  expect(localStorage.getItem("outputFolder")).toBe("Pictures/Hoard");
});

test("cancelling the picker keeps the current folder", async () => {
  localStorage.setItem("outputFolder", "Old/Folder");
  backend({ pick_folder: () => null });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose output folder…" }));

  await vi.waitFor(() => expect(invoke).toHaveBeenCalled());
  expect(screen.getByText("Old/Folder")).toBeInTheDocument();
});

test("a scan lists images largest first, hides small ones and counts failures", async () => {
  backend(scanAnswers([ICON, MEDIUM, BIG], ["https://example.com/broken.jpg"]));
  render(<App />);

  scan();

  expect(await screen.findByText("Found 3 images. 1 could not be loaded.")).toBeInTheDocument();
  expect(invoke).toHaveBeenCalledWith("scan_page", { url: "example.com/gallery" });
  const boxes = screen.getAllByRole("checkbox", { name: /\.(jpg|png)/ });
  expect(boxes.map((box) => box.closest("label")?.textContent)).toEqual([
    expect.stringContaining("big.jpg4000 × 3000 · 5.0 MB"),
    expect.stringContaining("medium.png800 × 600"),
  ]);
  expect(screen.getByText(/0 of 2 selected · 1 small hidden/)).toBeInTheDocument();

  fireEvent.click(screen.getByRole("checkbox", { name: "Hide small images" }));
  expect(screen.getByRole("checkbox", { name: /icon\.png/ })).toBeInTheDocument();
});

test("the list view shows the same images in a table", async () => {
  backend(scanAnswers([BIG]));
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("button", { name: "List" }));

  expect(screen.getByRole("button", { name: "List" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("table")).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: "Select big.jpg" })).toBeInTheDocument();
  expect(screen.getByRole("cell", { name: "4000 × 3000" })).toBeInTheDocument();
});

test("saves only the selected images into the chosen folder", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  const save = vi.fn(({ urls }: Record<string, unknown>) =>
    (urls as string[]).map((url) => ({ url, path: "Hoard/big.jpg", error: null })),
  );
  backend({ ...scanAnswers([BIG, MEDIUM]), save_images: save });
  render(<App />);
  scan();
  await screen.findByText("Found 2 images.");

  expect(screen.getByRole("button", { name: "Save selected" })).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  expect(await screen.findByText("Saved 1 file.")).toBeInTheDocument();
  expect(save).toHaveBeenCalledWith({ urls: [BIG.url], folder: "Hoard", convertTo: "jpg", recycleOriginals: false });
  expect(screen.getByRole("checkbox", { name: /big\.jpg/ })).not.toBeChecked();
});

test("the conversion format can be switched to PNG and is remembered", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  const save = vi.fn(() => []);
  backend({ ...scanAnswers([BIG]), save_images: save });
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("button", { name: "PNG" }));
  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  await vi.waitFor(() =>
    expect(save).toHaveBeenCalledWith({ urls: [BIG.url], folder: "Hoard", convertTo: "png", recycleOriginals: false }),
  );
  expect(localStorage.getItem("convertTo")).toBe("png");
});

test("select all, then a partly failed save reports the failure", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  backend({
    ...scanAnswers([BIG, MEDIUM]),
    save_images: () => [
      { url: BIG.url, path: "Hoard/big.jpg", error: null },
      { url: MEDIUM.url, path: null, error: "Could not save: disk full" },
    ],
  });
  render(<App />);
  scan();
  await screen.findByText("Found 2 images.");

  fireEvent.click(screen.getByRole("button", { name: "Select all" }));
  fireEvent.click(screen.getByRole("button", { name: "Save 2 images" }));

  expect(await screen.findByText("Saved 1 file. 1 failed: Could not save: disk full")).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: /medium\.png/ })).toBeChecked();
});

test("picking types shows only those and ticks them all", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  const AVIF: ImageInfo = { ...BIG, url: "https://example.com/a.avif", fileStem: "a", extension: "avif" };
  const save = vi.fn(() => []);
  backend({ ...scanAnswers([BIG, MEDIUM, ICON, AVIF]), save_images: save });
  render(<App />);
  scan();
  await screen.findByText("Found 4 images.");

  // A tick on a type that is then filtered out must not be saved.
  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "AVIF 1" }));
  expect(screen.getByRole("button", { name: "AVIF 1" })).toHaveAttribute("aria-pressed", "true");
  expect(screen.queryByRole("checkbox", { name: /big\.jpg/ })).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Save 1 image" })).toBeEnabled();

  // The small PNG stays hidden and is not counted.
  fireEvent.click(screen.getByRole("button", { name: "PNG 1" }));
  expect(screen.getByText(/2 of 2 selected · 1 small hidden/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Save 2 images" }));
  await vi.waitFor(() =>
    expect(save).toHaveBeenCalledWith({ urls: [AVIF.url, MEDIUM.url], folder: "Hoard", convertTo: "jpg", recycleOriginals: false }),
  );

  // Unpicking unticks that type; with none picked every type is shown again.
  fireEvent.click(await screen.findByRole("button", { name: "AVIF 1" }));
  fireEvent.click(screen.getByRole("button", { name: "PNG 1" }));
  expect(screen.getByRole("checkbox", { name: /a\.avif/ })).not.toBeChecked();
  expect(screen.getByRole("checkbox", { name: /medium\.png/ })).not.toBeChecked();
  expect(screen.getByRole("checkbox", { name: /big\.jpg/ })).toBeChecked();
});

test("types cannot be picked until every image has loaded", async () => {
  let finish = () => {};
  const slow = new Promise<void>((resolve) => (finish = resolve));
  const answers = scanAnswers([BIG, MEDIUM]);
  backend({
    ...answers,
    load_image: async (args) => {
      if (args.url === MEDIUM.url) await slow;
      return answers.load_image(args);
    },
  });
  render(<App />);
  scan();

  expect(await screen.findByRole("button", { name: "JPG 1" })).toBeDisabled();
  finish();
  await screen.findByText("Found 2 images.");
  expect(screen.getByRole("button", { name: "JPG 1" })).toBeEnabled();
});

test("saving needs an output folder", async () => {
  backend(scanAnswers([BIG]));
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));

  expect(screen.getByRole("button", { name: "Save 1 image" })).toBeDisabled();
  expect(screen.getByText("No folder chosen yet")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Choose output folder…" })).toHaveClass("btn-primary");
});

test("explains an empty result and a page with only small images", async () => {
  backend(scanAnswers([]));
  render(<App />);
  expect(screen.getByText("Paste the address of a page to list its images")).toBeInTheDocument();

  scan();
  expect(await screen.findByText(/Found 0 images\. The page may need a login/)).toBeInTheDocument();

  backend(scanAnswers([ICON]));
  scan();
  expect(await screen.findByText(/Only small images here/)).toBeInTheDocument();
});

test("a save that fails outright shows the reason next to the Save button", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  backend({
    ...scanAnswers([BIG]),
    save_images: () => {
      throw "The output folder does not exist: Hoard";
    },
  });
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  expect(await screen.findByText("The output folder does not exist: Hoard")).toBeInTheDocument();
});

test("a failed scan shows the error", async () => {
  backend({
    scan_page: () => {
      throw "Could not load https://example.com/: could not connect";
    },
  });
  render(<App />);

  scan("example.com");

  expect(await screen.findByRole("alert")).toHaveTextContent("could not connect");
});

test("moving originals to the Recycle Bin is opt-in, and moved images leave the list", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  const CAT: ImageInfo = { ...BIG, url: "In/cat.webp", fileStem: "cat", extension: "webp" };
  const DOG: ImageInfo = { ...BIG, url: "In/dog.webp", fileStem: "dog", extension: "webp" };
  const JPG: ImageInfo = { ...BIG, url: "In/plain.jpg", fileStem: "plain" };
  const save = vi.fn(({ urls }: Record<string, unknown>) =>
    (urls as string[]).map((url) => ({
      url,
      path: "Hoard/x.jpg",
      error: null,
      recycled: url === CAT.url,
      kept: url === DOG.url ? "it is animated" : null,
    })),
  );
  backend({
    ...scanAnswers([CAT, DOG, JPG]),
    pick_folder: () => "In",
    scan_folder: () => [CAT.url, DOG.url, JPG.url],
    save_images: save,
  });
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Folder" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose source folder…" }));
  await screen.findByText("Found 3 images.");

  const option = screen.getByRole("checkbox", { name: "Move WebP and AVIF originals to Recycle Bin" });
  expect(option).not.toBeChecked();
  fireEvent.click(option);
  fireEvent.click(screen.getByRole("button", { name: "WEBP 2" }));
  fireEvent.click(screen.getByRole("button", { name: "Save 2 images" }));

  expect(
    await screen.findByText("Saved 2 files. Moved 1 original to the Recycle Bin. Kept 1 original: it is animated."),
  ).toBeInTheDocument();
  expect(save).toHaveBeenCalledWith(expect.objectContaining({ recycleOriginals: true }));
  expect(screen.queryByRole("checkbox", { name: /cat\.webp/ })).not.toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: /dog\.webp/ })).toBeInTheDocument();
  expect(localStorage.getItem("recycleOriginals")).toBe("true");

  // A website has no originals on this PC.
  fireEvent.click(screen.getByRole("button", { name: "Website" }));
  scan();
  await screen.findByText("Found 3 images.");
  expect(screen.queryByRole("checkbox", { name: /Recycle Bin/ })).not.toBeInTheDocument();
});

test("the save result stays readable when every original was moved", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  localStorage.setItem("recycleOriginals", "true");
  const CAT: ImageInfo = { ...BIG, url: "In/cat.webp", fileStem: "cat", extension: "webp" };
  backend({
    ...scanAnswers([CAT]),
    pick_folder: () => "In",
    scan_folder: () => [CAT.url],
    save_images: () => [{ url: CAT.url, path: "Hoard/cat.jpg", error: null, recycled: true, kept: null }],
  });
  render(<App />);
  fireEvent.click(screen.getByRole("button", { name: "Folder" }));
  fireEvent.click(screen.getByRole("button", { name: "Choose source folder…" }));
  await screen.findByText("Found 1 image.");
  fireEvent.click(screen.getByRole("button", { name: "Select all" }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  expect(await screen.findByText("Saved 1 file. Moved 1 original to the Recycle Bin.")).toBeInTheDocument();
  expect(screen.getByText(/No images left to save/)).toBeInTheDocument();
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:preview");
});

test("deriveImageView filters, sorts largest first, counts types and drops disappeared picked types", () => {
  const result = deriveImageView([ICON, MEDIUM, BIG], new Set(["png"]), true);
  expect(result.visible).toEqual([MEDIUM]);
  expect(result.hiddenCount).toBe(1);
  expect(result.types).toEqual([
    { type: "jpg", count: 1, picked: false },
    { type: "png", count: 1, picked: true },
  ]);

  // A picked type that is no longer present falls back to showing all remaining types.
  const fallback = deriveImageView([MEDIUM, BIG], new Set(["webp"]), false);
  expect(fallback.visible).toEqual([BIG, MEDIUM]);
  expect(fallback.hiddenCount).toBe(0);
  expect(fallback.types).toEqual([
    { type: "jpg", count: 1, picked: false },
    { type: "png", count: 1, picked: false },
  ]);
});

test("decodeLoadedImage unpacks JPEG and PNG frames and returns null for empty buffers", () => {
  expect(decodeLoadedImage(new ArrayBuffer(0))).toBeNull();

  const jpeg = decodeLoadedImage(packLoadedImage(BIG, new Uint8Array([1, 2, 3]), 0));
  expect(jpeg?.info).toEqual(BIG);
  expect(jpeg?.preview.type).toBe("image/jpeg");
  expect(jpeg?.preview.size).toBe(3);

  const png = decodeLoadedImage(packLoadedImage(MEDIUM, new Uint8Array([4, 5]), 1));
  expect(png?.info).toEqual(MEDIUM);
  expect(png?.preview.type).toBe("image/png");
  expect(png?.preview.size).toBe(2);
});

test("unmounting revokes preview blob URLs", async () => {
  backend(scanAnswers([BIG]));
  const { unmount } = render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  unmount();
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:preview");
});

test("memory budget error stops loading remaining images and shows the message", async () => {
  const urls = [BIG.url, ...Array.from({ length: 12 }, (_, i) => `https://example.com/over-${i}.jpg`)];
  const loadedUrls: string[] = [];
  backend({
    scan_page: () => urls,
    load_image: ({ url }: Record<string, unknown>) => {
      loadedUrls.push(String(url));
      if (url === BIG.url) return packLoadedImage(BIG);
      throw "Memory limit reached. Save what you need, then scan again.";
    },
  });
  render(<App />);
  scan();

  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Memory limit reached. Save what you need, then scan again.",
  );
  // Already-loaded image stays selectable and type filters re-enable instead of staying stuck loading.
  expect(await screen.findByText("Found 1 image.")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "JPG 1" })).toBeEnabled();
  // Pool stops dispatching once the budget error arrives instead of hammering all remaining URLs.
  expect(loadedUrls.length).toBeLessThan(urls.length);
});

test("picking a type does not secretly select hidden small images", async () => {
  backend(scanAnswers([BIG, MEDIUM, ICON]));
  render(<App />);
  scan();
  await screen.findByText("Found 3 images.");

  fireEvent.click(screen.getByRole("button", { name: "PNG 1" }));
  expect(screen.getByRole("button", { name: "Save 1 image" })).toBeInTheDocument();

  // Unticking "Hide small images" reveals the small PNG unchecked rather than pre-selected.
  fireEvent.click(screen.getByRole("checkbox", { name: "Hide small images" }));
  expect(screen.getByRole("checkbox", { name: /medium\.png/ })).toBeChecked();
  expect(screen.getByRole("checkbox", { name: /icon\.png/ })).not.toBeChecked();
});

test("source switching and scanning are disabled while saving", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  let resolveSave: ((outcomes: unknown[]) => void) | null = null;
  backend({
    ...scanAnswers([BIG]),
    save_images: () =>
      new Promise((resolve) => {
        resolveSave = resolve;
      }),
  });
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  expect(screen.getByRole("button", { name: "Folder" })).toBeDisabled();
  expect(screen.getByRole("button", { name: "Scan page" })).toBeDisabled();

  resolveSave!([{ url: BIG.url, path: "Hoard/big.jpg", error: null, recycled: false, kept: null }]);
  expect(await screen.findByText("Saved 1 file.")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Folder" })).toBeEnabled();
});
