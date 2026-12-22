# Version control with Git

Version control works in the window since 22 December 2026: `crates/git` starts Git, `apps/gui/src/git` shows it. `crates/versions` connects it with the firmware, the command line and assistants. The state of each function is in the step *Version control* of [roadmap.md](roadmap.md).

## What it is for

Firmware developers need Git for the same few things each day: see what changed, commit the right part of it, go back, switch branches, and exchange work with others. These must be quick and must never lose work. Rare operations stay in a terminal, and Blinkwright must notice what happened there.

It should also answer questions that only an IDE for firmware can answer:

- Which commit is the program on this chip, and did it contain changes that were not committed?
- How much flash and RAM did my changes cost, compared with the last commit?
- What did CubeMX change when it generated the project again?

## Decision: the `git` program of the user

| Way | For | Against |
| --- | --- | --- |
| **`git` program** | Same result as in a terminal: hooks, signatures, credentials, SSH, LFS, worktrees, sparse checkouts. Stable formats for programs, such as `status --porcelain=v2 -z` | Must be installed. A process for each question |
| gitoxide (`gix`) | Pure Rust, fast | Its [own list](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md) has push, client hooks, `checkout`, `merge` and `rebase` still open |
| libgit2 | Complete library | C code, and it does not run hooks or use the SSH and credential setup of `git` by itself |

We use the program, for reading and writing, behind one crate. This follows the project's rule to use official software first. A `status` of this repository took 16 ms. If a large repository proves too slow, only reading may move to `gix`, behind the same interface.

If `git` is missing, everything else works and one line says how to install it. On macOS `/usr/bin/git` can be a placeholder that opens an installer, so ask `xcode-select -p` before the first call.

## Safety: opening a folder must run nothing

A repository can name programs in `.git/config`, and ordinary read commands start them. Git's [security page](https://git-scm.com/docs/git#_security) says that configuration and hooks of an unknown `.git` folder are not safe. A clone does not copy them, but an unpacked archive can contain them. We tried it with Git 2.54:

| Command | Programs that ran |
| --- | --- |
| `git status` | `core.fsmonitor` and the hook `post-index-change` |
| The same with `--no-optional-locks -c core.fsmonitor=false -c core.hooksPath=/dev/null` | `filter.<name>.clean`, when a changed file has its old size |
| `git diff` with these options | The filter and `diff.<name>.textconv` |
| `git diff` also with `--no-ext-diff --no-textconv` | The filter |
| `status` with the filter set to nothing | None, but the filters of submodules still ran |
| `status` also with `--ignore-submodules=dirty` | None |
| `cat-file blob`, `ls-files -s`, `log` | None |

So there are two levels, as for the local build hooks:

1. **Not trusted yet.** Only commands that ran nothing above. Names of filters are read with `git config --local --includes --name-only -z --get-regexp` and set to nothing. Changed lines are computed by Blinkwright from `cat-file` and the text in the editor, not by `git diff`. Files with a filter, such as those of LFS, show *not compared*.
2. **Trusted by the user on this computer.** The first action that writes asks once, and names the hooks, filters and helpers that the repository sets up. After that, commands run as in a terminal. The answer is kept outside the repository. If this list changes, it asks again.

A repository created or cloned by Blinkwright starts as trusted. Never add a folder to `safe.directory` for the user: show what Git says about the owner.

The test `reading_a_hostile_repository_starts_nothing` makes a repository whose settings start programs that leave a mark, opens it, and expects no mark. It has run with Git 2.54 only.

## How it works

- A new crate `git` has no user interface: start the program, read its formats, compute changed lines, build patches. The window, the command line and the MCP server call it, like `project`. The engine does not need it.
- Every call has a time limit, a size limit and can be cancelled. `GIT_TERMINAL_PROMPT=0`, no editor, no pager, `LC_ALL=C`. Never decide by the text of a message: use exit codes and formats made for programs.
- Paths are bytes and end with NUL. A path that is not UTF-8 is shown, but never guessed.
- Reading never takes a lock (`--no-optional-locks`), so it cannot disturb a terminal. Writing goes through one queue for each repository. If `index.lock` exists, say so and offer to try again. Never delete it.
- State is read again when a file is saved, when the window gets the focus and after our own commands. While the window is in front, the times of a few files in `.git` are compared every two seconds, which starts no program. Git is asked only if they differ, such as after a commit in a terminal. An old answer never replaces a newer one.
- The folder of the project can be a part of the repository, a worktree or a submodule. Ask `rev-parse` for the folders. `.git` can be a file.

### Changed lines

The bar beside the text compares with the last commit, and so does the tab with the changes. Both then show the same thing as the file tree, whatever is chosen for the next commit. The text of the commit is read once with `cat-file` and compared in memory after a pause in typing, with the unsaved text. Line endings follow the settings of the repository, or a file with other line endings would be marked completely. Large or binary files are not compared.

The bar uses the place of the icons beside a line. The editor component draws one icon for each line, so a breakpoint covers the bar there.

### Choosing a part of a file

Blinkwright computes the text for the next commit, writes it with `hash-object` and names it in the index with `update-index`. A patch for `git apply` could land in the wrong place. If the index has another text than the one on the screen, nothing is written and the user sees the new state.

## What the user sees

- **Title bar:** the branch, how many commits to send and to get, and a mark for a merge or rebase that is not finished. The menu has pull, push, fetch, history, new branches and all branches with their own actions.
- **File tree and tabs:** the name in a colour and a letter after it: green for new, blue for modified, cyan for renamed, red for a conflict. Folders with changes have a dot, ignored files are pale. Never colour alone.
- **Beside the text:** a green or blue bar for new and changed lines, a red corner where lines are missing.
- **Git**, next to Files and Search: the changed files with a checkbox each, the message, and one main button. A tick means *in the next commit*. The button says what it will do, such as *Commit 3 files*. If nothing is ticked, it commits all changes of known files. New files must be ticked, and a line above the button says when some are not.
- **Tabs beside the files**, one of each kind: *Changes* compares side by side, or below each other in a narrow window, and has a checkbox for each change. *History* has the branches, the graph, a search, and the files of each commit. *Conflict* shows both versions with a choice for each place.
- **Dialogs** only for questions: a name, what cannot be undone easily, or two ways to go on.
- **Problems in words:** no name and e-mail yet, no server yet, newer commits on the server, a hook that refused with its output. Each with the next step.

The words are those that other programs use. *Stage* and *stash* are explained with what they do, because beginners do not know them.

### Work is never lost

- Unsaved tabs are saved, or the user is asked, before a commit, a switch or a pull.
- Discarding puts the present file into the trash first. *Undo this change* works in the editor, where it can be undone.
- A switch of branches with changes offers to keep them or to stash them with a clear name. The stash is offered again after coming back.
- Pull only fast-forwards. If both sides have commits, the user chooses merge or rebase, and the choice is explained in one sentence.
- Force push only as `--force-with-lease`, after a question that names the branch and how many commits vanish. Never for the main branch.
- Not planned: `reset --hard`, `clean`, rewriting older commits and removing the history of a file. The terminal has them.

### While debugging

Switching branches or discarding changes the source under a running program. The program on the chip stays the old one, so the window says that lines may not match, like after an edit. Building and writing go on as usual. Git never waits for the chip, and never touches it.

## Functions for firmware

The crate `versions` connects Git with the firmware.

### The journal of builds

The engine notes each successful build of a project in a repository: the commit, the changed files with the names that Git gives to their content, the use of flash and RAM, and a checksum of each part of the flash. The journal is a file for each project in the folder `builds` of the settings, with the last 200 builds. It is not in the project, because build folders are deleted often. Losing it does no harm, and a problem with it never makes a build fail.

- The sources are read before and after the build. If they differ, nobody knows what the compiler has seen, and the build belongs to no commit for certain.
- People often build first and commit then. A build counts as the one of a later commit if that commit contains exactly the changes that were built.
- Files that Git does not know do not count as changes.

### What it is used for

- **Which commit is on the chip.** The flash is compared with the noted builds, newest first. This needs no build ID and no change of the firmware. A program from another computer is not recognized. The tools of Espressif change the program on the way to the chip, so there only the last build is recognized.
- **Cost in flash and RAM.** *Firmware size* compares with the last commit that was built here. Nothing is built for the comparison. Without such a build it compares with the build before, as always.
- **New projects** get a repository with a first commit, a `.gitignore` and a `.gitattributes`. The box is not shown without Git or inside another repository.
- **Secrets.** A question comes before a commit that contains private keys, such as those for signing images, or files from 20 MiB. Only keys in the PEM format are found.

- **CubeMX.** In a project with a `.ioc` file, *Generated by CubeMX* is a group of its own in the list of changes. A file belongs to it if CubeMX writes it as a whole, or if the code between `USER CODE BEGIN` and `USER CODE END` is the same as before. If such a place is gone and had code in it, the panel warns and shows the change. Code outside these places looks like generated code. The history tells them apart: a line that came with a commit in which neither the `.ioc` nor `.mxproject` changed was written by the user. If CubeMX has run and such lines are gone, the panel shows them. If both came in one commit, nothing can tell, and there is no warning. The linker script always counts as a change of the user.
- **Submodules**, such as HAL drivers. The panel says when one is missing or at another commit than the project expects, and one button corrects it. Changed files are never replaced. It refuses when a submodule has commits on no branch, because they would be hard to find, or names programs of its own, because the approval of the project does not count for them.

### Not there yet

- Blinkwright does not start CubeMX, so it cannot offer a commit before CubeMX generates.

## Command line and assistants

`git` is there already, so the command line gets only what it does not have: `blinkwright changes` with files, changed lines and the cost in flash and RAM, and `blinkwright identify`.

| MCP level | Tools |
| --- | --- |
| Observe | `git_changes`, `git_diff`, `git_history`, `identify_program`. The content of files that Git ignores is never returned |
| Modify | `git_stage` for named files, `git_commit`, `git_create_branch`. Private keys, very large files and unfinished merges are refused |
| Never | Push, pull, discard, stash and trust. The user does these in the window |

A repository that names programs has to be trusted in the window first. The approval counts for assistants too.

## Passwords

Git first uses the helpers and the SSH agent of the user. If it still needs an answer, the window asks: name and password in one dialog, the passphrase of a key, or whether to trust a new server with its fingerprint. Cancel ends the command.

Git and SSH start the program in `SSH_ASKPASS` for this, which is Blinkwright itself. It passes the question to the window over a connection inside this computer, with a secret that is new for each command. The answer goes back the same way. It is never written to a file or a log, and it is forgotten when the command ends. Only a helper that the user has set up in Git remembers it. An own `GIT_ASKPASS`, `core.askPass` or `SSH_ASKPASS` of the user is used instead of the window.

The command line and assistants never ask. There, a command that needs a password fails.

## What is next

Try it with servers on the internet, and on Windows and Linux.

Before CubeMX generates, the window tells how many files are not committed. With CubeMX 6.19 a `USER CODE` place that it removed was reported. A line outside of these places is not reported if it was committed together with the generated files.

## How it is tested

Real repositories in temporary folders, with an own `HOME` and `GIT_CONFIG_GLOBAL`, so that the settings of the developer have no influence. Servers are local folders. `crates/git/tests/servers.rs` starts an HTTP server with a password and, where the system has one, an `sshd` for a key with a passphrase. `crates/git/tests/repositories.rs` tests the crate `crates/versions/tests/builds.rs` the journal and `apps/gui/src/git/window_tests.rs` the window. Not every case of this list has a test yet:

- No commit yet, no branch, a worktree, a submodule, a project below the root, links.
- Names with spaces, line breaks, other alphabets and bytes that are not UTF-8.
- CRLF, no line break at the end, files that became binary, renamed files that differ only in upper case.
- A conflict, a rebase that is not finished, a lock of another program, a hook that fails or never ends.
- 50,000 files: the status arrives within a second, and typing never waits for it.

## Open questions

- Which is the oldest version of Git to support? Ubuntu 22.04 has 2.34.
