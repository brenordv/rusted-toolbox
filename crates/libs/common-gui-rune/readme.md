# common-gui-rune

The tool-neutral part of the workspace's Rune design system. A Rune tool in this repo builds
its windows from this crate and rune-kit, and keeps only its own sizes and parts in its own
design module. A windowed tool boots logging with `common-cli`'s `gui_boot::boot_gui`.

The rules the design system sets (window shapes, color, type, motion, words, accessibility, how
an app is built and tested, and which parts still live in one app) are in
[DESIGN.md](DESIGN.md). A new GUI starts there.

Modules:

- the crate root: `Ds` (the dark and light kits with the shared overrides: the `Submit` blue,
  light muted text, the accent focus rings), `Surface` and `surface` (the window, content, and
  raised levels in either appearance), `drop_fill` (a drop target's fill while a file drag
  hovers it), `floating_tint` (the fill of a floating pill or bar), `selection_fill` and
  `selected_secondary_text` (a selected list row), and `Theme` (the kits plus the appearance a
  window was told: `kit(cx.system_dark())`, `set(dark)`).
- `tokens`: `rgb`, the palette seeds, the spacing scale (`SPACE_XS` 4 through `SPACE_XXL` 32),
  the radii, the nine type roles, `CONTROL_HEIGHT`, `HAIRLINE`, `FOCUS_RING_WIDTH`,
  `DROP_FILL_ALPHA`, `REVEAL_OFFSET`, and the sizes of a workspace window (its panes, sheets,
  popovers, list rows, tiles, and floating overlays).
- `motion`: the roles `FEEDBACK`, `CONTROL`, `LAYOUT`, and `SURFACE` with the two exits, all
  critically damped. `CONTROL_PAIR` and `SURFACE_PAIR` are for presence transitions.
  `TOAST_PULSE` is the ring of a repeated toast.
- `keys`: `is_chord` (is this key the chord `mod+enter`?), `is_newline` (Return, with or
  without Shift), `area_chord` (which area `mod+1..n` picks, fresh presses only), and
  `type_newline` (Return types a line break into a field) for key handlers.
- `parts`: the shared parts of a form and of a window.
  - Text: `field_label`, `caption`, `issue`, `warning`, `section_header`, `detail_row`, and
    `status_line`. `hairline` is the separator.
  - Fields: `line_field` is a labelled single-line field. `text_editor` is a multi-line editor in
    any type role, and `lines_editor` is one for short lines. `reveal` is the transition that shows
    a field.
  - Buttons: `action_row` is the fixed row under an area, with a hairline, a status, and buttons.
    `form_action_row` is the same row, aligned to a centred form column.
    `choice_switch` is a segmented choice that can be disabled. `KeepsFocus` keeps the focus on a
    button that its own press makes unavailable.
  - Lists: `list_box` is a list in a form, with its empty text. `ListRows` gives it built or virtual
    rows, and `ListHeight` gives its height. `list_height` is the height for a row count.
  - `badge` is a status badge in a fixed-width column, in one of the five `BadgeTone`s.
  - For the parts of a workspace window, see [Workspace windows](#workspace-windows).
- `panes`: `fit` (the widths that the side panes show beside a content area) and `hold_shown`.
- `scroll`: `ScrollMemory`, which keeps the offset of a scroll viewport while the viewport is out of
  the window, and puts it back.
- `metrics`: the words of a stat tile (`count`, `rate`, `last_message`, `elapsed`,
  `short_duration`).
- `text`: `breakable`, which puts a zero-width space between graphemes. A tooltip can then wrap a
  long path or topic.
- `toast`: the toast card, its size, and the height of a stack.
- `notices`: the toast stack and the error details sheet of a workspace window.
- `icons`: the Lucide icons of a workspace window, and `lucide` for a new one.
- `appearance`: `SystemAppearance` reads the system's dark or light setting on Windows, where
  Rune's own theme event does not arrive on Windows 10; `set_appearance` stores what a window
  draws in and says whether it changed.
- `window`: `spawn_window_watch` for an app with one window, the pure `window_failure`
  decision behind it, `run_watched` (run an app under the watch with no Rune flags read from
  the process), and `report_failure` (the one log line for a window that could not be created).

## Rules for consumers

1. A color, size, radius, or spring literal lives in this crate or in the tool's own design
   module, never in a view.
2. Text takes one of the type roles. Prose the user writes or reads is `TYPE_BODY`; a value
   the user copies (an id, a path, a URL, a timestamp, a payload) is `TYPE_MONO`.
3. An animation names a motion role, never a spring of its own.
4. One `Submit` button per surface.

## Status lines

`status_line(k, key, tone, lines, text)` is a caption that reports a status: muted, danger,
or warning; wrapping, or one line cut at its width. It shows the text on one line with control
and bidirectional characters as spaces, cut at 140 characters with "…", so text from outside
the program (a server's error, a file error) is safe to pass in. It is a `status` in a polite
live region named by what shows, and a text that was cut is carried whole as its description.

## Editors

`text_editor` takes an `EditorSpec` whose `font` is the type role; a line of that role is the
unit of `EditorHeight`. `Fill { min_lines }` grows to the space it is given; `Fixed { lines }`
never grows, breaks long lines anywhere, and scrolls only once it holds text. The editor has no
submit: `on_key` sees every key first, so the caller inserts the newline on Return and takes
its own shortcuts.

## Single-line fields

`line_field(k, spec, edit, access, on_key, on_change)` is a label over a single-line field.
`on_key` sees every key before the field does, so a window's shortcuts (`mod+enter`, `mod+1`)
work while the field has focus; the kit's `TextField` has no key hook and swallows them.
`on_change` runs after every edit the field makes. A `LineFieldSpec::issue` shows under the
field as a danger `status_line` keyed `{key}-issue`, and marks the field invalid.

## The window watch

`spawn_window_watch(handle, hooks)` starts one thread that looks at the window four times a
second. It applies `hooks.shown` once when the window is first on screen and
`hooks.appearance` when the system appearance is first read or changes.

When Rune cannot create the first window, the app ends, and `run_watched` returns the error. The
error has the context from the caller, with the reason from Rune as its cause. A missing GPU is not
such an error: the CPU then draws the window.

An app with `keep_running` stays alive without a window. When two seconds pass with an error from
Rune and no window, the watch keeps the reason, asks Rune for an orderly exit, and quits the app. The
run then returns, and `WindowWatch::failure()` gives the reason to `main`. The watch logs nothing.

A normal quit ends the process inside Rune with exit code 0, and no code after the run executes. Call
`rune::orderly_exit` before the run when `main` has work to do after a close. DESIGN.md section 10
says which apps must not do this.

## Workspace windows

A workspace window shows a stream or a large data set. [DESIGN.md](DESIGN.md) section 14 has its
rules. `parts` holds these groups for it:

| Group | Parts |
|---|---|
| Content | `empty_state`, `empty_state_with_note`, `stat_tile`, `live_numbers` |
| Toolbar | `pill_face`, `status_dot`, `warning_count`, `small_icon`, `toolbar_reason` |
| Sheets and popovers | `sheet`, `sheet_footer`, `footer_status`, `popover_body`, `form_popover`, `labeled_switch` |
| Floating overlays | `floating_pill`, `floating_bar` |
| Side pane | `form_pane`, `show_focused_editor` |
| Dense list | `list_row`, and the pieces of a cell: `column_label`, `list_text`, `list_icon`, `list_frame` |
| Inspector and editor | `metadata_card`, `body_text`, `warning_badge`, `body_editor`, `sample_block` |

`form_pane` draws a form over its buttons. A form that does not fit scrolls under a line, and the
buttons stay in view. When the user types in a field or goes to it with Tab, the pane also shows an
issue of four lines or less under the field. Any other form that scrolls gets the same space with
`.scroll_margin(ISSUE_ROOM)`.

Rune scrolls only the nearest scroll area around the focus, and a multi-line editor is its own one.
Call `show_focused_editor` for each editor in a form that scrolls. Give it a layer outside the pane.

`body_editor` takes its key and its label from the caller. The label is the accessible name of
the editor, and the text that the empty editor shows.

`toolbar_reason(k, reason)` draws one muted line while there is a reason, and nothing otherwise.
Give the disabled control the same text as its accessible description.

### Panes

`panes::fit(window, sidebar, inspector)` returns the width that each side pane shows. The panes
give way so that the content area keeps `CONTENT_MIN`: the inspector first, then the sidebar.
Neither pane goes below its own minimum. The stored widths do not change.

### Toasts and error details

An app state holds one `Notices` and implements `NoticeHost`. `NoticeHost::notice` applies a
`NoticeInput` through the transition function of the app.

- `toast` and `toast_titled` show a toast. A repeat of the front toast rings its card. A fourth
  toast removes the oldest one.
- `tick_toasts` runs the clock of the stack. Call it once a second. An info toast closes after six
  ticks, and a danger toast stays.
- `show_details` opens the error details sheet. While a sheet from a toast is open, new toasts
  wait.
- `mark` and `settle` go around each input of the app. `settle` shows the toasts that waited, and
  returns whether a card arrived or rang.
- `toast_stack` and `details_sheet` draw the two parts. `details_button` is the "View details"
  button for text that is cut. Give `toast_stack` the key of the open sheet, and the stack stays
  clear of the footer of that sheet.
- `fan_out_toasts`, `fold_toasts_on_escape`, `keep_toast_focus`, and `return_toast_focus` keep
  the keyboard focus on a card that takes it.

## Test support

The `test-harness` feature adds these modules for tests:

- `test_harness`: headless helpers over Rune's `Runtime`, generic over the state type
  (`runtime_at(state, view, size)`, `runtime_with_keys`, `settle`, `deliver`, `press`,
  `press_key`, `command`, `type_into`, `element`, `rect`, `bottom`, `has_key`, `has_text`,
  `text_visible`, `focused_key`, `focus_is_inside`, `label_of`, `is_disabled`, `a11y_nodes`,
  `a11y_node`, `use_memory_clipboard`, `clipboard_text`, `answer_dialog`, `tooltip_of`,
  `tooltip_over`, `inside`, `inside_window`, `number_color`, `overlap`, `past_the_window`,
  `texts_past_the_right_edge`).
- `test_harness::child`: runs a test program again as a child process and ends it after 120 seconds.
  Use it for code that ends its own process or needs the main thread. The program is a `[[test]]`
  target with `harness = false`.
- `contrast`: WCAG ratio helpers and the `Contract` collector for a contrast-contract test.

A consumer lists the crate again under `[dev-dependencies]` with the feature on, so a plain
`cargo test` compiles the helpers and a release build leaves them out:

```toml
[dependencies]
common-gui-rune = { workspace = true }

[dev-dependencies]
common-gui-rune = { workspace = true, features = ["test-harness"] }
```

The pairs this crate's own tokens produce (text, muted, and accent text, danger and warning
captions, on the three surfaces; the `Submit` label in its four states; the focus rings,
`border_focus` and the checkbox's `border_active`, at 3:1 on the three surfaces; the neutral
and accent badge labels on their fills; text on a popover, on a sheet, on the selection fill,
and on the floating tint; the warning count and badge) are tested here in both appearances. A
tool tests only the pairs its own parts add. A button with a text label needs no 3:1 edge and a
badge's text carries its status, so neither edge is in the contract; a checkbox's or radio's
edge, the only mark of an empty one, is tested by the first tool that shows one.

## Credits

The icons in `assets/icons` are from [Lucide](https://lucide.dev), under the ISC license. Lucide
includes icons from Feather, under the MIT license. `assets/icons/LICENSE` holds both licenses.
