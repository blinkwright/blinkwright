//! All SDKs and drivers, by what they are for: how much room they take, how to
//! remove one, and how to add another one or another version. Programs are on the
//! page Tools.

use crate::busy::{busy, working};
use std::{path::PathBuf, rc::Rc};

use client::{
    packages::{Installed, size_name},
    setup::Setup,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
        notification::Notification,
        v_flex,
    },
    *,
};
use tools::Tool;

use super::{ToolsView, megabytes, progress_line, purpose, setup_line, version_button};
use crate::{
    preferences::{
        controls::muted,
        versions::{Pick, versions_menu},
    },
    question::{Tone, notice},
};

/// What the packages of a section have in common for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Nordic,
    Zephyr,
    St,
    Esp,
    Pico,
}

impl Section {
    const ALL: [Self; 5] = [Self::Nordic, Self::Zephyr, Self::St, Self::Esp, Self::Pico];

    fn name(self) -> &'static str {
        match self {
            Self::Nordic => "nRF Connect SDK",
            Self::Zephyr => "Zephyr",
            Self::St => "STM32",
            Self::Esp => "ESP32",
            Self::Pico => "Raspberry Pi Pico",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Nordic => "For Nordic’s chips. Each project can use another version",
            Self::Zephyr => {
                "For the chips of all manufacturers. Each project can use another version"
            }
            Self::St => "ST’s drivers, a package for each family",
            Self::Esp => "Espressif’s SDK with its compilers",
            Self::Pico => "The SDK for the RP2040 and the RP2350",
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

    /// The tool whose copy is chosen for all projects of this section. For the
    /// others, each project names its version.
    fn tool(self) -> Option<Tool> {
        match self {
            Self::Esp => Some(Tool::EspIdf),
            Self::Pico => Some(Tool::PicoSdk),
            _ => None,
        }
    }

    /// `None` for a program.
    fn of(tool: Tool) -> Option<Self> {
        match tool {
            Tool::Zephyr | Tool::ZephyrCompilers => Some(Self::Zephyr),
            Tool::EspIdf => Some(Self::Esp),
            Tool::PicoSdk => Some(Self::Pico),
            _ if tool.is_cube_package() => Some(Self::St),
            _ => None,
        }
    }

    /// By the name of a package, also of one from another program.
    fn with(package: &tools::Package) -> Option<Self> {
        match package.tool() {
            Some(tool) => Self::of(tool),
            None if package.name == Self::Nordic.name() => Some(Self::Nordic),
            None => Some(Self::St),
        }
    }
}

pub(crate) struct PackagesView {
    tools: Entity<ToolsView>,
}

pub(crate) fn packages_view(cx: &mut App) -> Entity<PackagesView> {
    let tools = super::view(cx);
    tools.update(cx, |tools, cx| {
        tools.measures_sdks = true;
        tools.look(cx);
    });
    cx.new(|cx| {
        cx.observe(&tools, |_, _, cx| cx.notify()).detach();
        PackagesView { tools }
    })
}

impl PackagesView {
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
        let is_removing = self.tools.read(cx).removing.as_ref() == Some(&package.id);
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
                .disabled(self.tools.read(cx).is_busy())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.tools
                        .update(cx, |tools, cx| tools.ask_to_remove(&one, window, cx));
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
        let own = own.filter(|(_, one)| Section::with(&one.package) == Some(section));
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
            .map(|kind| self.offer_versions(kind, list, cx).into_any_element());
        let version =
            version.or_else(|| Some(self.choose_copy(section.tool()?, cx)?.into_any_element()));
        let is_empty = rows.is_empty() && section != Section::St;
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
            .children(is_empty.then(|| muted("No version is installed", cx).py_2()))
            .children(offers)
            .children(self.cube_mx(section, cx))
    }

    /// The same menu as that of a program.
    fn choose_copy(&self, tool: Tool, cx: &App) -> Option<impl IntoElement + use<>> {
        let view = self.tools.read(cx);
        let found = view.found.iter().find(|one| one.tool == tool)?;
        let can_install = found.path.is_some() && !view.downloads.contains_key(&tool);
        Some(version_button(
            found,
            can_install,
            Vec::new(),
            &self.tools,
            cx,
        ))
    }

    /// Only STM32CubeMX can add or remove its own packages.
    fn cube_mx(&self, section: Section, cx: &App) -> Option<Div> {
        let mut found = self.tools.read(cx).found.iter();
        let has_cube = found.any(|one| one.tool == Tool::CubeMx && one.path.is_some());
        if section != Section::St || !has_cube {
            return None;
        }
        let open = |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            let program = client::cubemx::find_program(false);
            let started = program
                .and_then(|program| tools::start(&program).map_err(|e| storage::explain(&e)));
            let note = match started {
                Ok(()) => Notification::info(
                    "In STM32CubeMX, choose Help → Manage embedded software packages.",
                ),
                Err(why) => Notification::error(why),
            };
            window.push_notification(note, cx);
        };
        let about = "Adds and removes its own ones";
        let button = Button::new("cube-packages")
            .small()
            .icon(crate::pages::Act::Website.icon())
            .label("Open STM32CubeMX")
            .on_click(open);
        Some(
            line(cx)
                .child(div().flex_none().child("Packages of STM32CubeMX"))
                .child(muted(about, cx).flex_1().truncate())
                .child(button),
        )
    }

    /// What this section can have and does not, or gets just now.
    fn offers(&self, section: Section, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = self.tools.read(cx);
        let missing = view
            .found
            .iter()
            .filter(|one| one.path.is_none() || view.downloads.contains_key(&one.tool));
        let missing = missing.map(|one| one.tool).filter(|tool| {
            // Its versions have a menu of their own.
            let is_shown = *tool != Tool::Zephyr || view.downloads.contains_key(tool);
            is_shown && tool.is_for_this_system() && Section::of(*tool) == Some(section)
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
        let Some(mut list) = self.tools.read(cx).installed() else {
            return v_flex().child(busy("Looking for packages", cx));
        };
        list.retain(|one| !one.package.is_program());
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
        let problem = self.tools.read(cx).problem.clone();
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
    fn each_sdk_has_a_section_and_no_program_has_one() {
        for tool in Tool::ALL {
            assert_eq!(
                Section::of(tool).is_some(),
                tool.is_sdk(),
                "{}",
                tool.name()
            );
        }
        assert_eq!(Section::of(Tool::ZephyrCompilers), Some(Section::Zephyr));
        assert_eq!(Section::of(Tool::CubeF4), Some(Section::St));
        assert_eq!(Section::of(Tool::Cmake), None);
    }

    #[test]
    fn what_the_user_chooses_for_all_projects_has_the_same_menu() {
        for section in Section::ALL {
            let tool = section.tool();
            assert!(tool.is_none_or(tools::can_choose));
            assert!(tool.is_none() || section.versions().is_none());
        }
    }
}
