import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import App from "./App";

test("shows the Workshop Ready screen", () => {
  render(<App />);

  expect(
    screen.getByRole("heading", { level: 1, name: "HiResHoard — Workshop Ready" }),
  ).toBeInTheDocument();
  expect(screen.getAllByRole("button")).toHaveLength(3);
});
