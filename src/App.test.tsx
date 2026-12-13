import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import App from "./App";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(() => {
  invoke.mockReset();
  localStorage.clear();
});

test("starts with no output folder", () => {
  render(<App />);

  expect(screen.getByRole("heading", { level: 1, name: "HiResHoard" })).toBeInTheDocument();
  expect(screen.getByText("No folder chosen yet.")).toBeInTheDocument();
});

test("choosing a folder shows it and remembers it", async () => {
  invoke.mockResolvedValue("D:\\Pictures\\Hoard");
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

  expect(await screen.findByText("D:\\Pictures\\Hoard")).toBeInTheDocument();
  expect(invoke).toHaveBeenCalledWith("pick_output_folder");
  expect(localStorage.getItem("outputFolder")).toBe("D:\\Pictures\\Hoard");
});

test("scanning a page reports how many images were found", async () => {
  invoke.mockResolvedValue(["https://example.com/a.jpg", "https://example.com/b.png"]);
  render(<App />);

  fireEvent.change(screen.getByLabelText("Web page address"), {
    target: { value: "example.com/gallery" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Scan page" }));

  expect(await screen.findByRole("status")).toHaveTextContent("Found 2 images.");
  expect(invoke).toHaveBeenCalledWith("scan_page", { url: "example.com/gallery" });
});

test("a failed scan shows the error", async () => {
  invoke.mockRejectedValue("Could not load https://example.com/: could not connect");
  render(<App />);

  fireEvent.change(screen.getByLabelText("Web page address"), { target: { value: "example.com" } });
  fireEvent.click(screen.getByRole("button", { name: "Scan page" }));

  expect(await screen.findByRole("alert")).toHaveTextContent("could not connect");
});

test("cancelling the picker keeps the current folder", async () => {
  localStorage.setItem("outputFolder", "D:\\Old");
  invoke.mockResolvedValue(null);
  render(<App />);

  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));

  await vi.waitFor(() => expect(invoke).toHaveBeenCalled());
  expect(screen.getByText("D:\\Old")).toBeInTheDocument();
});
