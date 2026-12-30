# The window

For `apps/gui`. The [rules](../../AGENTS.md#rules-for-the-window) come first.

## Dialogs, focus and keys

- While a page is open, `dispatch_action` does not reach the window behind it, and says nothing. That also holds for the buttons of messages. Close the page first and send the action in `defer`, as `build_button` in `apps/gui/src/pages.rs` does, or listen for the whole program, as `init` in `apps/gui/src/windows.rs` does.
- In a dialog, Enter belongs to the button that has the focus, and without a choice of ours that is the first one. In the question about unsaved changes, that button loses them. So a dialog with buttons of its own gives the focus to the main one, as `ask` in `apps/gui/src/question.rs` does.
- An area with `overflow_y_scroll` alone does not scroll to what the Tab key reaches, and the focus is then nowhere to be seen. Use `scrolls` in `apps/gui/src/pages.rs`, as `Page` does.
- The bar of tabs of the component library remembers which one has the focus by its place, not its name. If a tab before it disappears, the next key changes to another. See `Tabs` in `apps/gui/src/debug/bottom.rs`.
- The help of the editor under the pointer lies above dialogs, also if its answer comes late. `Opened` in `apps/gui/src/pages.rs` closes it.
- Outside of macOS, the component library binds Ctrl-C to copying in the whole window, not only in its text fields. The terminal never got it. What needs such a key itself lists it in `free_keys_for_the_terminal` of `apps/gui/src/main.rs`.
- A message that is pushed while the window is still being made ends the program: `push_notification` needs the finished window. Push it from a task, as `start` in `apps/gui/src/updating.rs` does.

## Pictures and drawing

- An icon that is not listed in `icon_assets!` of `apps/gui/src/assets.rs` stays invisible, without a word.
- GPUI draws an SVG with twice the size that stands in the file, however small it is shown. The graphics of a Raspberry Pi 4 take at most 4096, and above that nothing appears, without an error in the window. The logo was 3378 wide, and also took 48 MB. Give each SVG for `img` a `width` and `height`.
- An animation of the component library draws the whole window with each picture of the screen, and kept 90% of a core busy while an SDK was installed. What turns for minutes draws itself again with a timer, as `hourglass` in `apps/gui/src/busy.rs` does.

## Start and end of a window

- At startup GPUI may have no event to flush a deferred action. Open the first window directly. The update check can hide this problem, so try a build with `--features measure` and `BLINKWRIGHT_MEASURE` set. Set `BLINKWRIGHT_TOOL_VERSIONS` to `end` or `packages` to see the offline controls in both themes.
- While the program starts, in `application.run`, nothing runs what is given to `cx.defer` until something else changes. A folder dropped on the icon of an app that is not running arrives even before the first window. `Windows` in `apps/gui/src/windows.rs` keeps it in `waiting`.
- The text of an `Editor` of the component library keeps the function that makes its menu. With a strong handle of the editor in it, both hold each other, and a closed window stays in memory with its clangd. `a_closed_window_leaves_nothing` in `apps/gui/src/windows_tests.rs` finds such circles: add a new page there. `GPUI_LEAK_DETECTION=1 LEAK_BACKTRACE=1` tells how many handles are left.
- On Linux, clangd stayed after its window was closed if somebody had clicked into the text before, as if the system's side of the window still held that text. The test platform does not show it. So what must end with a window is ended by `window_may_close` in `apps/gui/src/workbench.rs`, as clangd is by `Assistant::end`.

## The title bar of Windows

- On Windows, the title bar is a place that moves the window. If nobody stops the press of the mouse there, Windows keeps the release, and `on_click` never runs. Menus and tabs stop it, a `Button` does not. Put each control into `in_title_bar` of `apps/gui/src/layout.rs`, and try it with a real mouse: a test that calls `on_click` or the function behind it does not show the problem.
- Behind a dialog, the whole window moves it on Windows, and Windows asks where the pointer was last. A program that jumps to a button and presses at once, without moving the pointer there, loses its first click. A hand does not. Let such a program click on plain text of the dialog first.

## Tests of the window

- Tests of the window need `cx.executor().allow_parking()`. Keys with `secondary-` crash, so use `main_key!`.
- In files that import `gpui_kit::*`, tests with `use super::*` fail with "recursion limit reached". Name what the test needs.
- `run_until_parked` does not wait for the engine, which answers from a thread of its own. A test that uses a page right after it opened passes on a fast computer and fails on a slow one. Use `wait` with something like `is_ready` first.
- Tests of the window that let the emulated chip run must not use `run_until_parked`, `simulate_input` or `advance_clock`. Samples can arrive faster than a slow computer draws them, and it never returns. Use `settle` and `press`.
- In a test, the Tab key finds a list of `base::Tabs` only after `simulate_next_frame`, and a control reacts to Enter only when the key is released. See `type_keys` in `apps/gui/src/workbench_tests.rs`.
- The test platform of GPUI does not bring a new window to the front, only `activate_window` does.
- A hidden dialog still has its `debug_bounds`, only its content has none. Tests that look whether a dialog is seen ask for something inside it.
- `InputState::set_value` tells nobody that the text changed. Tests that search type the text with `simulate_input`.
- After a key was pressed, GPUI gives dropped files to nobody until the pointer moves in the window. A test that types first must move the pointer, or the drop never arrives and the test may still pass.
- The comparison of the component library folds what has not changed. A test that scrolls it needs many changes, not a long file.
