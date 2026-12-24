# memoryd logo

Use `logo.svg` on Paper and `logo-dark.svg` on Ink. Both have transparent backgrounds.
The seven letters are drawn as paths. The top of the final `d` has a small 45° cut
that repeats the angle of the folds.

## Palette

| Name | Hex | Role | WCAG contrast on the specified background |
| --- | --- | --- | --- |
| Pine | `#08665B` | Primary mark | 6.45:1 on Paper |
| Ink | `#162629` | Wordmark and caption | 14.70:1 on Paper |
| Paper | `#F9F8F3` | Light background and reversed wordmark | 14.70:1 on Ink |
| Seafoam | `#80D1BC` | Accent for the mark on dark backgrounds | 8.76:1 on Ink |

Ratios use linearized sRGB relative luminance and the WCAG formula
`(L_lighter + 0.05) / (L_darker + 0.05)`. Keep Pine on light surfaces and Seafoam
on dark ones. For other backgrounds, use `mark-mono.svg` inline and set CSS
`color` to a foreground with at least 4.5:1 contrast. It uses `currentColor`.

## Construction

A single line folds back twice to fit three linked records in one square.
Follow it from the upper-left dot to the lower-right dot to read the time order.

- The 64 × 64 canvas uses a 4-unit grid. The rows sit at y = 12, 32 and 52.
- The path runs through (12, 12), (36, 12), (56, 32), (8, 32), (28, 52)
  and (52, 52). Both diagonals are 45°.
- The stroke is 10 units wide. Round joins give the outside corners a
  5-unit radius. The two endpoint circles have a 9-unit radius.
- `favicon.svg` increases the endpoint radius to 10 units so each dot is
  5 pixels across at 16 px. It switches to Seafoam in dark mode where supported.

## Placement

Use `mark.svg` for the symbol alone. The minimum size is 16 × 16 px.
Prefer `favicon.svg` at 16–32 px. Keep the full logo at least 164 px wide.
For smaller spaces, use the symbol alone.

Leave at least one quarter of the symbol's canvas width clear on every side
of the visible artwork. That is 16 units at the native scale of either logo.
Browser favicon slots can use the full square.

Keep the proportions, spacing and direction intact. Avoid extra nodes, shadows,
outlines and gradients. Do not retype the wordmark or place it over a busy image.

`social.svg` is a 1280 × 640 preview on Paper. Only the caption uses system fonts.

`logo.png` and `logo-dark.png` are for the README. They show the logos at twice
the displayed size of 315 × 58 px, on a transparent background.
