//! One draft shared across target selection, examples, location and tool review.
use crate::preferences::{
    StarterTools,
    controls::{choice, muted, option},
    starter_tools,
};
use crate::question::{Tone, notice};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::{STARTERS, Starter};
use std::{path::PathBuf, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    New,
    Examples,
    Demo,
}
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub enum Step {
    Target,
    Application,
    Details,
    Review,
}
const STEPS: [(Step, &str); 4] = [
    (Step::Target, "Target"),
    (Step::Application, "Application"),
    (Step::Details, "Project"),
    (Step::Review, "Tools"),
];
type Open = Rc<dyn Fn(PathBuf, bool, &mut Window, &mut App)>;

pub struct Wizard {
    step: Step,
    filter: usize,
    query: Entity<InputState>,
    name: Entity<InputState>,
    zephyr: Entity<InputState>,
    boards: Vec<String>,
    board_scan: Option<Task<()>>,
    defines: Entity<InputState>,
    profile: usize,
    optimization: usize,
    probe: usize,
    parent: Option<PathBuf>,
    /// The user wants a repository, which is only possible in some places.
    git: bool,
    can_have_git: bool,
    git_look: Option<Task<()>>,
    /// Being created, which takes a moment with a repository.
    creating: bool,
    selected: Option<&'static Starter>,
    tools: Option<Entity<StarterTools>>,
    watching: Option<Subscription>,
    problem: Option<String>,
    open: Open,
}

struct Target {
    entry: &'static Starter,
    board: Option<String>,
}

fn targets(filter: usize, query: &str) -> Vec<&'static Starter> {
    let query = query.to_lowercase();
    let mut names = std::collections::HashSet::new();
    let mut results: Vec<_> = STARTERS
        .iter()
        .filter(|s| match filter {
            1 => s.board().is_none() && !s.emulated() && !s.chip.is_empty(),
            2 => s.board().is_some(),
            3 => s.emulated(),
            _ => true,
        })
        .filter(|s| {
            let text = format!(
                "{} {} {} {} {} {}",
                s.target_name(),
                s.label,
                s.id,
                s.framework,
                s.hardware(),
                s.example().0
            )
            .to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .filter(|s| names.insert(s.target_name()))
        .collect();
    if !query.trim().is_empty() {
        results.sort_by_key(|s| {
            !s.id.eq_ignore_ascii_case(query.trim())
                && !s.target_name().eq_ignore_ascii_case(query.trim())
        });
    }
    results
}

pub fn open(
    start: Start,
    parent: Option<PathBuf>,
    open: impl Fn(PathBuf, bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Wizard> {
    let query = cx.new(|cx| {
        InputState::new(window, cx).placeholder("Search by part, board, framework or example")
    });
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Project name")
            .default_value(if start == Start::Demo {
                "motor-demo"
            } else {
                ""
            })
    });
    let zephyr = cx.new(|cx| InputState::new(window, cx).placeholder("nrf52840dk/nrf52840"));
    let defines = cx.new(|cx| InputState::new(window, cx).placeholder("USE_UART DEBUG_LEVEL=2"));
    let view = cx.new(|cx| {
        for input in [&query, &name, &zephyr, &defines] {
            cx.subscribe_in(
                input,
                window,
                |this: &mut Wizard, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.problem = None;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.next(window, cx),
                    _ => {}
                },
            )
            .detach();
        }
        Wizard {
            step: if start == Start::Demo {
                Step::Details
            } else {
                Step::Target
            },
            filter: if start == Start::Examples { 2 } else { 0 },
            selected: (start == Start::Demo).then(|| project::starter("emulator").unwrap()),
            query,
            zephyr,
            boards: Vec::new(),
            board_scan: None,
            defines,
            profile: 0,
            optimization: 0,
            probe: 0,
            name,
            parent,
            git: true,
            can_have_git: false,
            git_look: None,
            creating: false,
            tools: None,
            watching: None,
            problem: None,
            open: Rc::new(open),
        }
    });
    view.update(cx, |this, cx| {
        this.look_for_git(cx);
        if start != Start::Demo {
            this.scan_boards(cx);
        }
    });
    let dialog_view = view.clone();
    // One dialog at a time, for example not above the first steps.
    window.close_all_dialogs(cx);
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(834.))
            .p_0()
            .centered()
            .on_ok(|_, _, _| false)
            .overlay_closable(false)
            .close_button(false)
            .child(dialog_view.clone())
    });
    let initial = view.clone();
    window.defer(cx, move |window, cx| {
        initial.update(cx, |this, cx| this.focus(window, cx))
    });
    view
}

impl Wizard {
    #[cfg(any(test, feature = "measure"))]
    pub fn step(&self) -> Step {
        self.step
    }

    #[cfg(feature = "measure")]
    pub fn sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name
            .update(cx, |input, cx| input.set_value("sensor", window, cx));
    }

    #[cfg(feature = "measure")]
    pub fn tools_example(&mut self, ask: Option<bool>, cx: &mut Context<Self>) {
        if let Some(tools) = self.tools.clone() {
            tools.update(cx, |tools, cx| match ask {
                Some(ask) => tools.example(ask, cx),
                None => tools.back(cx),
            });
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        let input = match self.step {
            Step::Target => &self.query,
            Step::Details => &self.name,
            _ => return,
        };
        input.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn select(&mut self, entry: &'static Starter, cx: &mut Context<Self>) {
        self.selected = Some(entry);
        self.problem = None;
        cx.notify();
    }

    fn matches_target(&self, s: &Starter) -> bool {
        self.selected
            .is_some_and(|e| e.id == s.id || (e.board().is_some() && e.board() == s.board()))
    }

    fn choices(&self, cx: &App) -> Vec<Target> {
        let query = self.query.read(cx).value().trim().to_ascii_lowercase();
        let mut choices = targets(self.filter, &query)
            .into_iter()
            .map(|entry| Target { entry, board: None })
            .collect::<Vec<_>>();
        if matches!(self.filter, 0 | 2) {
            let entry = project::starter("zephyr").unwrap();
            for id in &self.boards {
                let text = format!("{id} nordic zephyr empty");
                if query.split_whitespace().all(|word| text.contains(word)) {
                    choices.push(Target {
                        entry,
                        board: Some(id.clone()),
                    });
                }
            }
        }
        choices
    }

    fn chosen(&self, target: &Target, cx: &App) -> bool {
        if target.entry.id != "zephyr" {
            return self.matches_target(target.entry);
        }
        let id = self.zephyr.read(cx).value();
        self.matches_target(target.entry)
            && match &target.board {
                Some(board) => board == id.as_ref(),
                None => !self.boards.iter().any(|b| b == id.as_ref()),
            }
    }

    fn choose(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) {
        if target.entry.id == "zephyr" {
            let id = target.board.clone().unwrap_or_default();
            self.zephyr
                .update(cx, |input, cx| input.set_value(id, window, cx));
        }
        self.select(target.entry, cx);
    }

    fn target_label(&self, entry: &Starter, cx: &App) -> String {
        if entry.id == "zephyr" {
            let value = self.zephyr.read(cx).value();
            if !value.trim().is_empty() {
                return value.trim().to_owned();
            }
        }
        entry.target_name()
    }

    fn options(&self, cx: &App) -> project::Creation {
        let mut options = project::Creation::default();
        let entry = self.selected.unwrap();
        if entry.id == "zephyr" {
            options.zephyr_board = self.zephyr.read(cx).value().trim().to_owned();
        } else if entry.stm32() {
            options.probe = ["auto", "stlink", "jlink"][self.probe].into();
            options.release = self.profile % 2 == 1;
            options.analyze = self.profile >= 2;
            if self.optimization != 0 {
                options.optimization = project::OPTIMIZATIONS[self.optimization - 1].into();
            }
            options.defines = self
                .defines
                .read(cx)
                .value()
                .split_whitespace()
                .map(str::to_string)
                .collect();
        }
        options
    }

    fn destination(&self, cx: &App) -> Result<PathBuf, String> {
        let name = self.name.read(cx).value();
        project::validate_name(name.trim())?;
        self.options(cx).validate(self.selected.unwrap())?;
        let root = self
            .parent
            .as_ref()
            .filter(|p| p.is_dir())
            .ok_or("Choose an existing project location.")?;
        let path = root.join(name.trim());
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("This folder already exists. Choose a different name or location.".into());
        }
        Ok(path)
    }

    #[cfg(test)]
    pub(crate) fn board_ids(&self) -> &[String] {
        &self.boards
    }

    #[cfg(test)]
    pub(crate) fn without_git(&mut self) {
        self.git = false;
    }

    fn scan_boards(&mut self, cx: &mut Context<Self>) {
        self.boards.clear();
        self.board_scan = None;
        let Some(parent) = self.parent.clone() else {
            return;
        };

        let scan = cx
            .background_executor()
            .spawn(async move { client::setup::nordic_boards(&parent) });
        self.board_scan = Some(cx.spawn(async move |this, cx| {
            let boards = scan.await;
            this.update(cx, |this, cx| {
                this.boards = boards;
                cx.notify();
            })
            .ok();
        }));
    }

    /// A project inside a repository belongs to that one.
    fn look_for_git(&mut self, cx: &mut Context<Self>) {
        self.can_have_git = false;
        let Some(parent) = self.parent.clone() else {
            return;
        };
        let look = cx
            .background_executor()
            .spawn(async move { versions::can_start(&parent) });
        self.git_look = Some(cx.spawn(async move |this, cx| {
            let can = look.await;
            this.update(cx, |this, cx| {
                this.can_have_git = can;
                cx.notify();
            })
            .ok();
        }));
    }

    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;

        self.problem = None;
        self.focus(window, cx);
        cx.notify();
    }

    pub fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = match self.step {
            Step::Target => {
                let list = self.choices(cx);
                if !list.iter().any(|e| self.chosen(e, cx)) {
                    if list.len() != 1 {
                        return;
                    }
                    self.choose(&list[0], window, cx);
                }
                Step::Application
            }
            Step::Application => Step::Details,
            Step::Details => {
                if let Err(message) = self.destination(cx) {
                    self.problem = Some(message);
                    cx.notify();
                    return;
                }
                let entry = self.selected.unwrap();
                let target_set =
                    !entry.chip.is_empty() || !self.options(cx).zephyr_board.is_empty();
                let tools = starter_tools(self.parent.clone().unwrap(), entry, target_set, cx);
                self.watching = Some(cx.observe(&tools, |_, _, cx| cx.notify()));
                self.tools = Some(tools);
                Step::Review
            }
            Step::Review => return,
        };
        self.go(step, window, cx);
    }

    pub fn create(&mut self, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.step != Step::Review || self.creating || (build && !self.can_build(cx)) {
            return;
        }
        let result = self.destination(cx).and_then(|_| {
            self.options(cx).create(
                self.parent.as_ref().unwrap(),
                self.name.read(cx).value().trim(),
                self.selected.unwrap().id,
            )
        });
        match result {
            Ok(path) if self.git && self.can_have_git => self.add_git(path, build, window, cx),
            Ok(path) => self.finish(path, build, window, cx),
            Err(message) => {
                self.problem = Some(message);
                cx.notify();
            }
        }
    }

    /// Without a repository the project is still complete, so problems are only
    /// told.
    fn add_git(&mut self, path: PathBuf, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = true;
        cx.notify();
        let folder = path.clone();
        let start = cx
            .background_executor()
            .spawn(async move { versions::start_project(&folder) });
        cx.spawn_in(window, async move |this, cx| {
            let note = start.await;
            this.update_in(cx, |this, window, cx| {
                this.creating = false;
                this.finish(path, build, window, cx);
                if let Some(note) = note {
                    window.push_notification(Notification::warning(note), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn finish(&mut self, path: PathBuf, build: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        let open = self.open.clone();
        window.defer(cx, move |window, cx| open(path, build, window, cx));
    }

    pub fn can_build(&self, cx: &App) -> bool {
        self.tools
            .as_ref()
            .is_some_and(|tools| tools.read(cx).can_build())
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose project location".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = answer.await
                && let Some(path) = paths.pop()
            {
                this.update(cx, |this, cx| {
                    if this.step == Step::Details {
                        this.parent = Some(path);
                        this.look_for_git(cx);
                        this.scan_boards(cx);
                        this.problem = None;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn target(&self, cx: &Context<Self>) -> Div {
        let list = self.choices(cx);
        let view = cx.entity();
        let tabs = choice(
            "target-types",
            ["All", "Chips", "Boards", "Emulator"],
            self.filter,
            move |filter, _, cx| {
                view.update(cx, |this, cx| {
                    this.filter = filter;
                    cx.notify();
                });
            },
        );
        let count = list.len();
        let rows = list.into_iter().enumerate().map(|(index, target)| {
            let view = cx.entity();
            let (name, description) = match &target.board {
                Some(id) => (
                    id.clone(),
                    "Nordic · Zephyr · Empty application".to_string(),
                ),
                None => (target.entry.target_name(), target.entry.hardware()),
            };
            option(
                ("project-target", index),
                name,
                Some(description.into()),
                self.chosen(&target, cx),
                move |window, cx| view.update(cx, |this, cx| this.choose(&target, window, cx)),
                cx,
            )
            .flex_none()
        });
        let empty = "No matching starter. Try a shorter search or open an existing project.";
        let results = v_flex()
            .id("targets")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_1()
            .when(count == 0, |rows| rows.child(muted(empty, cx)))
            .children(rows);
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(Input::new(&self.query).cleanable(true))
            .child(
                h_flex()
                    .justify_between()
                    .child(tabs)
                    .child(muted(format!("{count} targets"), cx)),
            )
            .child(results)
    }

    fn application(&self, entry: &Starter, cx: &Context<Self>) -> Div {
        let name = entry.target_name();
        v_flex()
            .gap_3()
            .child(self.target_label(entry, cx))
            .child(muted(entry.hardware(), cx))
            .children(
                STARTERS
                    .iter()
                    .filter(|s| s.target_name() == name)
                    .map(|s| {
                        let view = cx.entity();
                        let (title, description) = s.example();
                        option(
                            s.id,
                            title,
                            Some(description.into()),
                            s.id == entry.id,
                            move |_, cx| view.update(cx, |this, cx| this.select(s, cx)),
                            cx,
                        )
                    }),
            )
            .child(muted(entry.tools, cx))
    }

    fn setting(
        &self,
        id: &'static str,
        labels: &[&'static str],
        field: fn(&mut Self) -> &mut usize,
        selected: usize,
        cx: &Context<Self>,
    ) -> Div {
        let view = cx.entity();
        let buttons = choice(id, labels.to_vec(), selected, move |i, _, cx| {
            view.update(cx, |this, cx| {
                *field(this) = i;
                cx.notify();
            });
        });
        h_flex()
            .gap_3()
            .child(div().w(px(144.)).flex_none().child(id))
            .child(buttons)
    }

    fn details(&self, cx: &Context<Self>) -> Div {
        let folder = self
            .parent
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Select a folder".into());
        v_flex()
            .gap_3()
            .text_sm()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().w(px(144.)).child("Project name"))
                    .child(div().flex_1().child(Input::new(&self.name))),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(div().w(px(144.)).flex_none().child("Parent folder"))
                    .child(div().flex_1().truncate().child(folder))
                    .child(
                        Button::new("browse")
                            .label("Browse…")
                            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                    ),
            )
            .child(muted(
                "A new folder will be created. Existing files are preserved.",
                cx,
            ))
            .when(self.can_have_git, |v| {
                let checkbox = Checkbox::new("project-git")
                    .label("Create a repository with a first commit")
                    .checked(self.git)
                    .on_click(cx.listener(|this, chosen: &bool, _, cx| {
                        this.git = *chosen;
                        cx.notify();
                    }));
                v.child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(144.)).flex_none().child("Git"))
                        .child(checkbox),
                )
            })
            .when(self.selected.unwrap().id == "zephyr", |v| {
                let query = self.zephyr.read(cx).value().trim().to_ascii_lowercase();
                let choices = self
                    .boards
                    .iter()
                    .filter(|s| s.contains(&query))
                    .enumerate()
                    .map(|(i, id)| {
                        let board = id.clone();
                        let input = self.zephyr.clone();
                        Button::new(("zephyr-id", i))
                            .small()
                            .label(id.clone())
                            .on_click(move |_, window, cx| {
                                input.update(cx, |input, cx| {
                                    input.set_value(board.clone(), window, cx)
                                });
                            })
                    });
                v.gap_2()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(div().w(px(144.)).child("Zephyr board ID"))
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(&self.zephyr).cleanable(true)),
                            ),
                    )
                    .when(!self.boards.is_empty(), |v| {
                        v.child(muted(
                            "Local nRF52 targets · type to filter, enter another ID or leave blank",
                            cx,
                        ))
                        .child(h_flex().flex_wrap().gap_1().children(choices))
                    })
                    .when(self.boards.is_empty(), |v| {
                        v.child(muted(
                            "Optional. Leave blank to choose a board in project settings later.",
                            cx,
                        ))
                    })
            })
            .when(self.selected.unwrap().stm32(), |v| {
                v.child(self.setting(
                    "Build profile",
                    &["Debug", "Release", "Debug + analysis", "Release + analysis"],
                    |w| &mut w.profile,
                    self.profile,
                    cx,
                ))
                .child(self.setting(
                    "Optimization",
                    &["Default", "Og", "O0", "O1", "O2", "O3", "Os"],
                    |w| &mut w.optimization,
                    self.optimization,
                    cx,
                ))
                .child(self.setting(
                    "Debug probe",
                    &["Auto", "ST-LINK", "J-Link"],
                    |w| &mut w.probe,
                    self.probe,
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().w(px(144.)).child("Defines"))
                        .child(div().flex_1().child(Input::new(&self.defines))),
                )
            })
            .when(!self.name.read(cx).value().is_empty(), |v| {
                match self.destination(cx) {
                    Ok(path) => v.child(muted(path.display().to_string(), cx).truncate()),
                    Err(message) => v.child(div().text_color(cx.theme().danger).child(message)),
                }
            })
    }
}

impl Render for Wizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;
        let primary = theme.primary;
        let border = theme.border;
        let pos = self.step as usize;
        let nav = v_flex()
            .w(px(200.))
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(border)
            .p_4()
            .gap_2()
            .child(div().text_lg().pb_4().child("New project"))
            .children(STEPS.into_iter().enumerate().map(|(i, (step, name))| {
                let current = self.step == step;
                h_flex()
                    .id(("step", i))
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .text_sm()
                    .text_color(if current { primary } else { muted_color })
                    .when(current, |v| v.bg(primary.opacity(0.1)))
                    .when(i < pos, |v| {
                        v.cursor_pointer()
                            .hover(|v| v.bg(primary.opacity(0.06)))
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.go(step, window, cx)),
                            )
                    })
                    .child(format!("{:02}", i + 1))
                    .child(name)
            }))
            .child(div().flex_1())
            .children(self.selected.map(|s| {
                v_flex()
                    .gap_1()
                    .text_xs()
                    .child(div().truncate().child(self.target_label(s, cx)))
                    .child(muted(s.example().0, cx))
            }));
        let asks = self.step == Step::Review
            && self
                .tools
                .as_ref()
                .is_some_and(|tools| tools.read(cx).asks(cx));
        let title = [
            "Choose a target",
            "Choose an application",
            "Configure your project",
            "Check your tools",
        ][pos];
        let title = if asks { "Accept a licence" } else { title };
        let body = match self.step {
            Step::Target => self.target(cx),
            Step::Application => self.application(self.selected.unwrap(), cx),
            Step::Details => self.details(cx),
            Step::Review if asks => v_flex().child(self.tools.clone().unwrap()),
            Step::Review => v_flex()
                .gap_2()
                .child(div().text_sm().truncate().child(format!(
                    "{}  ·  {}",
                    self.name.read(cx).value(),
                    self.target_label(self.selected.unwrap(), cx)
                )))
                .when(self.selected.unwrap().stm32(), |v| {
                    let o = self.options(cx);
                    let profile = if o.release { "Release" } else { "Debug" };
                    let opt = if o.optimization.is_empty() {
                        if o.release { "O2" } else { "Og" }
                    } else {
                        &o.optimization
                    };
                    v.child(muted(
                        format!(
                            "{profile}{} · -{opt} · Probe {} · {} defines",
                            if o.analyze { " + GCC analysis" } else { "" },
                            o.probe,
                            o.defines.len()
                        ),
                        cx,
                    ))
                })
                .child(self.tools.clone().unwrap()),
        };
        let enabled = match self.step {
            Step::Target => {
                let list = self.choices(cx);
                list.len() == 1 || list.iter().any(|s| self.chosen(s, cx))
            }
            Step::Details => self.destination(cx).is_ok(),
            _ => true,
        };
        let buttons = h_flex()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(border)
            .child(
                Button::new("cancel")
                    .ghost()
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .child(div().flex_1())
            .when(pos > 0, |v| {
                v.child(Button::new("back").label("Back").on_click(
                    cx.listener(move |this, _, window, cx| this.go(STEPS[pos - 1].0, window, cx)),
                ))
            })
            .map(|v| {
                if self.step == Step::Review {
                    // What brings the user further is the main button.
                    let ready = self.can_build(cx);
                    let tools = self.tools.as_ref();
                    let installs = tools.is_some_and(|tools| tools.read(cx).can_install(cx));
                    v.child(
                        Button::new("create")
                            .label("Create project")
                            .when(!ready && !installs, |button| button.primary())
                            .loading(self.creating)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::new("build")
                            .label("Create and build")
                            .when(ready, |button| button.primary())
                            .disabled(self.creating || !self.can_build(cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.create(true, window, cx)),
                            ),
                    )
                } else {
                    v.child(
                        Button::new("next")
                            .label("Next")
                            .primary()
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, window, cx| this.next(window, cx))),
                    )
                }
            });
        let height = (window.viewport_size().height - px(112.)).min(px(550.));
        h_flex().h(height).items_start().child(nav).child(
            v_flex()
                .h_full()
                .flex_1()
                .min_w_0()
                .p_5()
                .gap_3()
                .child(div().text_xl().child(title))
                .child(
                    div()
                        .id(("content", pos))
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .when(pos != 0, |v| v.overflow_y_scroll())
                        .child(body),
                )
                .children(
                    self.problem
                        .clone()
                        .map(|text| notice(Tone::Danger, text, cx).flex_none()),
                )
                .when(!asks, |page| page.child(buttons)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::targets;
    #[test]
    fn search_distinguishes_custom_pcbs_boards_and_emulated_targets() {
        assert_eq!(targets(1, "esp32c6")[0].id, "esp32c6");
        assert_eq!(targets(1, "ESP32-S3")[0].id, "esp32s3");
        assert_eq!(targets(2, "401re").len(), 1);
        assert_eq!(targets(2, "401re hal")[0].id, "nucleo-f401re-hal");
        assert_eq!(targets(1, "401re")[0].id, "stm32f401re");
        assert!(targets(1, "blink").is_empty());
        assert_eq!(targets(3, "")[0].id, "emulator");
        assert!(targets(0, "no-such-part").is_empty());
    }
}
