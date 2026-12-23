use std::{fs, path::Path};

use super::*;
use crate::{build_command, tests::folder};

const CPROJECT: &str = r#"<?xml version="1.0"?><?fileVersion 4.0.0?><cproject>
<configuration artifactExtension="elf" name="Debug" postbuildStep="copy"
  parent="com.st.stm32cube.ide.mcu.gnu.managedbuild.config.exe.debug">
 <folderInfo name="/" resourcePath=""><toolChain>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.option.target_mcu" value="STM32F446RETx"/>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.option.fpu" value="x.option.fpu.value.fpv4-sp-d16"/>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.option.floatabi" value="x.option.floatabi.value.hard"/>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.option.nanoprintffloat" value="true"/>
  <option name="Stack report" superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.option.new" value="true"/>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.tool.c.compiler.option.optimization.level" value="x.level.value.os"/>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.tool.c.compiler.option.definedsymbols">
   <listOptionValue value="STM32F446xx"/><listOptionValue value="NAME=&quot;a;b&quot;"/></option>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.tool.c.compiler.option.includepaths">
   <listOptionValue value="../Core/Inc"/><listOptionValue value="&quot;C:\other&quot;"/></option>
  <option superClass="com.st.stm32cube.ide.mcu.gnu.managedbuild.tool.c.linker.option.script"
   value="${workspace_loc:/${ProjName}/F446.ld}"/>
 </toolChain></folderInfo>
 <fileInfo resourcePath="Core/main.c"/>
 <sourceEntries><entry excluding="old.c|Tests" kind="sourcePath" name="Core"/>
  <entry kind="sourcePath" name="Shared"/></sourceEntries>
</configuration></cproject>"#;

const PROJECT: &str = r"<projectDescription><name>Blink</name><linkedResources>
<link><name>Shared/led.c</name><type>1</type><locationURI>PARENT-1-PROJECT_LOC/common/led.c</locationURI></link>
<link><name>Far.c</name><type>1</type><location>C:/far.c</location></link>
</linkedResources></projectDescription>";

fn write(folder: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

const MAKEFILE: &str = "# tool: [projectgenerator]
TARGET = blink
DEBUG = 1
OPT = -Og
BUILD_DIR = build
C_SOURCES = \\
Core/Src/main.c \\
Core/Src/system.c
CXX_SOURCES = $(wildcard App/*.cpp)
ASM_SOURCES = startup.s
CPU = -mcpu=cortex-m4
FPU = -mfpu=fpv4-sp-d16
MCU = $(CPU) -mthumb $(FPU) -mfloat-abi=hard
C_DEFS = -DUSE_HAL_DRIVER -D STM32F446xx '-D__weak=__attribute__((weak))'
C_INCLUDES = -ICore/Inc -I /far/away
CFLAGS += $(MCU) $(C_DEFS) $(C_INCLUDES) $(OPT) -Wall -fdata-sections -fstack-usage
ifeq ($(DEBUG), 1)
CFLAGS += -g -gdwarf-2
endif
CFLAGS += -MMD -MP -MF\"$(@:%.o=%.d)\"
CXXFLAGS = $(CFLAGS) -std=c++20
LDSCRIPT = STM32F446RETx_FLASH.ld
LIBS = -lc -lm -lnosys -ldsp
LDFLAGS = $(MCU) -specs=nano.specs -T$(LDSCRIPT) $(LIBS) -u _printf_float -Wl,-Map=$(BUILD_DIR)/$(TARGET).map,--cref -Wl,--gc-sections
all: x
\t$(CC) $(CFLAGS)
";

#[test]
fn a_makefile_of_cubemx_becomes_a_cmake_project() {
    let dir = folder("import-make");
    write(
        &dir,
        &[
            ("Makefile", MAKEFILE),
            ("STM32F446RETx_FLASH.ld", ""),
            ("App/b.cpp", ""),
            ("App/b.h", ""),
        ],
    );
    // It is built as it is, so that nobody has to import it.
    assert!(build_command(&dir, &Project::default()).is_some_and(|it| it.starts_with("make")));
    let found = inspect(&dir).unwrap();
    let [one] = &found[..] else {
        panic!("{found:?}")
    };
    assert_eq!((one.tool, one.file.as_str()), (Tool::Make, "Makefile"));
    assert_eq!(one.chip.as_deref(), Some("STM32F446RE"));
    assert_eq!(one.device, "STM32F446xx");
    let sources = [
        "Core/Src/main.c",
        "Core/Src/system.c",
        "App/b.cpp",
        "startup.s",
    ];
    assert_eq!(one.sources, sources);
    assert_eq!(one.includes, ["Core/Inc"]);
    assert_eq!(one.defines.len(), 3);
    assert_eq!(one.program.as_deref(), Some("build/blink.elf"));
    assert!(one.notes[0].contains("/far/away"));

    apply(&dir, &plan(&dir, one, None).unwrap()).unwrap();
    let lists = fs::read_to_string(dir.join("CMakeLists.txt")).unwrap();
    for part in [
        "-mcpu=cortex-m4",
        "-mfloat-abi=hard",
        "-Og",
        "-fstack-usage",
        "__weak=__attribute__((weak))",
        "-u _printf_float",
        "--specs=nano.specs",
        "-ldsp",
        "-std=c++20",
    ] {
        assert!(lists.contains(part), "{part}: {lists}");
    }
    assert!(!lists.contains("-MF") && !lists.contains("--cref"));
    assert!(build_command(&dir, &Project::default()).is_some_and(|it| it.starts_with("cmake")));
    assert_eq!(fs::read_to_string(dir.join("Makefile")).unwrap(), MAKEFILE);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cubeide_becomes_a_cmake_project() {
    let dir = folder("cubeide");
    write(
        &dir,
        &[
            ("app/.cproject", CPROJECT),
            ("app/.project", PROJECT),
            ("app/Core/main.c", ""),
            ("app/Core/start.s", ""),
            ("app/Core/old.c", ""),
            ("app/Core/Tests/t.c", ""),
            ("app/Other/x.c", ""),
            ("common/led.c", ""),
        ],
    );
    let found = inspect(&dir).unwrap();
    let [one] = &found[..] else {
        panic!("{found:?}")
    };
    assert_eq!(
        (one.tool, one.configuration.as_str()),
        (Tool::CubeIde, "Debug")
    );
    assert_eq!(one.chip.as_deref(), Some("STM32F446RE"));
    assert_eq!(
        one.sources,
        ["app/Core/main.c", "app/Core/start.s", "common/led.c"]
    );
    assert_eq!(one.includes, ["app/Core/Inc"]);
    assert_eq!(one.linker_script.as_deref(), Some("app/F446.ld"));
    let notes = one.notes.join("\n");
    for expected in [
        "Far.c",
        "C:/other",
        "Core/main.c has",
        "Stack report",
        "after the build",
    ] {
        assert!(notes.contains(expected), "{expected}: {notes}");
    }

    assert!(plan(&dir, one, Some("STM32XX")).is_err());
    let made = plan(&dir, one, None).unwrap();
    assert!(!dir.join("CMakeLists.txt").exists() && !Project::exists(&dir));
    let cmake = &made.files[0].1;
    for expected in [
        "project(firmware C ASM)",
        "\"${CMAKE_CURRENT_SOURCE_DIR}/common/led.c\"",
        "\"-mcpu=cortex-m4\"",
        "\"-mfpu=fpv4-sp-d16\"",
        "$<$<COMPILE_LANGUAGE:C>:-Os>",
        "NAME=\\\"a\\;b\\\"",
        "-u _printf_float",
        "\"-T${CMAKE_CURRENT_SOURCE_DIR}/app/F446.ld\"",
    ] {
        assert!(cmake.contains(expected), "{expected}\n{cmake}");
    }
    // Nothing is replaced, and a failed import leaves nothing behind.
    write(&dir, &[("CMakePresets.json", "mine")]);
    assert!(
        plan(&dir, one, None)
            .unwrap_err()
            .contains("CMakePresets.json")
    );
    assert!(apply(&dir, &made).is_err());
    assert!(!dir.join("CMakeLists.txt").exists() && !Project::exists(&dir));
    fs::remove_file(dir.join("CMakePresets.json")).unwrap();
    apply(&dir, &made).unwrap();
    let project = Project::load(&dir).unwrap();
    assert_eq!(project.build.program, "build/firmware.elf");
    assert_eq!(exact_chip("Default"), None);
    assert_eq!(project.target.chip, "STM32F446RE");
    assert!(
        build_command(&dir, &project)
            .unwrap()
            .contains("--preset debug")
    );
    assert!(plan(&dir, one, None).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keil_and_iar_keep_their_build() {
    let dir = folder("vendors");
    let keil = r"<Project><Targets><Target><TargetName>Flash</TargetName>
<Device>STM32F103C8</Device><OutputDirectory>Objects\</OutputDirectory><OutputName>motor</OutputName>
<Cads><VariousControls><Define>USE_HAL, STM32F103xB</Define><IncludePath>..\Inc;.\RTE</IncludePath></VariousControls></Cads>
<Groups><Group><GroupName>App</GroupName><Files>
<File><FileName>main.c</FileName><FilePath>..\Src\main.c</FilePath></File>
<File><FilePath>..\Src\off.c</FilePath><FileOption><IncludeInBuild>0</IncludeInBuild></FileOption></File>
<File><FilePath>notes.txt</FilePath></File></Files></Group>
<Group><GroupName>::CMSIS</GroupName></Group></Groups></Target></Targets></Project>";
    let iar = r"<project><configuration><name>Release</name><toolchain><name>ARM</name></toolchain><settings><data>
<option><name>ExePath</name><state>$CONFIG_NAME$\Exe</state></option>
<option><name>OGChipSelectEditMenu</name><state>GD32L235xB	GD GD32L235xB</state></option>
<option><name>IlinkOutputFile</name><state>###Unitialized###</state></option>
<option><name>CCDefines</name><state>GD32L235</state><state></state></option>
<option><name>CCIncludePath2</name><state>$PROJ_DIR$\User</state></option>
</data></settings></configuration>
<group><name>App</name><file><name>$PROJ_DIR$\User\main.c</name></file>
<group><name>Off</name><excluded><configuration>Release</configuration></excluded>
<file><name>$PROJ_DIR$\User\can.c</name></file></group></group></project>";
    write(&dir, &[("MDK-ARM/motor.uvprojx", keil), ("fan.ewp", iar)]);
    let found = inspect(&dir).unwrap();
    let (iar, keil) = (&found[0], &found[1]);
    assert_eq!(keil.program.as_deref(), Some("MDK-ARM/Objects/motor.axf"));
    assert_eq!(keil.sources, ["Src/main.c"]);
    assert_eq!(keil.includes, ["Inc", "MDK-ARM/RTE"]);
    assert_eq!(keil.defines, ["USE_HAL", "STM32F103xB"]);
    assert!(keil.notes.iter().any(|note| note.contains("packs")));
    assert_eq!(iar.program.as_deref(), Some("Release/Exe/fan.out"));
    assert_eq!((iar.sources.len(), iar.defines.len()), (1, 1));
    // A kind of chips is not enough for a debug probe.
    assert_eq!((iar.device.as_str(), &iar.chip), ("GD32L235xB", &None));
    assert!(plan(&dir, iar, None).unwrap_err().contains("exact chip"));

    let made = plan(&dir, iar, Some("GD32L235RB")).unwrap();
    assert!(made.files.is_empty());
    apply(&dir, &made).unwrap();
    let project = Project::load(&dir).unwrap();
    assert_eq!(project.target.chip, "GD32L235RB");
    assert_eq!(project.build.program, "Release/Exe/fan.out");
    // The chip of an existing project is the user's decision.
    assert!(plan(&dir, keil, None).unwrap_err().contains("GD32L235RB"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_can_be_built_comes_first() {
    let dir = folder("first");
    let keil = "<Project><Targets><Target><TargetName>A</TargetName><Device>STM32F407VG</Device>\
                </Target></Targets></Project>";
    write(&dir, &[("MDK-ARM/old.uvproj", keil)]);
    assert!(advice(&dir).unwrap().contains("cannot be built here"));
    write(
        &dir,
        &[
            ("MDK-ARM/Backup of a.uvprojx", keil),
            ("STM32CubeIDE/.cproject", CPROJECT),
            ("STM32CubeIDE/.project", PROJECT),
        ],
    );
    let files: Vec<_> = inspect(&dir)
        .unwrap()
        .into_iter()
        .map(|one| one.file)
        .collect();
    assert_eq!(
        files,
        [
            "STM32CubeIDE/.cproject",
            "MDK-ARM/old.uvproj",
            "MDK-ARM/Backup of a.uvprojx"
        ]
    );
    assert!(advice(&dir).unwrap().contains("Import it first"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_old_file_gets_the_header_that_it_misses() {
    let dir = folder("caddr");
    write(
        &dir,
        &[
            ("app/.cproject", CPROJECT),
            ("app/.project", PROJECT),
            ("app/F446.ld", ""),
            ("app/Core/main.c", "#include <sys/types.h>\ncaddr_t a;"),
            (
                "app/Core/sysmem.c",
                "#include <stdio.h>\ncaddr_t _sbrk(int incr);",
            ),
        ],
    );
    let found = inspect(&dir).unwrap();
    let made = plan(&dir, &found[0], None).unwrap();
    let text = &made.files[0].1;
    let (_, end) = text.split_once("set_source_files_properties(").unwrap();
    assert!(
        end.contains("Core/sysmem.c") && !end.contains("main.c"),
        "{end}"
    );
    assert!(end.contains("-include;sys/types.h"));
    assert!(made.notes.iter().any(|note| note.contains("sysmem.c")));
    fs::remove_dir_all(dir).unwrap();
}

/// The start of a startup file of Keil, with the table of interrupts.
fn startup_of_keil() -> String {
    format!(
        "Stack_Size EQU 0x800\nHeap_Size EQU 0x100\n__Vectors DCD __initial_sp\n DCD Reset_Handler\n\
         {} DCD TIM2_IRQHandler ; Timer\n__Vectors_End\n AREA |.text|, CODE\n IMPORT SystemInit\n",
        " DCD 0\n".repeat(14)
    )
}

#[test]
fn keil_becomes_a_project_for_gcc() {
    let dir = folder("keil-gcc");
    let keil = r#"<Project><Targets><Target><TargetName>Flash</TargetName><Device>STM32F407VG</Device>
<Cpu>IRAM(0x20000000-0x2001FFFF) IRAM2(0x10000000,0x10000) IROM(0x8000000-0x80FFFFF) CPUTYPE("Cortex-M4") FPU2</Cpu>
<OutputDirectory>out\</OutputDirectory><OutputName>motor</OutputName><RvdsVP>2</RvdsVP>
<OCR_RVCT4><StartAddress>0x8004000</StartAddress><Size>0xFC000</Size></OCR_RVCT4>
<Cads><VariousControls><IncludePath>..\CMSIS\Device\Include</IncludePath></VariousControls></Cads>
<Groups><Group><Files><File><FilePath>..\Src\main.c</FilePath></File>
<File><FilePath>..\old.lib</FilePath></File><File><FilePath>startup.s</FilePath></File>
</Files></Group></Groups></Target></Targets></Project>"#;
    write(
        &dir,
        &[
            ("MDK/motor.uvprojx", keil),
            ("MDK/startup.s", &startup_of_keil()),
            ("CMSIS/Include/core_cm4.h", ""),
            (
                "Src/main.c",
                "__weak void go(void) {}\nint fputc(int c, FILE *f) {\n}",
            ),
        ],
    );
    let one = inspect(&dir).unwrap().remove(0);
    assert!(one.builds() && one.changes_compiler(), "{:?}", one.notes);
    assert_eq!(one.sources, ["gcc/startup.c", "Src/main.c"]);
    assert_eq!(
        one.includes,
        ["CMSIS/Device/Include", "gcc", "CMSIS/Include"]
    );
    assert!(one.notes.iter().any(|note| note.contains("old.lib")));
    let made = plan(&dir, &one, None).unwrap();
    let file = |name: &str| &made.files.iter().find(|file| file.0 == name).unwrap().1;
    let script = file("gcc/firmware.ld");
    // The dialog wins over the chip: a bootloader lies before it.
    assert!(script.contains("ORIGIN = 0x08004000, LENGTH = 0xFC000"));
    assert!(script.contains("RAM2 (xrw) : ORIGIN = 0x10000000, LENGTH = 0x10000"));
    assert!(script.contains("_Min_Stack_Size = 0x800"));
    let startup = file("gcc/startup.c");
    assert!(startup.contains("WEAK void TIM2_IRQHandler(void);"));
    assert!(startup.contains("SystemInit();") && startup.contains("_write"));
    assert!(!startup.contains('@') && !script.contains('@'));
    let cmake = file("CMakeLists.txt");
    assert!(cmake.contains("-mfpu=fpv4-sp-d16") && cmake.contains("blinkwright_words.h"));

    // Whoever has the other compiler can keep it.
    let made = plan(&dir, &one.clone().debug_only(), None).unwrap();
    assert!(made.files.is_empty());
    assert!(made.settings.contains(&"Program: MDK/out/motor.axf".into()));

    apply(&dir, &plan(&dir, &one, None).unwrap()).unwrap();
    assert!(dir.join("gcc/startup.c").is_file());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn iar_becomes_a_project_for_gcc() {
    let dir = folder("iar-gcc");
    let iar = r"<project><configuration><name>Debug</name><toolchain><name>ARM</name></toolchain><settings><data>
<option><name>OGChipSelectEditMenu</name><state>STM32F103RB	ST STM32F103RB</state></option>
<option><name>IlinkIcfOverride</name><state>1</state></option>
<option><name>IlinkIcfFile</name><state>$PROJ_DIR$\flash.icf</state></option>
</data></settings></configuration>
<file><name>$PROJ_DIR$\startup.s</name></file><file><name>$PROJ_DIR$\main.c</name></file></project>";
    let icf = "define symbol __ICFEDIT_region_ROM_start__ = 0x08000000;\n\
               define symbol __ICFEDIT_region_ROM_end__   = 0x0801FFFF;\n\
               define symbol __ICFEDIT_region_RAM_start__ = 0x20000000;\n\
               define symbol __ICFEDIT_region_RAM_end__   = 0x20004FFF;\n\
               define symbol __ICFEDIT_size_cstack__ = 0x600;\n";
    let startup = format!(
        "__vector_table\n DCD sfe(CSTACK)\n DCD Reset_Handler\n{} THUMB\n",
        " DCD 0\n".repeat(14)
    );
    write(
        &dir,
        &[
            ("fan.ewp", iar),
            ("flash.icf", icf),
            ("startup.s", &startup),
            ("main.c", ""),
        ],
    );
    let one = inspect(&dir).unwrap().remove(0);
    let made = plan(&dir, &one, None).unwrap();
    let file = |name: &str| &made.files.iter().find(|file| file.0 == name).unwrap().1;
    assert!(file("CMakeLists.txt").contains("-mcpu=cortex-m3"));
    let script = file("gcc/firmware.ld");
    assert!(script.contains("LENGTH = 0x20000") && script.contains("LENGTH = 0x5000"));
    assert!(script.contains("_Min_Stack_Size = 0x600"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn freertos_needs_its_part_for_gcc() {
    let dir = folder("rtos-gcc");
    let keil = r"<Project><Target><TargetName>A</TargetName><Device>STM32F407VG</Device>
<Cpu>IRAM(0x20000000,0x20000) IROM(0x8000000,0x100000) CPUTYPE(&quot;Cortex-M4&quot;)</Cpu>
<File><FilePath>startup.s</FilePath></File>
<File><FilePath>OS/portable/RVDS/ARM_CM4F/port.c</FilePath></File></Target></Project>";
    let keil = keil.replace("<File><FilePath>s", "<Group><File><FilePath>s");
    let keil = keil.replace("</File></Target>", "</File></Group></Target>");
    write(
        &dir,
        &[("a.uvprojx", &keil), ("startup.s", &startup_of_keil())],
    );
    let one = inspect(&dir).unwrap().remove(0);
    assert!(!one.builds() && one.notes[0].contains("portable/GCC/ARM_CM4F"));
    write(&dir, &[("OS/portable/GCC/ARM_CM4F/port.c", "")]);
    let one = inspect(&dir).unwrap().remove(0);
    assert_eq!(
        one.sources,
        ["gcc/startup.c", "OS/portable/GCC/ARM_CM4F/port.c"]
    );
    fs::remove_dir_all(dir).unwrap();
}
