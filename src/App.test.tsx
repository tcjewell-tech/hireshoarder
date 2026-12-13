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

function scanAnswers(images: ImageInfo[], broken: string[] = []) {
  return {
    scan_page: () => [...images.map((image) => image.url), ...broken],
    load_image: ({ url }: Record<string, unknown>) => {
      const image = images.find((candidate) => candidate.url === url);
      if (!image) throw "Not an image.";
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
  backend({ pick_output_folder: () => "D:\\Pictures\\Hoard" });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

  expect(await screen.findByText("D:\\Pictures\\Hoard")).toBeInTheDocument();
  expect(localStorage.getItem("outputFolder")).toBe("D:\\Pictures\\Hoard");
});

test("cancelling the picker keeps the current folder", async () => {
  localStorage.setItem("outputFolder", "D:\\Old");
  backend({ pick_output_folder: () => null });
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

  await vi.waitFor(() => expect(invoke).toHaveBeenCalled());
  expect(screen.getByText("D:\\Old")).toBeInTheDocument();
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
  localStorage.setItem("outputFolder", "D:\\Hoard");
  const save = vi.fn(({ urls }: Record<string, unknown>) =>
    (urls as string[]).map((url) => ({ url, path: "D:\\Hoard\\big.jpg", error: null })),
  );
  backend({ ...scanAnswers([BIG, MEDIUM]), save_images: save });
  render(<App />);
  scan();
  await screen.findByText("Found 2 images.");

  expect(screen.getByRole("button", { name: "Save selected" })).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));
  fireEvent.click(screen.getByRole("button", { name: "Save selected" }));

  expect(await screen.findByText("Saved 1 file.")).toBeInTheDocument();
  expect(save).toHaveBeenCalledWith({ urls: [BIG.url], folder: "D:\\Hoard" });
  expect(screen.getByRole("checkbox", { name: /big\.jpg/ })).not.toBeChecked();
});

test("select all, then a partly failed save reports the failure", async () => {
  localStorage.setItem("outputFolder", "D:\\Hoard");
  backend({
    ...scanAnswers([BIG, MEDIUM]),
    save_images: () => [
      { url: BIG.url, path: "D:\\Hoard\\big.jpg", error: null },
      { url: MEDIUM.url, path: null, error: "Could not save: disk full" },
    ],
  });
  render(<App />);
  scan();
  await screen.findByText("Found 2 images.");

  fireEvent.click(screen.getByRole("button", { name: "Select all" }));
  fireEvent.click(screen.getByRole("button", { name: "Save selected" }));

  expect(await screen.findByText("Saved 1 file. 1 failed: Could not save: disk full")).toBeInTheDocument();
  expect(screen.getByRole("checkbox", { name: /medium\.png/ })).toBeChecked();
});

test("saving needs an output folder", async () => {
  backend(scanAnswers([BIG]));
  render(<App />);
  scan();
  await screen.findByText("Found 1 image.");

  fireEvent.click(screen.getByRole("checkbox", { name: /big\.jpg/ }));

  expect(screen.getByRole("button", { name: "Save selected" })).toBeDisabled();
  expect(screen.getByText("Choose an output folder first.")).toBeInTheDocument();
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
