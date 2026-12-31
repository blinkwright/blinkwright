# Guide for contributors and AI assistants

Blinkwright is an open-source IDE for microcontroller firmware, written in Rust. Read this page first, then [docs/status.md](docs/status.md), which tells where the work stands and what comes next.

## Where to find what

| Question | Place |
| --- | --- |
| What is done, what comes next, known problems | [docs/status.md](docs/status.md) |
| How it is built, where new code belongs | [docs/architecture.md](docs/architecture.md) |
| Why something is as it is | [docs/decisions.md](docs/decisions.md) |
| How version control works | [docs/git.md](docs/git.md) |
| Every function and its state | `features.toml`, shown in [docs/features.md](docs/features.md) |
| What was tested on real boards | `hardware.toml`, shown in [docs/hardware.md](docs/hardware.md) |
| How a release is made | [docs/release.md](docs/release.md) |
| How to use it: window, commands, project file, MCP tools | [docs/commands.md](docs/commands.md) |
| What assistants of our users read | [skills/blinkwright](skills/blinkwright/SKILL.md), and `crates/assistants/guides` |
| What other tools do, and sources | [docs/research.md](docs/research.md) |
| How to take pictures of the window | [docs/pictures.md](docs/pictures.md) |
| Traps that cost time once, by topic | [below](#before-you-begin) |
| Programs to test with | [firmware](firmware/README.md), and `projects.toml` for those of others |

## Goals

- Fast, simple and clear. It is not a copy of VS Code, and it has full debugging like IAR, Keil and STM32CubeIDE.
- Official software of the vendors first, and as few other projects as possible. probe-rs is not used.
- macOS, Windows and Linux. Every function works in the window, on the command line and over MCP.
- Everything in the repository is in English.

## Commands

```bash
cargo run --release -p gui -- firmware/demo     # the window
cargo build --release -p cli                    # target/release/blinkwright
cargo xtask app                                 # local macOS development app with icon
cargo xtask package                             # package of this system in target/package, see decisions 27 and 29
cargo xtask check                               # before every commit
cargo xtask features                            # after a change of features.toml
cargo xtask hardware                            # after a change of hardware.toml
cargo xtask boards                              # compares the lists of boards, and of the versions of ST's drivers, with their makers
cargo xtask versions                            # compares the versions of others that were tried with the newest ones
cargo xtask projects                            # opens and builds real projects from GitHub, see projects.toml
cargo xtask clean                               # when target/debug takes too much space
blinkwright -C firmware/boards/f446re test-board   # tests a real board
```

`cargo xtask check` runs the format, clippy, all tests, and compiles for Windows and Linux. Tests with the emulated chip are skipped without QEMU.

- An engine keeps running after its window or command ends. Stop the old one after a new build, or it still answers: `pkill -f "blinkwright engine"` and `pkill -f "blinkwright-gui engine"`.
- `blinkwright run --wait` waits forever if the program never stops. Scripts need `--seconds`.
- The window cannot be compiled for Windows or Linux from a Mac.
- Some tests are skipped until something is there, once on each system: `blinkwright install llvm` for those with Arm's LLVM compiler, `blinkwright -C firmware/zephyr build` for the options and devices of Zephyr, and `blinkwright tests run` for the one with Twister.
- Push to a branch `check/...`. GitHub tests it on all systems, and then it comes to `main` by itself, see [decision 30](docs/decisions.md#30-what-comes-to-main-has-passed-on-all-systems). GitHub does not count a check that was started by hand, and maintainers get past the rule of `main` with only a remark in the output of `git push`.

## Before you begin

Chips, probes and the programs of others do things that nobody expects. Each page has what cost time once, and where the code takes care of it. Read the one of your topic first:

| You work on | Read |
| --- | --- |
| An STM32, option bytes, the ST-LINK | [stm32.md](docs/lessons/stm32.md) |
| The J-Link | [jlink.md](docs/lessons/jlink.md) |
| A chip of Nordic, a Raspberry Pi Pico | [nordic-and-rp2040.md](docs/lessons/nordic-and-rp2040.md) |
| An ESP32, OpenOCD | [esp32.md](docs/lessons/esp32.md) |
| Steps, breakpoints, SWO, the emulated chip | [cortex-m-and-qemu.md](docs/lessons/cortex-m-and-qemu.md) |
| `apps/gui` and its tests | [window.md](docs/lessons/window.md) |
| Files, programs and shells on Windows, macOS or Linux | [systems.md](docs/lessons/systems.md) |
| Building, Zephyr, compilers, installing them | [builds.md](docs/lessons/builds.md) |
| STM32CubeMX | [cubemx.md](docs/lessons/cubemx.md) |
| Serial ports, Bluetooth, updates of devices | [serial-and-updates.md](docs/lessons/serial-and-updates.md) |

Before you try things on a chip, read its reference manual and its errata sheet. The manuals of Arm tell what depends on the core, also for the cores that you have no board of. Their websites let `curl` load them, and `pdftotext` makes them searchable. What they call IMPLEMENTATION DEFINED must be read back from the chip. Then let the chip confirm what they say, with a reset before each try: what ran before changes the result.

## One theme at a time

- A branch has one theme, which can be said in one sentence. What you find on the way goes into a list and not into the branch: `work` in `features.toml`, or *Known problems* in `docs/status.md`.
- A theme is finished when it passes on all three systems, a driver that it touched was tried again on a board with that code, and the documents are true. The next theme begins only then.

## Rules for the code

- The engine owns the chip. The window, the command line and the MCP server only send requests and follow events. Replies and events can arrive in either order.
- A new request goes into `requests!` in `crates/api`, and gets its line in the table of `crates/engine/src/worker/answer.rs`. What it does is a function in the file of its topic beside it. Raise the number in `VERSION` of `crates/api` when the protocol changes.
- Code for one vendor stays in its `probe-*` crate. `crates/probe` has what all share.
- Short functions, clear names, few comments that say why. No warnings. `unsafe` only for vendor libraries and where the standard library lacks a system call, with a reason.
- Nothing may be right only because something else takes long enough. Wait for a condition that the chip or the program tells, and take a time only as the limit after which an error is shown. What works on a fast computer must work on a slow one, and on each system.
- Error messages tell the user what to do next.
- A bug gets a test that fails without the fix. If only a real chip shows it, add a check to `apps/cli/src/board_test.rs`, and see it fail there with the old code.
- No code that goes around an error of another program. First find out whether Blinkwright uses it wrongly: read its documentation, and its source if it is open. If the error is its own, prepare a pull request for its repository if it has one, and write it under *Known problems* in `docs/status.md`. Whoever maintains Blinkwright decides whether it is sent. See [decision 57](docs/decisions.md#57-no-code-around-the-errors-of-others).
- A test with a program of others uses the real one. A stand-in that answers what our code expects proves only itself.
- What debugs chips is proven on a real board. Tests with the emulated chip are for what is essential, so do not add one for what a board can show.

## Rules for the window

The interface is what makes Blinkwright better than other IDEs, so clarity comes before everything else.

- Two people use each page. A beginner needs one clear next step, a safe default and no unknown word without an explanation. A professional needs versions, paths and commands one click away, and no step that cannot be skipped. Walk through a new page as both.
- Whatever a project needs, such as a compiler, a package or an SDK, can be installed from the window. Never end with "open a terminal".
- The user must understand a dialog without reading all of it. Ask with `Question` in `apps/gui/src/question.rs`: old and new value large, what is lost in red with an icon, then warnings, then the way back.
- Only one dialog can be seen, also when it asks something. Open each with `open` or `open_alert` of `apps/gui/src/pages.rs`: a dialog above another takes its place and has a Back button. Clippy refuses any other way.
- A new page is made with `Page` from the same file: a sentence that tells how things stand, then the content, and the one next step at the bottom right. Paths, versions and technical names go under Details, which stays open for those who opened it. After an action, the page offers what comes next. `images_view.rs` is the example.
- What stands first in a long list is counted from what is installed, never written down by name. See [decision 37](docs/decisions.md#37-the-order-of-boards-is-counted).
- A field or a switch needs a contrast of 3 to its background, and text 4.5. Colours come only from `theme.json`, and a state is never told by its colour alone.
- A headline says enough to decide, and one short sentence below it explains. Never write a paragraph of equal grey text.
- Warnings and errors use `note` or `notice` from the same file, not only coloured text.
- What the user looks for has the strongest contrast. Grey is for names and hints that can be skipped.
- A button says what it does. It is red only if something is lost, and then Enter does not choose it.
- The colour of the main button belongs to the next step, and there is one at most. `Close`, `Cancel` and `Back` never have it.
- A button has no dots at its end. They stay in menus.
- What is going on, such as reading or installing, has the turning hourglass of `apps/gui/src/busy.rs` and no dots: `busy` or `working` for a line, `Page::busy` at the bottom of a page, `Tone::Busy` for a note.
- Only a button of the kinds in `Act` of `pages.rs` has an icon beside its word: add, build, choose a file, install, remove, open a website. A new kind goes there first. What stands in each line, such as `Change size`, has none, except `Remove`.
- Look at a picture in the dark and in the light theme before it is done.

## Rules for the documents

- A function is `done` only with a proof that `features.toml` names: a test that runs by itself, a picture, a script or workflow of GitHub, or a check on a real board. For a board, the newest result of this check in `hardware.toml` must have passed. A test with `#[ignore]` is no proof. What debugs real chips stays `preview` until it was tested on them. It needs both proofs then: a test that runs with each change, and a check on a board.
- Never write that something works on a chip or probe that was not tested.
- Documents are part of the work. A change is finished only when the pages that it touches are true again, in the same commit:

  | What changed | What to update |
  | --- | --- |
  | Anything that users notice, also a corrected error | `CHANGELOG.md` under *Next*, in their words. Add this heading above the newest version if it is missing |
  | A function, or its proof | `features.toml`, then `cargo xtask features` |
  | Work of the roadmap is finished or added | `work` of the step in `features.toml`, then `cargo xtask features` |
  | A test on a real board | `hardware.toml`, then `cargo xtask hardware`, and the boards in `docs/status.md` |
  | A new version of a program of others was tried | `crates/tools/data/tried.txt` |
  | A system was tried, a problem is known or solved, other work comes next | `docs/status.md` |
  | A command, an MCP tool, a setting, or what the user does in the window | `docs/commands.md`, and the guides for assistants in `crates/assistants/guides` if it belongs to one of their tasks |
  | The window looks different from the pictures of the README | The pictures, see `docs/pictures.md` |
  | A crate, a rule between crates, the protocol | `docs/architecture.md` |
  | A choice with a reason, or one that is no longer true | `docs/decisions.md` |
  | How releases are made or signed | `docs/release.md` |
  | Version control | `docs/git.md` |
  | A trap that cost time | The page of its topic in `docs/lessons`: what happens, why, and where the code takes care of it |

- Before a commit, search the documents for the names of what changed, and correct or remove what is no longer true. Also remove "not tried" and "planned" when it was done.
- `README.md` says what Blinkwright is and how to begin. What changes often, such as lists of boards, versions, results and limits, stands only in `docs`, and the README links to it. Change it only if the start, the main functions or a link changes.
- Each fact stands in one place. Other pages link to it.
- `docs/status.md` is for users and stays short. What was changed belongs in the commit message.
- The repository is written for everybody. Leave out names of people, what stands on your desk, business plans and notes about how the work went.
- Do not edit `docs/features.md`, `docs/roadmap.md` and `docs/hardware.md`. They are generated.
