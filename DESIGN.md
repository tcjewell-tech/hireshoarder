# HiResHoarder visual contract (Tier 1 utility)

A quiet tool for sorting images. The images are the content; the interface stays out of the way.

Source of truth for values: `src/theme/tokens.css`. This file says how to use them.

## Rules

1. Tokens only. No raw colors or pixel values outside `tokens.css`.
2. Light and dark follow the operating system setting. Every color token carries both values.
3. Numbers that get compared (dimensions, counts, file sizes) use the `.num` class so digits line up.
4. One primary button per view.
5. Every interactive control shows the focus ring when reached by keyboard.

## Color

| Token | Use |
|---|---|
| `--color-bg` | Window background |
| `--color-surface` | Panels, cards, secondary buttons |
| `--color-border` | Dividers and outlines |
| `--color-text` | Body text |
| `--color-text-muted` | Secondary text, disabled text |
| `--color-accent`, `--color-accent-hover`, `--color-accent-active` | Primary action and its hover and pressed states |
| `--color-selected` | Background of a selected tile, row or view button |
| `--color-hover` | Hover wash on ghost buttons |
| `--color-on-accent` | Text on accent |
| `--color-danger` | Errors and destructive actions |
| `--color-focus` | Keyboard focus ring |

## Spacing and shape

Spacing uses the 4px scale only: `--space-1` (4), `-2` (8), `-3` (12), `-4` (16), `-6` (24), `-8` (32), `-12` (48).
Corners: `--radius-sm` for controls, `--radius-md` for panels.

## Type

System font (`--font-sans`); `--font-mono` for paths and filenames.
Sizes: `--text-sm`, `--text-base` (body), `--text-lg` (section heading), `--text-xl` (page heading).
Weights: `--weight-normal` and `--weight-strong` only.

## Buttons

| Class | Use |
|---|---|
| `.btn .btn-primary` | The main action of the view |
| `.btn .btn-secondary` | Other actions |
| `.btn .btn-ghost` | Low-emphasis actions, toolbars |

Text fields and dropdowns use `.input`.

## Layout

One screen, top to bottom in the order of use: 1. Source, 2. Output folder, Images, Save. Width is capped by `--content-width`.

- **Source:** a Website / Folder switch next to the heading. Website shows the address field and "Scan page"; Folder shows "Choose source folder…" and the chosen path. Switching clears the results.
- **Output folder:** one row: heading, path (cut with an ellipsis, full path on hover), button.
- **Select by type:** in the Images toolbar, one toggle per file type found, with its count. Picking types shows only those and ticks all their images. Disabled until loading is done.
- **Save bar:** stuck to the bottom of the window, so saving never needs a scroll past the images. The button names what it will do ("Save 3 images"). With a folder source it also holds the "Move WebP and AVIF originals to Recycle Bin" checkbox. Moved images leave the list; the result says how many were moved, and why any were kept.
- **Messages sit where the action is:** scan errors in the Source panel, save results and save errors in the save bar.

- **Grid:** tiles of `--thumb-size`, as many per row as fit. Each tile shows a checkbox, the preview, the file name in `--font-mono`, then dimensions and size with `.num`.
- **List:** a table with Select, Preview (`--thumb-size-sm`), Name, Dimensions, Size, Format.
- **Order:** largest image first, in both views.
- **Selected:** the tile or row gets the `--color-selected` tint (tiles also an accent border). The checkbox is the control; colour is never the only signal.
- **File names** in tiles are cut at two lines; the full name shows on hover.
- **Primary button:** "Scan page" (or "Choose source folder…") until images are showing, then "Save selected".

## States and motion

- Every button has hover, pressed, focus and disabled looks. Disabled is `--disabled-opacity`.
- Loading shows a thin progress bar and a count. Empty results say why and what to try.
- Transitions use `--transition-fast` and only mark a state change. They switch off under "reduce motion".
- Text selection, the text cursor and checkboxes use the accent colour.
