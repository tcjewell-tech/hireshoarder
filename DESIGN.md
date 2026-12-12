# HiResHoard visual contract (Tier 1 utility)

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
| `--color-accent`, `--color-accent-hover` | Primary action, selection |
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

## Not decided yet

Grid/list layout, thumbnails, selection states and empty states are designed with their P0 features.
