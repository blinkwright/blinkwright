//! The settings dialog. The list at the left separates what belongs to the
//! user from what belongs to the project.

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::{FONT_SIZES, Settings, TAB_WIDTHS, Theme as ThemeChoice};

use super::{
    change,
    controls::{choice, heading, nav_item, row, setting, title, two_columns},
    get,
    project_form::ProjectForm,
    tools_view::{self, ToolsView},
};
use crate::{assets, debug::Session};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Editing,
    Assistance,
    Tools,
    Chip,
    Probe,
    ExternalFlash,
    Build,
    Analysis,
}

impl Page {
    pub const USER: [Self; 4] = [
        Self::Appearance,
        Self::Editing,
        Self::Assistance,
        Self::Tools,
    ];
    pub const PROJECT: [Self; 5] = [
        Self::Chip,
        Self::Probe,
        Self::ExternalFlash,
        Self::Build,
        Self::Analysis,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Editing => "Editing",
            Self::Assistance => "Code assistance",
            Self::Tools => "Tools",
            Self::Chip => "Chip",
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
            Self::Tools => Icon::new(IconName::HardDrive),
            Self::Chip => Icon::new(IconName::Cpu),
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
            Self::Tools => "Programs that Blinkwright works with.",
            Self::Chip => "The microcontroller or the board that runs this program.",
            Self::Probe => "What connects this computer to the chip.",
            Self::ExternalFlash => {
                "A second memory on the board, for programs that do not fit into the chip."
            }
            Self::Build => "How the program is made and where it stops first.",
            Self::Analysis => "What is checked beyond the messages of the compiler.",
        }
    }
}

struct SettingsView {
    page: Page,
    /// `None` without an open folder.
    project: Option<(SharedString, Entity<ProjectForm>)>,
    tools: Entity<ToolsView>,
}

pub fn open(page: Page, session: &Entity<Session>, window: &mut Window, cx: &mut App) {
    let folder = session.read(cx).project().read(cx).folder();
    let name = folder.map(|folder| {
        let project = session.read(cx).project().read(cx).get();
        SharedString::from(project.display_name(folder))
    });
    let project = name.map(|name| {
        let form = cx.new(|cx| ProjectForm::new(session.clone(), window, cx));
        (name, form)
    });
    let page = if project.is_none() && Page::PROJECT.contains(&page) {
        Page::Appearance
    } else {
        page
    };
    if let (Page::ExternalFlash, Some((_, form))) = (page, &project) {
        form.update(cx, ProjectForm::find_loaders);
    }
    let tools = tools_view::view(cx);
    let view = cx.new(|cx| {
        cx.observe_global::<super::Preferences>(|_, cx| cx.notify())
            .detach();
        SettingsView {
            page,
            project,
            tools,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.w(px(820.)).p_0().child(view.clone())
    });
}

impl SettingsView {
    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex()
            .size_full()
            .gap(px(2.))
            .child(heading("Blinkwright", cx).px_2().pt_1());
        for page in Page::USER {
            list = list.child(self.nav_page(page, cx));
        }
        if let Some((name, form)) = &self.project {
            let has_loaders = form.read(cx).has_loaders(cx);
            list = list.child(
                div()
                    .px_2()
                    .pt_5()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .child(name.clone()),
            );
            for page in Page::PROJECT {
                if page == Page::ExternalFlash && !has_loaders {
                    continue;
                }
                list = list.child(self.nav_page(page, cx));
            }
        }
        list
    }

    fn nav_page(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        nav_item(page.name(), page.icon(), page.name(), page == self.page, cx).on_click(
            cx.listener(move |this, _, _, cx| {
                this.page = page;
                if let (Page::ExternalFlash, Some((_, form))) = (page, &this.project) {
                    // The chip can have changed.
                    form.update(cx, ProjectForm::find_loaders);
                }
                cx.notify();
            }),
        )
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        let settings = get(cx).clone();
        let form = self.project.as_ref().map(|(_, form)| form.clone());
        match (self.page, form) {
            (Page::Chip, Some(form)) => form.update(cx, |form, cx| form.chip(cx)),
            (Page::Probe, Some(form)) => form.update(cx, |form, cx| form.probe(cx)),
            (Page::ExternalFlash, Some(form)) => form.update(cx, |form, cx| form.flash(cx)),
            (Page::Build, Some(form)) => form.update(cx, |form, cx| form.build(cx)),
            (Page::Analysis, Some(form)) => form.update(cx, |form, cx| form.analysis(cx)),
            (Page::Editing, _) => editing(&settings, cx).into_any_element(),
            (Page::Assistance, _) => assistance(&settings, cx).into_any_element(),
            (Page::Tools, _) => self.tools.clone().into_any_element(),
            _ => appearance(&settings, cx).into_any_element(),
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content(cx);
        let own = Page::USER.contains(&self.page) && self.page != Page::Tools;
        let changed = *get(cx) != defaults(get(cx));
        // The list of chips scrolls by itself.
        let scrolls = self.page != Page::Chip;
        let page = v_flex()
            .id(self.page.name())
            .size_full()
            .p_5()
            .child(title(self.page.name(), self.page.description(), cx))
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_h_0()
                    .when(scrolls, |page| page.overflow_y_scroll())
                    .child(content),
            )
            .when(own, |page| {
                page.child(
                    h_flex().pt_3().child(
                        Button::new("defaults")
                            .ghost()
                            .small()
                            .label("Restore defaults")
                            .disabled(!changed)
                            .on_click(|_, window, cx| {
                                change(window, cx, |settings| *settings = defaults(settings));
                            }),
                    ),
                )
            });
        let nav = self.nav(cx).into_any_element();
        two_columns(nav, page, cx)
    }
}

/// Programs stay as they are, because they are no matter of taste.
fn defaults(settings: &Settings) -> Settings {
    Settings {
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
