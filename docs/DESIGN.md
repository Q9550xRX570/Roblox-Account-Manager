# Design of the interface

The user chooses in Settings > General, without a restart. `style().modern` tells which one is shown.

| | Classic | Modern |
| --- | --- | --- |
| Look | Square, title bar, list with its actions beside it | Round panels, cards, a bar that starts accounts |
| Smallest window | 760 x 520 | 900 x 560 |
| First size | 860 x 580 | 1000 x 620 |
| Setting with the size | `main_window_size` | `modern_window_size` |

The layout of Modern follows a music player, Mochy: a menu at the left, contents as cards, a bar at the bottom that
"plays" the selection. Only the idea of the layout is used. Do not take its code, name or pictures.

## One code path where possible

- `framed` and buttons take their corners from `Style::corner(height)`: 0 in Classic, 28 % of the height and at most 10
  in Modern. Fields, lists and dialogs therefore need no code of their own.
- `src/ui/pages/form.rs` places settings. Below each other in Classic, every section as a card in Modern, in two columns
  from 560 points on. A new setting needs no code for the interfaces.
- Where the arrangement is really different, the page has its own function for Modern, `cards` on most pages, and
  `show` begins with the choice. Both use the same state and the same actions.

## Modern

```text
+----------+-------------------------------+
| menu     | name of the page        [- x] |   panels: radius 12, gaps 8
| 204 / 56 | explanation or tabs           |   menu: 204, only icons 56
|          | cards                         |   bar: 68 high
+----------+-------------------------------+
| selected accounts   game   server   Join |
+------------------------------------------+
```

- Name of the page bold 23, names of accounts semibold 13, settings 12, explanations 11, names of sections bold 9 in
  spaced capitals.
- Cards: radius 12, gaps 10, controls 16 from the side and 12 from the top. Account cards in lists are 58 high with a
  gap of 8 and an avatar of 38.
- Yes and no is a switch at the right end of its row, one of several is a round radio button.
- A state is a colored pill at the right: green works, yellow waits, red is off or has a problem, gray is unimportant.
- Buttons for one account are small icons at the right end of its card and have a tooltip. The menu of the right mouse
  button keeps everything.
- An empty list says what belongs there and how to add it.
- Pages can be opened in their own window (at least 480 x 360). There they have the frame of Windows.

Dialogs, the password window and Setup:

- Small windows have no frame of Windows: one panel with radius 12, a head of 58 with the title in bold and ×, 24 from
  the sides, a foot of 72 with buttons of 34. The head moves the window, Escape closes it.
- The main button is in the accent color at the right end, the others are gray at its left, and a dangerous one is red.
  Buttons that do not close the window (copy, details) are at the left end.
- Enter presses the main button. It is off until everything it needs is there.
- Accounts, groups and servers to choose from are cards, never plain lists.
- At the first start both interfaces are shown with a picture from `assets/interface`. `tools/previews.sh` makes them,
  run it again when the account page of an interface has changed.

Parts, all in `src/ui/pages/modern.rs`: `about` (line below the name, returns the room for the contents), `show_form`
(cards with settings, scrolls), `FromRight` (buttons from the right end, `head` leaves room for the window buttons),
`card`, `state`, `empty`, `AccountCard`, `account_line` (a card to choose an account). Dialogs use `frame`, `body` and
`foot` from `src/ui/dialogs/modern.rs`. The frame is `src/ui/main_window/modern.rs`, the account cards and the bar are
`src/ui/pages/accounts/modern.rs`.

## Colors

- Themes belong to both interfaces. A theme has 9 base colors, the others are made from them (`src/theme/colors.rs`).
- Paint with the fields of `style()`, never with fixed colors. Red, green and orange are there as well.
- With a picture or video behind the interface the surfaces let it through. Menus, lists and tooltips use the `solid_`
  colors.

## Words

- English in the code and Turkish in `core/turkish.txt`, short, without technical terms. Buttons say what they do: "Download Handle64".
- An explanation says what it is good for, a tooltip has the details.

## Before a change is finished

Look at it in both interfaces, in the smallest window, in its own window, with long names, with an empty list and with
another accent color. `tools/pictures.sh` takes most of these; add new pictures to `examples/screens.rs`.
