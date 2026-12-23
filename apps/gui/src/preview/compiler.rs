//! Draft compiler, linker and export settings without configuring or executing
//! the project.
use super::{Snapshot, memory::changed_lines};
use crate::preferences::controls::{choice, muted, row, switch, text_field};
use crate::question::{Tone, note, notice};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::InputState,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::compiler::{self, Already, Kind, Options};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tab {
    Compiler,
    Linker,
    Outputs,
}

const TABS: [Tab; 3] = [Tab::Compiler, Tab::Linker, Tab::Outputs];

pub(crate) struct Build {
    snapshot: Snapshot,
    options: Options,
    original: Options,
    /// Own rules in the file write the map or the exports.
    own_outputs: bool,
    kind: Kind,
    /// What the other files of the project switch on themselves.
    already: Already,
    tab: Tab,
    defines: Entity<InputState>,
    includes: Entity<InputState>,
    libraries: Entity<InputState>,
    linker_flags: Entity<InputState>,
    export_name: Entity<InputState>,
    review: Option<String>,
    details: bool,
    error: Option<String>,
}

pub(crate) fn open(
    snapshot: Snapshot,
    options: Options,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Build> {
    let mut input = |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
    let defines = input(options.defines.join(" "));
    let includes = input(options.includes.join(", "));
    let libraries = input(options.libraries.join(", "));
    let linker_flags = input(options.linker_flags.join(" "));
    let export_name = input(options.export_name.clone());
    let own_outputs = !compiler::outputs_editable(&snapshot.path, &snapshot.text);
    let kind = compiler::kind(&snapshot.text);
    let already = match kind {
        Kind::Starter => Already::default(),
        Kind::Own => compiler::already(&snapshot.path, &snapshot.text),
    };
    let view = cx.new(|_| Build {
        snapshot,
        kind,
        already,
        original: options.clone(),
        options,
        own_outputs,
        tab: Tab::Compiler,
        defines,
        includes,
        libraries,
        linker_flags,
        export_name,
        review: None,
        details: false,
        error: None,
    });
    let handle = view.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let cancel = view.clone();
        dialog
            .w(px(792.))
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .on_cancel(move |_, _, cx| cancel.update(cx, |v, cx| v.back(cx)))
            .child(view.clone())
    });
    handle
}

impl Build {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        self.error = None;
        cx.notify();
        self.review.take().is_none()
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn sample(&mut self) {
        self.options.lto = true;
        self.options.optimization = "Os".into();
    }

    #[cfg(feature = "measure")]
    pub(crate) fn sample_exports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.options.nano = true;
        self.options.gc_sections = true;
        self.export_name
            .update(cx, |name, cx| name.set_value("app-1.0", window, cx));
    }

    #[cfg(any(test, feature = "measure"))]
    pub(crate) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn type_text(
        &mut self,
        tab: Tab,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = match tab {
            Tab::Compiler => &self.defines,
            Tab::Linker => &self.linker_flags,
            Tab::Outputs => &self.export_name,
        };
        field.update(cx, |field, cx| field.set_value(text, window, cx));
    }

    #[cfg(test)]
    pub(crate) fn tab(&self) -> Tab {
        self.tab
    }

    /// The settings with what stands in the text fields.
    fn typed(&self, cx: &App) -> Options {
        let words = |field: &Entity<InputState>| {
            let text = field.read(cx).value();
            text.split_whitespace().map(String::from).collect()
        };
        let list = |field: &Entity<InputState>| {
            let text = field.read(cx).value();
            if text.trim().is_empty() {
                Vec::new()
            } else {
                text.split(',').map(|s| s.trim().to_owned()).collect()
            }
        };
        Options {
            defines: words(&self.defines),
            includes: list(&self.includes),
            libraries: list(&self.libraries),
            linker_flags: words(&self.linker_flags),
            export_name: self.export_name.read(cx).value().trim().to_owned(),
            ..self.options.clone()
        }
    }

    /// The page with the setting that cannot be used.
    fn tab_with_error(&self, options: &Options) -> Tab {
        let works = |options: &Options| {
            compiler::draft(&self.snapshot.path, &self.snapshot.text, options).is_ok()
        };
        let outputs = options.with_outputs_of(&self.original);
        if works(&outputs) {
            Tab::Outputs
        } else if works(&outputs.with_linker_of(&self.original)) {
            Tab::Linker
        } else {
            Tab::Compiler
        }
    }

    pub(crate) fn advance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(text) = &self.review {
            self.snapshot.replace(text.clone(), window, cx)?;
            window.close_dialog(cx);
            return Ok(());
        }
        self.snapshot.check_current(cx)?;
        self.options = self.typed(cx);
        let draft = compiler::draft(&self.snapshot.path, &self.snapshot.text, &self.options);
        let text = match draft {
            Ok(text) => text,
            Err(why) => {
                self.tab = self.tab_with_error(&self.options);
                return Err(why);
            }
        };
        if text == self.snapshot.text.as_ref() {
            return Err("Choose a different setting to review changes.".into());
        }
        self.review = Some(text);
        self.details = false;
        self.error = None;
        cx.notify();
        Ok(())
    }

    fn group(
        &self,
        id: &'static str,
        labels: &'static [&'static str],
        values: &'static [&'static str],
        field: fn(&mut Options) -> &mut String,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        let mut options = self.options.clone();
        let current = field(&mut options);
        let index = values.iter().position(|v| v == current).unwrap_or(0);
        choice(id, labels.iter().copied(), index, move |i, _, cx| {
            view.update(cx, |v, cx| {
                *field(&mut v.options) = values[i].into();
                v.error = None;
                cx.notify();
            })
        })
    }

    fn toggle(
        &self,
        id: &'static str,
        on: bool,
        set: fn(&mut Options, bool),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.entity();
        switch(id, on, move |on, _, cx| {
            view.update(cx, |v, cx| {
                set(&mut v.options, on);
                v.error = None;
                cx.notify();
            })
        })
    }

    /// A switch, or the word that the project has it on already.
    fn toggle_unless(
        &self,
        already: bool,
        id: &'static str,
        on: bool,
        set: fn(&mut Options, bool),
        cx: &Context<Self>,
    ) -> AnyElement {
        if already && !on {
            let text = "Already on in the project";
            return div().text_sm().child(text).into_any_element();
        }
        self.toggle(id, on, set, cx).into_any_element()
    }

    /// For projects of other tools: what is not chosen stays as it is.
    fn own_compiler_fields(&self, cx: &Context<Self>) -> Div {
        let optimization = self.group(
            "optimization",
            &["Keep", "Og", "O0", "O1", "O2", "O3", "Os"],
            &["default", "Og", "O0", "O1", "O2", "O3", "Os"],
            |o| &mut o.optimization,
            cx,
        );
        let debug = self.group(
            "debug-info",
            &["Keep", "Off", "Minimal", "Full"],
            &["default", "g0", "g1", "g3"],
            |o| &mut o.debug,
            cx,
        );
        let warnings = self.group(
            "warnings",
            &["Keep", "Basic", "Extra", "As errors"],
            &["default", "basic", "extra", "strict"],
            |o| &mut o.warnings,
            cx,
        );
        self.compiler_rows(optimization, debug, warnings, cx)
    }

    fn compiler_fields(&self, cx: &Context<Self>) -> Div {
        if self.kind == Kind::Own {
            return self.own_compiler_fields(cx);
        }
        let optimization = self.group(
            "optimization",
            &["Auto", "Og", "O0", "O1", "O2", "O3", "Os"],
            &["default", "Og", "O0", "O1", "O2", "O3", "Os"],
            |o| &mut o.optimization,
            cx,
        );
        let debug = self.group(
            "debug-info",
            &["Off", "Minimal", "Full"],
            &["g0", "g1", "g3"],
            |o| &mut o.debug,
            cx,
        );
        let warnings = self.group(
            "warnings",
            &["Basic", "Extra", "As errors"],
            &["basic", "extra", "strict"],
            |o| &mut o.warnings,
            cx,
        );
        self.compiler_rows(optimization, debug, warnings, cx)
    }

    fn compiler_rows(
        &self,
        optimization: impl IntoElement,
        debug: impl IntoElement,
        warnings: impl IntoElement,
        cx: &Context<Self>,
    ) -> Div {
        let is_own = self.kind == Kind::Own;
        let opt_hint = match self.options.optimization.as_str() {
            "default" if is_own => "Debug and Release stay as the project sets them.",
            "default" => "Auto uses Og in Debug and O2 in Release.",
            "Os" => "Favor smaller firmware in both profiles.",
            "Og" => "Keep source stepping practical in both profiles.",
            "O0" => "Disable optimization in both profiles.",
            _ => "Optimize for speed. Stepping may skip source lines.",
        };
        let debug_hint = match self.options.debug.as_str() {
            "default" => "Stays as the project sets it.",
            "g0" => "Source breakpoints and variables will be unavailable.",
            "g1" => "Line numbers only. Local variables may be unavailable.",
            _ => "Include source lines, variables and macros in the ELF.",
        };
        let warning_hint = match self.options.warnings.as_str() {
            "default" => "Stay as the project sets them.",
            "strict" => "Any warning stops the build, including driver warnings.",
            "extra" => "Enable common and additional checks (-Wall -Wextra).",
            _ => "Enable common checks (-Wall).",
        };
        v_flex()
            .child(row("Optimization", Some(opt_hint), optimization, cx))
            .child(row("Debug information", Some(debug_hint), debug, cx))
            .child(row("Compiler warnings", Some(warning_hint), warnings, cx))
            .child(text_field(
                "Preprocessor definitions",
                "Separate entries with spaces, for example LED=1 USE_UART. Omit -D.",
                &self.defines,
                cx,
            ))
            .child(text_field(
                "Include folders",
                "Relative to the project. Separate paths with commas, for example include, lib/sensors.",
                &self.includes,
                cx,
            ))
    }

    fn linker_fields(&self, cx: &Context<Self>) -> Div {
        let options = &self.options;
        let already = self.already;
        let has_nano = options.nano || already.nano;
        let gc = self.toggle_unless(
            already.gc_sections,
            "gc-sections",
            options.gc_sections,
            |o, on| o.gc_sections = on,
            cx,
        );
        let lto = self.toggle("lto", options.lto, |o, on| o.lto = on, cx);
        let heap = self.toggle("c-heap", options.c_heap, |o, on| o.c_heap = on, cx);
        let float = self.toggle(
            "float",
            options.float_printf,
            |o, on| o.float_printf = on,
            cx,
        );
        let nano = self.toggle_unless(
            already.nano,
            "nano",
            options.nano,
            |o, on| {
                o.nano = on;
                o.float_printf &= on;
            },
            cx,
        );
        v_flex()
            .child(row(
                "Remove unused code",
                Some("Leave out functions and variables that nothing uses. Smaller firmware."),
                gc,
                cx,
            ))
            .child(row(
                "Link-time optimization",
                Some("Optimize across files. Builds and stepping may be slower."),
                lto,
                cx,
            ))
            .child(row(
                "Small C library",
                Some("Use newlib-nano. printf and malloc take much less flash."),
                nano,
                cx,
            ))
            .when(has_nano, |page| {
                page.child(row(
                    "Decimals in printf",
                    Some("The small library prints %f only with this. Takes several KiB."),
                    float,
                    cx,
                ))
            })
            .when(self.kind == Kind::Starter, |page| {
                let about = "printf and malloc need it. It grows after .bss without a limit check, so leave room for the stack.";
                page.child(row("C library heap", Some(about), heap, cx))
            })
            .child(text_field(
                "Libraries",
                "Names without -l, separated by commas. For example, m adds sin and sqrt.",
                &self.libraries,
                cx,
            ))
            .child(text_field(
                "More linker options",
                "Each starts with -Wl, and spaces separate them. For example -Wl,--no-warn-rwx-segments.",
                &self.linker_flags,
                cx,
            ))
    }

    fn output_fields(&self, cx: &Context<Self>) -> Div {
        if self.own_outputs {
            return v_flex().gap_2().py_4().text_sm().child(
                "This CMakeLists.txt has its own rules for output files, so they are not changed here.",
            ).child(muted("Go back to the source to edit them. The other two pages still work.", cx));
        }
        let options = &self.options;
        let map = self.group(
            "map",
            &["Off", "On", "With cross-references"],
            &["off", "on", "cross"],
            |o| &mut o.map,
            cx,
        );
        let has_map = self.already.map && options.map == "off";
        let map = if has_map {
            let text = "Already on in the project";
            div().text_sm().child(text).into_any_element()
        } else {
            map.into_any_element()
        };
        let map_hint = match options.map.as_str() {
            _ if has_map => "Firmware size reads regions and files from it.",
            "off" => "Firmware size will not show regions and files.",
            "cross" => "Also lists which files use each symbol. The map gets longer.",
            _ => "Writes firmware.map. Firmware size reads regions and files from it.",
        };
        let usage = self.toggle_unless(
            self.already.memory_usage,
            "memory-usage",
            options.memory_usage,
            |o, on| o.memory_usage = on,
            cx,
        );
        let hex = self.toggle("hex", options.hex, |o, on| o.hex = on, cx);
        let bin = self.toggle("bin", options.bin, |o, on| o.bin = on, cx);
        let fill = self.group(
            "bin-fill",
            &["0x00", "0xFF"],
            &["00", "FF"],
            |o| &mut o.bin_fill,
            cx,
        );
        v_flex()
            .child(row(
                "Intel HEX",
                Some("Contains addresses. Suits most programming tools."),
                hex,
                cx,
            ))
            .child(row(
                "Binary (BIN)",
                Some("Only the bytes, without addresses. Suits bootloaders and updates."),
                bin,
                cx,
            ))
            .when(options.bin, |page| {
                page.child(row(
                    "Fill gaps in BIN with",
                    Some("0xFF is what erased flash contains."),
                    fill,
                    cx,
                ))
            })
            .when(options.hex || options.bin, |page| {
                page.child(text_field(
                    "File name",
                    "Without extension. The files appear next to the ELF file, which keeps its name.",
                    &self.export_name,
                    cx,
                ))
            })
            .child(row("Linker map", Some(map_hint), map, cx))
            .child(row(
                "Memory use in the build output",
                Some("The linker prints how full each region is."),
                usage,
                cx,
            ))
            .child(
                muted(
                    "Debug and Upload use the ELF file, so they work without any of these.",
                    cx,
                )
                .pt_2(),
            )
    }

    fn fields(&self, cx: &Context<Self>) -> Div {
        match self.tab {
            Tab::Compiler => self.compiler_fields(cx),
            Tab::Linker => self.linker_fields(cx),
            Tab::Outputs => self.output_fields(cx),
        }
    }

    fn summary(&self, cx: &App) -> Div {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .rounded_md()
            .bg(theme.sidebar)
            .p_4()
            .text_sm()
            .children(self.options.changes(&self.original).into_iter().map(
                |(name, before, after)| {
                    h_flex()
                        .items_start()
                        .gap_4()
                        .child(div().w(px(220.)).flex_none().child(name))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme.muted_foreground)
                                .child(before),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child("→"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(theme.primary)
                                .child(after),
                        )
                },
            ))
    }

    fn changes(&self, text: &str, cx: &Context<Self>) -> Div {
        let old = self.options.left_behind(&self.original);
        let mut body = v_flex()
            .gap_3()
            .child(self.summary(cx))
            .child(notice(
                Tone::Info,
                "Rebuild after saving to use the new settings.",
                cx,
            ))
            .when(!old.is_empty(), |body| {
                body.child(note(
                    Tone::Warning,
                    format!("The build no longer writes {}", old.join(", ")),
                    "Copies from earlier builds stay in the build folder until you delete them.",
                    cx,
                ))
            })
            .child(
                h_flex().child(
                    Button::new("cmake-details")
                        .small()
                        .label(if self.details {
                            "Hide CMake changes"
                        } else {
                            "Show CMake changes"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.details = !this.details;
                            cx.notify();
                        })),
                ),
            );
        if !self.details {
            return body;
        }
        let current = self.snapshot.text.as_ref();
        let sides = [
            (
                "Current lines",
                changed_lines(current, text),
                cx.theme().warning,
            ),
            (
                "New lines",
                changed_lines(text, current),
                cx.theme().success,
            ),
        ];
        if sides.iter().all(|(_, lines, _)| lines.is_empty()) {
            return body.child(muted("The same lines in a different order.", cx));
        }
        for (title, lines, color) in sides {
            if lines.is_empty() {
                continue;
            }
            body = body.child(
                v_flex()
                    .gap_2()
                    .rounded_md()
                    .bg(cx.theme().sidebar)
                    .p_3()
                    .child(div().text_sm().text_color(color).child(title))
                    .child(
                        div()
                            .text_xs()
                            .font_family(crate::debug::mono(cx))
                            .child(lines.join("\n")),
                    ),
            );
        }
        body
    }

    fn tabs(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let index = TABS.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        h_flex().child(choice(
            "build-tabs",
            ["Compiler", "Linker", "Output files"],
            index,
            move |i, _, cx| {
                view.update(cx, |v, cx| {
                    v.tab = TABS[i];
                    v.error = None;
                    cx.notify();
                })
            },
        ))
    }
}

impl Render for Build {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, hint, body, back, next) = if let Some(text) = &self.review {
            (
                "Review build options",
                "Apply updates CMakeLists.txt in the editor. Auto-save and Undo follow your editor settings.",
                self.changes(text, cx),
                "← Back",
                "Apply to editor",
            )
        } else {
            let hint = match self.kind {
                Kind::Starter => "CMakeLists.txt   ·   Settings apply to both Debug and Release.",
                Kind::Own => {
                    "They are added to what the project sets itself, for both Debug and Release."
                }
            };
            (
                "Build options",
                hint,
                self.fields(cx),
                "Cancel",
                "Review changes",
            )
        };
        v_flex()
            .h(px(526.))
            .p_5()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_lg().font_weight(FontWeight::MEDIUM).child(title))
                    .child(muted(hint, cx)),
            )
            .when(self.review.is_none(), |page| page.child(self.tabs(cx)))
            .child(
                div()
                    .id(("options-scroll", self.tab as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|e| notice(Tone::Danger, e.clone(), cx).flex_none()),
            )
            .child(
                h_flex()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .justify_between()
                    .child(Button::new("back").label(back).on_click(cx.listener(
                        |v, _, window, cx| {
                            if v.back(cx) {
                                window.close_dialog(cx);
                            }
                        },
                    )))
                    .child(
                        Button::new("review")
                            .label(next)
                            .primary()
                            .on_click(cx.listener(|v, _, window, cx| {
                                if let Err(e) = v.advance(window, cx) {
                                    v.error = Some(e);
                                    cx.notify();
                                }
                            })),
                    ),
            )
    }
}
