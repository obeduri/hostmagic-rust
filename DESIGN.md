# HostMagic Design System — "Concrete"

The desktop app (`crates/hostmagic-app`, egui/eframe) uses a single design language called **Concrete**: an architectural, print-inspired, brutalist-leaning UI. Flat surfaces, hard square edges, visible strokes, one loud accent colour, and pixel-display numerals.

The source of truth is [`crates/hostmagic-app/src/theme.rs`](crates/hostmagic-app/src/theme.rs). If this document and the code disagree, the code wins. Update this file whenever you change the theme.

---

## 1. Principles

1. **Square, always.** Every corner radius is `0`: windows, menus, buttons, cards, inputs, progress bars. Don't round anything.
2. **No shadows.** Use strokes, rules, and contrasting surface fills to show depth. `window_shadow` and `popup_shadow` are `Shadow::NONE`.
3. **Ink on paper.** In Light mode the background is a warm off-white "paper" (`#f4f3ee`) with near-black ink. Dark mode flips this to pure black with warm off-white ink. Neutrals are warm-tinted. Never use pure cool greys.
4. **One accent.** Signal Vermilion (`#d93200` light / `#f04b18` dark) marks focus, active state, links, selection, and the brand. Use it sparingly.
5. **Numbers are display type.** Ports, counts, versions, and other numerals use the Jersey 10 pixel font, so the data stands out from the prose.
6. **Information density over decoration.** The UI is a full-width dashboard with a KPI strip and tables divided by thin rules, laid out like a technical drawing.

---

## 2. Colour Tokens

All tokens live in `ConcretePalette` and come from `palette(AppTheme)`.

### Surfaces

| Token           | Light     | Dark      | Usage                                                     |
| --------------- | --------- | --------- | --------------------------------------------------------- |
| `bg`            | `#f4f3ee` | `#000000` | App/panel background (scroll workspace)                   |
| `surface`       | `#ffffff` | `#111110` | Masthead, KPI strip, cards, windows/modals                |
| `surface_alt`   | `#ebe9e1` | `#181816` | Table headers, Linux menubar, code bg, pressed widgets    |
| `surface_hover` | `#e3e0d5` | `#232320` | Hover fill for controls and rows                          |
| `control_bg`    | `#ffffff` | `#161614` | Inputs and secondary buttons                              |

### Ink (text)

| Token           | Light     | Dark      | Usage                           |
| --------------- | --------- | --------- | ------------------------------- |
| `ink`           | `#0a0a0a` | `#f4f3ee` | Primary text, icons             |
| `ink_secondary` | `#454540` | `#c8c6bc` | Supporting text                 |
| `ink_muted`     | `#66665f` | `#98958b` | Captions, column headers, `·` separators |

### Borders

| Token           | Light     | Dark      | Usage                                              |
| --------------- | --------- | --------- | -------------------------------------------------- |
| `border_strong` | `#585852` | `#3a3a35` | Control outlines, window stroke, card frames       |
| `border_rule`   | `#d3d0c5` | `#242421` | Hairline dividers, table rules, non-interactive    |
| `border_hover`  | `#0a0a0a` | `#96938a` | Hovered/open control outline                       |

### Brand & actions

| Token        | Light     | Dark      | Usage                                          |
| ------------ | --------- | --------- | ---------------------------------------------- |
| `accent`     | `#d93200` | `#f04b18` | Links, active stroke, selection, logo          |
| `primary_bg` | `#0a0a0a` | `#f4f3ee` | Primary button fill (inverted ink)             |
| `primary_ink`| `#ffffff` | `#0a0a0a` | Primary button label                           |

Selection uses `accent × 0.28` as the fill with a 1.5px `accent` stroke.

### Status

| Token                   | Light                 | Dark                  | Meaning                    |
| ----------------------- | --------------------- | --------------------- | -------------------------- |
| `live_bg / live_ink / live_border` | `#dcfce7 / #0a4a24 / #0e6b3a` | `#0d2c1b / #6ee79d / #237446` | Running / healthy |
| `stop_bg / stop_ink`    | `#ebe9e1 / #4a4a45`   | `#181816 / #a8a59b`   | Stopped / idle             |
| `warn_bg / warn_ink`    | `#fef3c7 / #78350f`   | `#291f09 / #fcd34d`   | Advisory (e.g. port 80 privilege banner) |
| `danger / danger_bg`    | `#c81e1e / #fee2e2`   | `#f85149 / #2f1010`   | Destructive, errors        |

### Service-kind tags

| Token           | Light                 | Dark                  | Meaning          |
| --------------- | --------------------- | --------------------- | ---------------- |
| `fe_bg / fe_ink`| `#e7efff / #0c3b99`   | `#122038 / #8bb8ff`   | Frontend service |
| `be_bg / be_ink`| `#f3ece6 / #5c2d0c`   | `#291b11 / #f4b07e`   | Backend service  |

### Terminal / logs

| Token     | Light     | Dark      |
| --------- | --------- | --------- |
| `term_bg` | `#0f0f0e` | `#050505` |
| `term_ink`| `#f4f3ee` | `#f4f3ee` |

The log viewer stays dark in both themes. ANSI output is colourised by `ansi.rs`.

### Accent presets

Users can pick a custom accent (`parse_hex_color` accepts `#rgb` / `#rrggbb`). Presets from `preset_swatches()`:

Signal Vermilion `#d93200` · Cobalt Ink `#1442a6` · Forest Signal `#0e6b3a` · Carbon Ink `#0a0a0a` · Signal Ochre `#b45309` · Teal Steel `#0f766e` · Crimson `#c81e1e` · Stone Slate `#4a4a45` · Cerulean `#0284c7` · Marigold `#d97706` · Emerald `#059669` · Sienna `#9a3412`

---

## 3. Typography

| Role      | Font                                   | Helper              | Notes                                   |
| --------- | -------------------------------------- | ------------------- | --------------------------------------- |
| Display   | **Jersey 10** (bundled, Inter fallback) | `display_font(size)` | Titles, headings, numerals, KPI values  |
| Body / UI | **Inter Regular** (bundled)            | `body_font(size)`   | Prose, labels, buttons                  |
| Mono      | Cascadia Mono → Consolas (Win), Menlo (macOS), DejaVu Sans Mono (Linux) | `mono_font(size)` | URLs, commands, logs, technical labels |

Both bundled fonts use the OFL license (see `assets/fonts/`).

### Base text styles

| `TextStyle` | Font / size        |
| ----------- | ------------------ |
| Small       | Inter 11.5         |
| Body        | Inter 13.5         |
| Button      | Inter 12.5         |
| Heading     | Jersey 10 · 22     |
| Monospace   | Mono 12.5          |

### Scale in use

| Size  | Font    | Where                                         |
| ----- | ------- | --------------------------------------------- |
| 29    | Display | Masthead wordmark                             |
| 31    | Display | KPI strip values                              |
| 24    | Display | About dialog title                            |
| 21–22 | Display | Project card titles, modal titles             |
| 17    | Display | Section headings, numeric inputs (ports)      |
| 14.5–16 | Display | Inline numerals in mixed text               |
| 12.5–13.5 | Body | Body copy, buttons, banners               |
| 10.5–11.5 | Body/Mono | Captions, column headers, meta lines, URLs |

### Mixed numeric text

`mixed_numeric_job(text, text_font, num_font, text_color, num_color)` renders digit runs (including `:` and `.` between digits, e.g. `:8080`, `1.2.3`) in the display font and everything else in the body or mono font. Use it whenever a label mixes prose and numbers. A typical pairing is body 11–13 with display 14.5–16.

---

## 4. Spacing & Sizing

| Property               | Value         |
| ---------------------- | ------------- |
| `item_spacing`         | 8 × 8         |
| `button_padding`       | 10 × 5.5      |
| `menu_margin`          | 6             |
| `window_margin`        | 14            |
| `interact_size`        | 36 × 28       |
| Scrollbar              | 6px floating, 3px inner margin, dormant opacity 0.45 |

Layout rhythm:

- **Page gutters:** 20px horizontal, 16px vertical (masthead uses 20 × 8).
- **Between sections:** 16px; 20px bottom padding.
- **Inline control rows:** 6–8px horizontal gap.
- **Icon buttons:** 28 × 28. **Chevron toggles:** 24 × 24. **Card icons:** 30 × 30. **Logo:** 64px.

---

## 5. Strokes

| Context                     | Width | Colour          |
| --------------------------- | ----- | --------------- |
| Window/modal frame          | 2.0   | `border_strong` |
| Non-interactive / rules     | 1.0   | `border_rule`   |
| Inactive control            | 1.5   | `border_strong` |
| Hovered / open control      | 1.5   | `border_hover`  |
| Active (pressed/focused)    | 2.0   | `accent`        |
| Buttons                     | 1.5   | `border_strong` |

Draw horizontal dividers with `draw_horizontal_rule(ui, thickness, color)`.

---

## 6. Layout

```
┌──────────────────────────────────────────────────────────┐
│ [Linux only] In-app menubar          surface_alt, 12×4   │
├──────────────────────────────────────────────────────────┤
│ MASTHEAD  logo · wordmark · gateway status · CTAs        │ surface
│           search/filter · utilities · theme toggle       │
├──────────────────────────────────────────────────────────┤
│ [conditional] Privilege advisory banner                  │ warn_bg
├─────────────┬─────────────┬─────────────┬────────────────┤
│ KPI         │ KPI         │ KPI         │ KPI            │ surface, 4 equal cols
├─────────────┴─────────────┴─────────────┴────────────────┤
│ Scrollable workspace (bg, 20×16 padding)                 │
│   Projects  → project cards → services tables            │
│   Custom routes                                          │
│   External hosts                                         │
└──────────────────────────────────────────────────────────┘
          Modals render on top (render_active_modal)
```

Windows and macOS use the native OS menu bar (muda). Linux and BSD draw an in-app menubar instead.

---

## 7. Components

### Buttons
- **Primary:** fill `primary_bg`, label `primary_ink` 12.5 strong, 1.5 `border_strong` stroke, square corners, pointer cursor. Use one per context.
- **Secondary:** fill `control_bg`, label `ink` 12.5, 1.5 `border_strong` stroke.
- **Icon action button** (28px, glyph inset 6.5px), with three styles:
  - *Primary:* `primary_bg`. On hover it lerps 14% toward `primary_ink` and the border becomes `border_hover`.
  - *Secondary:* `control_bg`, hover `surface_hover` with `border_hover`.
  - *Danger:* `danger_bg` fill with a `danger` border and glyph. On hover the fill becomes `danger × 0.18`.
  - *Disabled:* bg × 0.55, border × 0.45, fg × 0.45.
- Icons are vector-painted in `icons.rs` (`ControlIcon`, `paint_control_icon`). No icon font.

### KPI strip
Four equal columns across the full width. Each has a caption at 10.5 (muted, uppercase-style), a value in display 31, and a mixed-numeric sub-line (body 11 with display 14.5).

### Project card
A square frame on `surface` with a `border_strong` stroke. The header row has a 30px icon, the title in display 21, and status/kind tags. Below that is a meta line at 11.5 (muted, `·`-separated) with the URL as a mono 11.5 `accent` link. Action icon buttons are right-aligned. The card expands to show its services table via the chevron toggle. Running projects auto-expand.

### Services table
Six fixed columns (`service_table_columns`, min width 480). The header row sits on `surface_alt` with 10.5 muted column titles. Rows are separated by `border_rule` hairlines. Long values use `truncate_middle` / `truncate_end`, never wrapping.

### Status pills & tags
Use the status token triplets (`live_*`, `stop_*`, `warn_*`, `danger*`) and the `fe_*` / `be_*` tags. Pills are square, with tinted bg and strong ink. Live pills may add `live_border`.

### Banners
Full-width top panel, padding 20 × 8, `warn_bg` fill, 1px `border_strong` stroke, 12.5 `warn_ink` text, primary CTA right-aligned.

### Modals
Square window with a 2px `border_strong` frame and no shadow. Default widths are 430 (forms/confirm), 470–500 (detail), 600 × 460 (pickers), and 800 × 480 (logs). The title is display 17–24. Form grids use `[14, 8]` spacing. The footer has right-aligned buttons with 8px gaps. Numeric inputs (ports) use display 17.

### Log viewer
`term_bg` / `term_ink` with mono 12 and ANSI colours. It has a 30px header row with a filter and controls.

### Progress bar (updater)
12px tall, square, track and fill drawn with `rect_filled`.

---

## 8. Theming Rules

- Light and Dark are the only themes (`AppTheme`). Apply them with `apply_concrete_theme(ctx, theme)`, which sets visuals for both egui themes plus the style. Install fonts once via `install_concrete_fonts`, which is guarded by a temp id.
- Always read colours from `palette(theme)`. **Never hard-code `Color32` in UI code.**
- If you add a token, add it to both Light and Dark in `ConcretePalette` and list it in this file.
- Check contrast: aim for WCAG AA (4.5:1) between each text token and the background it's paired with, and verify every new pair.

## 9. Do / Don't

| Do                                                   | Don't                                       |
| ---------------------------------------------------- | ------------------------------------------- |
| `CornerRadius::ZERO` everywhere                      | Rounded corners, pills with radius          |
| Strokes and fill contrast for hierarchy              | Drop shadows, gradients, blur               |
| Jersey 10 for numbers and titles                     | Jersey 10 for paragraphs                    |
| Accent for one focal thing per region                | Multiple accent-coloured buttons together   |
| Warm neutrals from the palette                       | Pure cool greys / ad-hoc hex values         |
| Truncate with ellipsis in tables                     | Wrapping table cells                        |
