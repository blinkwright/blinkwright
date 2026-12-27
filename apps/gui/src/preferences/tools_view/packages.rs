//! All packages and SDKs, by what they are for: how much room they take, how to
//! remove one, and how to add another one or another version.

use crate::busy::{busy, working};
use std::{path::PathBuf, rc::Rc};

use client::{
    packages::{Installed, list, size_name},
    setup::Setup,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        v_flex,
    },
    *,
};
use tools::{Group, Tool};

use super::{Preferences, ToolsView, megabytes, progress_line, purpose, setup_line};
use crate::{
    preferences::{
        controls::muted,
        versions::{Pick, versions_menu},
    },
    question::{Question, Tone, notice},
};

/// What the packages of a section have in common for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Nordic,
    Zephyr,
    St,
    Esp,
    Pico,
    Build,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::Nordic,
        Self::Zephyr,
        Self::St,
        Self::Esp,
        Self::Pico,
        Self::Build,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Nordic => "nRF Connect SDK",
            Self::Zephyr => "Zephyr",
            Self::St => "STM32",
            Self::Esp => "ESP32",
            Self::Pico => "Raspberry Pi Pico",
            Self::Build => "Compilers and tools",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Nordic => "For Nordic’s chips. Each project can use another version",
            Self::Zephyr => {
                "For the chips of all manufacturers. Each project can use another version"
            }
            Self::St => "ST’s drivers and programs",
            Self::Esp => "Espressif’s SDK and its emulator",
            Self::Pico => "The SDK for the RP2040 and the RP2350",
            Self::Build => "Shared by all projects",
        }
    }

    /// The versions of an SDK begin with this.
    fn versions(self) -> Option<&'static str> {
        match self {
            Self::Nordic => Some("ncs-"),
            Self::Zephyr => Some("zephyr-"),
            _ => None,
        }
    }

    fn of(tool: Tool) -> Self {
        match tool {
            Tool::Zephyr | Tool::ZephyrCompilers => Self::Zephyr,
            Tool::EspIdf | Tool::EspEmulator => Self::Esp,
            Tool::PicoSdk | Tool::PicoTools => Self::Pico,
            Tool::StProgrammer | Tool::StlinkServer => Self::St,
            _ if tool.group() == Group::St => Self::St,
            _ => Self::Build,
        }
    }

    /// By the name of a package, also of one from another program.
    fn with(name: &str) -> Self {
        if name == Self::Nordic.name() {
            return Self::Nordic;
        }
        let tool = Tool::ALL.into_iter().find(|tool| tool.name() == name);
        match tool {
            Some(tool) => Self::of(tool),
            None if name.starts_with("STM32Cube") => Self::St,
            None => Self::Build,
        }
    }
}

pub(crate) struct PackagesView {
    tools: Entity<ToolsView>,
    /// `None` until the first look.
    list: Option<Vec<Installed>>,
    /// Only the last look counts.
    looking: Task<()>,
    removing: Option<String>,
    problem: Option<String>,
}

pub(crate) fn packages_view(cx: &mut App) -> Entity<PackagesView> {
    let tools = super::view(cx);
    cx.new(|cx| {
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        // Also changes when something was installed.
        cx.observe_global::<Preferences>(PackagesView::look)
            .detach();
        let mut view = PackagesView {
            tools,
            list: None,
            looking: Task::ready(()),
            removing: None,
            problem: None,
        };
        view.look(cx);
        view
    })
}

impl PackagesView {
    /// The names are there at once, and the sizes some seconds later.
    fn look(&mut self, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        self.looking = cx.spawn(async move |this, cx| {
            for with_sizes in [false, true] {
                let mut found = executor.spawn(async move { list(with_sizes) }).await;
                let shown = this.update(cx, |this, cx| {
                    let known = this.list.take().unwrap_or_default();
                    for one in &mut found {
                        let same = known.iter().find(|old| old.package.id == one.package.id);
                        let size = same.and_then(|old| old.package.size);
                        one.package.size = one.package.size.or(size);
                    }
                    this.list = Some(found);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
        });
    }

    fn ask_to_remove(&self, one: &Installed, window: &mut Window, cx: &mut Context<Self>) {
        let package = &one.package;
        let title = package.title();
        let mut question = Question::new(format!("Remove {title}?"));
        if let Some(size) = package.size {
            question = question.lead(format!("This frees {} on the disk.", size_name(size)));
        }
        if !one.projects.is_empty() {
            let count = match one.projects.len() {
                1 => "A project asks for this version".to_owned(),
                count => format!("{count} projects ask for this version"),
            };
            let detail = "They cannot be built until it is installed again.";
            question = question
                .note(Tone::Warning, count, detail)
                .names(one.projects.iter().map(|path| path.display().to_string()));
        } else if package.used {
            let detail = "Projects then use another copy on this computer, if there is one.";
            question = question.note(Tone::Warning, "Blinkwright works with it now", detail);
        }
        if !package.left_over {
            question = match package.available {
                true => question.note(Tone::Safe, "You can install it again here", ""),
                false => question.note(
                    Tone::Danger,
                    "This version cannot be installed again from here",
                    "Blinkwright now installs another one.",
                ),
            };
        }
        let (view, id) = (cx.entity(), package.id.clone());
        let remove = move |_: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| this.remove(id.clone(), cx));
        };
        question.ask(vec![("Remove", Box::new(remove))], window, cx);
    }

    fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        self.removing = Some(id.clone());
        self.problem = None;
        let work = cx
            .background_executor()
            .spawn(async move { tools::remove_package(&id) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            this.update(cx, |this, cx| {
                this.removing = None;
                this.problem = result.err().map(|why| why.to_string());
                // Everybody who shows programs looks again.
                cx.update_global::<Preferences, _>(|_, _| {});
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn row(&self, index: usize, one: &Installed, cx: &mut Context<Self>) -> Div {
        let package = &one.package;
        let theme = cx.theme();
        let (icon, color) = match (package.left_over, package.used) {
            (true, _) => (IconName::CircleAlert, theme.warning),
            (_, true) => (IconName::CircleCheck, theme.success),
            _ => (IconName::Minus, theme.muted_foreground),
        };
        let projects = one.projects.iter().filter_map(|path| path.file_name());
        let projects: Vec<_> = projects.map(|name| name.to_string_lossy()).collect();
        let from = match package.managed {
            true => "",
            false => " · not installed by Blinkwright",
        };
        let state = match () {
            () if package.left_over => "An installation that was cut off".to_owned(),
            () if !projects.is_empty() => format!("For {}", projects.join(", ")),
            () if package.used => "In use".to_owned(),
            () => "Not in use".to_owned(),
        } + from;
        let is_removing = self.removing.as_ref() == Some(&package.id);
        let size = match package.size {
            _ if is_removing => working("Removing"),
            Some(size) => div().child(size_name(size)),
            None => working(""),
        };
        let button = if package.managed {
            let one = one.clone();
            let button = Button::new(("remove-package", index))
                .icon(crate::pages::Act::Remove.icon())
                .label("Remove");
            button
                .disabled(self.removing.is_some() || self.tools.read(cx).is_busy())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_to_remove(&one, window, cx);
                }))
        } else {
            let folder = package.folder.clone();
            let button = Button::new(("show-package", index)).label("Show folder");
            button.on_click(move |_, _, cx| cx.reveal_path(&folder))
        };
        let name = div().flex_none().font_weight(FontWeight::SEMIBOLD);
        line(cx)
            .child(Icon::new(icon).small().text_color(color))
            .child(
                v_flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(name.child(package.title()))
                            .child(muted(state, cx).truncate()),
                    )
                    .child(muted(package.folder.display().to_string(), cx).truncate()),
            )
            .child(size.flex_none())
            .child(button.small().ghost())
    }

    /// What is on the disk first, then what can be added.
    fn section(&self, section: Section, list: &[Installed], cx: &mut Context<Self>) -> Div {
        let own = list.iter().enumerate();
        let own = own.filter(|(_, one)| Section::with(&one.package.name) == section);
        let mut own: Vec<_> = own.collect();
        own.sort_by_key(|(_, one)| {
            let package = &one.package;
            (package.left_over, !package.managed)
        });
        let rows: Vec<_> = own
            .into_iter()
            .map(|(index, one)| self.row(index, one, cx).into_any_element())
            .collect();
        let offers = self.offers(section, cx);
        let version = section
            .versions()
            .map(|kind| self.offer_versions(kind, list, cx));
        let is_empty = rows.is_empty() && section.versions().is_some();
        let running = self.running(section, cx);
        let title = v_flex()
            .flex_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(section.name()),
            )
            .child(muted(section.about(), cx));
        let head = h_flex()
            .pb_1()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(title)
            .children(version);
        v_flex()
            .pt_5()
            .child(head)
            .children(rows)
            .children(running)
            .children(is_empty.then(|| muted("No version is installed.", cx).py_2()))
            .children(offers)
    }

    /// Programs of this section that are missing.
    fn offers(&self, section: Section, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = self.tools.read(cx);
        let missing = view.found.iter().filter(|one| one.path.is_none());
        let missing = missing.map(|one| one.tool).filter(|tool| {
            // Its versions have a menu of their own.
            let is_shown = *tool != Tool::Zephyr || view.downloads.contains_key(tool);
            is_shown && tool.is_for_this_system() && Section::of(*tool) == section
        });
        let missing = missing.filter_map(|tool| Some((tool, tools::download(tool)?.size)));
        // One line for each family of STM32 would hide everything else.
        let (drivers, others): (Vec<_>, Vec<_>) = missing
            .partition(|(tool, _)| tool.is_cube_package() && !view.downloads.contains_key(tool));
        let mut rows: Vec<_> = others
            .into_iter()
            .map(|(tool, size)| self.offer(tool, size, cx).into_any_element())
            .collect();
        if !drivers.is_empty() {
            rows.push(self.offer_drivers(drivers, cx).into_any_element());
        }
        rows
    }

    fn offer_drivers(&self, drivers: Vec<(Tool, u64)>, cx: &App) -> Div {
        let tools = self.tools.clone();
        let button = Button::new("add-drivers")
            .small()
            .icon(crate::pages::Act::Install.icon())
            .label("Install a family")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let items = drivers.iter().map(|&(tool, size)| {
                    let label = format!("{} ({} MB)", tool.name(), megabytes(size));
                    let tools = tools.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        tools.update(cx, |tools, cx| tools.install(vec![tool], cx));
                    })
                });
                let menu = menu.scrollable(true).max_h(px(320.));
                items.fold(menu, PopupMenu::item)
            });
        let about = "A new project installs those that it needs";
        line(cx)
            .child(div().flex_none().child("ST’s drivers"))
            .child(muted(about, cx).flex_1().truncate())
            .child(button)
    }

    fn offer(&self, tool: Tool, size: u64, cx: &mut Context<Self>) -> Div {
        let active = self.tools.read(cx).downloads.get(&tool).cloned();
        let button = Button::new(("add-package", tool as usize)).small();
        let button = button
            .icon(crate::pages::Act::Install.icon())
            .label(format!("Install ({} MB)", megabytes(size)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tools
                    .update(cx, |tools, cx| tools.install(vec![tool], cx));
            }));
        let first = line(cx)
            .child(div().flex_none().child(tool.name()))
            .child(muted(purpose(tool), cx).flex_1().truncate())
            .children(active.is_none().then_some(button));
        let progress = active.map(|active| progress_line(tool, &active, cx));
        v_flex().child(first).children(progress)
    }

    /// Several versions can stay side by side.
    fn offer_versions(&self, kind: &str, list: &[Installed], cx: &App) -> impl IntoElement + use<> {
        let is_there = |id: &String| {
            let mut all = list.iter().map(|one| &one.package);
            all.any(|one| one.managed && one.id == *id && !one.left_over)
        };
        let ids = tools::sdks().into_iter();
        let ids: Vec<_> = ids
            .filter(|id| id.starts_with(kind) && !is_there(id))
            .collect();
        let tools = self.tools.clone();
        let is_busy = !tools.read(cx).setups.is_empty();
        let pick: Pick = Rc::new(move |id, cx| {
            let setup = Setup::Sdk(id.to_owned());
            tools.update(cx, |tools, cx| {
                tools.install_with(Vec::new(), vec![setup], PathBuf::new(), cx);
            });
        });
        let name = SharedString::from(format!("add-{kind}"));
        Button::new(name)
            .small()
            .icon(crate::pages::Act::Install.icon())
            .label(format!("Install a version ({})", tools::SDK_ON_DISK))
            .disabled(is_busy)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| versions_menu(menu, &ids, &pick, window, cx))
    }

    /// Versions that are being installed now.
    fn running(&self, section: Section, cx: &App) -> Vec<Div> {
        let kind = section.versions().unwrap_or("none");
        let setups = self.tools.read(cx).setups.iter().enumerate();
        let own = setups.filter(|(_, (setup, _))| match setup {
            Setup::Sdk(id) => id.starts_with(kind),
            Setup::Module(_) => section == Section::Zephyr,
        });
        own.map(|(at, (setup, progress))| {
            v_flex()
                .py_2()
                .text_sm()
                .child(div().pl(px(28.)).child(setup.name()))
                .child(setup_line(at, setup, progress, cx))
        })
        .collect()
    }
}

fn line(cx: &App) -> Div {
    h_flex()
        .py(px(6.))
        .gap_3()
        .text_sm()
        .border_b_1()
        .border_color(cx.theme().border)
}

impl Render for PackagesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(licence) = &self.tools.read(cx).licence {
            return v_flex().child(licence.clone());
        }
        let Some(mut list) = self.list.clone() else {
            return v_flex().child(busy("Looking for packages", cx));
        };
        if self.tools.read(cx).is_busy() {
            // It is not cut off, but being installed.
            list.retain(|one| !one.package.left_over);
        }
        let sizes = list.iter().filter(|one| one.package.managed);
        let sizes: Option<Vec<_>> = sizes.map(|one| one.package.size).collect();
        let total = match sizes {
            Some(sizes) => div().child(size_name(sizes.iter().sum())),
            None => working(""),
        };
        let sections: Vec<_> = Section::ALL
            .into_iter()
            .map(|section| self.section(section, &list, cx))
            .collect();
        let problem = self.problem.clone();
        let problem = problem.or_else(|| self.tools.read(cx).problem.clone());
        v_flex()
            .children(problem.map(|why| notice(Tone::Danger, why, cx)))
            .child(
                h_flex()
                    .gap_2()
                    // As high with the hourglass as with the number.
                    .h(px(32.))
                    .child(total.text_xl())
                    .child(muted("on the disk, installed by Blinkwright", cx)),
            )
            .children(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::{Section, Tool};

    #[test]
    fn each_package_has_a_section() {
        for (name, section) in [
            ("nRF Connect SDK", Section::Nordic),
            ("Zephyr", Section::Zephyr),
            ("STM32CubeF4", Section::St),
            ("ESP-IDF", Section::Esp),
            ("Pico SDK", Section::Pico),
            ("CMake", Section::Build),
        ] {
            assert_eq!(Section::with(name), section, "{name}");
        }
        assert_eq!(Section::of(Tool::StProgrammer), Section::St);
        assert_eq!(Section::of(Tool::ZephyrCompilers), Section::Zephyr);
    }
}
