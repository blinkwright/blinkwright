//! The tools, with everything that an assistant has to know about them.

use std::time::Duration;

use api::*;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    Level,
    chip::{Chip, Result},
    question::Question,
    versions,
};

/// Long lists cost an assistant a lot and help it little.
const BOARD: &str = "An ID of find_boards, such as nucleo-g071rb, stm32g071rb-hal, pico or nrf54l15dk/nrf54l15/cpuapp";
const MOST_OPTIONS: usize = 60;
const MOST_DEVICES: usize = 20;
const MOST_ENTRIES: usize = 100;
const MOST_MEMBERS: usize = 40;
const MOST_INSTRUCTIONS: usize = 400;
const MOST_FRAMES: usize = 20;
const MOST_LINES: usize = 200;
/// Tests of which the log is told.
const MOST_LOGS: usize = 5;
const MOST_BYTES: u32 = 4096;
/// Variables take much more text than bytes.
const MOST_DESCRIBED: u32 = 512;
const MOST_PATCH: usize = 1000;
/// Points of a recording, after the statistics of all of them.
const MOST_POINTS: usize = 40;
const LONGEST_WAIT: f64 = 60.0;
const STEP_TIME: Duration = Duration::from_secs(10);

pub struct Tool {
    pub name: &'static str,
    title: &'static str,
    pub level: Level,
    description: &'static str,
    properties: fn() -> Value,
    required: &'static [&'static str],
    pub run: fn(&mut Chip, Value) -> Result<Value>,
}

impl Tool {
    /// What this call needs. Tests on the connected chip replace its program.
    pub fn level_for(&self, arguments: &Value) -> Level {
        if self.name == "run_tests" && arguments["device"] == true {
            return Level::Modify;
        }
        self.level
    }
}

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

pub fn describe(level: Level) -> Vec<Value> {
    let allowed = TOOLS.iter().filter(|tool| tool.level <= level);
    let describe = |tool: &Tool| {
        json!({
            "name": tool.name,
            "title": tool.title,
            "description": tool.description,
            "inputSchema": {
                "type": "object",
                "properties": (tool.properties)(),
                "required": tool.required,
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": tool.level == Level::Observe,
                "destructiveHint": tool.level == Level::Modify,
                "openWorldHint": tool.name == "install_starter_tool",
            },
        })
    };
    allowed.map(describe).collect()
}

fn workspace_file(chip: &Chip, file: &str) -> Result<std::path::PathBuf> {
    let root = dunce::canonicalize(chip.path(".")).map_err(|e| e.to_string())?;
    let relative = std::path::Path::new(file);
    if !relative
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        || file.contains([':', '\\'])
    {
        return Err("Use a workspace-relative path with forward slashes.".into());
    }
    let path = dunce::canonicalize(root.join(relative)).map_err(|e| e.to_string())?;

    if !path.starts_with(&root) {
        return Err("Choose a file inside this workspace.".into());
    }
    Ok(path)
}

/// A file that may not exist yet, inside the workspace even through links.
fn new_workspace_file(chip: &Chip, file: &str) -> Result<std::path::PathBuf> {
    let parts: Vec<_> = std::path::Path::new(file).components().collect();
    if parts.is_empty()
        || !parts
            .iter()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        || file.contains([':', '\\'])
    {
        return Err("Use a workspace-relative path with forward slashes.".into());
    }
    let root = dunce::canonicalize(chip.path(".")).map_err(|e| e.to_string())?;
    let path = root.join(file);
    // Links count as existing here, also those that lead nowhere.
    let there = path
        .ancestors()
        .find(|part| part.symlink_metadata().is_ok())
        .and_then(|part| dunce::canonicalize(part).ok());
    if there.is_none_or(|part| !part.starts_with(&root)) {
        return Err("Choose a place inside this workspace.".into());
    }
    Ok(path)
}

fn workspace_binary(chip: &Chip, file: &str) -> Result<std::path::PathBuf> {
    let path = workspace_file(chip, file)?;
    if !project::bytes::binary(&path) {
        return Err("Choose a binary image inside this workspace.".into());
    }
    Ok(path)
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "list_build_profiles",
        title: "List build profiles",
        level: Level::Observe,
        description: "List the builds of a Zephyr project that lie side by side, each with its folder, board and files, or explicit visible CMake configure/build preset pairs, with the commands they would run. Does not execute them.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListBuildProfiles {})?)
        },
    },
    Tool {
        name: "select_build_profile",
        title: "Select a build profile",
        level: Level::Modify,
        description: "Choose a listed build profile. A CMake preset also needs its workspace-relative ELF or AXF path as `program`, one of Zephyr does not. `standard` is the build of Zephyr without a profile. Disconnect the chip and finish ongoing builds first. Does not build or write flash.",
        properties: || json!({"name":{"type":"string"},"program":{"type":"string"}}),
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Selection {
                name: String,
                #[serde(default)]
                program: String,
            }
            let Selection { name, program } = read(arguments)?;
            chip.ask(SelectBuildProfile { name, program })?;
            Ok(json!({"selected":true}))
        },
    },
    Tool {
        name: "add_build_profile",
        title: "Add a build profile",
        level: Level::Modify,
        description: "Add a build of a Zephyr project beside the others, in a folder of its own: for another `board`, or with options of `kind` release or debug in a file `<name>.conf`. Does not select or build it.",
        properties: || {
            json!({"name":{"type":"string","description":"Such as release"},
            "board":{"type":"string","description":"Zephyr's name of the board. Without it, that of the project"},
            "kind":{"type":"string","enum":["same","release","debug"]}})
        },
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct New {
                name: String,
                #[serde(default)]
                board: String,
                #[serde(default)]
                kind: api::ProfileKind,
            }
            let New { name, board, kind } = read(arguments)?;
            chip.ask(AddBuildProfile { name, board, kind })?;
            to_json(&chip.ask(ListBuildProfiles {})?)
        },
    },
    Tool {
        name: "remove_build_profile",
        title: "Remove a build profile",
        level: Level::Modify,
        description: "Remove a build profile of a Zephyr project with its build folder. Files that somebody changed stay, and are returned.",
        properties: || json!({"name":{"type":"string"}}),
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Old {
                name: String,
            }
            let Old { name } = read(arguments)?;
            Ok(json!({"kept_files": chip.ask(RemoveBuildProfile { name })?}))
        },
    },
    Tool {
        name: "list_images",
        title: "List the programs of a build",
        level: Level::Observe,
        description: "What the last build of a Zephyr project made: its program, a bootloader and those for other cores, each with its files, size and version, and with which key updates are signed. `public_key` means that everybody can sign one: tell the user before devices are given away. `needs_own_port` means that Blinkwright cannot write it yet.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListImages {})?)
        },
    },
    Tool {
        name: "create_signing_key",
        title: "Create a key for updates",
        level: Level::Modify,
        description: "Make a key of its own for a Zephyr project with MCUboot, and sign with it from the next build on. Never replaces a key. Ask the user first, and tell them to keep a copy: without it nobody can update devices with this bootloader, and devices with the old bootloader need the new one once. Do not read or show the key.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            Ok(json!({"key": chip.ask(CreateSigningKey {})?, "next": "Build the project"}))
        },
    },
    Tool {
        name: "list_device_images",
        title: "List the programs of a device",
        level: Level::Observe,
        description: "The programs in the slots of a running device with MCUboot, asked over its serial port with MCUmgr. `runs` without `confirmed` means that it is on trial: after the next restart the old one is back.",
        properties: device_port,
        required: &[],
        run: |chip, arguments| {
            let DevicePort { port, baud } = read(arguments)?;
            let keep = false;
            to_json(&chip.ask(ListDeviceImages { port, baud, keep })?)
        },
    },
    Tool {
        name: "list_bluetooth",
        title: "List devices near over Bluetooth",
        level: Level::Observe,
        description: "Devices that others can connect with over Bluetooth, the nearest first. Takes 4 seconds. `takes_updates` is true if a device says that update_device works with it. Many that take updates do not say so. The first time, macOS asks the user for permission.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListBluetooth {})?)
        },
    },
    Tool {
        name: "keep_device_image",
        title: "Keep the program of a device",
        level: Level::Modify,
        description: "Confirm the program that runs on a device with MCUboot, so that its bootloader does not go back to the old one. Only after it was seen to work.",
        properties: device_port,
        required: &[],
        run: |chip, arguments| {
            let DevicePort { port, baud } = read(arguments)?;
            let keep = true;
            to_json(&chip.ask(ListDeviceImages { port, baud, keep })?)
        },
    },
    Tool {
        name: "keep_radio",
        title: "Keep the radio alive at a breakpoint",
        level: Level::Modify,
        description: "Let the radio and all interrupts go on while the program waits at a breakpoint, or not. Needs a J-Link and a Cortex-M3 or larger. Adds the options that a Zephyr project needs, or removes them, and returns the files that changed. Then build and start debugging again. A breakpoint inside an interrupt crashes the program while this is on.",
        properties: || json!({"on": {"type": "boolean"}}),
        required: &["on"],
        run: |chip, arguments| to_json(&chip.ask(read::<KeepRadio>(arguments)?)?),
    },
    Tool {
        name: "prepare_updates",
        title: "Let a project take updates",
        level: Level::Modify,
        description: "Add the bootloader MCUboot and MCUmgr over the serial port to the options of a Zephyr project, where they are missing. Returns the files that changed. Then build, and write the program once with a debug probe: update_device works from the next version on.",
        properties: || json!({"bluetooth": {"type": "boolean", "description": "Over Bluetooth instead. The program must already use it with CONFIG_BT_PERIPHERAL. Anybody near can then send a program that is signed with the right key"}}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Wanted {
                #[serde(default)]
                bluetooth: bool,
            }
            let Wanted { bluetooth } = read(arguments)?;
            to_json(&chip.ask(TakeUpdates { bluetooth })?)
        },
    },
    Tool {
        name: "update_device",
        title: "Update a device",
        level: Level::Modify,
        description: "Send the update of the last Zephyr build to a running device over its serial port or Bluetooth, start it and check that it runs. Needs no debug probe, but MCUboot and a running program with MCUmgr. Can take minutes. With `on_trial`, the old program is back after the next restart, unless keep_device_image is called.",
        properties: || {
            let mut all = device_port();
            all["file"] = text("Another update, seen from the project");
            all["on_trial"] = json!({"type": "boolean", "description": "Do not keep it yet"});
            all
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Wanted {
                #[serde(default)]
                port: String,
                baud: Option<u32>,
                #[serde(default)]
                file: String,
                #[serde(default)]
                on_trial: bool,
            }
            let wanted: Wanted = read(arguments)?;
            to_json(&chip.ask(UpdateDevice {
                port: wanted.port,
                baud: wanted.baud,
                file: wanted.file,
                on_trial: wanted.on_trial,
            })?)
        },
    },
    Tool {
        name: "list_tests",
        title: "List the tests",
        level: Level::Observe,
        description: "The tests of a Zephyr project, each with its folder, and the `board` on which run_tests would run them, with a `note` if it is not that of the project.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListTests {})?)
        },
    },
    Tool {
        name: "create_test",
        title: "Create a first test",
        level: Level::Modify,
        description: "Write a small test that passes into tests/first of a Zephyr project, to begin with. Never replaces a file. Then change its source and call run_tests.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            Ok(json!({"source": chip.ask(CreateTest {})?}))
        },
    },
    Tool {
        name: "build_hooks",
        title: "Local build hooks",
        level: Level::Observe,
        description: "Report enabled local build stages and the number of ordered programs without disclosing their commands or arguments. Only the local user can authorize programs.",
        properties: || json!({}),
        required: &[],
        run: |chip, _| {
            let hooks = settings::hooks::Hooks::load(&chip.path(".")).map_err(|e| e.to_string())?;
            Ok(json!({
                "before": !hooks.before.is_empty(),
                "after": !hooks.after.is_empty(),
                "before_count": hooks.before.len(),
                "after_count": hooks.after.len()
            }))
        },
    },
    Tool {
        name: "preview_file",
        title: "Preview firmware source",
        level: Level::Observe,
        description: "Preview compiler, linker and export options of an STM32 starter or a CubeMX project, or custom sections without writing. Inspect Markdown, Intel HEX, GNU ld regions or linker map output sections. Compare two maps, keep room for a bootloader or settings (set_aside), edit a region, split RAM, place STM32 .data and .bss or reserve heap and stack or declare a reserved range in a validated linker draft without writing it.",
        properties: || {
            let region = json!({"type":"object","properties":{"name":{"type":"string"},"origin":{"type":"string"},"length":{"type":"string"}},"required":["name","origin","length"]});
            json!({"file":{"type":"string"},"address":{"type":"string","description":"Show only the Intel HEX record with this address, such as 0x08004000"},"compare":{"type":"string","description":"Newer GNU ld map to compare with the first file"},"offset":{"type":"integer","minimum":0,"description":"First preview block"},"limit":{"type":"integer","minimum":1,"maximum":100,"description":"Number of preview blocks"},"region":region,"reserve":region,
            "set_aside":{"type":"object","description":"Keep a part of a region free, for a bootloader or settings. The addresses follow","properties":{"region":{"type":"string","description":"Such as FLASH"},"name":{"type":"string","description":"Such as BOOT"},"size":{"type":"string","description":"Such as 32 KB"},"side":{"enum":["start","end"]}},"required":["region","name","size","side"],"additionalProperties":false},
            "resize":{"type":"object","description":"Another size for a region. What is kept free takes from the region beside it","properties":{"name":{"type":"string"},"size":{"type":"string"}},"required":["name","size"],"additionalProperties":false},
            "give_back":{"type":"string","description":"Name of a region that was kept free. Its space goes to the region beside it"},
            "place":{"type":"object","properties":{"data":{"type":"string"},"bss":{"type":"string"}},"required":["data","bss"],"additionalProperties":false},
            "section":{"type":"object","properties":{"name":{"type":"string"},"region":{"type":"string","description":"FLASH for constants, RAM banks for uninitialized buffers"}},"required":["name","region"],"additionalProperties":false},
            "remove_section":{"type":"string"},
            "compiler":{"type":"object","properties":{
               "optimization":{"enum":["default","Og","O0","O1","O2","O3","Os"]},
               "debug":{"enum":["g0","g1","g3"]},"warnings":{"enum":["basic","extra","strict"]},
               "lto":{"type":"boolean"},"defines":{"type":"array","items":{"type":"string"}},"includes":{"type":"array","items":{"type":"string"}},
               "gc_sections":{"type":"boolean","description":"Remove unused functions and variables"},
               "nano":{"type":"boolean","description":"Use newlib-nano"},"float_printf":{"type":"boolean","description":"Print decimals with newlib-nano"},
               "c_heap":{"type":"boolean","description":"Start the C library heap after .bss, for printf and malloc. No limit check"},
               "libraries":{"type":"array","items":{"type":"string"},"description":"Names without -l"},
               "linker_flags":{"type":"array","items":{"type":"string"},"description":"Each starts with -Wl,"},
               "map":{"enum":["off","on","cross"]},"memory_usage":{"type":"boolean"},
               "hex":{"type":"boolean"},"bin":{"type":"boolean"},"bin_fill":{"enum":["00","FF"]},
               "export_name":{"type":"string","description":"Name of the HEX and BIN files without extension"}
            },"additionalProperties":false},
            "split_ram":{"type":"object","properties":{"name":{"type":"string"},"length":{"type":"string"}},"required":["name","length"],"additionalProperties":false},
            "heap_stack":{"type":"object","properties":{"heap":{"type":"string"},"stack":{"type":"string"}},"required":["heap","stack"],"additionalProperties":false}})
        },
        required: &["file"],
        run: |chip, args| {
            use project::linker::arrange;
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Edit {
                name: String,
                origin: String,
                length: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct HeapStack {
                heap: String,
                stack: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Place {
                data: String,
                bss: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct SplitRam {
                name: String,
                length: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Section {
                name: String,
                region: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct SetAside {
                region: String,
                name: String,
                size: String,
                side: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Resize {
                name: String,
                size: String,
            }
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Preview {
                set_aside: Option<SetAside>,
                resize: Option<Resize>,
                give_back: Option<String>,
                section: Option<Section>,
                remove_section: Option<String>,
                compiler: Option<serde_json::Value>,
                place: Option<Place>,
                split_ram: Option<SplitRam>,
                heap_stack: Option<HeapStack>,
                file: String,
                address: Option<String>,
                region: Option<Edit>,
                reserve: Option<Edit>,
                compare: Option<String>,
                offset: Option<usize>,
                limit: Option<usize>,
            }
            let Preview {
                set_aside,
                resize,
                give_back,
                section,
                remove_section,
                compiler,
                place,
                split_ram,
                heap_stack,
                file,
                address,
                region,
                reserve,
                compare,
                offset,
                limit,
            } = read(args)?;
            let edits = [
                set_aside.is_some(),
                resize.is_some(),
                give_back.is_some(),
                region.is_some(),
                reserve.is_some(),
                heap_stack.is_some(),
                place.is_some(),
                split_ram.is_some(),
                section.is_some(),
                remove_section.is_some(),
                compiler.is_some(),
            ]
            .into_iter()
            .filter(|v| *v)
            .count();
            let pages = offset.is_some() || limit.is_some();
            let views = usize::from(compare.is_some()) + usize::from(address.is_some());
            if edits + views > 1 || (edits == 1 || address.is_some()) && pages {
                return Err("Choose one draft or a paginated preview.".into());
            }
            let path = workspace_file(chip, &file)?;
            let text = project::preview::read(&path)?;
            if let Some(address) = address {
                let address = project::bytes::offset(&address)?;
                return to_json(&project::hex::find(&text, address)?);
            }
            let draft = if let Some(o) = compiler {
                Some(project::compiler::patch(&path, &text, o)?)
            } else if let Some(r) = set_aside {
                let (size, side) = (arrange::size(&r.size)?, arrange::Side::parse(&r.side)?);
                Some(arrange::set_aside(
                    &path, &text, &r.region, &r.name, size, side,
                )?)
            } else if let Some(r) = resize {
                let size = arrange::size(&r.size)?;
                Some(arrange::resize(&path, &text, &r.name, size)?)
            } else if let Some(name) = give_back {
                Some(arrange::give_back(&path, &text, &name)?)
            } else if let Some(r) = section {
                Some(project::linker::custom::draft(
                    &path,
                    &text,
                    &r.name,
                    Some(&r.region),
                )?)
            } else if let Some(name) = remove_section {
                Some(project::linker::custom::draft(&path, &text, &name, None)?)
            } else if let Some(r) = place {
                Some(project::linker::ram::place(&path, &text, &r.data, &r.bss)?)
            } else if let Some(r) = split_ram {
                Some(project::linker::ram::split(
                    &path, &text, &r.name, &r.length,
                )?)
            } else if let Some(r) = heap_stack {
                Some(project::linker::ram::draft(
                    &path, &text, &r.heap, &r.stack,
                )?)
            } else if let Some(r) = region {
                Some(project::preview::linker_draft(
                    &path, &text, &r.name, &r.origin, &r.length,
                )?)
            } else if let Some(r) = reserve {
                Some(project::preview::reserve_draft(
                    &path, &text, &r.name, &r.origin, &r.length,
                )?)
            } else {
                None
            };
            if let Some(draft) = draft {
                if draft.len() > 65536 {
                    return Err("Use CLI preview for scripts over 64 KiB.".into());
                }
                return Ok(json!({"draft":draft}));
            }
            let blocks = if let Some(after) = compare {
                project::preview::compare_maps(&path, &text, &workspace_file(chip, &after)?)?
            } else {
                project::preview::blocks(&path, &text)?
            };
            let offset = offset.unwrap_or(0);
            let limit = limit.unwrap_or(MOST_ENTRIES);
            if offset > blocks.len() || !(1..=MOST_ENTRIES).contains(&limit) {
                return Err(
                    "Use an offset within the preview and a limit between 1 and 100.".into(),
                );
            }
            let end = (offset + limit).min(blocks.len());
            let result = json!({
                "total": blocks.len(),
                "offset": offset,
                "blocks": &blocks[offset..end],
                "next_offset": (end < blocks.len()).then_some(end)
            });
            if result.to_string().len() > 65536 {
                return Err(
                    "Reduce the preview limit or use CLI preview for larger reports.".into(),
                );
            }
            Ok(result)
        },
    },
    Tool {
        name: "firmware_size",
        title: "Firmware size",
        level: Level::Observe,
        description: "Flash and RAM of the built program by memory region, with the largest files and symbols. Reads the ELF file and the linker map next to it. Does not build.",
        properties: || {
            json!({"file":{"type":"string","description":"ELF file in the project. Default: the program of the project"},
                "limit":{"type":"integer","minimum":1,"maximum":100,"description":"Number of files and symbols, largest first. Default 20"}})
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Size {
                file: Option<String>,
                limit: Option<usize>,
            }
            let Size { file, limit } = read(arguments)?;
            let limit = limit.unwrap_or(20);
            if !(1..=MOST_ENTRIES).contains(&limit) {
                return Err("Use a limit between 1 and 100.".into());
            }
            let mut report = match file {
                Some(file) => project::size::read(&workspace_file(chip, &file)?)?,
                None => project::size::for_project(&chip.path("."))?,
            };
            let (files, symbols) = (report.files.len(), report.symbols.len());
            report.files.truncate(limit);
            report.symbols.truncate(limit);
            let cost = ::versions::cost(&chip.path("."), &report);
            let mut result = to_json(&report)?;
            result["since_commit"] = to_json(&cost.ok().flatten())?;
            result["total_files"] = json!(files);
            result["total_symbols"] = json!(symbols);
            Ok(result)
        },
    },
    Tool {
        name: "stack_by_call_path",
        title: "Stack by call path",
        level: Level::Observe,
        description: "Deepest call path of the built program and its stack, for the start, each interrupt, and functions that nothing calls directly such as tasks. Reads the machine code of an ELF file for Arm Cortex-M or 32-bit RISC-V, such as an ESP32-C6, and runs nothing. `at_least` tells why the real use can be higher. Interrupts can nest and each adds `interrupt_frame` bytes, which are 0 on RISC-V.",
        properties: || {
            json!({"file":{"type":"string","description":"ELF file in the project. Default: the program of the project"},
                "limit":{"type":"integer","minimum":1,"maximum":100,"description":"Number of entries. Default 20"}})
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Stack {
                file: Option<String>,
                limit: Option<usize>,
            }
            let Stack { file, limit } = read(arguments)?;
            let limit = limit.unwrap_or(20);
            if !(1..=MOST_ENTRIES).contains(&limit) {
                return Err("Use a limit between 1 and 100.".into());
            }
            let mut report = match file {
                Some(file) => project::stack::read(&workspace_file(chip, &file)?)?,
                None => project::stack::for_project(&chip.path("."))?,
            };
            let total = report.entries.len();
            report.entries.truncate(limit);
            let mut result = to_json(&report)?;
            result["total_entries"] = json!(total);
            Ok(result)
        },
    },
    Tool {
        name: "find_project_options",
        title: "Find options of Zephyr or ESP-IDF",
        level: Level::Observe,
        description: "Finds Kconfig options of a Zephyr or ESP-IDF project by words of their name \
                      or text, with value, help, range and choices. Without `search`, those that \
                      the project sets itself. `unavailable` has options that need others first. \
                      The project must have been built once.",
        properties: || json!({"search":{"type":"string","description":"For example `shell stack`"}}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                #[serde(default)]
                search: String,
            }
            let Search { search } = read(arguments)?;
            let mut config = chip.ask(ReadConfig {
                changes: Vec::new(),
                search: search.clone(),
            })?;
            config
                .entries
                .retain(|entry| match search.trim().is_empty() {
                    true => entry.own,
                    false => entry.matches(&search),
                });
            let total = config.entries.len();
            config.entries.truncate(MOST_OPTIONS);
            config.unavailable.truncate(MOST_OPTIONS);
            Ok(json!({
                "file": config.file, "total": total,
                "options": to_json(&config.entries)?,
                "unavailable": to_json(&config.unavailable)?,
            }))
        },
    },
    Tool {
        name: "change_project_options",
        title: "Change options of Zephyr or ESP-IDF",
        level: Level::Modify,
        description: "Changes Kconfig options in `prj.conf` or `sdkconfig`, and tells what else \
                      changes. Refuses values that the system would not accept, with the reason. \
                      Set `save` to false to only try. Build the project afterwards.",
        properties: || {
            json!({
                "changes": {"type":"array","minItems":1,"items":{"type":"object",
                    "properties":{"name":{"type":"string","description":"Without CONFIG_"},
                        "value":{"type":"string","description":"y, n, a number or a text"}},
                    "required":["name","value"]}},
                "save": {"type":"boolean","description":"Default true"},
            })
        },
        required: &["changes"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Arguments {
                changes: Vec<ConfigChange>,
                save: Option<bool>,
            }
            let Arguments { mut changes, save } = read(arguments)?;
            for change in &mut changes {
                if let Some(name) = change.name.strip_prefix("CONFIG_") {
                    change.name = name.into();
                }
            }
            let tried = chip.ask(ReadConfig {
                changes: changes.clone(),
                search: String::new(),
            })?;
            let saves = save != Some(false) && tried.problems.is_empty();
            if saves {
                chip.ask(SaveConfig { changes })?;
            }
            Ok(json!({
                "saved": saves, "file": tried.file,
                "effects": to_json(&tried.effects)?, "problems": tried.problems,
            }))
        },
    },
    Tool {
        name: "show_devicetree",
        title: "Show the devices of a Zephyr board",
        level: Level::Observe,
        description: "Devices of a Zephyr project from its devicetree, by words of their name, \
                      text, use or pin. Without `search`, those that are on, without their \
                      settings. Tells pins and which other devices share them. The project must \
                      have been built once.",
        properties: || json!({"search":{"type":"string","description":"For example `uart` or `PA5`"}}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                #[serde(default)]
                search: String,
            }
            let Search { search } = read(arguments)?;
            let mut tree = chip.ask(ReadDevices {
                additions: Vec::new(),
                changes: Vec::new(),
            })?;
            let has_words = !search.trim().is_empty();
            tree.devices.retain(|device| match has_words {
                true => device.matches(&search),
                false => device.on,
            });
            let total = tree.devices.len();
            if has_words {
                tree.devices.truncate(MOST_DEVICES);
            }
            for device in &mut tree.devices {
                if !has_words {
                    device.properties.clear();
                    device.help.clear();
                }
            }
            Ok(json!({
                "file": tree.file, "outdated": tree.outdated, "total": total,
                "devices": to_json(&tree.devices)?,
            }))
        },
    },
    Tool {
        name: "find_zephyr_parts",
        title: "Find parts that Zephyr has a driver for",
        level: Level::Observe,
        description: "Sensors, displays, memories and others for I2C and SPI, by words such as \
                      the name on the chip. `needs` tells which properties must be given.",
        properties: || json!({"search":{"type":"string"}}),
        required: &["search"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                search: String,
            }
            let Search { search } = read(arguments)?;
            let mut parts = chip.ask(api::FindParts { search })?;
            parts.truncate(MOST_DEVICES);
            Ok(json!({"parts": to_json(&parts)?}))
        },
    },
    Tool {
        name: "change_devicetree",
        title: "Change devices of a Zephyr board",
        level: Level::Modify,
        description: "Turns devices on or off and changes their properties in the overlay of a \
                      Zephyr project. Zephyr's own library checks the changes, and refused ones \
                      come back with the reason. Look at `warnings`: two devices can be the same \
                      hardware or use the same pin. Set `save` to false to only try. Build the \
                      project afterwards. `additions` connect parts of `find_zephyr_parts` to a \
                      bus. Take the address from the datasheet or the user, never guess it. If \
                      `options` come back, turn them on with `change_project_options`.",
        properties: || {
            json!({
                "additions": {"type":"array","items":{"type":"object",
                    "properties":{"compatible":{"type":"string"},
                        "bus":{"type":"string","description":"Like i2c0"},
                        "address":{"type":"integer","description":"On I2C, or the number of the select pin on SPI"},
                        "select":{"type":"string","description":"A new select pin on SPI, like P0.21"},
                        "name":{"type":"string"},
                        "properties":{"type":"array","items":{"type":"object",
                            "properties":{"name":{"type":"string"},"value":{"type":"string"}},
                            "required":["name","value"]}}},
                    "required":["compatible","bus","address"]}},
                "changes": {"type":"array","items":{"type":"object",
                    "properties":{"device":{"type":"string","description":"Like uart0, or a path"},
                        "property":{"type":"string","description":"Like current-speed, or status, or pin:UART_TX to move a signal"},
                        "value":{"type":"string","description":"okay or disabled for status, y or n \
                         for a switch, numbers, a text, or references like `&gpio0 13 1`"}},
                    "required":["device","property","value"]}},
                "save": {"type":"boolean","description":"Default true"},
            })
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Arguments {
                #[serde(default)]
                additions: Vec<api::NewDevice>,
                #[serde(default)]
                changes: Vec<DeviceChange>,
                save: Option<bool>,
            }
            let Arguments {
                additions,
                changes,
                save,
            } = read(arguments)?;
            if additions.is_empty() && changes.is_empty() {
                return Err("give `additions` or `changes`".into());
            }
            let tried = chip.ask(ReadDevices {
                additions: additions.clone(),
                changes: changes.clone(),
            })?;
            let saves = save != Some(false) && tried.problems.is_empty();
            if saves {
                chip.ask(SaveDevices { additions, changes })?;
            }
            Ok(json!({
                "saved": saves, "file": tried.file,
                "warnings": tried.warnings, "problems": tried.problems,
                "options": tried.options,
            }))
        },
    },
    Tool {
        name: "show_partitions",
        title: "Show the partitions of the flash",
        level: Level::Observe,
        description: "How the flash of a Zephyr project is divided: bootloader, slots for the \
                      program, settings and others, with offsets and sizes in bytes. The project \
                      must have been built once.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Nothing {}
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(api::ReadPartitions { changes: vec![] })?)
        },
    },
    Tool {
        name: "change_partitions",
        title: "Change the partitions of the flash",
        level: Level::Modify,
        description: "Divides the flash of a Zephyr project in another way, in its overlay and \
                      in the one of MCUboot if the project builds it. `resize` lets the slots \
                      for the program share what is left, `place` moves nothing else. Zephyr's \
                      own library checks the result. Tell the user the `warnings`: chips that \
                      are in use can lose their settings or need a new bootloader. Set `save` to \
                      false to only try. Build the project afterwards.",
        properties: || {
            json!({
                "changes": {"type":"array","minItems":1,"items":{"type":"object",
                    "properties":{
                        "do":{"type":"string","enum":["resize","place","add","remove","divide","reset"],
                            "description":"divide makes the usual partitions in an empty flash, reset goes back to those of the board"},
                        "name":{"type":"string","description":"Like storage_partition. For all but divide and reset"},
                        "size":{"type":"integer","description":"In bytes, for resize, place and add"},
                        "offset":{"type":"integer","description":"From the start of the memory, for place"},
                        "memory":{"type":"string","description":"For add and divide. Default: the flash with the program"}},
                    "required":["do"]}},
                "save": {"type":"boolean","description":"Default true"},
            })
        },
        required: &["changes"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Arguments {
                changes: Vec<api::PartitionChange>,
                save: Option<bool>,
            }
            let Arguments { changes, save } = read(arguments)?;
            if changes.is_empty() {
                return Err("give `changes`".into());
            }
            let tried = chip.ask(api::ReadPartitions {
                changes: changes.clone(),
            })?;
            let saves = save != Some(false) && tried.problems.is_empty();
            if saves {
                chip.ask(api::SavePartitions { changes })?;
            }
            let mut result = to_json(&tried)?;
            result["saved"] = saves.into();
            Ok(result)
        },
    },
    Tool {
        name: "export_firmware",
        title: "Export firmware",
        level: Level::Modify,
        description: "Write the built program as HEX or BIN files into the workspace, with its bootloader and extra images. Does not build. Existing files are refused unless `replace` is true.",
        properties: || {
            json!({"files":{"type":"array","minItems":1,"maxItems":8,"items":{"type":"string"},"description":"Workspace-relative paths that end in .hex or .bin"},
                "fill":{"type":"string","enum":["00","FF"],"description":"Byte between the parts of a BIN file. Default 00"},
                "program":{"type":"string","description":"ELF or HEX file in the workspace. Default: the program of the project"},
                "replace":{"type":"boolean","description":"Replace files that exist. Default false"}})
        },
        required: &["files"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Export {
                files: Vec<String>,
                fill: Option<String>,
                program: Option<String>,
                #[serde(default)]
                replace: bool,
            }
            let Export {
                files,
                fill,
                program,
                replace,
            } = read(arguments)?;
            if files.is_empty() || files.len() > 8 {
                return Err("Name one to eight files.".into());
            }
            let fill = match fill.as_deref() {
                None | Some("00") => 0,
                Some("FF") => 0xff,
                _ => return Err("Fill gaps with 00 or FF.".into()),
            };
            let paths = files
                .iter()
                .map(|file| new_workspace_file(chip, file))
                .collect::<Result<Vec<_>>>()?;
            if let Some(old) = paths
                .iter()
                .position(|path| path.exists())
                .filter(|_| !replace)
            {
                return Err(format!(
                    "{} exists. Choose another name, or set `replace` to true.",
                    files[old]
                ));
            }
            let image = match program {
                Some(program) => project::export::Image::read(&[workspace_file(chip, &program)?])?,
                None => project::export::Image::for_project(&chip.path("."))?,
            };
            let written = image.write(&paths, fill)?;
            Ok(
                json!({"sources": image.sources, "files": to_json(&written)?, "program_bytes": image.len()}),
            )
        },
    },
    Tool {
        name: "analyze_code",
        title: "Analyze the source",
        level: Level::Control,
        description: "Looks for mistakes in the C and C++ files of the last build with clang-tidy, by the rules in .clang-tidy or a selection for firmware. With `misra` it checks a part of the rules of MISRA C with Cppcheck, only in projects that switched it on. Changes nothing and needs no chip. `unread` names files that could not be checked, so an empty list of findings is no proof for them.",
        properties: || {
            json!({"files":{"type":"array","items":{"type":"string"},"description":"Source files in the project. Default: all of the last build, without folders of vendors"},
            "misra":{"type":"boolean","description":"Check MISRA C in place of probable mistakes"},
            "limit":{"type":"integer","minimum":1,"maximum":100,"description":"Number of findings, errors first. Default 50"}})
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Wanted {
                #[serde(default)]
                files: Vec<String>,
                #[serde(default)]
                misra: bool,
                limit: Option<usize>,
            }
            let Wanted {
                files,
                misra,
                limit,
            } = read(arguments)?;
            let rules = match misra {
                true => client::analysis::Rules::Misra,
                false => client::analysis::Rules::Mistakes,
            };
            let limit = limit.unwrap_or(50);
            if !(1..=MOST_ENTRIES).contains(&limit) {
                return Err("Use a limit between 1 and 100.".into());
            }
            let files = files.iter().map(|file| workspace_file(chip, file));
            let files = files.collect::<Result<Vec<_>>>()?;
            let stop = || chip.check_cancelled().is_err();
            let mut report = client::analysis::run(&chip.path("."), &files, rules, &stop)?;
            let total = report.findings.len();
            report.findings.truncate(limit);
            let mut result = to_json(&report)?;
            result["total_findings"] = json!(total);
            Ok(result)
        },
    },
    Tool {
        name: "misra_rules",
        title: "MISRA C rules",
        level: Level::Observe,
        description: "Whether the project checks MISRA C, which most do not want, in which edition, and the rules that analyze_code can check with `misra`, each on or off.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            misra(chip, &Default::default())
        },
    },
    Tool {
        name: "choose_misra_rules",
        title: "Choose MISRA C rules",
        level: Level::Modify,
        description: "Switches MISRA C on or off for this project, chooses its rules or the edition, and saves it in blinkwright.toml. Switch it on only if the user asks for MISRA C. Do not switch rules off only to have fewer findings: ask the user.",
        properties: || {
            json!({"check":{"type":"boolean","description":"Whether the project wants MISRA C at all"},
            "profile":{"type":"string","enum":client::analysis::PROFILES,"description":"Begin again with the rules that find mistakes, or with all"},
            "edition":{"type":"string","enum":["2012","2023","2025"]},
            "on":{"type":"array","items":{"type":"string"},"description":"Numbers such as 15.5"},
            "off":{"type":"array","items":{"type":"string"},"description":"Numbers such as 8.7"}})
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Choice {
                check: Option<bool>,
                profile: Option<String>,
                edition: Option<String>,
                #[serde(default)]
                on: Vec<String>,
                #[serde(default)]
                off: Vec<String>,
            }
            let Choice {
                check,
                profile,
                edition,
                on,
                off,
            } = read(arguments)?;
            let change = client::analysis::MisraChange {
                check,
                profile,
                edition,
                on,
                off,
            };
            misra(chip, &change)
        },
    },
    Tool {
        name: "build_plan",
        title: "Build plan",
        level: Level::Observe,
        description: "What a build would run: the build command, the hooks by program name, and the compiler and linker calls of the last build. Runs and changes nothing.",
        properties: || json!({"file":{"type":"string","description":"Return the full compiler call of up to 20 files whose path contains this text. Without it only file names are listed"}}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Wanted {
                file: Option<String>,
            }
            let Wanted { file } = read(arguments)?;
            let mut plan = client::build_plan::for_project(&chip.path("."))?;
            plan.hide_hook_arguments();
            if let Some(file) = &file {
                plan.sources.retain(|source| source.file.contains(file));
            }
            let total = plan.sources.len();
            plan.sources
                .truncate(if file.is_some() { 20 } else { MOST_ENTRIES });
            let mut result = to_json(&plan)?;
            if file.is_none() {
                result["sources"] = plan
                    .sources
                    .iter()
                    .map(|source| json!(source.file))
                    .collect();
            }
            result["total_sources"] = json!(total);
            Ok(result)
        },
    },
    Tool {
        name: "inspect_cubemx",
        title: "Inspect CubeMX project",
        level: Level::Observe,
        description: "Read the chip and proposed build command from one CubeMX project without running it.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&project::cubemx::inspect(&chip.path("."))?)
        },
    },
    Tool {
        name: "import_cubemx",
        title: "Import CubeMX project",
        level: Level::Modify,
        description: "Create a new blinkwright.toml for the chip returned by inspect_cubemx. No replacement, regeneration, build or programming.",
        properties: || json!({"expected_chip":{"type":"string"}}),
        required: &["expected_chip"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Import {
                expected_chip: String,
            }
            let Import { expected_chip } = read(arguments)?;
            to_json(&project::cubemx::import(&chip.path("."), &expected_chip)?)
        },
    },
    Tool {
        name: "generate_cubemx",
        title: "Generate CubeMX code again",
        level: Level::Modify,
        description: "Let STM32CubeMX write the files of the .ioc project in the current folder again, for example after a change of the .ioc file. It REMOVES code outside of USER CODE BEGIN and END, and places of features that are switched off. Commit first, and look at git_changes after it. Returns the changed files. Takes about 15 seconds. For an .ioc2 project, STM32CubeMX2 does it, and leaves files that the user changed as they are.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&client::cubemx::generate(&chip.path("."), &&*chip)?)
        },
    },
    Tool {
        name: "find_targets",
        title: "Connected boards and chips",
        level: Level::Observe,
        description: "Which boards and chips are connected to this computer, asked over every debug probe at the same time. Only reads, so their programs go on. `chip` and `board` are for the project file, and `device` is what the chip says if only its family is known. A probe that a debug session uses is reported as in use.",
        properties: || json!({}),
        required: &[],
        run: |_, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&client::find_targets()?)
        },
    },
    Tool {
        name: "show_drivers",
        title: "Versions of ST's drivers",
        level: Level::Observe,
        description: "The version of ST's HAL in a project that Blinkwright has made for an STM32, and all versions that ST has published, newest first. Asks GitHub.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&client::drivers::versions(&chip.path("."))?)
        },
    },
    Tool {
        name: "change_drivers",
        title: "Change the version of ST's drivers",
        level: Level::Modify,
        description: "Replace ST's HAL in the project with another version of show_drivers, newer or older, and download it from GitHub if needed. The behaviour of the firmware can change, so ask the user first. If the folder Drivers can have changes of the user, it is kept under the name in `kept`. Build the project after it.",
        properties: || json!({"version":{"type":"string","description":"Such as 1.28.3"}}),
        required: &["version"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Change {
                version: String,
            }
            let Change { version } = read(arguments)?;
            to_json(&client::drivers::change(
                &chip.path("."),
                &version,
                |_, _| true,
            )?)
        },
    },
    Tool {
        name: "inspect_project_import",
        title: "Inspect projects of other tools",
        level: Level::Observe,
        description: "Read the configurations of STM32CubeIDE, Keil and IAR projects and of a \
                      makefile of STM32CubeMX in the current folder: chip, sources, definitions, and what does not come along. \
                      Writes and runs nothing.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&project::import::inspect(&chip.path("."))?)
        },
    },
    Tool {
        name: "import_project",
        title: "Import a project of another tool",
        level: Level::Modify,
        description: "Import a configuration that inspect_project_import returned. It gets CMake \
                      files for GCC. A project of Keil or IAR also gets a startup file and a \
                      linker script, if its own ones can be read, or only settings to debug what \
                      the vendor tool builds. Replaces no file, builds nothing.",
        properties: || {
            json!({
                "file": text("The project file, if there are several"),
                "configuration": text("For example Debug"),
                "chip": text("The exact chip, if the project does not name it"),
                "debug_only": {"type": "boolean", "description": "Keil and IAR: keep building there, and only debug the program here"},
            })
        },
        required: &["configuration"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Import {
                file: Option<String>,
                configuration: String,
                chip: Option<String>,
                #[serde(default)]
                debug_only: bool,
            }
            let wanted: Import = read(arguments)?;
            let folder = chip.path(".");
            let found = project::import::inspect(&folder)?;
            let name = Some(wanted.configuration.as_str());
            let mut one = project::import::choose(found, wanted.file.as_deref(), name)?;
            if wanted.debug_only {
                one = one.debug_only();
            }
            let plan = project::import::plan(&folder, &one, wanted.chip.as_deref())?;
            project::import::apply(&folder, &plan)?;
            to_json(&plan)
        },
    },
    Tool {
        name: "read_binary_page",
        title: "Read a firmware file page",
        level: Level::Observe,
        description: "Read up to 256 bytes from a binary image inside this workspace. Offset is a file position, not a chip address.",
        properties: || json!({"file":{"type":"string"},"offset":{"type":"integer","minimum":0}}),
        required: &["file"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Page {
                file: String,
                #[serde(default)]
                offset: u64,
            }
            let Page { file, offset } = read(arguments)?;
            let path = workspace_binary(chip, &file)?;
            to_json(&project::bytes::read(&path, offset)?)
        },
    },
    Tool {
        name: "find_binary",
        title: "Find bytes in a firmware file",
        level: Level::Observe,
        description: "Search exact hexadecimal bytes from a file offset. Each call searches up to 16 MiB of start positions. Continue from next_offset, including overlapping matches.",
        properties: || json!({"file":{"type":"string"},"pattern":{"type":"string","description":"Hexadecimal byte pattern, e.g. DE AD BE EF"},"offset":{"type":"integer","minimum":0}}),
        required: &["file", "pattern"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                file: String,
                pattern: String,
                #[serde(default)]
                offset: u64,
            }
            let Search {
                file,
                pattern,
                offset,
            } = read(arguments)?;
            let path = workspace_binary(chip, &file)?;
            let pattern = project::bytes::pattern(&pattern)?;
            to_json(&project::bytes::search(&path, offset, &pattern)?)
        },
    },
    Tool {
        name: "compare_binary_pages",
        title: "Compare two firmware file pages",
        level: Level::Observe,
        description: "Compare up to 256 bytes at the same file offset in two binary images inside the workspace. Report changed and missing bytes independently of target memory.",
        properties: || json!({"before":{"type":"string"},"after":{"type":"string"},"offset":{"type":"integer","minimum":0}}),
        required: &["before", "after"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Pages {
                before: String,
                after: String,
                #[serde(default)]
                offset: u64,
            }
            let Pages {
                before,
                after,
                offset,
            } = read(arguments)?;
            let before = workspace_binary(chip, &before)?;
            let after = workspace_binary(chip, &after)?;
            to_json(&project::bytes::compare(&before, &after, offset)?)
        },
    },
    Tool {
        name: "list_chips",
        title: "Search chip catalogs",
        level: Level::Observe,
        description: "Search chip names, manufacturers, CubeMX references, packages and cores, exact debugger core device names, and SDK build target IDs. Return local source versions, starter IDs, declared build targets, reviewed memory ranges, discrepancies and historical flash and debug checks for exact chip/probe combinations. Returns up to 100 matches.",
        properties: || json!({"text":{"type":"string"}}),
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Search {
                #[serde(default)]
                text: String,
            }
            let text = read::<Search>(arguments)?.text.to_uppercase();
            let matches: Vec<_> = chip
                .ask(ListChips {})?
                .into_iter()
                .filter(|c| c.matches_catalog(&text))
                .collect();
            Ok(json!({"total":matches.len(),"chips":&matches[..matches.len().min(100)]}))
        },
    },
    Tool {
        name: "list_flash_loaders",
        title: "List loaders for external flash",
        level: Level::Observe,
        description: "ST's loaders for a flash memory beside the STM32 of the project, first those \
                      made for a board with exactly this chip. A loader drives the pins of its \
                      board, so it fits only the same wiring. Set its name, or a .stldr file, as \
                      `flash_loader` under `[target]` in blinkwright.toml. Then program_chip also \
                      writes the parts of the program that belong there.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListFlashLoaders {})?)
        },
    },
    Tool {
        name: "list_starters",
        title: "List firmware templates",
        level: Level::Observe,
        description: "The emulator, the chips of ESP-IDF, and Zephyr for a board of your own. All other chips and boards are found with find_boards.",
        properties: || json!({}),
        required: &[],
        run: |_, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&project::STARTERS)
        },
    },
    Tool {
        name: "find_boards",
        title: "Find a chip or board",
        level: Level::Observe,
        description: "Chips and boards of all manufacturers for which a new project can be made, by words from the name, chip, framework or manufacturer. Give `id` to create_project as board. One board can be there for several frameworks. Its SDK may not be installed yet: check_starter tells that. Returns up to 50.",
        properties: || json!({"search":{"type":"string","description":"Such as nrf54l15, nucleo g071 or pico"}}),
        required: &["search"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Find {
                search: String,
            }
            let Find { search } = read(arguments)?;
            let mut boards = client::setup::find_boards(&chip.path("."), &search);
            let count = boards.len();
            boards.truncate(50);
            Ok(json!({ "count": count, "boards": boards }))
        },
    },
    Tool {
        name: "find_hal_starters",
        title: "Find an STM32 for ST's HAL",
        level: Level::Observe,
        description: "Starters for STM32 chips and boards of ST with the HAL, by a part of the name such as G071 or DISCO. A board blinks its own light. No other program of ST is needed. Give `id` to create_project as board. Returns up to 50.",
        properties: || json!({"search":{"type":"string"}}),
        required: &["search"],
        run: |_, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Find {
                search: String,
            }
            let Find { search } = read(arguments)?;
            let found = project::find_hal_starters(&search);
            to_json(&found.into_iter().take(50).collect::<Vec<_>>())
        },
    },
    Tool {
        name: "find_cube_chips",
        title: "Find chips for CubeMX",
        level: Level::Observe,
        description: "STM32 chips, and boards of ST, for which the installed STM32CubeMX or STM32CubeMX2 can create a project, by a part of the name. With `asks`, CubeMX needs its window, and create_project refuses. Returns up to 50.",
        properties: || json!({"search":{"type":"string","description":"Such as G071"}}),
        required: &["search"],
        run: |_, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Find {
                search: String,
            }
            let Find { search } = read(arguments)?;
            let mut chips = project::find_cube_chips(&search);
            let count = chips.len();
            chips.truncate(50);
            Ok(json!({ "count": count, "chips": chips }))
        },
    },
    Tool {
        name: "find_zephyr_boards",
        title: "Find boards of Zephyr",
        level: Level::Observe,
        description: "Boards for which Zephyr or the nRF Connect SDK can build, by words from their name, chip or manufacturer. With `to_install`, no installed version has it yet. Give `id` to create_project as zephyr_board, with the starter zephyr. With `has_led`, the blink example works. Returns up to 50.",
        properties: || json!({"search":{"type":"string","description":"Such as nrf54l15 or Adafruit"}}),
        required: &["search"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Find {
                search: String,
            }
            let Find { search } = read(arguments)?;
            let mut boards = client::setup::find_zephyr_boards(&chip.path("."), &search);
            let count = boards.len();
            boards.truncate(50);
            Ok(json!({ "count": count, "boards": boards }))
        },
    },
    Tool {
        name: "find_zephyr_samples",
        title: "Find samples of Zephyr",
        level: Level::Observe,
        description: "Samples of the installed versions of Zephyr and of the nRF Connect SDK, by words from their name or description. Give `id` to create_project as sample. With `knows_board`, the files of the sample name the board: others may not build for it. Returns up to 50.",
        properties: || {
            json!({
                "search":{"type":"string","description":"Such as bluetooth uart"},
                "board":{"type":"string","description":"From find_zephyr_boards"}
            })
        },
        required: &["search", "board"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Find {
                search: String,
                board: String,
            }
            let Find { search, board } = read(arguments)?;
            let mut samples = client::samples::find(&chip.path("."), &board, &search);
            let count = samples.len();
            samples.truncate(50);
            Ok(json!({ "count": count, "samples": samples }))
        },
    },
    Tool {
        name: "list_zephyr_versions",
        title: "List versions of Zephyr",
        level: Level::Observe,
        description: "Installed versions of Zephyr and of Nordic's nRF Connect SDK, the one that builds this project (`used`), the one it asks for (`wanted`), the one that files of VS Code or west name (`named`), and those that the user can install (`available`). An old project often builds only with the version it was made with. Only the user installs one: in the project settings under Target, or with `blinkwright sdk install ncs-2.9.2` or `zephyr-4.4.3`.",
        properties: || json!({}),
        required: &[],
        run: |chip, _| to_json(&client::sdk::versions(&chip.path("."))),
    },
    Tool {
        name: "choose_zephyr_version",
        title: "Choose the version of Zephyr",
        level: Level::Modify,
        description: "Build this project with an installed version from now on. The next build begins from the beginning. An empty id leaves the choice to Blinkwright.",
        properties: || json!({"id":{"type":"string","description":"From list_zephyr_versions, such as ncs-2.9.2"}}),
        required: &["id"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Choose {
                id: String,
            }
            let Choose { id } = read(arguments)?;
            to_json(&client::sdk::choose(&chip.path("."), &id)?)
        },
    },
    Tool {
        name: "list_offline_archives",
        title: "List available offline packages",
        level: Level::Observe,
        description: "List package IDs, sizes and checksums supported by the local archive catalog. Only the user downloads or installs them.",
        properties: || json!({}),
        required: &[],
        run: |_, _| to_json(client::packages::archive_catalog()),
    },
    Tool {
        name: "check_build_lock",
        title: "Check saved build tools",
        level: Level::Observe,
        description: "Check blinkwright.lock against local build tools without starting them or installing anything.",
        properties: || json!({}),
        required: &[],
        run: |chip, _| {
            to_json(&client::lock::run(
                &chip.path("."),
                client::lock::Action::Check,
            )?)
        },
    },
    Tool {
        name: "manage_build_lock",
        title: "Manage saved build tools",
        level: Level::Modify,
        description: "Save a new blinkwright.lock, cache installed managed tools locally, restore missing copies, pause or resume the lock. Never overwrites an existing lock or installation.",
        properties: || json!({"action":{"type":"string","enum":["save","cache","restore","pause","resume"]}}),
        required: &["action"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Change {
                action: client::lock::Action,
            }
            let change: Change = read(arguments)?;
            to_json(&client::lock::run(&chip.path("."), change.action)?)
        },
    },
    Tool {
        name: "list_project_needs",
        title: "List what the project needs",
        level: Level::Observe,
        description: "What the open project needs to be built, whichever tool made it: Zephyr, nRF Connect SDK, ESP-IDF, Pico SDK, STM32CubeMX, STM32CubeIDE, Keil, IAR, CMake or make. Each entry of `checks` tells whether it was found. `first` is what to do before that. Call this if a build fails because something is not installed. Only the user installs the parts: in the project settings under What it needs, or with `blinkwright needs --install`.",
        properties: || json!({}),
        required: &[],
        run: |chip, _| to_json(&client::needs::needs(&chip.path("."))),
    },
    Tool {
        name: "list_packages",
        title: "List installed packages",
        level: Level::Observe,
        description: "Packages and SDKs on this computer with their size in bytes, whether Blinkwright installed and uses them, and which projects opened lately ask for them. Only the user removes one: in Settings → Packages, or with `blinkwright packages remove <id>`.",
        properties: || json!({}),
        required: &[],
        run: |_, _| to_json(&client::packages::list(true, &client::lately::folders())),
    },
    Tool {
        name: "check_update",
        title: "Look for a newer Blinkwright",
        level: Level::Observe,
        description: "Whether there is a newer version of Blinkwright than this one, where its changes are described, and how the user installs it. Only the user installs it, because all windows close for that. Afterwards, the assistant has to start its connection to Blinkwright again.",
        properties: || json!({}),
        required: &[],
        run: |_, _| to_json(&updates::report()?),
    },
    Tool {
        name: "check_starter",
        title: "Check starter requirements",
        level: Level::Observe,
        description: "Check local tool discovery for one starter and list setup links and available download sizes. Does not execute tools.",
        properties: || json!({"board":{"type":"string","description":BOARD}}),
        required: &["board"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Check {
                board: String,
            }
            let Check { board } = read(arguments)?;
            let folder = chip.path(".");
            to_json(&client::setup::target(&folder, &board)?.check(&folder))
        },
    },
    Tool {
        name: "install_starter_tool",
        title: "Install a missing build tool",
        level: Level::Modify,
        description: "Download and install one missing managed build tool, ST's drivers for a family of STM32, or the Pico SDK, for this user. Use a package.id from check_starter. Does not install Zephyr or ESP-IDF, or execute project scripts. A package with a licence is refused, because only the user can accept it: tell the user to do so in the window or on the command line. The same holds for what needs the password of the user on Linux.",
        properties: || json!({"board":{"type":"string","description":BOARD},"package":{"type":"string"}}),
        required: &["board", "package"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Install {
                board: String,
                package: String,
            }
            let Install { board, package } = read(arguments)?;
            let folder = chip.path(".");
            let entry = project::starter(&board)?;
            chip.check_cancelled()?;
            // Only the user can accept a licence, not an assistant.
            client::setup::install_package(&folder, entry, &package, false, |bytes| {
                let text = format!("Downloaded {} MB", bytes / 1_000_000);
                chip.doing().says(&text);
                chip.check_cancelled().is_ok()
            })?;
            to_json(&client::setup::check(&folder, entry))
        },
    },
    Tool {
        name: "git_changes",
        title: "Changed files",
        level: Level::Observe,
        description: "Files that changed since the last commit, with the number of lines, and what the changes cost in flash and RAM if the last commit was built on this computer. Without ignored files.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&::versions::changes(&chip.path("."))?)
        },
    },
    Tool {
        name: "git_diff",
        title: "Changed lines",
        level: Level::Observe,
        description: "The changed lines of one file since the last commit, as a patch. Only for files that git_changes lists.",
        properties: || json!({"path":{"type":"string","description":"As in git_changes"}}),
        required: &["path"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Diff {
                path: String,
            }
            let Diff { path } = read(arguments)?;
            let patch = ::versions::patch(&chip.path("."), &path)?;
            let lines = patch.lines().count();
            let shown: Vec<_> = patch.lines().take(MOST_PATCH).collect();
            Ok(
                json!({"path":path,"patch":shown.join("\n"),"lines":lines,"complete":lines<=MOST_PATCH}),
            )
        },
    },
    Tool {
        name: "git_history",
        title: "Commits",
        level: Level::Observe,
        description: "The latest commits of the current branch, newest first, or those that changed one file.",
        properties: || {
            json!({"path":{"type":"string","description":"Starts at the root of the repository"},
                "limit":{"type":"integer","minimum":1,"maximum":50,"description":"Default 10"}})
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct History {
                path: Option<String>,
                limit: Option<usize>,
            }
            let History { path, limit } = read(arguments)?;
            versions::history(&chip.path("."), path, limit.unwrap_or(10))
        },
    },
    Tool {
        name: "git_stage",
        title: "Choose files for the next commit",
        level: Level::Modify,
        description: "Put named changed files as they are now into the next commit. Refuses private keys and very large files.",
        properties: || json!({"paths":{"type":"array","minItems":1,"items":{"type":"string"},"description":"As in git_changes"}}),
        required: &["paths"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Stage {
                paths: Vec<String>,
            }
            let Stage { paths } = read(arguments)?;
            versions::stage(&chip.path("."), &paths)
        },
    },
    Tool {
        name: "git_commit",
        title: "Commit the chosen files",
        level: Level::Modify,
        description: "Commit what is staged, also what the user has staged before. Look at git_changes first. Never pushes.",
        properties: || json!({"message":{"type":"string"}}),
        required: &["message"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Commit {
                message: String,
            }
            let Commit { message } = read(arguments)?;
            versions::commit(&chip.path("."), &message)
        },
    },
    Tool {
        name: "git_create_branch",
        title: "Create a branch",
        level: Level::Modify,
        description: "Create a branch at the last commit. Changes that are not committed stay as they are.",
        properties: || json!({"name":{"type":"string"},"switch":{"type":"boolean","description":"Also switch to it. Default true"}}),
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Branch {
                name: String,
                switch: Option<bool>,
            }
            let Branch { name, switch } = read(arguments)?;
            versions::create_branch(&chip.path("."), &name, switch.unwrap_or(true))
        },
    },
    Tool {
        name: "identify_program",
        title: "Commit of the program on the chip",
        level: Level::Observe,
        description: "Find the commit from which the program on the connected chip was built, by comparing its flash with the builds that this computer remembers.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            let origin = chip.ask(IdentifyProgram {})?;
            let mut result = to_json(&origin)?;
            result["summary"] = json!(::versions::describe_chip(&origin));
            Ok(result)
        },
    },
    Tool {
        name: "recent_actions",
        title: "Who did what to the chip",
        level: Level::Observe,
        description: "What the user in the window, the command line, and assistants did to the chip lately, oldest first: who halted, stepped or reset the program, and who changed a variable, memory, a register or breakpoints. `time` is in seconds since 1970. A halted state also has `by`.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListActions {})?)
        },
    },
    Tool {
        name: "create_project",
        title: "Create firmware project",
        level: Level::Modify,
        description: "Create a new child folder of the current workspace, either from a starter with `board`, or with `chip` by STM32CubeMX or STM32CubeMX2, which then writes a file for pins and clocks. Search the names for `board` with find_boards, and those for `chip` with find_cube_chips. It is made in the folder where this server was started. Work in it with open_project. Does not install tools or program a chip.",
        properties: || {
            json!({"name":{"type":"string"},
            "chip":{"type":"string","description":"In place of board, such as STM32G071RB or STM32G071RBTx, or a board of ST from find_cube_chips such as NUCLEO-G071RB. Without options"},
            "board":{"type":"string","description":BOARD},
            "options":{"type":"object","additionalProperties":false,"properties":{
                "zephyr_board":{"type":"string","description":"For the starter zephyr. Search it with find_zephyr_boards"},"zephyr":{"type":"string","description":"Which Zephyr builds it, such as ncs-3.4.3 or zephyr-4.5.1. Without it, the best one for the board. For chips of Nordic that is its own nRF Connect SDK"},"blink":{"type":"boolean","description":"Let the light of the Zephyr board blink"},"drivers":{"type":"string","description":"Another version of ST's drivers than the recommended one, such as 1.27.1, for a starter with ST's HAL. Only if the user asks for it"},"light":{"type":"string","description":"Pin of a light that blinks, such as PA5, for a starter of find_hal_starters. Ask the user or read the schematic, do not guess"},"release":{"type":"boolean"},"probe":{"enum":["auto","jlink","stlink"]},
                "analyze":{"type":"boolean"},"optimization":{"enum":project::OPTIMIZATIONS},"defines":{"type":"array","items":{"type":"string"}}
            }},
            "sample":{"type":"string","description":"In place of board and chip, from find_zephyr_samples. Needs options.zephyr_board and takes no other option"},
            "git":{"type":"boolean","description":"Also create a Git repository with a first commit. Default false"}})
        },
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct New {
                name: String,
                board: Option<String>,
                chip: Option<String>,
                sample: Option<String>,
                options: Option<project::Creation>,
                #[serde(default)]
                git: bool,
            }
            let New {
                name,
                board,
                chip: wanted,
                sample,
                options,
                git,
            } = read(arguments)?;
            if let Some(sample) = sample {
                let options = options.unwrap_or_default();
                let zephyr_board = options.zephyr_board.clone();
                let only_board = project::Creation {
                    zephyr_board: zephyr_board.clone(),
                    ..Default::default()
                };
                if board.is_some() || wanted.is_some() || options != only_board {
                    return Err("With sample, give only options.zephyr_board.".into());
                }
                let parent = chip.root();
                let sample = client::samples::get(&parent, &zephyr_board, &sample)?;
                let path = client::samples::create(&parent, &name, &sample, &zephyr_board)?;
                let note = git.then(|| ::versions::start_project(&path)).flatten();
                return Ok(json!({"folder":path,"sample":sample,"git_note":note}));
            }
            let board = match (board, wanted) {
                (Some(board), None) => board,
                (None, Some(wanted)) if options.is_none() => {
                    return create_with_cube(chip, &name, &wanted, git);
                }
                _ => return Err("Give either board, or chip without options.".into()),
            };
            let parent = chip.root();
            let mut options = options.unwrap_or_default();
            let target = client::setup::target(&parent, &board)?;
            let starter = target.complete(&parent, &mut options)?;
            let path = options.create(&parent, &name, starter.id)?;
            let note = git.then(|| ::versions::start_project(&path)).flatten();
            Ok(json!({"folder":path,"starter":starter,"zephyr":options.zephyr,"git_note":note}))
        },
    },
    Tool {
        name: "open_project",
        title: "Open another project",
        level: Level::Observe,
        description: "All tools work with this project from now on, such as one that \
                      create_project has made. Give its folder, seen from the one where this \
                      server was started, or `.` to go back there. Nothing outside of it can be \
                      opened. If the project before is connected to a chip, it stays so and \
                      keeps its probe, until `disconnect` there.",
        properties: || json!({ "folder": text("Such as my-firmware, or .") }),
        required: &["folder"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Open {
                folder: String,
            }
            let Open { folder } = read(arguments)?;
            chip.open_project(&folder)?;
            let folder = chip.path(".");
            let chosen = project::Project::load(&folder).map_err(|error| error.to_string())?;
            Ok(json!({ "folder": folder, "chip": chosen.chip(&folder),
                "board": chosen.target.board, "build": chosen.build.command }))
        },
    },
    Tool {
        name: "set_up_project",
        title: "Choose chip, probe and serial port",
        level: Level::Modify,
        description: "Writes into blinkwright.toml what the project runs on and how to reach it. \
                      What is not given stays. Never guess the chip: take it from find_targets, \
                      list_chips or the user. Counts from the next connection.",
        properties: || {
            json!({
                "chip": text("Such as STM32F407VG, an entry of list_chips"),
                "board": text("Zephyr's name of the board, from find_zephyr_boards"),
                "probe": text("auto, emulator, jlink, stlink, or one probe of find_targets"),
                "interface": { "enum": ["swd", "jtag"] },
                "speed_khz": { "type": "integer", "minimum": 1 },
                "port": text("auto, or an `id` of list_ports"),
                "baud": { "type": "integer", "minimum": 1 },
                "format": text("Data bits, parity and stop bits, such as 8N1"),
                "program": text("The ELF file that the build makes, seen from the project folder, if it is not found by itself"),
            })
        },
        required: &[],
        run: |chip, arguments| {
            let choices: project::Choices = read(arguments)?;
            if choices == project::Choices::default() {
                return Err("Give at least one thing to choose.".into());
            }
            if let Some(program) = &choices.program {
                new_workspace_file(chip, program)?;
            }
            let project = choices
                .save(&chip.path("."))
                .map_err(|error| error.to_string())?;
            Ok(json!({ "target": project.target, "debug": project.debug,
                "program": project.build.program }))
        },
    },
    Tool {
        name: "read_guide",
        title: "Read a guide",
        level: Level::Observe,
        description: "How to go about a usual task with Blinkwright, in one page: the order of \
                      the steps, what to look at and what to avoid. Without `topic`, all topics \
                      with what they help with.",
        properties: || json!({ "topic": text("Such as crash") }),
        required: &[],
        run: |_, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Topic {
                topic: Option<String>,
            }
            let Topic { topic } = read(arguments)?;
            if let Some(topic) = topic {
                return Ok(assistants::guide(&topic)?.text.into());
            }
            let guides = assistants::GUIDES.iter();
            let topics = guides.map(|one| json!({ "topic": one.name, "about": one.about }));
            Ok(json!({ "topics": topics.collect::<Vec<_>>() }))
        },
    },
    Tool {
        name: "check_zephyr",
        title: "Check Zephyr configuration",
        level: Level::Observe,
        description: "Mistakes in prj.conf and in the overlays of the Zephyr project, with file and line, as the files are saved now. Much faster than a build. An option that has no effect is a warning and says what it needs first. The project must have been built once.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            let problems = chip.ask(api::CheckZephyr {})?;
            Ok(json!({ "problems": problems }))
        },
    },
    Tool {
        name: "create_board",
        title: "Create own Zephyr board",
        level: Level::Modify,
        description: "Add a board of your own to the Zephyr project, in boards/, and build for it from now on. Begin with `from`, a copy of a board from find_zephyr_boards, or with `chip` and `wiring`. Never guess what is connected: ask the user, and leave out what is not known. Changes no files of Zephyr.",
        properties: || {
            let pin = |about: &str| json!({"type":"string","description":about});
            json!({
                "name": {"type":"string","description":"Small letters, digits and underscores, such as my_sensor"},
                "title": {"type":"string","description":"One line that describes the board"},
                "from": {"type":"string","description":"Such as nrf52840dk/nrf52840"},
                "chip": {"enum": project::zephyr::board::CHIPS.map(|chip| chip.name)},
                "wiring": {"type":"object","additionalProperties":false,"properties":{
                    "console_tx": pin("Sends messages, such as P0.06"),
                    "console_rx": pin("Receives, such as P0.08"),
                    "led": pin("A light"),
                    "led_is_high": {"type":"boolean","description":"The light shines if its pin is high"},
                    "button": pin("A button to ground"),
                    "crystal": {"type":"boolean","description":"There is a crystal of 32.768 kHz"},
                    "converter": {"type":"boolean","description":"There is the coil for the DC/DC converter"},
                    "bootloader": {"type":"boolean","description":"Divide the flash for MCUboot and two versions of the program"}
                }},
                "keep_board": {"type":"boolean","description":"Only add it, and still build for the board of before"}
            })
        },
        required: &["name"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct New {
                name: String,
                #[serde(default)]
                title: String,
                from: Option<String>,
                chip: Option<String>,
                wiring: Option<project::zephyr::board::Wiring>,
                #[serde(default)]
                keep_board: bool,
            }
            let new: New = read(arguments)?;
            let start = match (new.from, new.chip, new.wiring) {
                (Some(board), None, None) => client::board::Start::Board(board),
                (None, Some(chip), wiring) => {
                    client::board::Start::Chip(chip, wiring.unwrap_or_default())
                }
                _ => return Err("Give either from, or chip with its wiring.".into()),
            };
            let folder = chip.path(".");
            let created =
                client::board::create(&folder, &start, &new.name, &new.title, !new.keep_board)?;
            to_json(&created)
        },
    },
    Tool {
        name: "status",
        title: "Status",
        level: Level::Observe,
        description: "Which project and chip this is, whether a probe is connected, and whether \
                      the program runs, or where and why it stopped. A crash is explained.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(GetStatus {})?)
        },
    },
    Tool {
        name: "read_variables",
        title: "Read variables",
        level: Level::Observe,
        description: "Values of C expressions. Members of structures come as expressions that can \
                      be read in turn.",
        properties: || {
            json!({
                "expressions": expressions(),
                "frame": frame(),
                "format": {
                    "type": "string",
                    "enum": ["automatic", "hex", "binary"],
                },
            })
        },
        required: &["expressions"],
        run: read_variables,
    },
    Tool {
        name: "list_variables",
        title: "List variables",
        level: Level::Observe,
        description: "Global and static variables of the program, with type, address and size.",
        properties: || json!({ "filter": text("A part of the name") }),
        required: &[],
        run: |chip, arguments| {
            let Filter { filter } = read(arguments)?;
            let all = chip.ask(ListStatics {})?;
            list(all, |variable| contains(&variable.name, &filter))
        },
    },
    Tool {
        name: "record_variables",
        title: "Record variables",
        level: Level::Observe,
        description: "Follows numbers while the program runs. Returns the smallest, largest, mean, \
                      first and last value, the number of changes between samples, and some \
                      points over time.",
        properties: || {
            json!({
                "expressions": expressions(),
                "seconds": seconds("How long, 2 without this"),
                "rate": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Samples per second, 100 without this. The real rate can be \
                                    lower and is returned",
                },
            })
        },
        required: &["expressions"],
        run: record_variables,
    },
    Tool {
        name: "read_stack",
        title: "Read the stack",
        level: Level::Observe,
        description: "The active functions, innermost first, with their local variables. The \
                      program must be halted.",
        properties: || json!({}),
        required: &[],
        run: read_stack,
    },
    Tool {
        name: "read_stack_use",
        title: "Read the stack use",
        level: Level::Observe,
        description: "Size of the stack, bytes in use now, and the most bytes in use since \
                      measure_stack. Tells whether the stack has overwritten other memory.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            stack_use(chip.ask(GetStackUse { quick: false })?)
        },
    },
    Tool {
        name: "measure_timing",
        title: "Measure the timing",
        level: Level::Control,
        description: "Lets the program run and tells where its time goes: the share of each \
                      function, sleep, and how often and how long each interrupt runs. Needs a \
                      Cortex-M3 or newer whose SWO pin is connected to the probe.",
        properties: || {
            json!({
                "seconds": {
                    "type": "number",
                    "minimum": 0,
                    "maximum": LONGEST_WAIT,
                    "description": "How long, 2 without this",
                },
            })
        },
        required: &[],
        run: measure_timing,
    },
    Tool {
        name: "record_accesses",
        title: "Record accesses to variables",
        level: Level::Control,
        description: "Lets the program run and records each access to up to four variables of at \
                      most 4 bytes: time and value, and for `write` also function and line. \
                      Misses none unless `lost` is above 0, unlike record_variables. Needs a Cortex-M3, M4 or M7 whose SWO pin \
                      is connected to the probe.",
        properties: || {
            json!({
                "expressions": { "type": "array", "items": { "type": "string" }, "maxItems": 4 },
                "access": {
                    "type": "string",
                    "enum": ["write", "read", "any"],
                    "description": "`write` without this",
                },
                "seconds": {
                    "type": "number",
                    "minimum": 0,
                    "maximum": LONGEST_WAIT,
                    "description": "How long, 1 without this",
                },
            })
        },
        required: &["expressions"],
        run: record_accesses,
    },
    Tool {
        name: "record_timeline",
        title: "Record a timeline",
        level: Level::Control,
        description: "Lets the program run and records interrupts, tasks of FreeRTOS, Zephyr or ThreadX, \
                      messages over SWO and what is written to some variables, on one axis of \
                      time. Returns how often and how long each was active, and the events of the \
                      last `detail` seconds. Needs a Cortex-M3 or newer whose SWO pin is \
                      connected to the probe, and M3, M4 or M7 for tasks and variables.",
        properties: || {
            json!({
                "expressions": {
                    "type": "array",
                    "items": { "type": "string" },
                    "maxItems": 4,
                    "description": "Variables of at most 4 bytes, three if there are tasks",
                },
                "seconds": {
                    "type": "number",
                    "minimum": 0,
                    "maximum": LONGEST_WAIT,
                    "description": "How long, 1 without this",
                },
                "detail": {
                    "type": "number",
                    "minimum": 0,
                    "maximum": 1,
                    "description": "0.01 without this",
                },
            })
        },
        required: &[],
        run: record_timeline,
    },
    Tool {
        name: "read_rtos_objects",
        title: "Read queues, semaphores and timers",
        level: Level::Observe,
        description: "Queues, semaphores, mutexes, events, timers and pools of memory of \
                      FreeRTOS, Zephyr or ThreadX: what is in them, who has a mutex, and \
                      which threads wait. Useful to find why a program stands still. The program must be halted. FreeRTOS \
                      keeps no list of them, so one that is only in a local variable is missing \
                      until a task waits for it.",
        properties: || json!({}),
        required: &[],
        run: read_objects,
    },
    Tool {
        name: "read_heap",
        title: "Read the heap",
        level: Level::Observe,
        description: "The memory that the program has taken with pvPortMalloc of FreeRTOS \
                      (heap_1, 2, 4 and 5) or malloc of newlib and newlib-nano: used and free \
                      bytes, the largest free piece, each block with the task, queue or \
                      variable that has it, and where a program has written past the end of a \
                      block. Useful if an allocation fails, for leaks and for damaged memory. \
                      The program must be halted. A block without an owner is only reached \
                      through other memory, or was lost.",
        properties: || json!({}),
        required: &[],
        run: read_heap,
    },
    Tool {
        name: "read_option_bytes",
        title: "Read the option bytes",
        level: Level::Observe,
        description: "The option bytes of an STM32 with their meaning: read protection, write \
                      protection of the flash, brown-out level, watchdog and boot settings. \
                      Useful when the chip does not start, resets or refuses to be programmed. \
                      This only reads, also while the program runs. `change_option_bytes` \
                      changes those with `changeable`.",
        properties: || json!({}),
        required: &[],
        run: read_option_bytes,
    },
    Tool {
        name: "change_option_bytes",
        title: "Change the option bytes",
        level: Level::Modify,
        description: "Changes option bytes of an STM32, such as the read or write protection, \
                      the brown-out level or a watchdog, and resets the chip. First use \
                      `save: false`, which changes nothing and tells what would happen, what is \
                      lost and how to go back. Without it, Blinkwright shows the same to the \
                      user, and only their yes in that dialog starts it. You cannot answer it, \
                      so tell them before why the change is needed. Names and values are those \
                      of read_option_bytes.",
        properties: || {
            json!({
                "changes": { "type": "array", "minItems": 1, "items": {
                    "type": "object",
                    "properties": { "name": { "type": "string" },
                        "value": { "type": "integer", "minimum": 0 } },
                    "required": ["name", "value"],
                    "additionalProperties": false,
                } },
                "save": { "type": "boolean", "description": "With false, only tells what would happen. Default true" },
            })
        },
        required: &["changes"],
        run: change_option_bytes,
    },
    Tool {
        name: "erase_chip",
        title: "Erase the whole flash",
        level: Level::Modify,
        description: "Erases the whole flash of an STM32, a Nordic chip or an ESP32, with the \
                      program and all data that it keeps there, and ends debugging. This also \
                      opens an STM32 or a Nordic chip that is locked against debuggers. Rarely needed, because program_chip \
                      erases what it writes. Blinkwright asks the user in a dialog, and only \
                      their yes starts it. You cannot answer it, so tell them before why it is \
                      needed.",
        properties: || json!({}),
        required: &[],
        run: erase_chip,
    },
    Tool {
        name: "read_threads",
        title: "Read the threads",
        level: Level::Observe,
        description: "The threads of FreeRTOS, Zephyr or ThreadX, what each one waits for, \
                      and how much of its stack was used. `needed` is what its code can need by the deepest \
                      calls, or at least that with `needs_more`. If it is above `size`, the stack is too \
                      small. The program must be halted. With `thread`, also its \
                      functions and their variables.",
        properties: || json!({ "thread": text("The name of one thread") }),
        required: &[],
        run: read_threads,
    },
    Tool {
        name: "read_cores",
        title: "Read the cores",
        level: Level::Observe,
        description: "Where each core of the chip stands, for chips whose cores are debugged \
                      together, such as the RP2040. They halt and run together, and a \
                      breakpoint counts for all. `selected` is the one that the other tools \
                      mean. A core with `is_used` false waits until the program starts it. The \
                      program must be halted. With `core`, also its functions and their variables.",
        properties: || json!({ "core": { "type": "integer", "minimum": 0, "description": "The number of one core" } }),
        required: &[],
        run: read_cores,
    },
    Tool {
        name: "select_core",
        title: "Choose a core",
        level: Level::Control,
        description: "Chooses the core that the other tools read and step, until the program \
                      stops on another one. The program must be halted. The user sees the same \
                      core in the window.",
        properties: || json!({ "core": { "type": "integer", "minimum": 0, "description": "Its number in read_cores" } }),
        required: &["core"],
        run: select_core,
    },
    Tool {
        name: "read_assembly",
        title: "Read assembly",
        level: Level::Observe,
        description: "The instructions of a function, mixed with its source lines. Shows what \
                      the compiler made, and where exactly the program stands.",
        properties: || {
            json!({
                "place": text("A function or an address. Where the program stands without this")
            })
        },
        required: &[],
        run: |chip, arguments| {
            let AssemblyPlace { place } = read(arguments)?;
            assembly(chip.ask(GetAssembly { place })?)
        },
    },
    Tool {
        name: "read_registers",
        title: "Read core registers",
        level: Level::Observe,
        description: "Registers of the core. The program must be halted.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            let registers = chip.ask(GetRegisters {})?;
            let registers = registers.into_iter();
            let registers = registers.map(|r| (r.name, json!(format!("{:#010x}", r.value))));
            Ok(Value::Object(registers.collect()))
        },
    },
    Tool {
        name: "read_memory",
        title: "Read memory",
        level: Level::Observe,
        description: "Bytes of RAM or flash, in hexadecimal. For peripherals use \
                      read_peripheral, because some registers change when they are read.",
        properties: || {
            json!({
                "address": text("A number or an expression, such as 0x20000000 or &motor"),
                "length": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MOST_BYTES,
                    "description": "Number of bytes, 64 without this",
                },
            })
        },
        required: &["address"],
        run: |chip, arguments| {
            let MemoryArguments { address, length } = read(arguments)?;
            if length > MOST_BYTES {
                return Err(format!("at most {MOST_BYTES} bytes at once"));
            }
            let memory = chip.ask(ReadMemory { address, length })?;
            Ok(json!({
                "address": format!("{:#010x}", memory.address),
                "data": hex::encode(&memory.data),
            }))
        },
    },
    Tool {
        name: "read_memory_as_variables",
        title: "Read memory as variables",
        level: Level::Observe,
        description: "Which variables are in a part of the RAM or flash, down to members and \
                      elements, with their values. An empty name is a place without a variable.",
        properties: || {
            json!({
                "address": text("A number or an expression, such as 0x20000000 or &motor"),
                "length": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": MOST_DESCRIBED,
                    "description": "Number of bytes, 64 without this",
                },
            })
        },
        required: &["address"],
        run: |chip, arguments| {
            let MemoryArguments { address, length } = read(arguments)?;
            if length > MOST_DESCRIBED {
                return Err(format!("at most {MOST_DESCRIBED} bytes at once"));
            }
            let format = Format::Automatic;
            let cells = chip.ask(DescribeMemory {
                address,
                length,
                format,
            })?;
            let cells = cells.iter().map(|cell| {
                json!({
                    "name": cell.name,
                    "type": cell.type_name,
                    "address": format!("{:#010x}", cell.address),
                    "size": cell.size,
                    "value": cell.text,
                })
            });
            Ok(json!({ "variables": cells.collect::<Vec<_>>() }))
        },
    },
    Tool {
        name: "find_in_memory",
        title: "Find in memory",
        level: Level::Observe,
        description: "Addresses in RAM or flash where some bytes are. The search ends where the \
                      memory does, which `memory_ends_at` then tells.",
        properties: || {
            json!({
                "address": text("Where to begin, a number or an expression"),
                "length": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "Number of bytes to search in",
                },
                "data": text("Hexadecimal bytes, such as 01A0. Numbers begin with the lowest byte"),
            })
        },
        required: &["address", "length", "data"],
        run: |chip, arguments| {
            let Search {
                address,
                length,
                data,
            } = read(arguments)?;
            let data = bytes(&data)?;
            let found = chip.ask(FindMemory {
                first_only: false,
                address,
                length,
                data,
            })?;
            let places: Vec<_> = found.found.iter().map(|a| format!("{a:#010x}")).collect();
            let mut result = list(places, |_| true)?;
            if let Some(end) = found.end {
                result["memory_ends_at"] = format!("{end:#010x}").into();
            }
            Ok(result)
        },
    },
    Tool {
        name: "compare_flash",
        title: "Compare the flash",
        level: Level::Observe,
        description: "Compares the flash with the compiled program, to see whether the chip has \
                      this program and whether it is damaged.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            let mut result = chip.ask(CompareMemory {
                address: String::new(),
                file: None,
            })?;
            let count = result.differences.len();
            result.differences.truncate(MOST_FRAMES);
            let mut shown = to_json(&result)?;
            shown["number_of_differences"] = count.into();
            Ok(shown)
        },
    },
    Tool {
        name: "list_peripherals",
        title: "List peripherals",
        level: Level::Observe,
        description: "Peripherals of the chip, such as GPIOA and USART2.",
        properties: || json!({ "filter": text("A part of the name or description") }),
        required: &[],
        run: |chip, arguments| {
            let Filter { filter } = read(arguments)?;
            let all = chip.ask(ListPeripherals {})?;
            list(all, |entry| {
                contains(&entry.name, &filter) || contains(&entry.description, &filter)
            })
        },
    },
    Tool {
        name: "read_peripheral",
        title: "Read a peripheral",
        level: Level::Observe,
        description: "All registers of a peripheral, or one register with its fields. Registers \
                      that change when they are read are left out.",
        properties: || json!({ "path": text("GPIOA for all registers, GPIOA.ODR for one") }),
        required: &["path"],
        run: read_peripheral,
    },
    Tool {
        name: "find_registers",
        title: "Find registers",
        level: Level::Observe,
        description: "Registers of the chip by a part of their name or description. TIM2.CR looks \
                      only in TIM2.",
        properties: || json!({ "text": text("A part of the name or description") }),
        required: &["text"],
        run: |chip, arguments| to_json(&chip.ask(read::<FindRegisters>(arguments)?)?),
    },
    Tool {
        name: "explain_register",
        title: "Explain a register in code",
        level: Level::Observe,
        description: "What code such as TIM2->CR1 or TIM_CR1_CEN means: the register, its fields \
                      and their values. Null if it is no register, or if the description of the \
                      chip is not on this computer.",
        properties: || json!({ "code": text("TIM2->CR1, or a name of bits such as TIM_CR1_CEN") }),
        required: &["code"],
        run: |chip, arguments| to_json(&chip.ask(read::<ExplainRegister>(arguments)?)?),
    },
    Tool {
        name: "read_log",
        title: "Read the log",
        level: Level::Observe,
        description: "New lines from the program (RTT and serial port) and from breakpoints that print, since the \
                      last call. Listening starts with the first use of any tool.",
        properties: || json!({ "seconds": seconds("Wait so long for more lines, 0 without this") }),
        required: &[],
        run: |chip, arguments| {
            let Wait { seconds } = read(arguments)?;
            chip.listen(duration(seconds.unwrap_or(0.0))?)?;
            let (lines, skipped) = chip.take_log(MOST_LINES);
            let mut result = json!({ "lines": lines });
            if skipped > 0 {
                result["older_lines_left_out"] = skipped.into();
            }
            Ok(result)
        },
    },
    Tool {
        name: "list_breakpoints",
        title: "List breakpoints",
        level: Level::Observe,
        description: "All breakpoints and watched variables, whether each one is active, and how \
                      often it was reached.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            breakpoints(chip)
        },
    },
    Tool {
        name: "cancel_build",
        title: "Cancel the build or the tests",
        level: Level::Control,
        description: "Request cancellation of the build or the tests of this project, including those started by another client. Never cancels flashing.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            chip.ask(CancelBuild { own_only: false })?;
            Ok(json!({"requested":true}))
        },
    },
    Tool {
        name: "build_project",
        title: "Build the project",
        level: Level::Control,
        description: "Runs the build command of the project. Returns errors and warnings with \
                      their place. The chip keeps the old program.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            chip.take_build_output();
            let report = chip.ask(RunBuild {})?;
            let output = chip.take_build_output();
            let mut result = to_json(&report)?;
            if !report.success && report.problems.is_empty() {
                let lines: Vec<_> = output.lines().collect();
                let start = lines.len().saturating_sub(MOST_LINES / 4);
                result["output"] = lines[start..].join("\n").into();
            }
            Ok(result)
        },
    },
    Tool {
        name: "run_tests",
        title: "Run the tests",
        level: Level::Control,
        description: "Build and run the tests of a Zephyr project with Twister on an emulated board, without touching the chip. With `device` they run on the connected board and replace its program: ask the user first. This also needs the permission `modify`. Can take minutes. `success` is true only if at least one test passed and nothing went wrong: `only_built` and `skipped` tests prove nothing, and `problem` tells why nothing ran. Tell the user on which `board` they ran. Failed tests come first, with their place and the end of the log.",
        properties: || {
            json!({
                "tests": {"type":"array","items":{"type":"string"},"description":"Names of list_tests. All without this"},
                "board": text("Zephyr's name of a board. Without it, that of the project or an emulated one"),
                "device": {"type":"boolean","description":"Run them on the connected board of the project. Default false"},
                "port": text("The serial port of this board. Without it, that of the project"),
            })
        },
        required: &[],
        run: |chip, arguments| {
            let wanted: RunTests = read(arguments)?;
            chip.take_build_output();
            let mut report = chip.ask(wanted)?;
            let output = chip.take_build_output();
            let all = report.suites.len();
            report.suites.sort_by_key(|suite| {
                !matches!(suite.outcome, TestOutcome::Failed | TestOutcome::Error)
            });
            report.suites.truncate(MOST_ENTRIES);
            for suite in report.suites.iter_mut().skip(MOST_LOGS) {
                suite.log.clear();
            }
            let mut result = to_json(&report)?;
            if all > MOST_ENTRIES {
                result["more_suites"] = (all - MOST_ENTRIES).into();
            }
            if report.suites.is_empty() {
                let lines: Vec<_> = output.lines().collect();
                let start = lines.len().saturating_sub(MOST_LINES / 4);
                result["log"] = lines[start..].join("\n").into();
            }
            Ok(result)
        },
    },
    Tool {
        name: "connect",
        title: "Connect to the chip",
        level: Level::Control,
        description: "Connects to the running program without disturbing it. Use program_chip to \
                      write the compiled program first.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(Connect { program: false })?)
        },
    },
    Tool {
        name: "disconnect",
        title: "Disconnect",
        level: Level::Control,
        description: "Gives the chip back. Its program continues. This also ends the debugging of \
                      the user.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            chip.ask(Disconnect {})?;
            Ok(json!({ "connected": false }))
        },
    },
    Tool {
        name: "save_state",
        title: "Save the state of the chip",
        level: Level::Control,
        description: "Writes registers, memory, peripherals and the program of a halted Arm chip \
                      to a file inside the workspace. open_state shows it later without the chip.",
        properties: || json!({ "file": text("Workspace-relative, such as crash.bwstate") }),
        required: &["file"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            struct Save {
                file: String,
            }
            let Save { file } = read(arguments)?;
            let file = new_workspace_file(chip, &file)?;
            chip.ask(SaveState { file: file.clone() })?;
            Ok(json!({ "saved": file }))
        },
    },
    Tool {
        name: "open_state",
        title: "Open a saved state",
        level: Level::Control,
        description: "Shows a file of save_state in place of the chip. Ends a connection to the \
                      chip. Everything can be read as before, but nothing can run or change. \
                      Use disconnect to close it.",
        properties: || json!({ "file": text("Workspace-relative path") }),
        required: &["file"],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            struct Open {
                file: String,
            }
            let Open { file } = read(arguments)?;
            let file = workspace_file(chip, &file)?;
            to_json(&chip.ask(OpenState { file })?)
        },
    },
    Tool {
        name: "open_serial",
        title: "Open the serial port",
        level: Level::Control,
        description: "Opens the serial port of the board. Its text arrives in read_log, with the \
                      source lines for addresses of a crash.",
        properties: || {
            json!({
                "port": text("The one of the project without this"),
                "baud": { "type": "integer", "minimum": 1 },
                "format": text("Data bits, parity and stop bits, such as 7E1. The one of the project without this"),
                "reset": { "type": "boolean", "description": "Start an ESP32 again first" },
            })
        },
        required: &[],
        run: |chip, arguments| to_json(&chip.ask(read::<OpenSerial>(arguments)?)?),
    },
    Tool {
        name: "list_ports",
        title: "List the serial ports",
        level: Level::Observe,
        description: "The serial ports of this computer. `id` is what open_serial and \
                      set_up_project want. Those of a board are on USB.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            to_json(&chip.ask(ListPorts {})?)
        },
    },
    Tool {
        name: "close_serial",
        title: "Close the serial port",
        level: Level::Control,
        description: "Closes the serial port for everybody who works on this project, also for \
                      the window. Other programs can use it then.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            chip.ask(CloseSerial {})?;
            to_json(&chip.ask(GetSerial {})?)
        },
    },
    Tool {
        name: "send_rtt",
        title: "Send over RTT",
        level: Level::Control,
        description: "Sends text to the program over the debug probe, if the program reads RTT. \
                      A chip must be connected. End a line with \\n. The answer arrives in \
                      read_log.",
        properties: || json!({ "text": text("What to send") }),
        required: &["text"],
        run: |chip, arguments| {
            chip.ask(read::<SendLog>(arguments)?)?;
            Ok(json!({ "sent": true }))
        },
    },
    Tool {
        name: "send_serial",
        title: "Send to the serial port",
        level: Level::Control,
        description: "Sends text to the program over the open serial port. End a line with \\n.",
        properties: || json!({ "text": text("What to send") }),
        required: &["text"],
        run: |chip, arguments| {
            chip.ask(read::<SendSerial>(arguments)?)?;
            Ok(json!({ "sent": true }))
        },
    },
    Tool {
        name: "control_program",
        title: "Control the program",
        level: Level::Control,
        description: "Runs, halts, steps or resets. Returns the new state. Steps go through the \
                      source: over called functions, into them, or out of this one.",
        properties: || {
            json!({
                "action": {
                    "type": "string",
                    "enum": [
                        "run", "halt", "step_over", "step_into", "step_out", "step_instruction",
                        "reset", "reset_and_halt", "reset_exact",
                    ],
                    "description": "`reset_exact` starts the program again after a crash with \
                        `inexact`: repeat what led to it, and the next one names the exact line. \
                        The program runs a little slower until the next reset",
                },
                "seconds": seconds(
                    "After `run`, `reset` or `reset_exact`: wait so long for the program to stop, 0 without this"
                ),
            })
        },
        required: &["action"],
        run: control,
    },
    Tool {
        name: "run_to_line",
        title: "Run to a line",
        level: Level::Control,
        description: "Runs a halted program until it comes to a line, and returns the state.",
        properties: || {
            json!({
                "file": file(),
                "line": line(),
                "seconds": seconds("Longest time to wait, 10 without this"),
            })
        },
        required: &["file", "line"],
        run: |chip, arguments| {
            let Place {
                file,
                line,
                seconds,
            } = read(arguments)?;
            let file = chip.path(&file);
            chip.forget_states()?;
            chip.ask(RunTo { file, line })?;
            stopped(chip, duration(seconds.unwrap_or(10.0))?)
        },
    },
    Tool {
        name: "measure_stack",
        title: "Measure the stack",
        level: Level::Control,
        description: "Begins to measure the highest use of the stack, which read_stack_use shows \
                      later. Fills the free part of the stack with a pattern. The program must \
                      be halted.",
        properties: || json!({}),
        required: &[],
        run: |chip, arguments| {
            let Nothing {} = read(arguments)?;
            stack_use(chip.ask(MeasureStack {})?)
        },
    },
    Tool {
        name: "set_breakpoint",
        title: "Set a breakpoint",
        level: Level::Control,
        description: "Stops at a line, always or by a rule. With a message it prints to the log \
                      and goes on, which replaces adding printf to the source. Replaces an \
                      older breakpoint at this line.",
        properties: || with_rule(json!({ "file": file(), "line": line() })),
        required: &["file", "line"],
        run: |chip, arguments| {
            let NewBreakpoint { file, line, rule } = read(arguments)?;
            let file = chip.path(&file);
            let mut lines = lines_of(chip, &file)?;
            lines.retain(|known| known.line != line);
            let rule = rule.into();
            lines.push(LineBreakpoint { line, rule });
            let all = chip.ask(SetBreakpoints {
                file: file.clone(),
                lines,
            })?;
            let new = all.iter().find(|b| b.file == file && b.line == line);
            to_json(&new)
        },
    },
    Tool {
        name: "stop_at_variable",
        title: "Stop at a variable",
        level: Level::Control,
        description: "Stops when the program changes, writes or reads a variable that stays at \
                      one address. The state then tells the old and the new value. Finds who \
                      damages a variable.",
        properties: || {
            with_rule(json!({
                "expression": text("Such as motor.duty or *(uint32_t *)0x20000010"),
                "access": {
                    "type": "string",
                    "enum": ["change", "write", "read", "any"],
                    "description": "`change` without this: writing another value",
                },
            }))
        },
        required: &["expression"],
        run: |chip, arguments| {
            let NewWatchpoint {
                expression,
                access,
                rule,
            } = read(arguments)?;
            let mut watchpoints = watched(chip)?;
            watchpoints.retain(|known| known.expression != expression);
            let new = Watchpoint {
                expression,
                access,
                rule: rule.into(),
            };
            watchpoints.push(new.clone());
            let all = chip.ask(SetWatchpoints { watchpoints })?;
            to_json(&all.iter().find(|status| status.watchpoint == new))
        },
    },
    Tool {
        name: "remove_breakpoint",
        title: "Remove a breakpoint",
        level: Level::Control,
        description: "Removes a breakpoint by file and line, or a watched variable by its \
                      expression. Remove your own when you are done.",
        properties: || {
            json!({
                "file": file(),
                "line": line(),
                "expression": text("The watched variable"),
            })
        },
        required: &[],
        run: remove_breakpoint,
    },
    Tool {
        name: "program_chip",
        title: "Write the program to the chip",
        level: Level::Modify,
        description: "Writes the compiled program to flash, starts it, and stops at `main`. Build \
                      it first.",
        properties: || {
            json!({
                "debug": {
                    "type": "boolean",
                    "description": "False writes the program and lets it run, which an ESP32 \
                                    can do with a serial port and no debug probe"
                },
            })
        },
        required: &[],
        run: |chip, arguments| {
            #[derive(Deserialize)]
            struct Arguments {
                debug: Option<bool>,
            }
            let Arguments { debug } = read(arguments)?;
            chip.forget_states()?;
            if debug == Some(false) {
                chip.ask(WriteProgram {})?;
                return Ok(json!({ "written": true }));
            }
            let status = chip.ask(Connect { program: true })?;
            if status.state == State::Running {
                return stopped(chip, STEP_TIME);
            }
            to_json(&status.state)
        },
    },
    Tool {
        name: "write_variable",
        title: "Write a variable",
        level: Level::Modify,
        description: "Changes a variable, or a core register such as $r0. Returns the new value.",
        properties: || {
            json!({
                "expression": text("What to change"),
                "value": text("Such as 12, 0x1F, 1.5, true or the name of an enum value"),
                "frame": frame(),
            })
        },
        required: &["expression", "value"],
        run: |chip, arguments| {
            let NewValue {
                expression,
                value,
                frame,
            } = read(arguments)?;
            let value = chip.ask(Assign {
                expression: expression.clone(),
                value,
                frame,
            })?;
            Ok(variable(&expression, value))
        },
    },
    Tool {
        name: "write_memory",
        title: "Write memory",
        level: Level::Modify,
        description: "Writes bytes to RAM.",
        properties: || {
            json!({
                "address": text("A number or an expression"),
                "data": text("Hexadecimal bytes, such as 01A0"),
            })
        },
        required: &["address", "data"],
        run: |chip, arguments| {
            let NewMemory { address, data } = read(arguments)?;
            let data = bytes(&data)?;
            let count = data.len();
            chip.ask(WriteMemory { address, data })?;
            Ok(json!({ "written_bytes": count }))
        },
    },
    Tool {
        name: "write_peripheral",
        title: "Write a peripheral register",
        level: Level::Modify,
        description: "Changes a register or one of its fields. This can switch real outputs.",
        properties: || {
            json!({
                "path": text("GPIOA.ODR, or GPIOA.ODR.ODR5 for a field"),
                "value": text("A number, or the name of a choice of the field"),
            })
        },
        required: &["path", "value"],
        run: |chip, arguments| {
            let NewRegister { path, value } = read(arguments)?;
            chip.ask(WritePeripheral {
                path: path.clone(),
                value,
            })?;
            Ok(json!({ "written": path }))
        },
    },
];

// Descriptions of arguments

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DevicePort {
    #[serde(default)]
    port: String,
    baud: Option<u32>,
}

fn device_port() -> Value {
    json!({
        "port": text("The serial port, or a `port` of list_bluetooth. Without it, that of the project or the only one on USB"),
        "baud": {"type": "integer", "description": "Bits per second. Without it, those of the project"},
    })
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn seconds(description: &str) -> Value {
    json!({
        "type": "number",
        "minimum": 0,
        "maximum": LONGEST_WAIT,
        "description": description,
    })
}

fn expressions() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "minItems": 1,
        "description": "Such as motor.pid[2].gain, ticks_ms or *(uint32_t *)0x20000000",
    })
}

fn frame() -> Value {
    json!({
        "type": "integer",
        "minimum": 0,
        "description": "For local variables: the function, as its number in read_stack. 0 is the \
                        innermost",
    })
}

fn file() -> Value {
    text("Source file, such as src/main.c")
}

fn line() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "Counts from 1" })
}

fn with_rule(mut properties: Value) -> Value {
    properties["condition"] =
        text("Only when this C expression is true, such as motor.duty > 0.9 && state != IDLE");
    properties["skip"] = json!({
        "type": "integer",
        "minimum": 0,
        "description": "Pass so many times before anything happens",
    });
    properties["message"] = text(
        "Print this and go on instead of stopping. Values stand in brackets: speed \
         {motor.speed_rpm}, or {flags,hex}",
    );
    properties
}

// Arguments

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    #[serde(default)]
    filter: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wait {
    seconds: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expressions {
    expressions: Vec<String>,
    #[serde(default)]
    frame: usize,
    #[serde(default)]
    format: Format,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    expressions: Vec<String>,
    seconds: Option<f64>,
    rate: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryArguments {
    address: String,
    #[serde(default = "usual_length")]
    length: u32,
}

fn usual_length() -> u32 {
    64
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssemblyPlace {
    #[serde(default)]
    place: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    address: String,
    length: u32,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Path {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    action: String,
    seconds: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    file: String,
    line: u32,
    seconds: Option<f64>,
}

/// The same as [`api::Rule`], but an error of the assistant is an error here.
#[derive(Default)]
struct RuleArguments(Rule);

impl From<RuleArguments> for Rule {
    fn from(arguments: RuleArguments) -> Self {
        arguments.0
    }
}

struct NewBreakpoint {
    file: String,
    line: u32,
    rule: RuleArguments,
}

struct NewWatchpoint {
    expression: String,
    access: Access,
    rule: RuleArguments,
}

/// Takes the rule out of the arguments. `flatten` would accept unknown names.
fn split_rule(value: &mut Value) -> std::result::Result<RuleArguments, serde_json::Error> {
    let mut rule = serde_json::Map::new();
    if let Value::Object(fields) = value {
        for name in ["condition", "skip", "message"] {
            if let Some(value) = fields.remove(name) {
                rule.insert(name.into(), value);
            }
        }
    }
    serde_json::from_value(Value::Object(rule)).map(RuleArguments)
}

impl<'de> Deserialize<'de> for NewBreakpoint {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plain {
            file: String,
            line: u32,
        }
        use serde::de::Error;
        let mut value = Value::deserialize(from)?;
        let rule = split_rule(&mut value).map_err(D::Error::custom)?;
        let Plain { file, line } = serde_json::from_value(value).map_err(D::Error::custom)?;
        Ok(Self { file, line, rule })
    }
}

impl<'de> Deserialize<'de> for NewWatchpoint {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plain {
            expression: String,
            #[serde(default)]
            access: Access,
        }
        use serde::de::Error;
        let mut value = Value::deserialize(from)?;
        let rule = split_rule(&mut value).map_err(D::Error::custom)?;
        let Plain { expression, access } =
            serde_json::from_value(value).map_err(D::Error::custom)?;
        Ok(Self {
            expression,
            access,
            rule,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldBreakpoint {
    file: Option<String>,
    line: Option<u32>,
    expression: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewValue {
    expression: String,
    value: String,
    #[serde(default)]
    frame: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMemory {
    address: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRegister {
    path: String,
    value: String,
}

fn read<T: DeserializeOwned>(arguments: Value) -> Result<T> {
    serde_json::from_value(arguments).map_err(|error| format!("wrong arguments: {error}"))
}

fn to_json(value: &impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn duration(seconds: f64) -> Result<Duration> {
    if !(0.0..=LONGEST_WAIT).contains(&seconds) {
        return Err(format!("`seconds` must be between 0 and {LONGEST_WAIT}"));
    }
    Ok(Duration::from_secs_f64(seconds))
}

fn contains(text: &str, part: &str) -> bool {
    text.to_lowercase().contains(&part.to_lowercase())
}

fn list<T: serde::Serialize>(all: Vec<T>, fits: impl Fn(&T) -> bool) -> Result<Value> {
    let found: Vec<T> = all.into_iter().filter(fits).collect();
    let mut result = json!({ "found": to_json(&found[..found.len().min(MOST_ENTRIES)].iter().collect::<Vec<_>>())? });
    if found.len() > MOST_ENTRIES {
        result["left_out"] = (found.len() - MOST_ENTRIES).into();
    }
    Ok(result)
}

fn bytes(text: &str) -> Result<Vec<u8>> {
    hex::decode(text.trim_start_matches("0x"))
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| "the data must be hexadecimal bytes, such as 01A0".into())
}

// What the larger tools do

fn stack_use(stack: StackUse) -> Result<Value> {
    Ok(json!({
        "size": stack.top - stack.limit,
        "top": format!("{:#010x}", stack.top),
        "limit": format!("{:#010x}", stack.limit),
        "below_the_limit": stack.below,
        "used_now": stack.used,
        "highest_use": stack.highest,
        "overflow": stack.overflow,
    }))
}

/// Plain text, because it is much shorter than JSON.
fn assembly(assembly: Assembly) -> Result<Value> {
    let mut lines = Vec::new();
    for instruction in assembly.instructions.iter().take(MOST_INSTRUCTIONS) {
        if let (Some(source), Some(location)) = (&instruction.source, &instruction.location) {
            lines.push(format!("{}: {source}", location.line));
        }
        let line = format!(
            "  {:08x} {} {}",
            instruction.address, instruction.name, instruction.arguments
        );
        lines.push(line.trim_end().to_owned());
    }
    let left_out = assembly
        .instructions
        .len()
        .saturating_sub(MOST_INSTRUCTIONS);
    if left_out > 0 {
        lines.push(format!(
            "{left_out} more instructions; ask for a later address"
        ));
    }
    let file = assembly
        .instructions
        .iter()
        .find_map(|i| i.location.as_ref());
    Ok(json!({
        "function": assembly.function,
        "file": file.map(|location| &location.file),
        "code": lines,
    }))
}

fn variable(name: &str, value: Variable) -> Value {
    let mut result = json!({
        "expression": name,
        "value": value.text,
        "type": value.type_name,
    });
    if let Some(address) = value.address {
        result["address"] = format!("{address:#010x}").into();
    }
    if !value.children.is_empty() {
        let members = value.children.iter().take(MOST_MEMBERS);
        let members: Vec<_> = members.map(|child| child.expression.as_str()).collect();
        result["members"] = json!(members);
    }
    result
}

fn read_variables(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Expressions {
        expressions,
        frame,
        format,
    } = read(arguments)?;
    let mut values = Vec::new();
    for expression in expressions {
        let value = chip.ask(Evaluate {
            expression: expression.clone(),
            frame,
            format,
        });
        // One wrong name must not hide the others.
        values.push(match value {
            Ok(value) => variable(&expression, value),
            Err(error) => json!({ "expression": expression, "error": error }),
        });
    }
    if let [only] = values.as_slice()
        && let Some(error) = only["error"].as_str()
    {
        return Err(error.into());
    }
    Ok(json!(values))
}

fn record_variables(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Recording {
        expressions,
        seconds,
        rate,
    } = read(arguments)?;
    let time = duration(seconds.unwrap_or(2.0))?;
    chip.forget_states()?;
    if chip.ask(GetStatus {})?.state != State::Running {
        return Err("the program does not run, so nothing changes".into());
    }
    for expression in &expressions {
        let value = chip.try_to(Evaluate {
            expression: expression.clone(),
            frame: 0,
            format: Format::Automatic,
        })?;
        // A program that is in Stop now can wake up later.
        if let Err(failure) = value
            && failure.code != Failure::ASLEEP
        {
            return Err(failure.message);
        }
    }
    let watch = SetWatch {
        expressions: expressions.clone(),
        rate: rate.unwrap_or(100),
        format: Format::Automatic,
    };
    let samples = chip.collect_samples(watch, time)?;
    Ok(describe_samples(&expressions, &samples))
}

fn describe_samples(expressions: &[String], samples: &[Sample]) -> Value {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return json!({ "samples": 0 });
    };
    let span = last.time - first.time;
    let rate = if span > 0.0 {
        (samples.len() - 1) as f64 / span
    } else {
        0.0
    };
    let round = |value: f64| (value * 1e4).round() / 1e4;
    let (mut variables, mut missing) = (Vec::new(), 0);
    for (index, expression) in expressions.iter().enumerate() {
        let values: Vec<(f64, f64)> = samples
            .iter()
            .filter_map(|sample| Some((sample.time, (*sample.values.get(index)?)?)))
            .collect();
        let numbers = || values.iter().map(|(_, value)| *value);
        let changes = values.windows(2).filter(|pair| pair[0].1 != pair[1].1);
        let every = values.len().div_ceil(MOST_POINTS).max(1);
        let points: Vec<_> = values
            .iter()
            .step_by(every)
            .map(|(time, value)| [round(time - first.time), *value])
            .collect();
        variables.push(json!({
            "expression": expression,
            "smallest": numbers().reduce(f64::min),
            "largest": numbers().reduce(f64::max),
            "mean": (!values.is_empty()).then(|| numbers().sum::<f64>() / values.len() as f64),
            "first": numbers().next(),
            "last": numbers().next_back(),
            "changes": changes.count(),
            "points_time_value": points,
        }));
        missing = missing.max(samples.len() - values.len());
    }
    let mut result = json!({
        "samples": samples.len(),
        "seconds": round(span),
        "samples_per_second": rate.round(),
        "variables": variables,
    });
    if missing > 0 {
        result["note"] = json!(format!(
            "{missing} of the samples have no value. A variable cannot be read then, for example \
             while the program of an STM32 is in Stop or Standby"
        ));
    }
    result
}

fn measure_timing(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        seconds: Option<f64>,
    }
    let Arguments { seconds } = read(arguments)?;
    let seconds = seconds.unwrap_or(2.0);
    if !(0.0..=LONGEST_WAIT).contains(&seconds) {
        return Err(format!("`seconds` must be between 0 and {LONGEST_WAIT}"));
    }
    chip.forget_states()?;
    chip.ask(StartTiming {})?;
    chip.ask(Run {})?;
    chip.wait_with_chip(Duration::from_secs_f64(seconds))?;
    chip.ask(StopTiming {})?;
    to_json(&chip.ask(GetTiming {})?)
}

fn record_accesses(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        expressions: Vec<String>,
        #[serde(default)]
        access: Access,
        seconds: Option<f64>,
    }
    let Arguments {
        expressions,
        access,
        seconds,
    } = read(arguments)?;
    let seconds = seconds.unwrap_or(1.0);
    if !(0.0..=LONGEST_WAIT).contains(&seconds) {
        return Err(format!("`seconds` must be between 0 and {LONGEST_WAIT}"));
    }
    chip.forget_states()?;
    chip.ask(StartAccesses {
        expressions,
        access,
    })?;
    chip.ask(Run {})?;
    chip.wait_with_chip(Duration::from_secs_f64(seconds))?;
    chip.ask(StopTiming {})?;
    to_json(&chip.ask(GetAccesses {
        most: MOST_ENTRIES as u32,
    })?)
}

fn record_timeline(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        #[serde(default)]
        expressions: Vec<String>,
        seconds: Option<f64>,
        detail: Option<f64>,
    }
    let Arguments {
        expressions,
        seconds,
        detail,
    } = read(arguments)?;
    let (seconds, detail) = (seconds.unwrap_or(1.0), detail.unwrap_or(0.01));
    if !(0.0..=LONGEST_WAIT).contains(&seconds) || !(0.0..=1.0).contains(&detail) {
        return Err(format!(
            "`seconds` must be between 0 and {LONGEST_WAIT}, and `detail` between 0 and 1"
        ));
    }
    chip.forget_states()?;
    chip.ask(StartTimeline { expressions })?;
    chip.ask(Run {})?;
    chip.wait_with_chip(Duration::from_secs_f64(seconds))?;
    chip.ask(StopTiming {})?;
    let part = |seconds, parts| GetTimeline {
        end: None,
        seconds,
        parts,
    };
    let all = chip.ask(part(f64::from(u32::MAX), 1))?;
    let last = chip.ask(part(detail, 0))?;
    let summary = all.lanes.iter().map(|lane| {
        json!({
            "kind": lane.kind,
            "name": lane.name,
            "count": lane.count,
            "busy_seconds": lane.busy,
        })
    });
    Ok(json!({
        "seconds": all.seconds,
        "lost": all.lost,
        "summary": summary.collect::<Vec<_>>(),
        "last_events": last,
    }))
}

fn read_objects(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Nothing {} = read(arguments)?;
    to_json(&chip.ask(GetObjects {})?)
}

fn read_heap(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Nothing {} = read(arguments)?;
    to_json(&chip.ask(GetHeap {})?)
}

fn read_option_bytes(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Nothing {} = read(arguments)?;
    to_json(&chip.ask(GetOptionBytes {})?)
}

fn change_option_bytes(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wanted {
        changes: Vec<OptionChange>,
        #[serde(default = "yes")]
        save: bool,
    }
    let Wanted { changes, save } = read(arguments)?;
    let plan = chip.ask(PlanOptionBytes {
        changes: changes.clone(),
    })?;
    if !save {
        let steps: Vec<_> = plan.steps.iter().map(OptionStep::text).collect();
        return Ok(
            json!({ "changed": false, "steps": steps, "effects": plan.effects,
            "erases_the_flash": plan.erases, "to_go_back": plan.back,
            "going_back_erases_the_flash": plan.back_erases }),
        );
    }
    chip.ask_the_user(&question_before_options(&project_of(chip), &changes, &plan))?;
    let after = chip.ask(SetOptionBytes {
        changes,
        confirm: plan.confirm,
        erase: plan.erases,
    })?;
    Ok(json!({ "changed": true, "to_go_back": plan.back, "option_bytes": after }))
}

fn yes() -> bool {
    true
}

/// The name of its folder, so that the user knows which board is meant.
fn project_of(chip: &Chip) -> String {
    let folder = chip.path(".");
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

fn question_before_options(project: &str, changes: &[OptionChange], plan: &OptionPlan) -> Question {
    let mut lines = vec![format!("Change the option bytes of the chip of {project}?")];
    lines.extend(plan.steps.iter().map(|step| format!("- {}", step.text())));
    lines.push(String::new());
    lines.extend(plan.effects.iter().map(|effect| {
        let mark = match effect.kind {
            EffectKind::Loss => "LOST: ",
            EffectKind::Warning => "WARNING: ",
            EffectKind::Note => "",
        };
        format!("{mark}{}. {}", effect.headline, effect.detail)
    }));
    let pairs = |changes: &[OptionChange]| {
        let pairs = changes.iter();
        let pairs = pairs.map(|one| format!("{}=0x{:X}", one.name, one.value));
        pairs.collect::<Vec<_>>().join(" ")
    };
    let erases = match plan.back_erases {
        true => ", which erases the whole flash",
        false => "",
    };
    lines.push(format!("To go back: {}{erases}.", pairs(&plan.back)));
    let consent = match plan.erases {
        true => "Erase the whole flash and change the option bytes",
        false => "Change the option bytes",
    };
    Question {
        message: lines.join("\n"),
        consent: consent.into(),
        code: format!("{project} {} {}", pairs(changes), plan.confirm),
        by_hand: format!(
            "in the window with Read the Option Bytes, or with `blinkwright options set {}`.",
            pairs(changes)
        ),
    }
}

fn erase_chip(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Nothing {} = read(arguments)?;
    let folder = chip.path(".");
    let name = project::Project::load(&folder)
        .map_err(|error| error.to_string())?
        .chip(&folder);
    if !project::can_erase(&name) {
        return Err(
            "Erasing a whole chip works only with an STM32, a Nordic chip or an ESP32 so far."
                .into(),
        );
    }
    chip.ask_the_user(&question_before_erasing(&project_of(chip), &name))?;
    chip.ask(EraseChip { confirm: name })?;
    Ok(json!({ "erased": true }))
}

fn question_before_erasing(project: &str, chip: &str) -> Question {
    let rest = if project::erases_settings(chip) {
        "LOST: the settings of the chip, such as the pin for the reset, or keys."
    } else if project::is_esp32(chip) {
        "LOST: the bootloader, the partitions and stored settings, such as the Wi-Fi password. \
         The eFuses stay."
    } else {
        "Most option bytes stay. A J-Link can take write protection away. A locked chip is open \
         afterwards."
    };
    Question {
        message: format!(
            "Erase the whole flash of the {chip} of {project}?\n\
             LOST: the program on the chip, and data that it keeps in the flash.\n\
             {rest}\n\
             Uploading writes your program again. What another program has stored does not come \
             back."
        ),
        consent: format!("Erase the flash of the {chip}"),
        code: format!("{project} {chip}"),
        by_hand: "in the window with Erase the Chip, or with `blinkwright erase`.".into(),
    }
}

fn read_threads(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        thread: Option<String>,
    }
    let Arguments { thread: name } = read(arguments)?;
    let threads = chip.ask(GetThreads {})?;
    let Some(name) = name else {
        return to_json(&threads);
    };
    let Some(thread) = threads.threads.iter().find(|thread| thread.name == name) else {
        return Err(format!("there is no thread `{name}`"));
    };
    let before = threads.selected;
    chip.ask(SelectThread {
        id: Some(thread.id),
    })?;
    let functions = read_stack(chip, json!({}));
    // The user may look at another one in the window.
    chip.ask(SelectThread { id: before })?;
    let mut result = to_json(thread)?;
    result["functions"] = functions?;
    Ok(result)
}

fn read_cores(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        core: Option<u32>,
    }
    let Arguments { core } = read(arguments)?;
    let list = chip.ask(GetCores {})?;
    let Some(index) = core else {
        return to_json(&list);
    };
    chip.ask(SelectCore { index })?;
    let functions = read_stack(chip, json!({}));
    // The user may look at another one in the window.
    chip.ask(SelectCore {
        index: list.selected,
    })?;
    let core = list.cores.iter().find(|core| core.index == index);
    let mut result = to_json(&core)?;
    result["functions"] = functions?;
    Ok(result)
}

fn select_core(chip: &mut Chip, arguments: Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Arguments {
        core: u32,
    }
    let Arguments { core } = read(arguments)?;
    to_json(&chip.ask(SelectCore { index: core })?)
}

fn create_with_cube(chip: &Chip, name: &str, wanted: &str, git: bool) -> Result<Value> {
    let wanted = project::cube_chip(wanted)?;
    let created = client::cubemx::create(&chip.root(), name, &wanted, &chip)?;
    let start = || ::versions::start_project(&created.folder);
    let git_note = git.then(start).flatten();
    Ok(
        json!({ "folder": created.folder, "project": created.project, "chip": wanted,
        "note": created.note, "git_note": git_note }),
    )
}

fn misra(chip: &Chip, change: &client::analysis::MisraChange) -> Result<Value> {
    let wanted = client::analysis::choose_misra(&chip.path("."), change)?;
    let rules = client::analysis::misra_rules(&wanted);
    Ok(
        json!({ "check": wanted.wants_misra(), "profile": wanted.misra_profile,
        "edition": wanted.misra, "rules": rules }),
    )
}

fn read_stack(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Nothing {} = read(arguments)?;
    let frames = chip.ask(GetStack {})?;
    let mut result = Vec::new();
    for (index, frame) in frames.iter().enumerate().take(MOST_FRAMES) {
        let mut entry = to_json(frame)?;
        entry["frame"] = index.into();
        entry["address"] = format!("{:#010x}", frame.address).into();
        let locals = chip.ask(GetLocals {
            frame: index,
            format: Format::Automatic,
        });
        if let Ok(locals) = locals {
            let locals = locals.into_iter().map(|l| variable(&l.name, l.value));
            entry["locals"] = locals.collect();
        }
        result.push(entry);
    }
    Ok(json!(result))
}

fn read_peripheral(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Path { path } = read(arguments)?;
    let (name, wanted) = match path.split_once('.') {
        Some((name, register)) => (name.to_owned(), Some(register.to_owned())),
        None => (path.clone(), None),
    };
    let registers = chip.ask(DescribePeripheral { name: name.clone() })?;
    let Some(wanted) = wanted else {
        // Those with side effects have no value here.
        let values = chip.ask(ReadPeripheral { path: name })?;
        let values = values.into_iter().map(|register| {
            let value = register.value.map(|value| format!("{value:#x}"));
            (register.name, json!(value))
        });
        return Ok(Value::Object(values.collect()));
    };
    let register = registers
        .iter()
        .find(|register| register.name.eq_ignore_ascii_case(&wanted))
        .ok_or_else(|| format!("{name} has no register `{wanted}`"))?;
    if register.changes_when_read {
        return Err(format!(
            "{path} changes when it is read, which would disturb the program. Ask the user to \
             read it in Blinkwright"
        ));
    }
    let values = chip.ask(ReadPeripheral { path })?;
    let value = values.iter().find_map(|value| value.value);
    let value = value.ok_or("this register cannot be read")?;
    let fields = register.fields.iter().map(|field| {
        let part = field.value(value);
        json!({
            "name": field.name,
            "value": part,
            "meaning": field.choice(part).map(|choice| &choice.name),
            "description": field.description,
        })
    });
    Ok(json!({
        "name": register.name,
        "description": register.description,
        "address": format!("{:#010x}", register.address),
        "value": format!("{value:#x}"),
        "fields": fields.collect::<Vec<_>>(),
    }))
}

/// Waits for the end of a movement.
fn stopped(chip: &mut Chip, time: Duration) -> Result<Value> {
    match chip.wait_for_stop(time)? {
        Some(state) => to_json(&state),
        None => Ok(json!({
            "state": "running",
            "note": "the program did not stop in this time and still runs",
        })),
    }
}

fn control(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let Action { action, seconds } = read(arguments)?;
    let wait = duration(seconds.unwrap_or(0.0))?;
    chip.forget_states()?;
    let step = match action.as_str() {
        "halt" => return to_json(&chip.ask(Pause {})?),
        "reset_and_halt" => {
            return to_json(&chip.ask(Reset {
                halt: true,
                exact: false,
            })?);
        }
        "run" | "reset" | "reset_exact" => {
            let state = match action.as_str() {
                "run" => chip.ask(Run {})?,
                reset => chip.ask(Reset {
                    halt: false,
                    exact: reset == "reset_exact",
                })?,
            };
            if wait.is_zero() {
                return to_json(&state);
            }
            return stopped(chip, wait);
        }
        "step_over" => StepKind::Over,
        "step_into" => StepKind::Into,
        "step_out" => StepKind::Out,
        "step_instruction" => StepKind::Instruction,
        other => return Err(format!("there is no action `{other}`")),
    };
    chip.ask(Step { kind: step })?;
    stopped(chip, STEP_TIME)
}

fn lines_of(chip: &mut Chip, file: &std::path::Path) -> Result<Vec<LineBreakpoint>> {
    let all = chip.ask(ListBreakpoints {})?.into_iter();
    let here = all.filter(|breakpoint| breakpoint.file == file);
    let lines = here.map(|Breakpoint { line, rule, .. }| LineBreakpoint { line, rule });
    Ok(lines.collect())
}

fn watched(chip: &mut Chip) -> Result<Vec<Watchpoint>> {
    let all = chip.ask(ListWatchpoints {})?.into_iter();
    Ok(all.map(|status| status.watchpoint).collect())
}

fn breakpoints(chip: &mut Chip) -> Result<Value> {
    Ok(json!({
        "lines": to_json(&chip.ask(ListBreakpoints {})?)?,
        "variables": to_json(&chip.ask(ListWatchpoints {})?)?,
        "slots": to_json(&chip.ask(GetSlots {})?)?,
    }))
}

fn remove_breakpoint(chip: &mut Chip, arguments: Value) -> Result<Value> {
    let unknown = || Err("there is no such breakpoint; see list_breakpoints".to_owned());
    match read(arguments)? {
        OldBreakpoint {
            file: Some(file),
            line: Some(line),
            expression: None,
        } => {
            let file = chip.path(&file);
            let mut lines = lines_of(chip, &file)?;
            let count = lines.len();
            lines.retain(|known| known.line != line);
            if lines.len() == count {
                return unknown();
            }
            chip.ask(SetBreakpoints { file, lines })?;
        }
        OldBreakpoint {
            file: None,
            line: None,
            expression: Some(expression),
        } => {
            let mut watchpoints = watched(chip)?;
            let count = watchpoints.len();
            watchpoints.retain(|known| known.expression != expression);
            if watchpoints.len() == count {
                return unknown();
            }
            chip.ask(SetWatchpoints { watchpoints })?;
        }
        _ => return Err("give `file` and `line`, or `expression`".into()),
    }
    breakpoints(chip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_are_complete() {
        for tool in describe(Level::Modify) {
            let name = tool["name"].as_str().unwrap();
            let properties = tool["inputSchema"]["properties"].as_object().unwrap();
            for required in tool["inputSchema"]["required"].as_array().unwrap() {
                assert!(
                    properties.contains_key(required.as_str().unwrap()),
                    "{name}"
                );
            }
            assert!(tool["description"].as_str().unwrap().len() > 15, "{name}");
        }
    }

    #[test]
    fn reads_rules_and_rejects_unknown_names() {
        let new: NewBreakpoint =
            read(json!({ "file": "a.c", "line": 3, "condition": "x > 1", "skip": 2 })).unwrap();
        let rule = Rule::from(new.rule);
        assert_eq!((rule.condition.as_str(), rule.skip), ("x > 1", 2));
        let wrong = read::<NewBreakpoint>(json!({ "file": "a.c", "line": 3, "if": "x" }));
        assert!(wrong.err().unwrap().contains("`if`"));
        assert!(read::<Nothing>(json!({ "x": 1 })).is_err());
    }

    #[test]
    fn questions_tell_what_is_lost_and_the_way_back() {
        let stm32 = question_before_erasing("pump", "STM32F407VG");
        assert!(stm32.message.contains("STM32F407VG of pump"));
        assert!(!stm32.message.contains("settings of the chip"));
        let nordic = question_before_erasing("pump", "nRF52832_xxAA");
        assert!(nordic.message.contains("LOST: the settings of the chip"));

        let change = |value| OptionChange {
            name: "BOR_LEV".into(),
            value,
        };
        let plan = OptionPlan {
            steps: Vec::new(),
            effects: vec![OptionEffect {
                kind: EffectKind::Loss,
                headline: "The flash is erased".into(),
                detail: "With the program.".into(),
            }],
            erases: true,
            back: vec![change(3)],
            back_erases: false,
            confirm: "c0de".into(),
        };
        let asked = question_before_options("pump", &[change(0)], &plan);
        assert!(asked.message.contains("LOST: The flash is erased"));
        assert!(asked.message.contains("To go back: BOR_LEV=0x3."));
        assert!(asked.consent.contains("Erase"));
        // Another plan needs another answer.
        let other = OptionPlan {
            confirm: "other".into(),
            ..plan
        };
        let other = question_before_options("pump", &[change(0)], &other);
        assert_ne!(asked.code, other.code);
    }

    #[test]
    fn describes_recordings() {
        let samples: Vec<_> = (0..101)
            .map(|index| Sample {
                time: 5.0 + f64::from(index) / 100.0,
                values: vec![Some(f64::from(index / 50)), None],
            })
            .collect();
        let result = describe_samples(&["a".into(), "b".into()], &samples);
        assert_eq!(result["samples_per_second"], 100.0);
        let a = &result["variables"][0];
        assert_eq!((&a["smallest"], &a["largest"]), (&json!(0.0), &json!(2.0)));
        assert_eq!(a["changes"], 2);
        assert!(a["points_time_value"].as_array().unwrap().len() <= MOST_POINTS);
        assert_eq!(result["variables"][1]["mean"], Value::Null);
        assert!(result["note"].as_str().unwrap().starts_with("101 of"));
    }
}
