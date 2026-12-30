//! Blinkwright.

// Otherwise Windows opens a black console beside the window. A debug build
// keeps it for its messages.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analysis;
mod assets;
mod assistant;
mod breakpoints;
mod built;
mod busy;
mod byte_view;
mod calls;
mod config_view;
#[cfg(test)]
mod contrast;
mod debug;
mod desk;
mod device_view;
mod devices_view;
mod dialogs;
mod document;
mod empty;
mod erase;
mod export_view;
mod files;
mod finder;
mod git;
mod images_view;
mod import_view;
mod installing;
mod layout;
mod led;
mod line_edits;
mod long_paths;
#[cfg(feature = "measure")]
mod measure;
mod misra_view;
mod names;
mod option_view;
mod own_board;
mod pages;
mod palette;
mod partitions_view;
mod places;
mod plan_view;
mod preferences;
mod preview;
mod problems;
mod profiles_view;
mod project_file;
mod question;
mod recovery;
mod register_hover;
mod search;
mod shell;
mod size_view;
mod start;
mod targets;
mod tests_view;
mod turns;
mod updating;
mod vendor_tools;
mod windows;
mod wizard;
mod workbench;
mod zephyr_help;

use std::{env, path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        Theme, ThemeMode, ThemeRegistry,
        input::{self, CursorBlink},
    },
    *,
};
use palette::NamedAction;
use windows::{MinimizeWindow, NewWindow, ZoomWindow};

actions!(
    blinkwright,
    [
        RevealRecovery,
        NewProject,
        OpenFolder,
        NewFile,
        Save,
        SaveAll,
        CloseTab,
        SplitEditor,
        ToggleTerminal,
        QuickOpen,
        SearchProject,
        ReplaceProject,
        FormatFile,
        ToggleComment,
        MoveLinesUp,
        MoveLinesDown,
        DuplicateLines,
        NextParameter,
        ToggleFold,
        FoldAll,
        UnfoldAll,
        SwitchHeader,
        GoToSymbol,
        /// Shows the functions of the active file.
        GoToFunction,
        FindUses,
        /// Lists the functions that call the one at the cursor.
        FindCallers,
        RenameSymbol,
        GoBack,
        GoForward,
        ToggleProblems,
        OpenSettings,
        CheckForUpdates,
        ShowAssistants,
        RestartToUpdate,
        OpenProjectSettings,
        OpenGuide,
        EditMode,
        DebugMode,
        Build,
        CancelBuild,
        ExportFirmware,
        ShowBuildOptions,
        ShowDevices,
        ShowMemory,
        ShowProfiles,
        ShowImages,
        ShowTests,
        UpdateDevice,
        CreateBoard,
        ShowBuildPlan,
        AnalyzeCode,
        CheckMisra,
        ChooseMisraRules,
        GenerateCube,
        ShowSize,
        WriteProgram,
        ShowSerial,
        RunOrHalt,
        Attach,
        SaveState,
        OpenState,
        IdentifyProgram,
        ReadOptionBytes,
        EraseChip,
        StopDebugging,
        Restart,
        StepOver,
        StepInto,
        StepOut,
        RunToCursor,
        WatchSelection,
        ToggleBreakpoint,
        EditBreakpoint,
        StopAtVariable,
        ClearBreakpoints,
        ToggleTheme,
        ShowGit,
        GitPull,
        GitPush,
        GitFetch,
        NewBranch,
        StashChanges,
        ShowHistory,
        FileHistory,
        FileChanges,
        WhoWrote,
        CloneRepository,
        Quit
    ]
);

/// Everything the command box offers, by name.
/// Only in projects that check MISRA C.
const MISRA_COMMANDS: &[NamedAction] = &[
    ("Check rules of MISRA C with Cppcheck", || {
        Box::new(CheckMisra)
    }),
    ("Rules of MISRA C: choose those that count", || {
        Box::new(ChooseMisraRules)
    }),
];

const COMMANDS: &[NamedAction] = &[
    ("Show recovery copies", || Box::new(RevealRecovery)),
    ("New project", || Box::new(NewProject)),
    ("STM32CubeMX: generate the code again", || {
        Box::new(GenerateCube)
    }),
    ("Open folder", || Box::new(OpenFolder)),
    ("New file", || Box::new(NewFile)),
    ("Save", || Box::new(Save)),
    ("Save all", || Box::new(SaveAll)),
    ("Close tab", || Box::new(CloseTab)),
    ("Terminal", || Box::new(ToggleTerminal)),
    ("Two files side by side, or one", || Box::new(SplitEditor)),
    ("Find in this file", || Box::new(input::Search)),
    ("Replace in this file", || Box::new(input::Replace)),
    ("Search in the project", || Box::new(SearchProject)),
    ("Replace in the project", || Box::new(ReplaceProject)),
    ("Show suggestions", || Box::new(input::ShowCompletions)),
    ("Correct the problem in this line", || {
        Box::new(input::ToggleCodeActions)
    }),
    ("Go to definition", || Box::new(input::GoToDefinition)),
    ("Functions in this file", || Box::new(GoToFunction)),
    ("Go to a name in this file", || Box::new(GoToSymbol)),
    ("Find all uses of a name", || Box::new(FindUses)),
    ("Who calls this function", || Box::new(FindCallers)),
    ("Rename everywhere", || Box::new(RenameSymbol)),
    ("Go back", || Box::new(GoBack)),
    ("Go forward", || Box::new(GoForward)),
    ("Switch between header and source", || {
        Box::new(SwitchHeader)
    }),
    ("Format file", || Box::new(FormatFile)),
    ("Comment lines, or remove the comment", || {
        Box::new(ToggleComment)
    }),
    ("Move lines up", || Box::new(MoveLinesUp)),
    ("Move lines down", || Box::new(MoveLinesDown)),
    ("Duplicate lines", || Box::new(DuplicateLines)),
    ("Fold or unfold this block", || Box::new(ToggleFold)),
    ("Fold all blocks", || Box::new(FoldAll)),
    ("Unfold all blocks", || Box::new(UnfoldAll)),
    ("Show or hide problems", || Box::new(ToggleProblems)),
    ("Build", || Box::new(Build)),
    ("Cancel build", || Box::new(CancelBuild)),
    ("Build options: compiler, linker, HEX and BIN", || {
        Box::new(ShowBuildOptions)
    }),
    ("Memory regions, stack and heap", || Box::new(ShowMemory)),
    ("Build profiles: other boards, release and debug", || {
        Box::new(ShowProfiles)
    }),
    (
        "Programs of the build: bootloader, other cores, signing key",
        || Box::new(ShowImages),
    ),
    ("Run the tests of a Zephyr project", || Box::new(ShowTests)),
    (
        "Update a device over its serial port, without a probe",
        || Box::new(UpdateDevice),
    ),
    ("Create your own board for Zephyr", || Box::new(CreateBoard)),
    ("Devices and pins of a Zephyr board (devicetree)", || {
        Box::new(ShowDevices)
    }),
    ("Build commands: what runs, compiler and linker", || {
        Box::new(ShowBuildPlan)
    }),
    ("Analyze the source: find mistakes with clang-tidy", || {
        Box::new(AnalyzeCode)
    }),
    ("Firmware size: flash and RAM", || Box::new(ShowSize)),
    ("Export firmware as HEX or BIN", || Box::new(ExportFirmware)),
    ("Write the program without debugging", || {
        Box::new(WriteProgram)
    }),
    ("Serial port", || Box::new(ShowSerial)),
    ("Debug, run or halt", || Box::new(RunOrHalt)),
    ("Attach to the running program", || Box::new(Attach)),
    ("Save the state of the chip", || Box::new(SaveState)),
    ("Open a saved state without the chip", || {
        Box::new(OpenState)
    }),
    ("Which commit is on the chip?", || Box::new(IdentifyProgram)),
    ("Erase the chip: empty the whole flash", || {
        Box::new(EraseChip)
    }),
    ("Read the option bytes and protection", || {
        Box::new(ReadOptionBytes)
    }),
    ("Stop debugging", || Box::new(StopDebugging)),
    ("Restart the program", || Box::new(Restart)),
    ("Step over", || Box::new(StepOver)),
    ("Step into", || Box::new(StepInto)),
    ("Step out", || Box::new(StepOut)),
    ("Run to the cursor", || Box::new(RunToCursor)),
    ("Watch the selected variable", || Box::new(WatchSelection)),
    ("Set or remove a breakpoint", || Box::new(ToggleBreakpoint)),
    ("Breakpoint with a condition or a message", || {
        Box::new(EditBreakpoint)
    }),
    ("Stop when a variable changes", || Box::new(StopAtVariable)),
    ("Remove all breakpoints", || Box::new(ClearBreakpoints)),
    ("Git: changes and commit", || Box::new(ShowGit)),
    ("Git: pull", || Box::new(GitPull)),
    ("Git: push", || Box::new(GitPush)),
    ("Git: look for new commits", || Box::new(GitFetch)),
    ("Git: new branch", || Box::new(NewBranch)),
    ("Git: put changes aside (stash)", || Box::new(StashChanges)),
    ("Git: history of the project", || Box::new(ShowHistory)),
    ("Git: history of this file", || Box::new(FileHistory)),
    ("Git: changes in this file", || Box::new(FileChanges)),
    ("Git: who wrote this line (blame)", || Box::new(WhoWrote)),
    ("Git: clone a repository", || Box::new(CloneRepository)),
    ("Edit layout", || Box::new(EditMode)),
    ("Debug layout", || Box::new(DebugMode)),
    ("Light or dark colors", || Box::new(ToggleTheme)),
    ("Settings", || Box::new(OpenSettings)),
    ("Check for updates of Blinkwright", || {
        Box::new(CheckForUpdates)
    }),
    ("AI assistants: let them work with Blinkwright", || {
        Box::new(ShowAssistants)
    }),
    ("Project settings: target, probe, memory, build", || {
        Box::new(OpenProjectSettings)
    }),
    ("Set up step by step", || Box::new(OpenGuide)),
    ("New window, for another project", || Box::new(NewWindow)),
    ("Quit", || Box::new(Quit)),
];

fn main() {
    // Git and SSH start this program to ask for a password.
    if let Some(code) = ::git::ask::answer() {
        std::process::exit(code);
    }
    // The same program is also the engine, in a process of its own.
    if let Some(result) = client::run_engine() {
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if updates::tells(installing::show) || updates::helper() {
        return;
    }
    // `--welcome` is from the time when the last project opened by itself.
    let named = env::args_os().skip(1).filter(|a| a != "--welcome");
    // Windows starts the program with all that was dropped on its icon.
    let (files, folders): (Vec<_>, Vec<_>) =
        named.map(PathBuf::from).partition(|path| path.is_file());
    let mut folders = folders.into_iter();
    let folder = folders.next();
    let more: Vec<_> = folders.chain(files).collect();
    if updates::install_ready(folder.as_deref()) {
        return;
    }
    updates::window_opens();
    let application = gpui_kit::application().with_assets(assets::Assets);
    let dropped = start::folders_from_the_system(&application);
    application.run(move |cx| {
        gpui_kit::init(cx);
        files::register_languages();
        let config = settings::folder();
        preferences::init(config.as_ref().map(|c| c.join("settings.toml")), cx);
        updating::init(cx);
        load_theme(cx);
        bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                updating::closed(cx);
                cx.quit();
            }
        })
        .detach();
        let history = config.map(|c| c.join("history.toml"));
        let others = windows::closed_by_an_update(history.as_deref());
        windows::init(history, cx);
        windows::open_from_the_system(dropped, cx);
        windows::open(folder, cx);
        windows::open_from_outside(more, cx);
        for folder in others {
            windows::open(Some(folder), cx);
        }
        if env::var_os("BLINKWRIGHT_MEASURE").is_none() {
            updating::start(updates::news(), cx);
            // After an update, the old skill would teach what is no longer true.
            cx.background_spawn(async { ::assistants::skill::renew() })
                .detach();
        }
    });
}

/// The menus, with the projects that were opened before.
fn menus(recent: Menu, misra: bool) -> Vec<Menu> {
    let item = MenuItem::separator;
    // Only for projects that want it.
    let misra = misra.then(|| {
        [
            MenuItem::action("Check MISRA C Rules", CheckMisra),
            MenuItem::action("Choose MISRA C Rules…", ChooseMisraRules),
        ]
    });
    let mut menus = vec![
        Menu::new("Blinkwright").items([
            MenuItem::action("Check for Updates…", CheckForUpdates),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::action("Set Up Step by Step…", OpenGuide),
            item(),
            MenuItem::action("Quit Blinkwright", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Project…", NewProject),
            MenuItem::action("New File…", NewFile),
            MenuItem::action("New Window", NewWindow),
            MenuItem::action("Open Folder…", OpenFolder),
            MenuItem::submenu(recent),
            MenuItem::action("Go to File or Command…", QuickOpen),
            item(),
            MenuItem::action("Save", Save),
            MenuItem::action("Save All", SaveAll),
            MenuItem::action("Show Recovery Copies", RevealRecovery),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
            item(),
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            item(),
            MenuItem::action("Find", input::Search),
            MenuItem::action("Search in the Project", SearchProject),
            MenuItem::action("Replace in the Project", ReplaceProject),
            MenuItem::action("Format File", FormatFile),
            item(),
            MenuItem::action("Comment or Uncomment Lines", ToggleComment),
            MenuItem::action("Duplicate Lines", DuplicateLines),
            MenuItem::action("Move Lines Up", MoveLinesUp),
            MenuItem::action("Move Lines Down", MoveLinesDown),
            item(),
            MenuItem::action(
                "Correct the Problem in This Line…",
                input::ToggleCodeActions,
            ),
            MenuItem::action("Rename Everywhere…", RenameSymbol),
        ]),
        Menu::new("View").items([
            MenuItem::action("Edit Layout", EditMode),
            MenuItem::action("Debug Layout", DebugMode),
            MenuItem::action("Two Files Side by Side", SplitEditor),
            item(),
            MenuItem::action("Fold or Unfold This Block", ToggleFold),
            MenuItem::action("Fold All Blocks", FoldAll),
            MenuItem::action("Unfold All Blocks", UnfoldAll),
            item(),
            MenuItem::action("Problems", ToggleProblems),
            MenuItem::action("Terminal", ToggleTerminal),
            MenuItem::action("Light or Dark Colors", ToggleTheme),
        ]),
        Menu::new("Go").items([
            MenuItem::action("Back", GoBack),
            MenuItem::action("Forward", GoForward),
            MenuItem::action("Definition", input::GoToDefinition),
            MenuItem::action("Header or Source", SwitchHeader),
            MenuItem::action("Function in This File…", GoToFunction),
            MenuItem::action("Name in This File…", GoToSymbol),
            MenuItem::action("All Uses of a Name", FindUses),
            MenuItem::action("Who Calls This Function", FindCallers),
        ]),
        Menu::new("Project").items(
            [
                MenuItem::action("Build", Build),
                MenuItem::action("Cancel Build", CancelBuild),
                MenuItem::action("Write the Program without Debugging", WriteProgram),
                MenuItem::action("Serial Port", ShowSerial),
                item(),
                MenuItem::action("Analyze the Source", AnalyzeCode),
            ]
            .into_iter()
            .chain(misra.into_iter().flatten())
            .chain([
                MenuItem::action("Firmware Size…", ShowSize),
                MenuItem::action("Export Firmware…", ExportFirmware),
                MenuItem::action("Build Commands…", ShowBuildPlan),
                MenuItem::action("Build Options…", ShowBuildOptions),
                MenuItem::action("Build Profiles…", ShowProfiles),
                MenuItem::action("Programs of the Build…", ShowImages),
                MenuItem::action("Tests…", ShowTests),
                MenuItem::action("Update a Device…", UpdateDevice),
                MenuItem::action("Devices and Pins…", ShowDevices),
                MenuItem::action("Memory…", ShowMemory),
                MenuItem::action("Project Settings…", OpenProjectSettings),
            ]),
        ),
        Menu::new("Git").items([
            MenuItem::action("Commit…", ShowGit),
            MenuItem::action("Pull", GitPull),
            MenuItem::action("Push", GitPush),
            MenuItem::action("Look for New Commits", GitFetch),
            item(),
            MenuItem::action("New Branch…", NewBranch),
            MenuItem::action("Put Changes Aside", StashChanges),
            item(),
            MenuItem::action("History", ShowHistory),
            MenuItem::action("History of This File", FileHistory),
            MenuItem::action("Changes in This File", FileChanges),
            MenuItem::action("Who Wrote This Line", WhoWrote),
            item(),
            MenuItem::action("Clone a Repository…", CloneRepository),
        ]),
        Menu::new("Debug").items([
            MenuItem::action("Debug, Run or Halt", RunOrHalt),
            MenuItem::action("Attach to the Running Program", Attach),
            MenuItem::action("Which Commit Is on the Chip?", IdentifyProgram),
            MenuItem::action("Read the Option Bytes…", ReadOptionBytes),
            MenuItem::action("Erase the Chip…", EraseChip),
            MenuItem::action("Restart the Program", Restart),
            MenuItem::action("Stop Debugging", StopDebugging),
            item(),
            MenuItem::action("Save the State of the Chip…", SaveState),
            MenuItem::action("Open a Saved State…", OpenState),
            item(),
            MenuItem::action("Step Over", StepOver),
            MenuItem::action("Step Into", StepInto),
            MenuItem::action("Step Out", StepOut),
            MenuItem::action("Run to the Cursor", RunToCursor),
            item(),
            MenuItem::action("Set or Remove a Breakpoint", ToggleBreakpoint),
            MenuItem::action("Breakpoint with a Condition or a Message…", EditBreakpoint),
            MenuItem::action("Stop When a Variable Changes…", StopAtVariable),
            MenuItem::action("Remove All Breakpoints", ClearBreakpoints),
            MenuItem::action("Watch the Selected Variable", WatchSelection),
        ]),
    ];
    // macOS adds the list of the windows to a menu with this name.
    if cfg!(target_os = "macos") {
        menus.push(Menu::new("Window").items([
            MenuItem::action("Minimize", MinimizeWindow),
            MenuItem::action("Zoom", ZoomWindow),
        ]));
    }
    menus
}

fn load_theme(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(include_str!("theme.json"))
        .expect("the built-in theme is valid");
    let find = |name: &str, cx: &App| ThemeRegistry::global(cx).themes()[name].clone();
    let (dark, light) = (find("Blinkwright Dark", cx), find("Blinkwright Light", cx));
    Theme::update(cx, |theme| {
        theme.dark_theme = dark;
        theme.light_theme = light;
        // Every blink repaints the window, so it stops when nobody types.
        theme.cursor_blink = CursorBlink::blinking(Duration::from_millis(500))
            .with_idle_timeout(Duration::from_secs(5));
    });
    Theme::change(ThemeMode::Dark, None, cx);
}

/// A shortcut with Command on macOS and Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! main_key {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! main_key {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

/// Gives the terminal the keys that otherwise mean the window.
fn free_keys_for_the_terminal(cx: &mut App) {
    let terminal = Some(shell::CONTEXT);
    let mut keys = vec!["tab", "shift-tab"];
    if !cfg!(target_os = "macos") {
        // What the window uses itself. Shells need Ctrl with these.
        keys.extend([
            "ctrl-b",
            // The component library copies with it in the whole window.
            "ctrl-c",
            "ctrl-d",
            "ctrl-k",
            "ctrl-n",
            "ctrl-o",
            "ctrl-p",
            "ctrl-q",
            "ctrl-s",
            "ctrl-t",
            "ctrl-w",
            "ctrl-\\",
            "alt-left",
            "alt-right",
        ]);
    }
    cx.bind_keys(
        keys.into_iter()
            .map(|key| KeyBinding::new(key, NoAction, terminal)),
    );
    let (copy, paste) = if cfg!(target_os = "macos") {
        ("cmd-c", "cmd-v")
    } else {
        ("ctrl-shift-c", "ctrl-shift-v")
    };
    cx.bind_keys([
        KeyBinding::new(copy, input::Copy, terminal),
        KeyBinding::new(paste, input::Paste, terminal),
    ]);
}

fn bind_keys(cx: &mut App) {
    free_keys_for_the_terminal(cx);
    cx.bind_keys([
        KeyBinding::new(main_key!("o"), OpenFolder, None),
        KeyBinding::new(main_key!("n"), NewFile, None),
        KeyBinding::new(main_key!("shift-n"), NewWindow, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new(main_key!("s"), Save, None),
        KeyBinding::new(main_key!("alt-s"), SaveAll, None),
        KeyBinding::new(main_key!("p"), QuickOpen, None),
        KeyBinding::new(main_key!("shift-p"), QuickOpen, None),
        KeyBinding::new(main_key!("shift-f"), SearchProject, None),
        KeyBinding::new(main_key!("shift-h"), ReplaceProject, None),
        KeyBinding::new(main_key!("shift-m"), ToggleProblems, None),
        KeyBinding::new(main_key!(","), OpenSettings, None),
        KeyBinding::new(main_key!("alt-,"), OpenProjectSettings, None),
        KeyBinding::new("ctrl-space", input::ShowCompletions, Some("Input")),
        // macOS can use Ctrl+Space to change the keyboard language.
        #[cfg(target_os = "macos")]
        KeyBinding::new("alt-escape", input::ShowCompletions, Some("Input")),
        KeyBinding::new("f12", input::GoToDefinition, Some("Input")),
        KeyBinding::new("ctrl--", GoBack, None),
        KeyBinding::new("ctrl-shift--", GoForward, None),
        // On macOS these move by a word.
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("alt-left", GoBack, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("alt-right", GoForward, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("alt-left", GoBack, Some("Code > Input")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("alt-right", GoForward, Some("Code > Input")),
        KeyBinding::new(main_key!("alt-o"), GoToFunction, None),
        KeyBinding::new(main_key!("shift-o"), GoToSymbol, None),
        KeyBinding::new("shift-f12", FindUses, None),
        KeyBinding::new("shift-alt-h", FindCallers, None),
        KeyBinding::new("f2", RenameSymbol, None),
        KeyBinding::new("f4", SwitchHeader, None),
        KeyBinding::new("shift-alt-f", FormatFile, None),
        // Only for code, not for other fields such as the commit message.
        KeyBinding::new(main_key!("/"), ToggleComment, Some("Code > Input")),
        // Goes on to the editor, which indents, if there is no parameter.
        KeyBinding::new("tab", NextParameter, Some("Code > Input")),
        KeyBinding::new(main_key!("d"), DuplicateLines, Some("Code > Input")),
        KeyBinding::new(main_key!("alt-["), ToggleFold, Some("Code > Input")),
        KeyBinding::new("alt-up", MoveLinesUp, Some("Code > Input")),
        KeyBinding::new("alt-down", MoveLinesDown, Some("Code > Input")),
        KeyBinding::new(main_key!("w"), CloseTab, None),
        KeyBinding::new(main_key!("\\"), SplitEditor, None),
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        KeyBinding::new("alt-f12", ToggleTerminal, None),
        KeyBinding::new(main_key!("1"), EditMode, None),
        KeyBinding::new(main_key!("2"), DebugMode, None),
        KeyBinding::new("f5", RunOrHalt, None),
        KeyBinding::new("shift-f5", StopDebugging, None),
        KeyBinding::new(main_key!("shift-f5"), Restart, None),
        KeyBinding::new("f7", Build, None),
        KeyBinding::new(main_key!("b"), Build, None),
        KeyBinding::new("f10", StepOver, None),
        KeyBinding::new("f11", StepInto, None),
        KeyBinding::new("shift-f11", StepOut, None),
        KeyBinding::new("ctrl-f10", RunToCursor, None),
        KeyBinding::new("shift-f9", WatchSelection, None),
        KeyBinding::new("f9", ToggleBreakpoint, None),
        KeyBinding::new("ctrl-f9", EditBreakpoint, None),
        KeyBinding::new(main_key!("shift-l"), ToggleTheme, None),
        KeyBinding::new(main_key!("k"), ShowGit, None),
        KeyBinding::new(main_key!("t"), GitPull, None),
        KeyBinding::new(main_key!("shift-k"), GitPush, None),
        KeyBinding::new(main_key!("q"), Quit, None),
    ]);
}
