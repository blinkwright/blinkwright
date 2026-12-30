# STM32CubeMX and STM32CubeMX2

For `crates/client/src/cubemx.rs` and `cubemx2.rs`. See also [decision 20](../decisions.md).

- STM32CubeMX without its window waits forever, without a word, if the path of its script is relative, if a second one starts at the same time, if the package is missing, or if the chip has a Cortex-M7, M33, M55 or two cores. On Windows it also waits if its `.exe` is started instead of the Java beside it, see `without_launcher` in `crates/client/src/cubemx.rs`. See [decision 20](../decisions.md).
- The process of STM32CubeMX is called `java`, with its name only far behind in the arguments. A search for its path finds nothing, and looks as if it had ended. Look for `name=STM32CubeMX`, and make sure that the search finds it while it works.
- STM32CubeMX answers `OK` to `project generate` and writes no code if `project path` got a folder with a space before, unless it reads the `.ioc` file again with `config load`. So look for the files, not for the answer. Without the package of the chip, the same command begins to download it. See `create_first` in `crates/client/src/cubemx.rs`.
- Without `config load`, some boards of ST cannot be taken from STM32CubeMX: its command `loadboard` never returns for them, such as the NUCLEO-F446RE. See `create_first` in `crates/client/src/cubemx.rs`.
- The command line of STM32CubeMX2 never replaces a file that exists, and leaves a program in the background. Export into an empty folder, close the project, then shut the program down. That program also holds the output of the command open, so a pipe behind `cube mx` never ends: write into a file. See `crates/client/src/cubemx2.rs`.
