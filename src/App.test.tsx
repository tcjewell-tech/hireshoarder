import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import App from "./App";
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

function scanAnswers(images: ImageInfo[], broken: string[] = []) {
  return {
    scan_page: () => [...images.map((image) => image.url), NOT_AN_IMAGE, ...broken],
    load_image: ({ url }: Record<string, unknown>) => {
      if (url === NOT_AN_IMAGE) return null;
      const image = images.find((candidate) => candidate.url === url);
      if (!image) throw "Could not load: the site answered 404";
      return image;
    },
    thumbnail: () => new ArrayBuffer(8),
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

  expect(screen.getByRole("heading", { level: 1, name: "HiResHoard" })).toBeInTheDocument();
  expect(screen.getByText("No folder chosen yet.")).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Images" })).not.toBeInTheDocument();
});

test("choosing a folder shows it and remembers it", async () => {
  backend({ pick_output_folder: () => "Pictures/Hoard" });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

  expect(await screen.findByText("Pictures/Hoard")).toBeInTheDocument();
  expect(localStorage.getItem("outputFolder")).toBe("Pictures/Hoard");
});

test("cancelling the picker keeps the current folder", async () => {
  localStorage.setItem("outputFolder", "Old/Folder");
  backend({ pick_output_folder: () => null });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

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
  expect(screen.getByText(/0 of 2 images selected · 1 small hidden/)).toBeInTheDocument();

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
  expect(save).toHaveBeenCalledWith({ urls: [BIG.url], folder: "Hoard", convertTo: "jpg" });
  expect(screen.getByRole("checkbox", { name: /big\.jpg/ })).not.toBeChecked();
});

test("the conversion format can be switched to PNG and is remembered", async () => {
  localStorage.setItem("outputFolder", "Hoard");
  const save = vi.fn(() => []);
  backend({ ...scanAnswers([BIG]), save_images: save });
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.change(screen.getByLabelText("Convert WebP and AVIF to"), { target: { value: "png" } });
  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save 1 image" }));

  await vi.waitFor(() =>
    expect(save).toHaveBeenCalledWith({ urls: [BIG.url], folder: "Hoard", convertTo: "png" }),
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

test("saving needs an output folder", async () => {
  backend(scanAnswers([BIG]));
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));

  expect(screen.getByRole("button", { name: "Save 1 image" })).toBeDisabled();
  expect(screen.getByText("Choose an output folder first.")).toBeInTheDocument();
});

test("explains an empty result and a page with only small images", async () => {
  backend(scanAnswers([]));
  render(<App />);
  expect(screen.getByText("Paste the address of a page to list its images.")).toBeInTheDocument();

  scan();
  expect(await screen.findByText(/Found 0 images\. The page may need a login/)).toBeInTheDocument();

  backend(scanAnswers([ICON]));
  scan();
  expect(await screen.findByText(/Every image on this page is small/)).toBeInTheDocument();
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
