//! All packages and SDKs: how much room they take, how to remove one, and how
//! to add another version.

use std::path::PathBuf;

use client::{
    packages::{Installed, list, size_name},
    setup::Setup,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    *,
};
use tools::Tool;

use super::{Preferences, ToolsView, megabytes, progress_line, purpose, setup_line};
use crate::{
    preferences::controls::{heading, muted},
    question::{Question, Tone, notice},
};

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
        let state = match () {
            () if package.left_over => "An installation that was cut off".to_owned(),
            () if !projects.is_empty() => format!("For {}", projects.join(", ")),
            () if package.used => "In use".to_owned(),
            () => "Not in use".to_owned(),
        };
        let is_removing = self.removing.as_ref() == Some(&package.id);
        let size = match package.size {
            _ if is_removing => "Removing…".to_owned(),
            Some(size) => size_name(size),
            None => "…".to_owned(),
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
            .child(div().flex_none().child(size))
            .child(button.small().ghost())
    }

    /// What can be added: programs that are missing, and more SDKs.
    fn available(&self, list: &[Installed], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = self.tools.read(cx);
        let missing = view.found.iter().filter(|one| one.path.is_none());
        let missing: Vec<_> = missing.map(|one| one.tool).collect();
        let missing = missing.into_iter().filter_map(|tool| {
            let size = tools::download(tool)?.size;
            Some((tool, size))
        });
        let mut rows: Vec<_> = missing
            .map(|(tool, size)| self.offer(tool, size, cx).into_any_element())
            .collect();
        rows.push(self.offer_nordic(list, cx).into_any_element());
        rows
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
    fn offer_nordic(&self, list: &[Installed], cx: &mut Context<Self>) -> Div {
        let is_there = |version: &str| {
            let mut all = list.iter().map(|one| &one.package);
            all.any(|one| one.name == "nRF Connect SDK" && one.version == version && !one.left_over)
        };
        let versions = tools::NORDIC_VERSIONS.into_iter();
        let versions: Vec<_> = versions.filter(|version| !is_there(version)).collect();
        let tools = self.tools.clone();
        let setups = tools.read(cx).setups.clone();
        let button = Button::new("add-nordic")
            .small()
            .icon(crate::pages::Act::Install.icon())
            .label("Install a version");
        let button = button.disabled(!setups.is_empty()).dropdown_caret(true);
        let button = button.dropdown_menu(move |mut menu, _, _| {
            for version in &versions {
                let (tools, version) = (tools.clone(), (*version).to_owned());
                let item = PopupMenuItem::new(version.clone()).on_click(move |_, _, cx| {
                    let setup = Setup::Nordic(version.clone());
                    tools.update(cx, |tools, cx| {
                        tools.install_with(Vec::new(), vec![setup], PathBuf::new(), cx);
                    });
                });
                menu = menu.item(item);
            }
            menu
        });
        let about = format!(
            "For Nordic’s chips. {} each, side by side",
            tools::NORDIC_ON_DISK
        );
        let active = setups.iter().enumerate();
        let active = active.map(|(at, (setup, progress))| {
            v_flex()
                .child(div().pl(px(28.)).child(setup.name()))
                .child(setup_line(at, setup, progress, cx))
        });
        let active: Vec<_> = active.collect();
        v_flex()
            .child(
                line(cx)
                    .child(div().flex_none().child("nRF Connect SDK"))
                    .child(muted(about, cx).flex_1().truncate())
                    .child(button),
            )
            .children(active)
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
            return v_flex().child(muted("Looking for packages…", cx));
        };
        if self.tools.read(cx).is_busy() {
            // It is not cut off, but being installed.
            list.retain(|one| !one.package.left_over);
        }
        let sizes = list.iter().filter(|one| one.package.managed);
        let sizes: Option<Vec<_>> = sizes.map(|one| one.package.size).collect();
        let total = sizes.map_or("…".to_owned(), |sizes| size_name(sizes.iter().sum()));
        let indexed = || list.iter().enumerate();
        let own: Vec<_> = indexed()
            .filter(|(_, one)| one.package.managed)
            .map(|(index, one)| self.row(index, one, cx))
            .collect();
        let others: Vec<_> = indexed()
            .filter(|(_, one)| !one.package.managed)
            .map(|(index, one)| self.row(index, one, cx))
            .collect();
        let nothing = own.is_empty().then(|| muted("Nothing yet.", cx).py_2());
        let problem = self.problem.clone();
        let problem = problem.or_else(|| self.tools.read(cx).problem.clone());
        let has_others = !others.is_empty();
        let about =
            "Blinkwright uses these, but only the program that installed them removes them.";
        v_flex()
            .children(problem.map(|why| notice(Tone::Danger, why, cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_xl().child(total))
                    .child(muted("on the disk, installed by Blinkwright", cx)),
            )
            .child(heading("Installed by Blinkwright", cx))
            .children(nothing)
            .children(own)
            .child(heading("Add", cx))
            .children(self.available(&list, cx))
            .children(has_others.then(|| heading("From other programs", cx)))
            .children(has_others.then(|| muted(about, cx)))
            .children(others)
    }
}
