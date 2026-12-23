# HiResHoarder visual contract (Tier 1 utility)

A photographer's contact sheet: rows of whole images on neutral grey, with a yellow grease-pencil line around the ones you pick. The images are the content; the interface stays out of the way.

Source of truth for values: `src/theme/tokens.css`. This file says how to use them.

## Rules

1. Tokens only. No raw colors or pixel values outside `tokens.css`.
2. Light and dark follow the operating system setting. Every color token carries both values.
3. Greys stay neutral. A tinted window changes how photos look.
4. Yellow means "picked" or "do this next". Nothing else is yellow.
5. Numbers that get compared (dimensions, counts, file sizes) use the `.num` class so digits line up.
6. One primary button per view.
7. Every interactive control shows the focus ring when reached by keyboard.

## Color

| Token | Use |
|---|---|
| `--color-bg` | The area behind the images, text fields |
| `--color-surface` | Top and bottom bars, the chosen option in a switch |
| `--color-raised` | Secondary buttons, switch background, a selected list row |
| `--color-border` | Dividers and outlines |
| `--color-text` | Body text |
| `--color-text-muted` | Secondary text |
| `--color-accent`, `--color-accent-hover`, `--color-accent-active` | Primary button, pencil line, checkboxes, progress. A fill or a thick line, never text |
| `--color-on-accent` | Text on accent |
| `--color-hover` | Hover wash on ghost buttons and list rows |
| `--color-danger` | Errors |
| `--color-focus` | Keyboard focus ring |
| `--color-film`, `--color-frame`, `--color-ink` | The drawn film on the empty screen only |

## Spacing and shape

Spacing uses the 4px scale only: `--space-1` (4), `-2` (8), `-3` (12), `-4` (16), `-6` (24), `-8` (32), `-12` (48). `--space-half` (2) is for insets inside a control.
Every button, field and switch is `--control-height` tall. Corners: `--radius-sm` for controls, `--radius-xs` for a control inside a control. Images keep square corners.

## Type

Both families ship with Windows, so no font files are bundled. `--font-sans` (Segoe UI Variable) for the interface; `--font-figures` (Bahnschrift) for figures and the app name.
Sizes: `--text-xs` (captions), `--text-sm` (table heads), `--text-base` (body), `--text-lg` (app name, empty-screen message).
Weights: `--weight-normal`, `--weight-strong` (primary button only) and `--weight-figures`.
Short labels have no full stop. Messages of a full sentence or more do.

## Buttons and switches

| Class | Use |
|---|---|
| `.btn .btn-primary` | The main action of the view. Grey, not pale yellow, when disabled |
| `.btn .btn-secondary` | Other actions |
| `.btn .btn-ghost` | Low-emphasis actions, toolbars |

A choice between a few options uses the `Segmented` component (Source, View, Save as). Text fields use `.input`.

## Layout

The window is three bands, in the order of use. Only the middle one scrolls.

- **Source (top bar):** app name, a Website / Folder switch, then the address field and "Scan page", or "Choose source folder…" and the chosen path. Switching clears the results. Scan errors show here.
- **Images (middle):** the status line, a toolbar that stays in view, then the grid or list. In a narrow window the toolbar scrolls away with the images.
- **Save (bottom bar):** the output folder and its button, then "Save as" and the save button once there are images. The button names what it will do ("Save 3 images"). With a folder source it also holds the "Move WebP and AVIF originals to Recycle Bin" checkbox. Save results and save errors show here. Moved images leave the list; the result says how many were moved, and why any were kept.

- **Select by type:** one toggle per file type found, with its count. Picking types shows only those and ticks all their images. Disabled until loading is done.
- **Grid:** rows of equal height, at least `--row-height`, filled edge to edge. Each tile takes width in proportion to its image, so nothing is cropped and there are no empty bars. Very wide or tall images are capped (`tileShape` in `format.ts`). Under the image: checkbox and file name on one line, then dimensions and size.
- **List:** a table with Select, Preview (`--thumb-size-sm`), Name, Dimensions, Size, Format.
- **Order:** largest image first, in both views.
- **Selected:** a pencil line around the image in the grid, a yellow edge on the row in the list. The checkbox is the control; colour is never the only signal.
- **File names** in tiles are cut with an ellipsis; the full name shows on hover.
- **Primary button:** "Scan page" (or "Choose source folder…") until images are showing, then the save button. If images are ticked and there is no output folder, "Choose output folder…" is primary.
- **Empty screen:** two strips of film (`ContactSheet`) above the message. The frames are blank after a scan that found nothing.

## States and motion

- Every button has hover, pressed, focus and disabled looks. Disabled is `--disabled-opacity`.
- Loading shows a thin progress bar on the edge of the top bar, and a count. Empty results say why and what to try.
- Transitions use `--transition-fast` and only mark a state change. The pencil line is wiped in with `--transition-mark`. Both switch off under "reduce motion".
- Text selection and checkboxes use the accent colour.
