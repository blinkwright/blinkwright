# Changes

Each release and what it brings to those who use Blinkwright. The text of a version becomes its notes on GitHub.

## 0.7.0

- **Teach your AI assistant to use Blinkwright.** *Settings → AI assistants* installs a small skill for Claude Code, Codex, Cursor, GitHub Copilot and all others that follow the same open format. It explains how to build, debug and look at a chip, and what only you decide. After an update, Blinkwright renews it. The same page has the text that connects Claude Code, Codex, Cursor, VS Code or another assistant to your project.
- **`blinkwright guide`** tells how to go about usual tasks, such as finding out why a program crashed. It is written for assistants, and useful for people too.
- **Every terminal of a Mac finds the command `blinkwright`**, after one click in *Settings → AI assistants* or `blinkwright add-to-path`.
- **An assistant can erase a chip and change option bytes over MCP, but only you say yes.** Blinkwright shows you what is lost and how to go back, in a dialog that the assistant cannot answer.
- **Erase the whole flash of an ESP32**, with **Debug → Erase the Chip…** or `blinkwright erase`. This also removes what an upload leaves there, such as stored Wi-Fi settings.
- **An assistant sees that a long build goes on**, with the last line of its output, if its program supports it.
- **An assistant goes on in a project that it has created.** Before, it had to be started again in the new folder. It can also choose the chip, the probe and the serial port of a project.
- **Assistants list and close serial ports, and send text over RTT.** On the command line, `blinkwright log --send` and `blinkwright serial --close` do the same.
- **Tests on the connected board need the permission `modify`**, because they replace its program. Before, an assistant with `control` could start them.
- **`blinkwright run --wait --seconds 10`** gives up after this time, so that a script does not wait forever. `run-to` has the same.
- **`blinkwright break add` on a line without code sets nothing.** Before, it failed and left a breakpoint that never stops. With `--json`, the answer is one document again.
- **`blinkwright init` also sets the serial port, its speed and format, the build command and the program.**
- If several serial ports are connected and none is chosen, the message names them.
- **You see that an update is being installed.** After **Restart now**, nothing was on the screen until the new version opened, up to half a minute on a small computer. Now a small window tells it. If you start Blinkwright in the meantime, it no longer opens the old version, which then stayed beside the new one and could not reach the debug engine.
- **Restart now** tells you if Blinkwright was started a second time and still shows its start page. Before, it closed your window and opened the old version again after 20 seconds.
- **Change the option bytes of all STM32 families with a J-Link too**, as far as Blinkwright allows them. Before, that needed an ST-LINK, except for an STM32F4. ST's own program now makes all changes, also those of the STM32F4.
- **Debug an STM32 that uses Stop or Standby.** Before, the connection of an ST-LINK ended as soon as the program entered them, and a J-Link could show wrong values. Now the connection stays, you can halt the program in Stop and see where it waits, and Live Watch says that the chip sleeps instead of a wrong value. The [documentation](https://github.com/blinkwright/blinkwright/blob/main/docs/commands.md#programs-that-sleep) tells what is different from a chip without a debugger.
- **Breakpoints stay after a change of option bytes.** Before, they were still shown, but the program did not stop there any more.
- **Debug an original ESP32 with a J-Link.** All checks of `blinkwright test-board` that suit it now pass on a real board.
  - A breakpoint in code that runs from the RAM, such as an interrupt, no longer makes the program crash when it goes on.
  - Connecting no longer crashes a program that is just starting or writing to its flash.
  - Breakpoints in the RAM stay after the program has restarted the chip.
  - A breakpoint in the first lines of the program stops at each start, also on a slow computer.
  - If another program uses the J-Link, the message says so. Before, it asked to install rules of Linux, also on a Mac.
- **Set more breakpoints in the flash of an ESP32 than the chip has units for.** Before, the third was refused on an original ESP32, and the fourth crashed the program on an ESP32-C6.
- **Two breakpoints that stand side by side both stop, also with an ST-LINK.** Before, only the first one stopped a Cortex-M0, M3 or M4 if both instructions were in the same four bytes, as those of two short lines often are. For the same reason, a step from a line that waits for an interrupt went once around the loop.
- **A breakpoint that the probe refuses is shown with the reason.** Before, it looked as if it was set.
- **An ESP32 runs on without a trace of the debugger after you disconnect.** Before, a breakpoint could stay in the program and crash it later, if it was running at that moment.
- **Breakpoints in the RAM of an ESP32-C6 come back after a restart** of the chip, also if you have set more than the chip has units for. Before, the program often ran past them.
- **Looking at the flash of an ESP32-C6 no longer crashes a program that is just starting or writing there.** Blinkwright waits until the chip can read it. Before, it could also show wrong bytes just after a restart, as with an original ESP32.
- **Blinkwright recognizes the program of an ESP-IDF project after connecting.** Before, it said each time that the chip had another program, and read all of it.
- **A new project for an ESP32-C6 keeps its debugger.** Before, the USB port of the chip could stop until you pulled its cable, if the debugger stopped the program just after a restart. The [known problems](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md#known-problems) tell how to change a project that you already have.
- **Read protection level 1 of the STM32L5, U3, U5 and WBA** is no longer refused after it was offered.
- **Ctrl-C stops a program in the terminal** on Windows and Linux. The window kept this key for itself.
- **An ST-LINK tells you if the board has no power or a wire is missing**, with the voltage that it measures.
- **Enter presses the button that has the focus**, in every dialog. A question begins on its main button, unless something is lost. Then Enter goes back.
- **The clock of an emulated Arm chip stands still between two steps.** Before, a step inside an interrupt could take many seconds on a slow computer.
- The emulated STM32 has no option bytes and no external flash any more. Both were only simulated, and showed nothing about a real chip.
- **The nRF Connect SDK and Zephyr are installed without looking at other SDKs on your computer.** Their compiler comes directly from its makers, with a checksum.
- A Zephyr project is built from the beginning after you add or remove an overlay. If it has a build command of its own, Blinkwright tells you to delete the build folder.
- **Know when nobody has tried your version.** If your J-Link Software, OpenOCD, QEMU or the firmware of your ST-LINK is another one than those that Blinkwright was tried with, *Settings → Tools*, `blinkwright doctor` and the output say so, and which one to try if something does not work. Nothing is refused.
- **`blinkwright test-board` tries 16 more functions on your board**, such as steps into functions, conditions, messages, local variables, the use of the stack and text over RTT.
- **A program of an ESP32, S2 or S3 keeps three quarters of its pace while you watch its values or its text over RTT.** These chips stop for each look at their memory, and Blinkwright looked so often that the program hardly ran: with three live values it had an eighth of its pace.
- **Measure the stack of a task on an ESP32.** Before, that failed with a message about a register that only Arm chips have.
- **Find the connected board also if it has an STM32F7 whose program sleeps.** Before, Blinkwright said to check the power and the wires.
- **Find a connected Raspberry Pi Pico with a J-Link too.** Before, the search did not recognise it, and left its chip in reset until you pulled the cable of the board.
- **A program of a Raspberry Pi Pico runs unchanged after the debugger has restarted it.** Before, the chip could keep wrong bytes in place of a few instructions, so that the program did something else or crashed, although its flash was right.
- **A crash opens the line of your program**, and not its handler. If a Cortex-M3 or M4 noticed a wrong write too late to know the line, **Find the exact line** starts the program again so that the next crash names it, with the address. On the command line, this is `blinkwright reset --exact`.
- **The window shows everything about a chip that the command line or an assistant connected.** Before, it did not name the chip, and the tabs *Timeline*, *Timing*, *Accesses*, *Threads* and *Heap* were missing.
- **`watch`, `log` and an assistant's measurements tell if somebody ends the connection.** Before, they ended like a complete recording, or waited for nothing. `blinkwright serial` tells if somebody closes the port, and goes on when it is open again.
- **The window says when it loses the probe or the chip, and what to check.** Before, debugging ended without a message, and the reason stood only under *Build output*. The command line and your AI assistant tell it too. If an ST-LINK cannot reach the chip, the message names the setting that helps with a program that sleeps.
- **The timeline shows both interrupts when two come at the same moment.** Before, one of them was missing, in some programs a thousand times in each second. Its times now go in steps of 64 cycles of the core, which is 0.8 µs at 84 MHz. `timing` still counts single cycles. A Cortex-M7 cannot count in steps, so there one of them is still missing, and a gap shows where.
- **The timeline shows how long each interrupt took, also when several follow each other.** Before, a short one could look as if it had lasted until the next one.
- **Measure the stack of a thread of Zephyr** also if the linker script does not tell how large the stack of the interrupts is, as on an nRF54L15. Before, that failed.
- Instructions that Blinkwright reads from the memory of an ESP32, S2 or S3 show their bytes in the same order as those from your program.
- **Debug an ESP32 with ESP-IDF 5.4.1 and older too.** Before, connecting failed with *OpenOCD has ended*, because its OpenOCD has other names for some commands.
- An OpenOCD that lacks something that Blinkwright needs, or that is older than your chip, is named when you connect, with what to do about it.

## 0.6.0

- **Blinkwright for Linux on Arm**, as a preview: `Blinkwright-linux-arm64.deb` for Debian 13, Ubuntu 24.04 and newer ones, with 64 bits. It brings the same window, command line and tools. clangd is installed from your system, with a button in *Settings → Tools*. For an ST-LINK, get *Linux Arm* of STM32CubeProgrammer from ST. STM32CubeMX is not offered, because ST has none for these computers. Projects that it has generated on another one open and build as usual.
- **Peripheral registers of most STM32 without a tool of ST.** Blinkwright downloads the description of your chip the first time you look at its peripherals, if neither STM32CubeIDE nor STM32CubeProgrammer has brought it. That helps most on Linux on Arm, where STM32CubeProgrammer has none.
- **An update over Bluetooth goes on after a lost connection.** Blinkwright connects again by itself and sends only what is missing. Before, the update ended with an error. A project that you prepare for updates from now on also asks for a connection that survives 4 seconds of silence in place of 0.4, which helps computers with one radio for Wi-Fi and Bluetooth.
- **A new project shows the boards and chips at once.** Those that Blinkwright knows itself, more than 3000, are there when the page opens. The ones of your installed SDKs and tools join them, and the line that you are reading stays where it is. Before, the list waited for thousands of files of Zephyr each time the page opened, which took seconds on an older computer with Windows. These files are now read once, by several threads, and again only after the SDK has changed. The list of examples and the last page are faster for the same reason.
- **See what a new project is doing.** While it is created, a page shows each step, such as starting STM32CubeMX, generating the code, the Git repository and the first build, with the time that it took. **Details** shows what the programs really say, as in a terminal. A build of many files has a bar that counts them. **Stop** ends STM32CubeMX too, and removes the folder that is not finished. If something fails, the page says why and offers to try again. Before, there was only an hourglass.
- **A project of STM32CubeMX is there sooner**: it starts once in place of twice. For an STM32F072RB, this took about 15 seconds in place of 24 on a Mac, 24 in place of 44 on Windows, and 18 in place of 30 on Linux.
- **A file is no longer open twice** in projects of STM32CubeMX with a folder `Src`. On macOS and Windows, `main.c` was opened as `src/main.c` first, and a click on a problem opened it again under its right name. On Linux, it was not opened with the project.
- **A breakpoint in the emulator counts each pass once.** On a busy computer with QEMU 10.0, as in Debian 13, a pass was sometimes counted twice, and its message was printed twice.
- **The settings page scrolls to the result** when you check saved build versions or work with an offline archive. If a package is already installed, its name appears once in the warning.
- A screenshot script that only watches a project leaves its debugger and serial port connected.
- **A folder on the icon of the app opens in a new window** if a project is open, as you know it from other editors. Before, it took the place of the project in the window in front. The same holds for a folder that you drop on the window of a project. An empty start page is used first. A file opens in the window of its project.
- **A folder dropped on the icon also opens if Blinkwright was not running yet.** On a Mac it was lost, and only the start page appeared.
- **Several folders and files that are dropped together on the icon all open.** On Windows and Linux only the first one did.
- **Folders have an icon in the list of files**, closed or open, so that they differ from files at a glance.
- **No gap beside the logo in full screen on a Mac.** The place of the three buttons, which are hidden there, is no longer kept free.
- **Changes in the Git tab open faster**: Blinkwright reads the versions of a file at the same time, and looks for the changed lines only once. If it still takes a moment, the page shows where the code will be, and that it is reading, in place of nothing. The same holds for conflicts.
- **A comparison stays where you are** when you choose a change for the commit. It went back to the first change each time.
- The welcome screen now shows the Blinkwright™ logo in both themes, also on a Raspberry Pi. The [trademark policy](TRADEMARK.md) explains how to use the name and logo in your own projects.
- **Restart now installs an update also while the settings are open.** In *Settings → Updates*, and in the message beside it, the button did nothing and said nothing. With 0.5.0 and older, close the settings first and choose it in the message, or close Blinkwright and open it again.
- **Take a package with you.** Choose a version under *Settings → Tools* or *Settings → Packages*. Save it to a folder or USB drive, check it and install it offline on a matching computer. No downloads are kept automatically.
- **See which projects need a package** before removing it, including projects that saved its version in `blinkwright.lock`. A changed Python environment now names a missing or unexpected package.
- **Keep the previous memory dump if a read fails.** Saving and filling memory now use small blocks. If a fill stops partway through, check the written range before trying again.
- **Browse the boards of a local Zephyr workspace** even if west or the compiler is missing. Build errors printed in color link to their source files.
- The first window opens even when no update check runs at startup.
- **Errors of the linker are listed too**, such as a function that is called but exists nowhere, or one that exists twice. A click opens the line that needs it. Before, **Problems** said "No problems." beside "Build failed", and `build --json` listed nothing. If an error belongs to no file, **Problems** says that the output of the build has the reason.
- **A search in memory ends where the memory ends**, and keeps what it found until then. Before, a range that went beyond the RAM ended with an error and showed nothing. After a search, the address of the match stands in the field of the **Memory** view. A comparison that fails no longer leaves the result of the one before.
- **All buttons of the Memory view fit into a small window.** **Compare** and **Check flash** were cut off, and the field for the address had no room.
- **The settings can be used without a mouse.** The Tab key reaches the list at the left, the arrows go through it, and Enter chooses. Enter closed the page before, wherever you were. These pages, and most others, now scroll to the field that the Tab key reaches. It was often below the visible part.
- **An installation of Zephyr modules that was cut off begins anew.** If Blinkwright was ended in the middle, an empty folder stayed, and the module counted as installed.
- **Save memory where you like**: `memory read --output` also writes into a pipe or to `/dev/stdout`, through a link, and over a file in a folder that takes no new ones. A file that is read-only stays as it is. New files have the usual rights, so that others on the computer can read an archive for offline use.
- **On Linux and macOS, a tool without the right to run is passed over**, as a terminal does. Before, Blinkwright chose it, and the build used another one or failed. For a saved version, the message tells how to allow it.
- **On Linux, clangd ends with its window** also if you clicked into the text. It stayed until the last window was closed.
- Pausing saved versions twice, a changed file in an offline archive, and a package that cannot be restored are explained in clear words. **What it needs** lists clangd once.

## 0.5.0

- **Several projects at once, each in a window of its own**: **File → New Window**, or **In a New Window** under **Open Recent**. Two boards can be debugged beside each other, and all windows use the same settings. A project that is open already comes to the front instead of a second time. If you drop several folders on a window, each gets its own. Quitting asks about unsaved text in all windows, and after an update all your projects open again.
- **All boards are there before anything is installed.** A new project shows the boards of Zephyr, of the nRF Connect SDK, of ST and of the Pico SDK on a new computer too, such as the nRF54L15-DK. What the chosen one needs is installed on the last page.
- **Choose between the nRF Connect SDK and Zephyr, and their version.** The last page of a new project explains both, and what you have already comes first. **Another version** has all releases that know your board, from the nRF Connect SDK 2.8.0 and from Zephyr 4.1.0 on. The project remembers its version. On the command line it is `blinkwright new --sdk`.
- **Install any of these versions of Zephyr**, side by side, in *Settings → Packages*, in the project settings, or with `blinkwright sdk install zephyr-4.4.3`. Before, only 4.5.1 could be installed, and of the nRF Connect SDK only the last release of each series.
- **Zephyr and the nRF Connect SDK can be installed on a Mac.** At the end, the installation failed with "GNU toolchain download failed", because it does not work in a folder with a space, such as `Application Support`. Compilers and SDKs are now in `.blinkwright` in your home folder, as on Windows. What you have already moves there by itself, and your projects still find it.
- **The nRF Connect SDK from 2.8 to 3.3 can be installed on a Mac.** The installation of its compiler ended with "Please install wget". The same held for Zephyr before 4.4.
- **Builds with Zephyr no longer stand still on a Mac.** In the window, a build could stop after the line `Board: …` and show **Building** for ever. The installation of Zephyr's compilers could stand still in the same way. Git, the code analysis and STM32CubeMX are protected from it too.
- **The buttons at the top of the window work on Windows.** **Build**, **Upload**, **Start debugging**, the steps and the button with the name of the board did nothing when they were clicked. Only the menus and the keys, such as F5, worked.
- **Keep the build tools of a working project.** In *Project settings → What it needs*, choose **Save versions**. Blinkwright checks the tools before each build. **Keep offline** saves local copies of packages installed by Blinkwright, and **Restore missing** puts them back without a download. Projects without `blinkwright.lock` keep their usual settings.
- **Install any version of ST's HAL drivers**, for each family and side by side, in *Settings → Packages*. A family that STM32CubeMX already had could not be installed at all. The packages of STM32CubeMX have a section of their own now.
- **Choose the version of ST's drivers for a new project**, on its last page under **Another version**, with `blinkwright new --drivers 1.27.1`, or by an assistant. The versions are listed without the internet too.
- **New HAL projects for the STM32F4 get ST's drivers 1.29.0**, in place of 1.28.3, with a third of the download. Your projects keep the version that they have. If a bootloader starts your program at another address, define `USER_VECT_TAB_ADDRESS` and `VECT_TAB_OFFSET` before you change to it.
- **Packages in clear sections**: the nRF Connect SDK, Zephyr, ST's HAL drivers, the packages of STM32CubeMX, ESP32 and Raspberry Pi Pico. Each shows what you have and what you can add.
- **Nothing stands in two places any more.** *Settings → Tools* has only programs, and *Settings → Packages* only SDKs and drivers. Before, Zephyr, ESP-IDF, the Pico SDK and the compilers were in both. A program shows the room that it takes, and is removed where you choose its version.
- **Choose which copy of a tool is used**, in *Settings → Tools* under **Version**: for the Arm compiler, CMake, Ninja, clangd and the Pico tools. Each copy says where it is from, such as Homebrew or STM32CubeIDE. **Install** puts the version of Blinkwright beside them, without a change to the others. Before, it was offered only if there was no copy at all.
- **Choose which copy of ESP-IDF and of the Pico SDK is used**, in *Settings → Packages* under **Version**, as for the programs. If a project was built with another copy, its next build begins anew, and says why.
- **Automatic now takes the version that Blinkwright installed, if there is one.** Before, a copy of Homebrew or of another program came first. If you have both, your next build can use another version. Choose the other copy under **Version** to go back.
- **Another compiler is really used.** A project that was built before kept its old compiler, also after you chose another one, and nothing said so. Now its next build begins anew, and says why.
- **A stop shows your line, not a header of the SDK.** With Zephyr and the nRF Connect SDK, the debugger stopped in `device.h` or `gpio.h` in place of `main.c`, because the compiler puts small functions into yours. **Step into** still goes into them.
- **Step out of such a small function comes back to your line.** Before, the program ran away.
- **A build that goes on after you close the window is shown when you open it again.** You can wait for it or cancel it. Before, the window offered **Build** and then refused with "Wait for the build before building". It also shows a build that an assistant or the command line began.
- **A board of your own can be built with the nRF Connect SDK.** Blinkwright made the board, and the build then said that Zephyr has no board of this name. It worked only with Zephyr alone.
- **No board is treated in a special way any more.** Boards such as the nRF52-DK or three Nucleos had an entry of their own, and now come from the same lists as all others. So there are 160 boards for the Pico SDK instead of two, and an empty project without drivers for nearly every STM32 instead of six.
- **One search for all chips and boards** on the command line, `blinkwright starters --find nrf54l15`. `new --board` takes each name that it finds. An assistant has `find_boards`.
- **Only options that fit your debug probe are shown**: sharing an ST-LINK when an ST-LINK is chosen, and keeping the radio alive when a J-Link is chosen.
- **A turning hourglass shows that something is going on**, in place of three dots. It stands still if your system asks for less motion.
- **The installation of an SDK shows that it goes on.** Before, it could stay at 3% for many minutes, although files came in.
- **Upload stays in Edit.** It changed to the page of the debugger, although nobody asked for it.
- **The line where the program stopped is always in view**, also if the panels of the debugger take a part of the editor.
- **No false errors in the headers of an SDK.** A look at one of them added up to 30 errors and warnings to the list of problems.
- **The command line finds the files of the project from any folder**, such as `blinkwright -C my-project break add src/main.c:42`.
- **An interrupted memory search tells you where it stopped.** A disconnected probe could make it look as though the bytes were missing. **Find next** stops at the first match and can show a match in the first row of RAM without trying to read before it. Comparing memory with a file or the compiled program uses less memory on the computer.
- **No black windows on Windows.** Debugging the emulated chip opened an empty console in front of Blinkwright, and closing it ended the emulator. Writing a program with an ST-LINK, debugging an ESP32 and reading the options of Zephyr could show one for a moment.
- **The serial port of a J-Link stays readable on Linux.** Ubuntu took it for a modem after Blinkwright was installed or updated, changed its speed and wrote to the board, so that the text turned into signs without a meaning. If you installed the rules for probes by hand, *Settings → Tools* now offers the new ones.
- **Linux shows only serial ports that exist.** The list had up to 32 names, `ttyS0` to `ttyS31`, also on a computer without any such port.
- **A serial port that does not open says why.** With several ports and none chosen, **Open** did nothing, without a word.
- **Ports have their name only once** in the list of serial ports. On Windows, the list showed names such as `STLink (COM6) (COM6)`.
- **The close button asks about unsaved text on Linux too.** The window closed at once. The text came back when the project was opened again, but not if the history was switched off.
- **On Linux, compilers and SDKs go to `~/.local/share/Blinkwright`**, and no longer between your settings in `~/.config`. What you have installed already stays where it is, and in use.
- **No emulator stays behind after a test that crashed.** If you ran the tests of a Zephyr project in the window on a Mac, QEMU went on unseen and kept a processor of your computer busy.
- **Older versions of ST's drivers can be built with today's compilers.** Some, such as those for the STM32H7 1.5.0, ended with "implicit declaration of function".
- **A project can be built after you removed the Zephyr that it was built with.** The build ended with "Not a file: …/pristine.cmake". Now it begins anew with the version that you have, and says why.
- **A project that asks for Zephyr 4.5.1 can install it.** The page **What it needs** said that Blinkwright could not.
- **A missing compiler can always be installed from the page What it needs.** If you had chosen a copy that is gone, the page only told you to correct its path.
- **Samples of the nRF Connect SDK 3.4 have their right names.** Many of them were called "Requirements" or "Overview". Samples with the same name now show their folder.
- **A new project offers only boards that exist.** A board with the name `NONE` stood among the suggestions.
- **Type at once to search for something else.** **Search in the project** proposes the selected word, and what you typed was added to its end.
- **The code analysis names files in the same way on Windows** as on macOS and Linux, such as `src/main.c`, on the command line and for assistants. It wrote `src\main.c`.
- **Two projects can no longer install modules into the same Zephyr workspace at once.** If another installation is in progress, Blinkwright asks you to wait. If it cannot undo a cancelled installation, it tells you which files to check.
- **Settings → Packages says "not installed by Blinkwright"** for copies that you put there yourself. It said "by another program", which Blinkwright cannot know.
- **An error stays until you close it.** Errors of the debugger, of a build or of Git disappeared after 5 seconds, also while you looked at the board. If the next attempt works, the message goes away by itself.
- **Errors of the last build move with their line** while you edit, and disappear when you change the line. **Undo** brings them back. Before, they stayed at the old line number until the next build.
- **A missing semicolon is told once.** The compiler and the editor each named it, at two different lines.
- **No false errors in a new Zephyr project.** Before its first build, the editor cannot know the headers and marked a dozen places in a correct program. Now it only says that the project has to be built once.
- **A new project remembers the probe of the board that you found** with **Find the connected board**, if several probes are connected. Before, the first upload asked which one to use.
- **The page of a new project always opens.** On a Mac it could stay at "Reading the lists of chips and boards" for ever, if one of your last projects is on the Desktop and macOS was asking whether Blinkwright may look there.
- **The terminal starts again when you open another project.** It stayed empty until you clicked **Terminal** once more.
- **"Not installed, but needed to build" goes away with its project.** It also stood above the next one, which did not need these tools.
- **What you write to the program is not lost.** If the program cannot take text over the debug probe, **Program output** keeps your line and leads to **Serial**.
- **New files of Git stay where they are when you choose them**, and one tick chooses them all.
- **Registers of the STM32C5 are found by the names in your code**, such as `TIM2->CR1`. Parts of a list of registers are explained too, such as `NRF_TIMER1->CC[0]`, and the description of a chip that was downloaded once is used at once the next time.
- **The keyboard stays with the tabs of the debugger** when one of them disappears. Before, the next key changed to another tab.
- **Screen readers can choose chips, boards and settings.** The lines had no name for them.
- **`blinkwright break add` fails if a line has no code**, and says what to do. It ended as if all was well.
- **Thousands of small files no longer pile up** in the folder of the settings. Blinkwright removes those that old debug sessions left behind.
- **The installer says how long to wait** if a project was debugged a moment ago and Blinkwright still works in the background.

## 0.4.0

- **A locked chip is never erased without a question.** Newer chips of Nordic lock themselves when they get power. With a J-Link, only connecting to such a chip erased it: its program was gone, also with **Attach**. Now nothing changes, and Blinkwright asks. **Erase and unlock**, or `blinkwright erase`, opens it again, and an nRF52 then stays open.
- **Debug both cores of a Raspberry Pi Pico together**, with a J-Link. They halt and run at the same time, a breakpoint stops both, and **Cores** in the window, or `blinkwright cores`, shows where each one stands. A click looks at the other one. The second core can also be debugged alone, as chip `RP2040_M0_1`.
- **Update a device over its serial port**, without a debug probe: **Project → Update a Device**, `blinkwright images send`, or an assistant. For programs of Zephyr. One button adds what a project needs for it. Blinkwright sends the new version, restarts the device, and looks whether the new program really runs. Tested on an nRF52-DK and an nRF54L15-DK.
- **Update a device over Bluetooth**, on the same page or with `blinkwright images send --bluetooth`. For programs of Zephyr that use Bluetooth already. **Take updates over Bluetooth** adds what is missing. An update that was cut off goes on where it stopped. If a connection ends as soon as it began, as it can on Windows and Linux, Blinkwright tries again. If a device answers only after pairing, or has forgotten its pairing, it says so. Tested with macOS, Windows and Linux on an nRF52-DK and an nRF54L15-DK, and with a paired nRF52-DK on Windows.
- **Run the tests of a Zephyr project** with Twister, Zephyr's own program, under **Project → Tests**, with `blinkwright tests` and by an assistant. No board is needed, because they run on an emulated one. Blinkwright writes a first test, leads to the line where one failed, and never calls it a success if nothing ran.
- **Run these tests on your own board too.** Choose **Connected board** on the page of the tests, or add `--device`. Blinkwright writes each test with your debug probe. If a test crashes, it says why.
- **Keep the radio alive at a breakpoint**: a Bluetooth connection stays while the program waits. For projects of Zephyr with a J-Link, under *Project settings → Build and start* or with `blinkwright radio on`. Tested on an nRF52-DK. The probe on the nRF54L15-DK cannot do it.
- **Change the option bytes of a real STM32F4**, such as its read and write protection, the brown-out level and the watchdog, with an ST-LINK or a J-Link. Blinkwright first shows what the change does and how to go back, and reads everything again afterwards. Level 2, which locks a chip for ever, is always refused. Tested on an STM32F401RE and an STM32F446RE.
- **Change the option bytes of nearly all other STM32 too**, with an ST-LINK. ST's own program makes the change. Blinkwright refuses what could lock the chip. Those of the STM32H5, L5, U3, U5 and WBA could not even be read before.
- **Debug the STM32C5.** Blinkwright did not recognise the chip, and read wrong values while its program slept. Its option bytes can be read too. The STM32H5 has its name at the same place, so it is recognised as well, and names of newer STM32 were added.
- **Share an ST-LINK with other programs**, such as STM32CubeProgrammer, through ST's ST-LINK server. Switch it on in the project settings.
- **Programs for the small RISC-V core of an nRF54L.** If the compiler for it is missing, the page **What it needs** installs it. Blinkwright writes the programs of both cores together, and says so if nothing starts the second one. Tested on an nRF54L15-DK.
- **All programs of a Zephyr build**, such as the bootloader and those for other cores. *Project → Programs of the Build* also tells whether anybody could update your device, and makes a key of your own. On the command line it is `blinkwright images`.
- **Only one dialog at a time.** A question takes the place of the page that asks it, and **Back** leads to it again, as you left it. The help of the editor no longer covers a dialog.
- **Pages that say first what matters.** Each one begins with how things stand in plain words, and the next step is always at the bottom right. Paths, addresses and technical names are under **Details**, which stays open for those who open it.
- **Buttons that are easier to read.** They no longer end with dots, and those that add, build, install, remove or choose a file have an icon. Only the next step has the strong colour.
- **A new project begins with boards that fit.** The ones you used lately come first, then two of each large manufacturer that most samples and boards of your installed Zephyr are made for, then the emulator. Chips without a start of their own appear when you search for them. If a board is connected, a button at the top finds out which one it is.
- **Less to decide in a new project.** Optimization, defines, build profile and probe are under **Advanced**, with defaults that fit.
- **Clearer names.** **Build** has its word, and **Start debugging** no longer looks like the view *Debug*. What the chip does stands in words beside its light.
- **Easier to see.** Fields and switches have a stronger outline, and in the light theme the gold is darker.
- **Every page closes at the same place**, at the bottom right. The settings tell that they save at once. An import shows in one note what to look at later.
- **New projects go where the last one went.** The first one is suggested in `blinkwright_projects` in your home folder, or beside the project that is open.
- **On the start page only the recent projects scroll**, so the actions always stay in sight.
- **Everything for a board also brings the help in the editor.** A computer without clangd got no suggestions and no errors while typing, and nothing said so. Now it is in the list of what a board or project needs.
- **Functions come with their parameters.** Choose a suggested function, and its parameters are written too. Tab goes from one to the next.
- **Problems in the code disturb less.** The explanation appears only when the pointer rests on the problem, and goes away when you type or click.
- **Change the speed or the port while the serial port is open.** It counts at once, without **Close** and **Open**.
- **Read serial ports with parity**, or with 7 data bits or 2 stop bits. Choose the format in the menu of the speed, or add `--format 7E1`. Before, such a text had wrong letters.
- **The linker map can be read.** It shows how full each memory is, then the largest sections. A comparison says what grew most.
- **Commands before and after a build are written as in a terminal**, one per line, instead of JSON. They run only after **Allow these commands**.
- **What you write with the probe is what runs**, also if the device had an update on trial or waiting. Before, MCUboot put another program in its place at the restart, although Blinkwright said `Written and started`. Now Blinkwright cancels that update, and says so.
- **Write-protected flash of an STM32F4 stays as it is.** With a J-Link, erasing took the protection away without a word. Now **Erase the Chip** and uploading stop and say which sector is protected.
- `blinkwright erase` and **Erase the Chip** open an STM32 with read protection level 1 through an ST-LINK. They promised it, but failed. With a J-Link it worked already. Debugging and uploading now say with both probes that the chip is locked, not that the connection is bad.
- **Long texts no longer stop the serial port of a board.** The J-Link of an nRF52-DK left the USB port until its cable was pulled, if somebody sent it more than it could pass on. Blinkwright now sends only as fast as the port is.
- **The serial port is free again after you close Blinkwright.** Before, other programs could not open it for up to an hour.
- **No half projects of STM32CubeMX.** If the package for the chip is missing, the page tells so and has a button that opens STM32CubeMX.
- The stack shows which line crashed, also when the crash handler of Zephyr runs already.
- **Measuring the stack of a Raspberry Pi Pico no longer disturbs its second core.** It filled the memory where the second core has its stack. The size of the stack is right now too: 2 KB for each core, not 8.
- **`printf` works in imported projects of Keil and IAR.** The program was built and ran, but often printed nothing: the text stayed in its memory, or had no way to the serial port. For a project that you imported before, move `CMakeLists.txt`, `CMakePresets.json`, `arm-none-eabi.cmake` and the folder `gcc` away, and import it again.
- **A change of `sysbuild.cmake` counts at the next build.** Zephyr ignored it without a word.
- **Errors with files tell what to do.** When a file cannot be opened, saved or deleted, the message says why, without a number of the system. Warnings about partitions use the names that the page shows.
- **Saving on Windows no longer fails because a file is busy for a moment**, for example while a virus scanner reads it. Blinkwright tries again for a fraction of a second, and the old content stays if it still cannot save. The message then says that another program may be using the file, not only that a right is missing.
- **A Zephyr without MCUboot says so**, and has a button that installs it. After a first build that failed early, the next one begins anew.
- **Cancelling a build stops all of it**, also the compiler calls that had just begun.
- **The Raspberry Pi Pico blinks with Zephyr too.** A new project did not offer it, because the board describes its light in a shared file.
- **Devices and pins work with older versions of Zephyr too**, such as the one in the nRF Connect SDK 3.4.2.

The [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) are those that were really tried.

## 0.3.1

- **Updates install themselves on Windows and Linux too.** Choose **Update**, then **Restart now**. Linux asks for your password. Versions up to 0.3.0 cannot do it, so install this one by hand once more. On Windows, a warning still appears then, see the [installation](https://www.blinkwright.com/docs/#windows).
- **The signature decides.** A version that is not signed by Blinkwright is refused, and on Windows the version before comes back if the new one does not start.

## 0.3.0

- **The version of ST's HAL.** *Project settings → ST's drivers* shows it, tells when ST has a newer one, and changes to any other, newer or older. Own changes are kept. Also with `blinkwright drivers`.
- **Back and forward in the code**, with arrows beside the open files, Alt-Left and Alt-Right on Windows and Linux, or Ctrl-- and Ctrl-Shift-- everywhere.
- **All functions of a file with one click** on ƒ, with a filter. The button shows the function in which the cursor is. The search also finds functions, variables and types of the project by name.
- **Who calls this function**, with each call and its line. In the menu of the right mouse button, or Shift-Alt-H.
- **Find the connected board**, in a new project, in the project settings and with `blinkwright find-target`.
- **HAL, Zephyr or ESP-IDF at a glance.** In a new project, each chip and board has a label for its framework, and a filter shows only one of them.
- **All HAL drivers for the NUCLEO-F031K6, F401RE and F446RE too.** Their projects had only those for pins. Create a new project to get the others.
- **Deep folders on Windows.** If a path is too long for the compiler, a button allows long paths, for STM32 and ESP32.
- **Boards with STM32CubeMX2.** A new project can begin with a board whose package is installed there, with its clock set up.

The [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) are those that were really tried. That a chip or board is in a list does not mean that it was.

## 0.2.0

- **Nearly every STM32 without STM32CubeMX.** A new project can begin with ST's HAL for 1563 chips of 22 families. Blinkwright brings the drivers of the family, and a light blinks on the pin that you name.
- **The boards of ST are in the list of boards.** It has 195 Nucleo, Discovery and evaluation boards, and most blink their own light at once. With STM32CubeMX installed, a project can also begin with all pins of the board set up, for the boards that STM32CubeMX knows.
- **Partitions of the flash for Zephyr.** *Zephyr → Partitions* shows how the flash is divided, and changes it, also for MCUboot.
- **Several builds of one Zephyr project**, for example for two boards or with and without a log, stay side by side. Choose one in the window or with `blinkwright profiles`.
- **Clearer messages:** a project in a folder that is too deep for the compiler on Windows now tells so.

The [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) are those that were really tried. That a chip or board is in a list does not mean that it was.

## 0.1.0

The first release, as a preview for macOS on Apple Silicon (M1 or later), Windows 11 and Ubuntu 24.04, both with 64 bits.

- **Edit, build and debug firmware in one window**, with the C and C++ completion of clangd.
- **Try it without a board.** The demo runs on an emulated chip. It needs QEMU 10 or later.
- **Watch and plot variables while the program runs**, and set breakpoints that stop or only print.
- **Find the cause of a crash** from the registers, the stack and the line where it happened.
- **STM32, Nordic nRF, ESP32 and Raspberry Pi Pico**, with a J-Link, an ST-LINK or the USB port of an ESP32. See the [tested boards](https://github.com/blinkwright/blinkwright/blob/main/docs/status.md) before you use another one.
- **Projects that exist already** open too: STM32CubeIDE, STM32CubeMX, Keil, IAR, Zephyr, the nRF Connect SDK, ESP-IDF and the Pico SDK.
- **Updates from the window.** Blinkwright tells when there is a newer version. On macOS it installs it if you want, on Windows and Linux it opens the page for downloads. *Settings → Updates* switches it off.
- **A command line and an MCP server for AI assistants** share the debug session with the window. In the terminal of the app, the command is `blinkwright`.

**To install it**, open the package for your system:

- **macOS:** `Blinkwright-macos-arm64.dmg`. Drag Blinkwright into the folder of applications.
- **Windows:** `Blinkwright-windows-x64.exe`. It has no signature yet, so Windows warns before it starts. It needs no administrator.
- **Ubuntu:** `Blinkwright-linux-x64.deb`, with `sudo apt install ./Blinkwright-linux-x64.deb`. It also brings the rights for debug probes.
