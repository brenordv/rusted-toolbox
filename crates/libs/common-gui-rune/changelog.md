# Changelog

## 1.5.0
- The generic design parts of `eh-gui` are here. A workspace window takes them from this crate.
- `tokens`: the sizes of a workspace window, and `EMPTY_STATE_WIDTH`.
- `motion`: `LAYOUT`, `SURFACE`, `SURFACE_EXIT`, `SURFACE_PAIR`, and `TOAST_PULSE`.
- The crate root: `floating_tint`, `selection_fill`, and `selected_secondary_text`. The contrast
  test covers their pairs.
- `parts`: the parts of a workspace window. The readme lists them. `body_editor` takes its label
  from the caller.
- New part `toolbar_reason`: a muted line under the toolbar that says why a toolbar control is
  disabled.
- New modules: `panes`, `metrics`, `toast`, `icons`, and `notices`. `notices` holds the toast stack
  and the error details sheet, and `NoticeHost` connects them to an app state.
- The Lucide icons and their license are in `assets/icons`. `icons::PIN` marks a pinned or a
  retained item.
- `DESIGN.md` has the new section 14, "The workspace window". Section 13 keeps only the
  differences of `eh-gui`.
- New module `text` with `breakable`, moved from seal-gui with its test. It lets a long path or
  topic wrap in a tooltip.
- New module `scroll` with `ScrollMemory`. It keeps the offset of a scroll viewport while the
  viewport is out of the window, and puts it back.
- `tokens`: `COLUMN_TIME` and `COLUMN_ICON` for the columns of a message list, and
  `TOOLTIP_MAX_CHARS` for the tooltip of a cut value.
- `parts`: `column_label`, `list_text`, `list_icon`, and `list_frame`, the pieces of a list cell
  that the caller sizes itself.
- `parts::form_pane` with `FormPaneKeys`: a side pane's form that scrolls over its buttons, which
  stay in view. `tokens::ISSUE_ROOM` is the space that a form keeps under a field for its issue.
- `parts::show_focused_editor`: scrolls the pane around a multi-line editor when Tab moves the focus
  to the editor.
- `test_harness::tooltip_over`: `tooltip_of` for an element that has no key.
- `test_harness`: `past_the_window` names the elements that no scroll can bring into the window.
  `inside` and `inside_window` compare a box with another box and with the window.
- Builds on Rune at `e21fa624` of the fork `brenordv/rune`. `DESIGN.md` gives the facts and the
  source links for that rev.
- `notices::toast_stack` stays usable while a sheet is open, and it blocks while the error details
  are open. Tab and Shift+Tab on a toast move through the controls of the stack.
- `window::run_watched` returns an error when Rune cannot create the window of an app without
  `keep_running`. The error has the context from the caller and the reason from Rune. Before, the
  app quit with exit code 0.
- `window::run_watched` returns the reason when Rune cannot create the window of an app with
  `keep_running`. Before, the process ended with exit code 0, and the reason was lost.
- `test_harness::child`: runs a test program again as a child process, with a limit of 120 seconds.
- Removed: `window::gpu_hint`, `window::GPU_BACKENDS`, and the `hint` field in the log line of
  `window::report_failure`. They said that a window needs a GPU. With this version of Rune, a GPU is
  optional, and the CPU draws the window when there is none.
- `parts::KeepsFocus`: a button keeps the focus when its own press makes it unavailable. The press
  started work, opened a dialog, or left the button with nothing to do. Rune moves the focus of a
  disabled button to a control near it.
- `parts::stat_tile`: a number that is wider than its tile fades out inside the tile, as before.
  `tokens::TILE_FADE` is the width of the fade. The `RollingText` of Rune no longer clips its row.
- New part `form_action_row`: `action_row` with its status and buttons at the edges of a centred form
  column.
- `parts::text_editor` and `parts::list_box` keep the wheel at their end, as before. They set
  `OverscrollBehavior::Contain`, because the default of Rune gives the wheel to the outer viewport.
- `test_harness`: `a11y_json` reads the accessibility tree, and fails when Rune gives none.
  `wheel_past_the_end` turns the wheel past the end of a viewport. `past_the_window` leaves out the
  digit strips of a rolling number.
- The `test-harness` feature turns on `rune/json`. The `demo` feature turns on `rune/devtools` and
  `rune/keys-overlay`, which shows the keys and the taps in a recording.
- `keys::is_submit`: tells a tool that the user pressed Return in a single-line field.
- `notices::toast_stack` takes the key of the open sheet and stands above the footer of that sheet
  when the two would meet. `parts::sheet_footer` and `toast::inset_over_footer` give the place.
- `metrics::count`: a count of a million or more has a short form, such as `395.1M`. `Metric::full`
  keeps the whole number. `parts::stat_tile` gives it as the tooltip and as the accessible name.
- `tokens::COLUMN_PREVIEW_MIN`: the least width of the Preview column of a message list.
- `test_harness`: `overlap` tells if two boxes meet. `texts_past_the_right_edge` names the texts that
  run past the right edge of an element. `number_color` gives the color of a rolling number.
- New dependencies: `chrono` and `unicode-segmentation`.
- Dev-only `demo` feature with `window::run_demo`: runs a tool's demo binary with Rune reading
  its own flags from the command line, the system appearance applied before the first frame,
  and the app's `shown` hook run from `on_ready` (which a headless run reaches with
  `--realtime`). Release builds leave it out.

## 1.4.0
- `parts::list_box` with `ListRows` (built or virtual rows) and `ListHeight` (a row count or
  `Fill` with a minimum), and `parts::list_height`: a list in a form, with its empty text
  centred in a box that keeps its height. Moved from seal-gui, with headless tests for the
  empty box, the minimum, and the named group.
- `parts::badge` and `parts::BadgeTone` (waiting, running, finished, attention, failed): a
  status badge in a fixed-width column. Moved from seal-gui with its contrast test, which
  covers all five tones on the list and on the drop fill; the focus-ring test no longer repeats
  the neutral and accent badge pairs.
- `DESIGN.md` section 7 lists both among the shared parts.

## 1.3.0
- `drop_fill(k)`: a drop target's fill while a file drag hovers it, the accent at
  `tokens::DROP_FILL_ALPHA` (0.12). The kit's selection fill (alpha 0.3) drops muted, danger,
  and warning captions to about 3.2:1; on this fill the worst is 4.7:1 over Content, and the
  contrast test covers those captions and the accent edge around the box.
- `test_harness::tooltip_of(rt, key)`: rests the pointer on an element past the hover delay and
  returns the tooltip it shows, text and box.
- `DESIGN.md`: the repo's GUI design system, the rules every windowed tool follows, with a
  table of the parts that still live in one app. The readme and CONTRIBUTING.md link it.

## 1.2.1
- `parts::action_row` holds the status in a row, so a status element that grows (eh-gui's Send
  status) keeps its height and sits centred on the buttons; in a column it collapsed to no
  height and hung below the row's centre.

## 1.2.0
- `Theme`: the two kits and the appearance a window watch read, with `kit(system_dark)`,
  `dark(system_dark)` (the read value wins once there is one), and `set(dark)`, which says
  whether it changed. It replaces the `Ds` plus `system_dark` pair each window held.
- New parts: `action_row` (a hairline over a fixed row with the status leading and the buttons
  trailing), `choice_switch` (a segmented choice with its accessible name, picking by index,
  every segment disabled when it is), and, moved from eh-gui, `reveal` and `section_header`.
- `keys::area_chord(count, key, tx)`: the area `mod+1` to `mod+<count>` picks, on a fresh press
  only. `keys::type_newline(edit, key)`: Return types a line break at the caret.
- `motion::CONTROL_PAIR` and, moved from eh-gui, `tokens::REVEAL_OFFSET`.
- `window::run_watched(app, hooks, context)` runs an app under the window watch with no Rune
  flags read from the process; `window::report_failure(tool, reason)` writes the one log line
  for a window that could not be created.
- `test_harness` gains `runtime_with_keys`, `deliver`, `type_into` (press, check focus, select
  all, paste), `focus_is_inside`, `bottom`, `is_disabled`, `use_memory_clipboard`,
  `clipboard_text`, and `answer_dialog`.
- `Ds` draws the kit's `border_active` (the checkbox focus ring, a progress fill) in the accent,
  which clears 3:1 on every surface where the kit's lifted neutral did not, and light muted text
  is `#6B6B70` (was `#6E6E73`) so a neutral badge's label clears 4.5:1 on its fill. The contrast
  test covers the focus rings and the neutral and accent badge labels.

## 1.1.0
- New part `parts::line_field` with `LineFieldSpec`: a label over a single-line field whose
  `on_key` runs before the field's own keys (the kit's `TextField` has no key hook, so a
  focused one swallows a window's shortcuts), with an `on_change` hook and the field's issue
  under it as a danger status keyed `{key}-issue`.
- `appearance::set_appearance(current, dark)`: stores the appearance a window draws in and
  says whether it changed, for a window watch's `appearance` hook.
- `window::gpu_hint(tool)`: the hint for the log line that reports a window that could not be
  created.
- New module `keys`: `is_chord(text, key, tx)` and `is_newline(key)` (Return, with or without
  Shift), the two checks every tool's key handlers repeated.

## 1.0.0
- Initial release, moved out of `eh-gui` so every Rune tool shares one copy.
- The crate root: `Ds`, `Surface`, `surface`.
- `tokens`: `rgb`, the palette seeds and the `Submit` and light-muted overrides, the spacing
  scale, the radii, the type roles, `CONTROL_HEIGHT`, `HAIRLINE`, `FOCUS_RING_WIDTH`.
- `motion`: `FEEDBACK`, `CONTROL`, `CONTROL_EXIT`.
- `parts`: `field_label`, `caption`, `issue`, `warning`, `hairline`, `detail_row`,
  `EditorHeight`, `EditorSpec`, `lines_editor`, and `text_editor` (eh-gui's private
  `mono_editor`, now taking its type role from `EditorSpec::font`).
- New part `status_line`: a status caption in a muted, danger, or warning tone, wrapping or on
  one line, cut at 140 characters with the whole text as its accessible description.
- `appearance`: `SystemAppearance`, `AppearanceWatch`, `is_light`.
- `window`: `spawn_window_watch`, `WindowWatch`, `WatchHooks`, the pure `window_failure`, and
  `GPU_BACKENDS`.
- Feature `test-harness`: the headless `test_harness` helpers, generic over the state type,
  and the `contrast` helpers.
