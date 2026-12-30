# Windows, macOS and Linux

For what starts programs, writes files, or behaves differently on each system.

## Windows

- The engine of the window has no console on Windows, so Windows opens a black one for each program that it starts without `CREATE_NO_WINDOW`. The command line has a console, and tests too, so they do not show it. Use `tools::background`, or `tools::hide_console` for a command that is there already. Only `crates/probe`, which knows no other crate of ours, has its own in `Process`.
- On Windows, a child process stays when its parent crashes. Start programs of manufacturers only through `Process` in `crates/probe/src/process.rs`.
- On Windows, a program that was started with Ctrl-C switched off passes this on to all its children. `allow_ctrl_c` in `crates/terminal` switches it on again before the shell starts.
- Windows refuses to rename a file while somebody uses it or the one that it replaces, with error 5 or 32, also if two threads replace the same file at once. Error 5 also means a missing right, so try again only for a moment. Write files through `storage::replace` or `storage::create`, which do so.
- On Windows, `canonicalize` of the standard library returns `\\?\C:\…`, which Git and clangd do not understand. Use `dunce::canonicalize`. Clippy checks it.
- On Windows, `metadata` of an entry of `read_dir` tells an old time for a folder in which a file is new, until somebody opens that folder. Ask `fs::metadata` with its path, as `folders_in` in `crates/tools/src/kept.rs` does.
- On Windows, `recv_timeout` of a channel waits about 15 ms, also if asked for one. `thread::sleep` is exact. See `receive_within` in `crates/engine/src/worker.rs`.
- Windows allows 32767 letters for all arguments of a program. Longer scripts go through its input, as `run` in `crates/engine/src/config/script.rs` does. There, `-I` also lets Python ignore `PYTHONUTF8`, so `-X utf8` is needed.
- `File::unlock` of the standard library fails on Windows if the file is not locked, and does nothing on macOS and Linux. After `try_lock` in vain, `unlock` and then `lock_shared` with `and_then` never took the lock again. See `is_shared` in `crates/updates/src/state.rs`.

## macOS

- The window of macOS works on threads that block nearly all signals, and each program that they start takes that over. `ps` does not show it, only `pthread_sigmask` inside the process does. Without `SIGCHLD`, `cmake_host_system_information` of CMake waits forever for `sw_vers`, so builds with Zephyr stood still after `Board:`. Without `SIGTERM`, Twister could not end QEMU, which stayed with a whole core. `let_signals_through` in `crates/tools` corrects it for the engine, and in the window where Git, clangd, STM32CubeMX, analyses and installations start. `tools::background` calls it too. Call it on the same thread before a new place starts a program. Tests from a terminal do not show the problem. Up to 0.4.0, only `pkill -9` ends the engine of the window.
- macOS kills every new process of a program that was overwritten in place while it ran, also after it ended. The J-Link helper then dies at once. Replace a program with a new file and a rename, as `assemble` in `xtask/src/app.rs` does.
- While macOS asks whether a program may read the Desktop, each access of it waits, also of a program that nobody looks at. So never read the files of recent projects before a page can be used, and give tests their own history: `preferences::projects`.
- `open` of macOS gives an app none of the variables of the program that calls it. Name them with `--env`.

## Linux

- Linux adds ` (deleted)` to `current_exe` if the package of a program was replaced since its start, and nothing can be started under that name. See `in_place` in `crates/updates/src/helper.rs`.
- ModemManager, which Ubuntu starts by itself, opens the serial port of a probe although Blinkwright has it alone, because it runs as administrator. It sets 57600 baud and sends `AT`, so the text turns into signs such as `!9^M[`. SEGGER's rules prevent it only until somebody calls `udevadm trigger`, as our package does. `assets/linux/70-blinkwright-probes.rules` names each probe for that reason. An old copy in `/etc/udev/rules.d` hides the file of the package.

## Files and shells

- Disks of macOS and Windows find `Src/main.c` also as `src/main.c`, so `is_file` says yes to a name that the compiler never uses. The editor then has the same file twice. Look for files with a fixed name through `as_named` in `apps/gui/src/files.rs`.
- What a script starts with `nohup` or `&` ignores Ctrl-C, and passes that on to each shell and program below it. A trial of the terminal then fails for that reason alone: start the window with `env --default-signal=INT,QUIT`.
- After `echo ready; sleep 100`, a shell writes `ready` before `sleep` runs, and loses a Ctrl-C that comes in between. A test that presses it at once passes only while something else is slow. Let the program that waits write the text: `sh -c 'echo ready; exec sleep 100'`. On Windows, wait for the first answer of `ping`.
