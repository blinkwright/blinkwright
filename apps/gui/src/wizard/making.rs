//! Creates the project, and shows step by step how far it is. A bar would have
//! to be made up, because ST's programs do not tell it. Only a build does.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use client::{
    Follower, Part,
    cubemx::{self, Created as Made},
    samples::{self, Sample},
};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        progress::Progress,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use project::CubeChip;

use super::{Created, Wizard};
use crate::{
    busy::{draw_again, hourglass},
    debug::{Session, Text, text_view},
    pages::{Page, back_button, shows_details},
    preferences::controls::muted,
    question::Tone,
};

/// The output that can be seen at once.
const OUTPUT: Pixels = px(184.);
/// The height of a step, and of a line below it.
const WORK: Pixels = px(34.);
const BELOW: Pixels = px(22.);
/// Builds with fewer steps show no bar.
const FEW: u32 = 20;
/// To end a program and remove its folder takes less than a second.
const END_WITHIN: Duration = Duration::from_secs(3);

/// What the new project is made from.
pub(super) enum Source {
    Cube(CubeChip),
    /// With the board that it is for.
    Sample(Sample, String),
    Starter(project::Creation, &'static str),
}

pub(super) struct Order {
    pub source: Source,
    pub parent: PathBuf,
    pub name: String,
    pub git: bool,
    pub probe: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Work {
    Files,
    /// One of ST's programs does it.
    Part(Part),
    Git,
    Build,
}

enum News {
    Begins(Work),
    Says(String),
}

/// What the thread that creates the project knows of this page.
struct Reporter {
    news: UnboundedSender<News>,
    stop: Arc<AtomicBool>,
}

impl Follower for Reporter {
    fn is_cancelled(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn begins(&self, part: Part) {
        self.news
            .unbounded_send(News::Begins(Work::Part(part)))
            .ok();
    }

    fn says(&self, text: &str) {
        self.news.unbounded_send(News::Says(text.to_owned())).ok();
    }
}

impl Order {
    fn works(&self, build: bool) -> Vec<Work> {
        let mut works = match self.source {
            Source::Cube(_) => [Part::Chip, Part::Code, Part::Prepare]
                .map(Work::Part)
                .to_vec(),
            _ => vec![Work::Files],
        };
        works.extend(self.git.then_some(Work::Git));
        works.extend(build.then_some(Work::Build));
        works
    }

    /// `None` if the user stopped it. Then nothing is left of it.
    fn carry_out(&self, reporter: &Reporter) -> Result<Option<(Made, Option<String>)>, String> {
        let folder = self.parent.join(&self.name);
        let is_own = !folder.exists();
        let made = self.make(reporter);
        if !reporter.is_cancelled() {
            return made.map(Some);
        }
        if !is_own {
            return Ok(None);
        }
        // It was made a moment ago, and nobody else has written into it.
        let gone = fs::remove_dir_all(&folder);
        match gone {
            Err(error) if folder.exists() => Err(format!(
                "Stopped, but {} is still there. {} Delete it before you try again.",
                folder.display(),
                storage::explain(&error)
            )),
            _ => Ok(None),
        }
    }

    /// The project, and what Git has to say.
    fn make(&self, reporter: &Reporter) -> Result<(Made, Option<String>), String> {
        let (parent, name) = (&self.parent, &self.name);
        let plain = |folder: PathBuf| Made {
            project: folder.clone(),
            folder,
            note: None,
        };
        let made = match &self.source {
            Source::Cube(chip) => cubemx::create(parent, name, chip, reporter)?,
            Source::Sample(sample, board) => plain(samples::create(parent, name, sample, board)?),
            Source::Starter(options, id) => plain(options.create(parent, name, id)?),
        };
        super::name_probe(&made.project, self.probe.clone());
        reporter.says(&format!("Created {}\n", made.folder.display()));
        let with_git = self.git && !reporter.is_cancelled();
        let git = with_git.then(|| {
            reporter.news.unbounded_send(News::Begins(Work::Git)).ok();
            versions::start_project(&made.folder)
        });
        Ok((made, git.flatten()))
    }
}

enum Stage {
    Making,
    /// The files were not made, and this is why.
    Failed(String),
    /// The project is complete, but the user did not open it yet.
    Made(PathBuf),
    Building(
        Entity<Session>,
        #[expect(dead_code, reason = "it ends with this")] Subscription,
    ),
    BuildFailed(Entity<Session>),
}

pub(super) struct Making {
    subject: SharedString,
    /// The program of ST that makes it, if one does.
    program: &'static str,
    /// With the time that each one took.
    works: Vec<(Work, Option<Duration>)>,
    now: usize,
    since: Instant,
    output: Text,
    stop: Arc<AtomicBool>,
    /// Its other end is gone when the work has ended.
    over: mpsc::Receiver<()>,
    /// Quitting does not always drop the page.
    _quit: Subscription,
    build: bool,
    stage: Stage,
    focus: FocusHandle,
}

/// The page is gone, also with its window. Then nobody would open the project.
impl Drop for Making {
    fn drop(&mut self) {
        self.end();
    }
}

impl Making {
    /// Waits until nothing is left of it, because Blinkwright may end right
    /// after. STM32CubeMX would go on without it.
    fn end(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.over.recv_timeout(END_WITHIN).ok();
    }

    fn new(
        order: &Order,
        target: String,
        build: bool,
        over: mpsc::Receiver<()>,
        cx: &mut Context<Wizard>,
    ) -> Self {
        let quit = cx.on_app_quit(|this, _| {
            if let Some(making) = &this.making {
                making.end();
            }
            std::future::ready(())
        });
        let works = order.works(build).into_iter().map(|work| (work, None));
        Self {
            subject: format!("{} · {target}", order.name).into(),
            program: match &order.source {
                Source::Cube(chip) => chip.tool.name(),
                _ => "",
            },
            works: works.collect(),
            now: 0,
            since: Instant::now(),
            output: Text::new(),
            stop: Arc::default(),
            over,
            _quit: quit,
            build,
            stage: Stage::Making,
            focus: cx.focus_handle(),
        }
    }

    /// What stands before it is done, also if nobody told of it.
    fn begins(&mut self, work: Work) {
        let Some(index) = self.works.iter().position(|(one, _)| *one == work) else {
            return;
        };
        if index > self.now {
            self.works[self.now].1 = Some(self.since.elapsed());
            self.now = index;
            self.since = Instant::now();
        }
    }

    fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Whether files are being made, which must not go on unseen.
    pub(super) fn holds(&self) -> bool {
        matches!(self.stage, Stage::Making)
    }

    fn name(&self, work: Work) -> String {
        match work {
            Work::Files => "Write the files".into(),
            Work::Part(Part::Chip) => format!("Start {} and choose the chip", self.program),
            Work::Part(Part::Code) => "Generate the code".into(),
            Work::Part(Part::Prepare) => "Prepare it for Blinkwright".into(),
            Work::Git => "Create the Git repository".into(),
            Work::Build => "Build it for the first time".into(),
        }
    }

    /// Only for what can take long.
    fn hint(&self, work: Work) -> Option<String> {
        match work {
            Work::Part(Part::Chip) => Some(format!(
                "{} reads the data of all its chips first. That can take half a minute.",
                self.program
            )),
            Work::Build => Some(
                "It compiles everything, so it takes longer than the next ones. It goes on \
                 while you look at the project."
                    .into(),
            ),
            _ => None,
        }
    }

    fn work(&self, index: usize, cx: &App) -> Div {
        let (work, took) = self.works[index];
        let theme = cx.theme();
        let is_now = index == self.now;
        let sign = |icon: IconName, color| Icon::new(icon).small().text_color(color);
        let icon = match &self.stage {
            _ if index < self.now => sign(IconName::Check, theme.success).into_any_element(),
            Stage::Failed(_) | Stage::BuildFailed(_) if is_now => {
                sign(IconName::Close, theme.danger).into_any_element()
            }
            Stage::Making | Stage::Building(..) if is_now => hourglass().into_any_element(),
            _ => {
                let ring = div().size(px(10.)).rounded_full().border_1();
                ring.border_color(theme.muted_foreground).into_any_element()
            }
        };
        let is_running = is_now && matches!(self.stage, Stage::Making | Stage::Building(..));
        let took = match is_running {
            true => Some(self.since.elapsed()),
            false => took,
        };
        let line = h_flex()
            .gap_3()
            .child(
                h_flex()
                    .size(px(16.))
                    .flex_none()
                    .justify_center()
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .when(is_running, |v| v.font_weight(FontWeight::MEDIUM))
                    .when(index > self.now, |v| v.text_color(theme.muted_foreground))
                    .child(self.name(work)),
            )
            .children(took.map(|took| muted(time(took), cx).flex_none()));
        let hint = self.hint(work).filter(|_| is_running);
        let bar = self.progress(cx).filter(|_| is_running);
        let below = |part: Div| part.pl(px(28.));
        v_flex()
            .gap_1()
            .child(line)
            .children(hint.map(|hint| below(muted(hint, cx))))
            .children(bar.map(|(done, all)| {
                let value = done as f32 * 100. / all.max(1) as f32;
                below(h_flex())
                    .gap_3()
                    .child(div().flex_1().child(Progress::new("built").value(value)))
                    .child(muted(format!("{done} of {all} steps"), cx).flex_none())
            }))
    }

    /// The text that belongs to what goes on.
    fn shown<'a>(&'a self, cx: &'a App) -> &'a Text {
        match &self.stage {
            Stage::Building(session, _) | Stage::BuildFailed(session) => &session.read(cx).output,
            _ => &self.output,
        }
    }

    fn progress(&self, cx: &App) -> Option<(u32, u32)> {
        let Stage::Building(session, _) = &self.stage else {
            return None;
        };
        session.read(cx).output.newest().take(40).find_map(steps)
    }

    fn show(&self, cx: &Context<Wizard>) -> Div {
        let mut page = Page::new("Creating your project")
            .hint(self.subject.clone())
            .details(cx);
        page = match &self.stage {
            Stage::Making if self.is_stopping() => page.busy("Stopping"),
            Stage::Failed(why) => page.problem(Some(why.clone())),
            Stage::Made(folder) => page.status(
                Tone::Info,
                "The project is there, but not open",
                folder.display().to_string(),
                cx,
            ),
            Stage::BuildFailed(_) => page.status(
                Tone::Warning,
                "The project is there, but its first build failed",
                "The list of problems, or the output, tells the reason.",
                cx,
            ),
            _ => page,
        };
        let works = (0..self.works.len()).map(|index| self.work(index, cx));
        // Room for all hints, or the page would move at each step.
        let room = match &self.stage {
            Stage::Making | Stage::Building(..) => {
                WORK * self.works.len() as f32 + BELOW * if self.build { 2. } else { 1. }
            }
            _ => px(0.),
        };
        page = page.body([v_flex().flex_none().min_h(room).gap_3().children(works)]);
        if shows_details(cx) {
            page = page.body([self.output(cx)]);
        }
        self.buttons(page, cx).show(cx).track_focus(&self.focus)
    }

    /// What the programs really say, as in a terminal.
    fn output(&self, cx: &App) -> Div {
        let text = self.shown(cx);
        let place = v_flex()
            .h(OUTPUT)
            // Below a warning there is less room, and its end must be seen.
            .min_h(OUTPUT / 2.)
            .flex_shrink(1.)
            .overflow_hidden()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background);
        match text.is_empty() {
            true => place.p_3().child(muted(
                match self.stage {
                    Stage::Failed(_) => "No output",
                    _ => "No output yet",
                },
                cx,
            )),
            false => place.py_2().child(text_view("making-output", text, cx)),
        }
    }

    fn buttons(&self, page: Page, cx: &Context<Wizard>) -> Page {
        let button = |id: &'static str, label: &'static str| {
            Button::new(id)
                .label(label)
                .debug_selector(move || id.into())
        };
        let close = |button: Button| button.on_click(|_, window, cx| window.close_dialog(cx));
        match &self.stage {
            Stage::Making => {
                let stop = cx.listener(|this: &mut Wizard, _: &ClickEvent, _, cx| {
                    this.stop_making(cx);
                });
                page.instead_of_close(button("making-stop", "Stop").on_click(stop))
            }
            Stage::Failed(_) => {
                let build = self.build;
                let back = cx.listener(|this: &mut Wizard, _: &ClickEvent, _, cx| {
                    this.making = None;
                    cx.notify();
                });
                let again = button("making-again", "Try again").primary();
                page.instead_of_close(back_button(back))
                    .button(again.on_click(cx.listener(move |this, _, window, cx| {
                        this.making = None;
                        this.create(build, window, cx);
                    })))
            }
            Stage::Made(folder) => {
                let folder = folder.clone();
                let open = button("making-open", "Open the project").primary();
                page.button(open.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_to_build(folder.clone(), window, cx);
                })))
            }
            Stage::Building(session, _) => {
                let session = session.clone();
                let stop = button("making-stop", "Stop the build").ghost();
                page.instead_of_close(stop.on_click(move |_, window, cx| {
                    session.update(cx, |session, cx| session.cancel_build(cx));
                    window.close_dialog(cx);
                }))
                .button(close(button("making-show", "Show the project").primary()))
            }
            Stage::BuildFailed(_) => {
                page.instead_of_close(close(button("making-show", "Show the project").primary()))
            }
        }
    }
}

impl Wizard {
    pub(super) fn is_making(&self) -> bool {
        self.making.is_some()
    }

    pub(super) fn making_page(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let making = self.making.as_ref()?;
        // Without the hourglass that turns, nothing else draws the time again.
        if cx.reduce_motion() {
            draw_again(Duration::from_secs(1), window.current_view(), cx);
        }
        Some(making.show(cx))
    }

    pub(crate) fn stop_making(&mut self, cx: &mut Context<Self>) {
        if let Some(making) = &self.making {
            making.stop.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    pub(super) fn carry_out(
        &mut self,
        order: Order,
        build: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (working, over) = mpsc::channel();
        let making = Making::new(&order, self.label(cx), build, over, cx);
        // What had the focus is no longer there.
        making.focus.focus(window, cx);
        let (news, mut heard) = unbounded();
        let stop = making.stop.clone();
        self.making = Some(making);
        self.problem = None;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            // It ends with this, and then `heard` does too.
            let reporter = Reporter { news, stop };
            let result = order.carry_out(&reporter);
            drop(working);
            result
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(news) = heard.recv().await {
                let is_there = this.update(cx, |this, cx| this.hear(news, cx));
                if is_there.is_err() {
                    break;
                }
            }
            let result = work.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(Some((made, git))) => this.made(made, git, window, cx),
                Ok(None) => {
                    this.making = None;
                    cx.notify();
                }
                Err(why) => {
                    if let Some(making) = &mut this.making {
                        making.stage = Stage::Failed(why);
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn hear(&mut self, news: News, cx: &mut Context<Self>) {
        if let Some(making) = &mut self.making {
            match news {
                News::Begins(work) => making.begins(work),
                News::Says(text) => making.output.push(&text, None),
            }
        }
        cx.notify();
    }

    /// Without a repository the project is still complete, so what Git says is
    /// only told.
    fn made(
        &mut self,
        made: Made,
        git: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(parent) = made.folder.parent() {
            cx.emit(Created(parent.to_owned()));
        }
        let Some(making) = &mut self.making else {
            return;
        };
        if making.build && made.note.is_none() {
            making.begins(Work::Build);
            self.open_to_build(made.project, window, cx);
        } else {
            self.finish(made.project, window, cx);
        }
        for note in made.note.into_iter().chain(git) {
            let note = Notification::warning(note).autohide(false);
            window.push_notification(note, cx);
        }
    }

    /// The page stays, and shows the build too.
    fn open_to_build(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(making) = &mut self.making {
            making.stage = Stage::Made(folder.clone());
        }
        cx.notify();
        let (open, page) = (self.open.clone(), cx.entity());
        window.defer(cx, move |window, cx| open(folder, Some(page), window, cx));
    }

    /// The project is open behind this page, and its build has begun.
    pub(crate) fn follow_build(
        &mut self,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(making) = &mut self.making else {
            return;
        };
        let changes = cx.observe_in(&session, window, |this, session, window, cx| {
            this.build_went_on(&session, window, cx);
        });
        making.since = Instant::now();
        making.stage = Stage::Building(session.clone(), changes);
        // The editor behind the page took it.
        making.focus.focus(window, cx);
        self.build_went_on(&session, window, cx);
    }

    fn build_went_on(
        &mut self,
        session: &Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let Some(making) = &mut self.making else {
            return;
        };
        let is_open = matches!(making.stage, Stage::Building(..));
        if !is_open || session.read(cx).is_building() {
            return;
        }
        let took = making.since.elapsed();
        making.works[making.now].1 = Some(took);
        let report = session.read(cx).last_build();
        if report.is_some_and(|report| !report.success) {
            making.stage = Stage::BuildFailed(session.clone());
        } else {
            // It succeeded, or never began. The window tells both.
            making.stage = Stage::Made(PathBuf::new());
            window.close_dialog(cx);
        }
    }
}

/// The steps that a build has done, and all of them, as Ninja writes them. With
/// few of them it is over soon, or it only holds another one, as with Zephyr.
/// Then the bar would go back.
fn steps(line: &str) -> Option<(u32, u32)> {
    let (inside, _) = line.trim_start().strip_prefix('[')?.split_once(']')?;
    let (done, all) = inside.split_once('/')?;
    let (done, all) = (done.trim().parse().ok()?, all.trim().parse().ok()?);
    (all >= FEW && done <= all).then_some((done, all))
}

fn time(time: Duration) -> String {
    match time.as_secs() {
        0 => "< 1 s".into(),
        seconds @ 1..60 => format!("{seconds} s"),
        seconds => format!("{} min {} s", seconds / 60, seconds % 60),
    }
}

#[cfg(any(test, feature = "measure"))]
impl Wizard {
    /// The number of what goes on now, or `None` without this page.
    pub(crate) fn work(&self) -> Option<usize> {
        self.making.as_ref().map(|making| making.now)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::atomic::Ordering, time::Duration};

    use client::Part;
    use futures_channel::mpsc::unbounded;

    use super::{News, Order, Reporter, Source, Work, steps, time};

    fn order(name: &str) -> Order {
        let parent = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        fs::create_dir_all(&parent).unwrap();
        Order {
            source: Source::Starter(project::Creation::default(), "emulator"),
            parent,
            name: "motor".into(),
            git: false,
            probe: None,
        }
    }

    #[test]
    fn reads_the_steps_of_a_build() {
        assert_eq!(steps("[12/345] Building C object"), Some((12, 345)));
        assert_eq!(steps("  [ 7/ 29] Linking"), Some((7, 29)));
        for other in [
            "[7/8] Zephyr",
            "[90/70] no",
            "[0/0] none",
            "12/345",
            "[a/b]",
            "main.c[1]",
        ] {
            assert_eq!(steps(other), None, "{other}");
        }
    }

    #[test]
    fn tells_how_long_it_took() {
        let texts = [(400, "< 1 s"), (11_900, "11 s"), (84_000, "1 min 24 s")];
        for (milliseconds, text) in texts {
            assert_eq!(time(Duration::from_millis(milliseconds)), text);
        }
    }

    #[test]
    fn each_project_has_its_own_steps() {
        let mut order = order("blinkwright-works");
        assert_eq!(order.works(false), [Work::Files]);
        order.git = true;
        assert_eq!(order.works(true), [Work::Files, Work::Git, Work::Build]);
        order.source = Source::Cube(project::CubeChip {
            board: String::new(),
            board_file: Default::default(),
            part: "STM32F072RB".into(),
            reference: "STM32F072RBTx".into(),
            package: "LQFP64".into(),
            core: "Cortex-M0".into(),
            flash_kib: 128,
            ram_kib: 16,
            tool: project::CubeTool::CubeMx,
            asks: false,
        });
        let first = [Part::Chip, Part::Code, Part::Prepare].map(Work::Part);
        assert!(order.works(false).starts_with(&first));
        fs::remove_dir_all(&order.parent).unwrap();
    }

    #[test]
    fn what_was_stopped_leaves_nothing_behind() {
        let order = order("blinkwright-stopped");
        let (news, mut heard) = unbounded();
        let reporter = Reporter {
            news,
            stop: Default::default(),
        };
        reporter.stop.store(true, Ordering::Relaxed);
        assert!(order.carry_out(&reporter).unwrap().is_none());
        assert_eq!(fs::read_dir(&order.parent).unwrap().count(), 0);
        reporter.stop.store(false, Ordering::Relaxed);
        let (made, git) = order.carry_out(&reporter).unwrap().unwrap();
        assert!(made.project.join("src/main.c").is_file() && git.is_none());
        let says = |news| matches!(news, News::Says(text) if text.contains("motor"));
        assert!(heard.try_recv().is_ok_and(says));
        // A folder that was there before belongs to somebody else.
        assert!(order.carry_out(&reporter).is_err());
        reporter.stop.store(true, Ordering::Relaxed);
        assert!(order.carry_out(&reporter).unwrap().is_none());
        assert!(made.project.join("src/main.c").is_file());
        fs::remove_dir_all(&order.parent).unwrap();
    }
}
