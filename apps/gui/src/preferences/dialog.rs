//! Two dialogs of the same shape: the settings of Blinkwright, which belong to
//! the user, and those of the project, which lie in its folder.

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::{FONT_SIZES, Settings, TAB_WIDTHS, Theme as ThemeChoice};

use super::{
    assistants_view::AssistantsView,
    change,
    controls::{choice, muted, nav_item, nav_list, row, setting, title, two_columns},
    get,
    project_form::ProjectForm,
    tools_view::{self, PackagesView, ToolsView, packages_view},
};
use crate::{assets, debug::Session, updating};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Editing,
    Assistance,
    Tools,
    Packages,
    Assistants,
    Updates,
    Target,
    Needs,
    Drivers,
    Probe,
    Memory,
    ExternalFlash,
    Build,
    Options,
    Devices,
    Analysis,
}

impl Page {
    pub const USER: [Self; 7] = [
        Self::Appearance,
        Self::Editing,
        Self::Assistance,
        Self::Tools,
        Self::Packages,
        Self::Assistants,
        Self::Updates,
    ];
    pub const PROJECT: [Self; 10] = [
        Self::Target,
        Self::Needs,
        Self::Drivers,
        Self::Probe,
        Self::Memory,
        Self::ExternalFlash,
        Self::Build,
        Self::Options,
        Self::Devices,
        Self::Analysis,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editing => "Editing",
            Self::Assistance => "Code assistance",
            Self::Tools => "Tools",
            Self::Packages => "Packages",
            Self::Assistants => "AI assistants",
            Self::Updates => "Updates",
            Self::Target => "Target",
            Self::Needs => "What it needs",
            Self::Drivers => "ST's drivers",
            Self::Memory => "Memory",
            Self::Options => "Options",
            Self::Devices => "Devices and pins",
            Self::Probe => "Debug probe",
            Self::ExternalFlash => "External flash",
            Self::Build => "Build and start",
            Self::Analysis => "Code analysis",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Appearance => Icon::new(IconName::Palette),
            Self::Editing => Icon::new(IconName::FileText),
            Self::Assistance => Icon::new(IconName::BookOpen),
            Self::Tools => Icon::new(IconName::Settings2),
            Self::Packages => Icon::new(IconName::HardDrive),
            Self::Assistants => Icon::new(IconName::Bot),
            Self::Updates => Icon::new(IconName::ArrowDown),
            Self::Target => Icon::new(IconName::Cpu),
            Self::Needs => Icon::new(IconName::HardDrive),
            Self::Drivers => Icon::new(IconName::BookOpen),
            Self::Memory => Icon::new(IconName::LayoutDashboard),
            Self::Options => Icon::new(IconName::Settings2),
            Self::Devices => Icon::new(IconName::Settings),
            Self::Probe => Icon::new(IconName::Network),
            Self::ExternalFlash => Icon::new(IconName::MemoryStick),
            Self::Build => Icon::empty().path(assets::BUILD),
            Self::Analysis => Icon::new(IconName::Search),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Appearance => "Colors and size of the text.",
            Self::Editing => "How the editor behaves while you write.",
            Self::Assistance => "Suggestions and errors while you write C and C++.",
            Self::Tools => "Programs that Blinkwright works with. SDKs are under Packages.",
            Self::Assistants => "Let an AI assistant build, debug and look at your boards.",
            Self::Updates => "Newer versions of Blinkwright itself.",
            Self::Packages => "SDKs and drivers for your projects, and the room they take.",
            Self::Memory => "Who gets how much of the flash and the RAM.",
            Self::Options => "What Kconfig describes: stacks, drivers, logging and more.",
            Self::Devices => "What is on, which pins it uses, and settings such as the baud rate.",
            Self::Target => "The microcontroller or the board that runs this program.",
            Self::Needs => "Programs and SDKs for this project, and what is missing.",
            Self::Drivers => {
                "The functions that ST has written for the parts of the chip, also called HAL."
            }
            Self::Probe => "What connects this computer to the chip.",
            Self::ExternalFlash => {
                "A second memory on the board, for programs that do not fit into the chip."
            }
            Self::Build => "How the program is made and where it stops first.",
            Self::Analysis => "What is checked beyond the messages of the compiler.",
        }
    }
}

/// Results appear below the last controls, which can be at the edge of the page.
pub(super) struct RevealResult(pub Page, pub WindowId);

impl EventEmitter<RevealResult> for ProjectForm {}
impl EventEmitter<RevealResult> for ToolsView {}

struct SettingsView {
    scroll: ScrollHandle,
    page: Page,
    session: Entity<Session>,
    /// `None` for the settings of Blinkwright.
    project: Option<(SharedString, Entity<ProjectForm>)>,
    tools: Entity<ToolsView>,
    /// Made when its page opens, because it reads many files.
    packages: Option<Entity<PackagesView>>,
    /// The same.
    assistants: Option<Entity<AssistantsView>>,
}

pub fn open(page: Page, session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let is_project = Page::PROJECT.contains(&page);
    let file = session.read(cx).project().read(cx);
    let name = file
        .folder()
        .map(|folder| SharedString::from(file.get().display_name(folder)));
    if is_project && name.is_none() {
        let message = "Open a project first. Its settings lie in its folder.";
        window.push_notification(Notification::info(message), cx);
        return;
    }
    let project = name.filter(|_| is_project).map(|name| {
        let form = cx.new(|cx| ProjectForm::new(session.clone(), window, cx));
        (name, form)
    });
    let page = match &project {
        Some((_, form)) if !form.read(cx).has(page, cx) => Page::Target,
        _ => page,
    };
    if let (Page::ExternalFlash, Some((_, form))) = (page, &project) {
        form.update(cx, ProjectForm::find_loaders);
    }
    let tools = tools_view::view(cx);
    let session = session.clone();
    let id = window.window_handle().window_id();
    let view = cx.new(|cx| {
        if let Some((_, form)) = &project {
            cx.subscribe(form, move |this: &mut SettingsView, _, result, cx| {
                this.reveal(id, result, cx);
            })
            .detach();
        } else {
            cx.subscribe(&tools, move |this: &mut SettingsView, _, result, cx| {
                this.reveal(id, result, cx);
            })
            .detach();
        }
        cx.observe_global::<super::Preferences>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<updating::Updating>(|_, cx| cx.notify())
            .detach();
        SettingsView {
            scroll: ScrollHandle::new(),
            page,
            session,
            project,
            tools,
            packages: None,
            assistants: None,
        }
    });
    crate::pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(crate::pages::WIDE)
            .centered()
            .p_0()
            .close_button(false)
            // Enter belongs to the control that has the focus.
            .on_ok(|_, _, _| false)
            .child(view.clone())
    });
}

impl SettingsView {
    fn reveal(&self, id: WindowId, result: &RevealResult, cx: &mut Context<Self>) {
        // ToolsView is shared by all windows.
        if self.page == result.0 && id == result.1 {
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, name) = match &self.project {
            Some((name, _)) => ("Project settings", name.clone()),
            None => ("Settings", "For all projects".into()),
        };
        let pages: Vec<_> = match &self.project {
            Some((_, form)) => {
                let form = form.read(cx);
                let pages = Page::PROJECT.into_iter();
                pages.filter(|page| form.has(*page, cx)).collect()
            }
            None => Page::USER.to_vec(),
        };
        nav_list("settings-pages")
            .child(
                v_flex()
                    .px_2()
                    .pt_1()
                    .pb_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(muted(name, cx).truncate()),
            )
            .children(pages.into_iter().map(|page| self.nav_page(page, cx)))
            .child(div().flex_1())
            .children(self.other(cx))
    }

    /// The way to the other dialog.
    fn other(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let has_folder = self.session.read(cx).project().read(cx).folder().is_some();
        let (label, page) = match self.project {
            Some(_) => ("Blinkwright settings", Page::Appearance),
            None => ("Project settings", Page::Target),
        };
        let session = self.session.clone();
        let button = nav_item("other-settings", IconName::Settings, label, false, cx);
        (has_folder || self.project.is_some()).then(|| {
            button.on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let session = session.clone();
                window.defer(cx, move |window, cx| open(page, &session, window, cx));
            })
        })
    }

    fn nav_page(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        nav_item(page.name(), page.icon(), page.name(), page == self.page, cx).on_click(
            cx.listener(move |this, _, _, cx| {
                if this.page != page {
                    this.scroll = ScrollHandle::new();
                    this.page = page;
                }
                if let (Page::ExternalFlash, Some((_, form))) = (page, &this.project) {
                    // The chip can have changed.
                    form.update(cx, ProjectForm::find_loaders);
                }
                cx.notify();
            }),
        )
    }

    fn content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let settings = get(cx).clone();
        let form = self.project.as_ref().map(|(_, form)| form.clone());
        match (self.page, form) {
            (Page::Target, Some(form)) => form.update(cx, |form, cx| form.target(cx)),
            (Page::Needs, Some(form)) => form.update(cx, |form, cx| form.needs(cx)),
            (Page::Drivers, Some(form)) => form.update(cx, |form, cx| form.drivers(cx)),
            (Page::Memory, Some(form)) => form.update(cx, |form, cx| form.memory(cx)),
            (Page::Options, Some(form)) => form.update(cx, |form, cx| form.options(cx)),
            (Page::Devices, Some(form)) => form.update(cx, |form, cx| form.devices(cx)),
            (Page::Probe, Some(form)) => form.update(cx, |form, cx| form.probe(cx)),
            (Page::ExternalFlash, Some(form)) => form.update(cx, |form, cx| form.flash(cx)),
            (Page::Build, Some(form)) => form.update(cx, |form, cx| form.build(cx)),
            (Page::Analysis, Some(form)) => form.update(cx, |form, cx| form.analysis(cx)),
            (Page::Editing, _) => editing(&settings, cx).into_any_element(),
            (Page::Assistance, _) => assistance(&settings, cx).into_any_element(),
            (Page::Updates, _) => updating::page(settings.updates, cx).into_any_element(),
            (Page::Tools, _) => self.tools.clone().into_any_element(),
            (Page::Assistants, _) => {
                let project = self.session.read(cx).project();
                let folder = project.read(cx).folder().map(ToOwned::to_owned);
                let view = self
                    .assistants
                    .get_or_insert_with(|| cx.new(|_| AssistantsView::new(folder)));
                view.clone().into_any_element()
            }
            (Page::Packages, _) => {
                let view = self.packages.get_or_insert_with(|| packages_view(cx));
                view.clone().into_any_element()
            }
            _ => appearance(&settings, cx).into_any_element(),
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content(cx);
        let has_nothing_to_restore =
            matches!(self.page, Page::Tools | Page::Packages | Page::Assistants);
        let own = Page::USER.contains(&self.page) && !has_nothing_to_restore;
        let changed = *get(cx) != defaults(get(cx));
        // The list of chips scrolls by itself.
        let scrolls = self.page != Page::Target;
        let page = v_flex()
            .id(self.page.name())
            .debug_selector(|| format!("page-{}", self.page.name()))
            .size_full()
            .p_5()
            .child(title(self.page.name(), self.page.description(), cx))
            .child(
                div()
                    .id("settings-page")
                    .debug_selector(|| "settings-viewport".into())
                    .flex_1()
                    .min_h_0()
                    .mx(-crate::pages::RING)
                    .px(crate::pages::RING)
                    .when(scrolls, |page| crate::pages::scrolls(page, &self.scroll))
                    .child(content),
            )
            .child(
                h_flex()
                    .mt_3()
                    .pt_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .child(muted("Changes are saved at once.", cx)),
                    )
                    .when(own, |bar| {
                        bar.child(
                            Button::new("defaults")
                                .ghost()
                                .label("Restore defaults")
                                .disabled(!changed)
                                .on_click(|_, window, cx| {
                                    change(window, cx, |settings| *settings = defaults(settings));
                                }),
                        )
                    })
                    .child(
                        Button::new("close-settings")
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            );
        let nav = self.nav(cx).into_any_element();
        two_columns(nav, page, cx)
    }
}

/// Programs stay as they are, because they are no matter of taste.
fn defaults(settings: &Settings) -> Settings {
    Settings {
        assistant: settings.assistant,
        tools: settings.tools.clone(),
        ..Settings::default()
    }
}

fn appearance(settings: &Settings, cx: &App) -> Div {
    v_flex()
        .child(row(
            "Colors",
            None,
            choice(
                "theme",
                ["System", "Dark", "Light"],
                settings.theme as usize,
                |index, window, cx| {
                    let themes = [ThemeChoice::System, ThemeChoice::Dark, ThemeChoice::Light];
                    change(window, cx, |settings| settings.theme = themes[index]);
                },
            ),
            cx,
        ))
        .child(row(
            "Size of the code",
            None,
            font_size(settings.editor.font_size),
            cx,
        ))
}

fn editing(settings: &Settings, cx: &App) -> Div {
    let editor = &settings.editor;
    let width = TAB_WIDTHS.iter().position(|w| *w == editor.tab_width);
    v_flex()
        .child(row(
            "Tab width",
            Some("For new files. Existing files keep their own style."),
            choice(
                "tab-width",
                TAB_WIDTHS.map(|width| width.to_string()),
                width.unwrap_or(1),
                |index, window, cx| {
                    change(window, cx, |s| s.editor.tab_width = TAB_WIDTHS[index]);
                },
            ),
            cx,
        ))
        .child(row(
            "Wrap long lines",
            None,
            setting("wrap", editor.wrap_lines, |s, on| s.editor.wrap_lines = on),
            cx,
        ))
        .child(row(
            "Close brackets and quotes",
            None,
            setting("brackets", editor.close_brackets, |s, on| {
                s.editor.close_brackets = on;
            }),
            cx,
        ))
        .child(row(
            "Save automatically",
            Some("One second after you stop typing."),
            setting("autosave", editor.save_automatically, |s, on| {
                s.editor.save_automatically = on;
            }),
            cx,
        ))
        .child(row(
            "Format when saving",
            Some("Follows the project's .clang-format file."),
            setting("format", editor.format_on_save, |s, on| {
                s.editor.format_on_save = on;
            }),
            cx,
        ))
}

fn assistance(settings: &Settings, cx: &App) -> Div {
    let help = &settings.assistance;
    v_flex()
        .child(row(
            "Suggest while typing",
            Some("When off, Ctrl+Space shows suggestions."),
            setting("suggest", help.suggest_while_typing, |s, on| {
                s.assistance.suggest_while_typing = on;
            }),
            cx,
        ))
        .child(row(
            "Show documentation",
            Some("When the pointer rests on a name."),
            setting("documentation", help.show_documentation, |s, on| {
                s.assistance.show_documentation = on;
            }),
            cx,
        ))
        .child(row(
            "Underline problems",
            Some("Errors and warnings appear while you type."),
            setting("problems", help.underline_problems, |s, on| {
                s.assistance.underline_problems = on;
            }),
            cx,
        ))
}

fn font_size(size: u32) -> impl IntoElement {
    let step = |id: &'static str, label: &'static str, new: u32| {
        Button::new(id)
            .small()
            .label(label)
            .disabled(!FONT_SIZES.contains(&new))
            .on_click(move |_, window, cx| change(window, cx, |s| s.editor.font_size = new))
    };
    h_flex()
        .gap_2()
        .child(step("smaller", "−", size - 1))
        .child(
            div()
                .w(px(28.))
                .text_center()
                .text_sm()
                .child(size.to_string()),
        )
        .child(step("larger", "+", size + 1))
}
