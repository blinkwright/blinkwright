//! The tests of a Zephyr project: a first one, running them on an emulated
//! board, and what came out.

use api::{
    CreateTest, ListTests, ProjectTests, RunTests, SourceLine, TestCase, TestOutcome, TestReport,
    TestSuite,
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonGroup, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use language::lsp_types::Position;

use crate::{
    debug::Session,
    pages::{self, Act, Page, facts, shows_details},
    preferences::controls::muted,
    question::{Tone, note},
    workbench::Workbench,
};

pub(crate) struct TestsView {
    session: Entity<Session>,
    workbench: WeakEntity<Workbench>,
    known: Option<ProjectTests>,
    /// Chosen by the user. Empty for the one that fits.
    board: String,
    /// On the board of the project, which is connected.
    device: bool,
    /// The source of the test that was just made.
    created: Option<String>,
    report: Option<TestReport>,
    problem: Option<String>,
    runs: bool,
    /// The user does not wait for the end any more.
    stops: bool,
}

/// The view belongs to the workbench, so tests go on and keep their results
/// while the page is closed.
pub(crate) fn new(workbench: &Entity<Workbench>, cx: &mut App) -> Entity<TestsView> {
    let session = workbench.read(cx).session.clone();
    let workbench = workbench.downgrade();
    cx.new(|_| TestsView {
        session,
        workbench,
        known: None,
        board: String::new(),
        device: false,
        created: None,
        report: None,
        problem: None,
        runs: false,
        stops: false,
    })
}

pub(crate) fn open(view: &Entity<TestsView>, window: &mut Window, cx: &mut App) {
    view.update(cx, TestsView::load);
    let content = view.clone();
    pages::open(window, cx, move |dialog, _, _| {
        dialog
            .w(pages::WIDTH)
            .centered()
            .p_0()
            .close_button(false)
            .on_ok(|_, _, _| false)
            .child(content.clone())
    });
}

fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        number => format!("{number} {many}"),
    }
}

/// One word for the result, and whether it is good, bad or neither.
fn word(outcome: TestOutcome) -> (&'static str, Tone) {
    match outcome {
        TestOutcome::Passed => ("Passed", Tone::Good),
        TestOutcome::Failed => ("Failed", Tone::Danger),
        TestOutcome::Error => ("Did not start", Tone::Danger),
        TestOutcome::Blocked => ("Not reached", Tone::Warning),
        TestOutcome::Skipped => ("Left out", Tone::Info),
        TestOutcome::OnlyBuilt => ("Only built", Tone::Info),
    }
}

/// How the run ended, and what that means.
fn summary(report: &TestReport) -> (Tone, String, String) {
    let counts = &report.counts;
    let wrong = (counts.failed + counts.errors) as usize;
    let place = format!("On {}, in {:.0} s.", report.board.name, report.seconds);
    if report.cancelled {
        return (Tone::Info, "The tests were stopped".into(), String::new());
    }
    if report.success {
        let passed = count(counts.passed as usize, "test passed", "tests passed");
        let detail = match report.board.real {
            true => format!("{place} The board keeps the last test. Upload your program again."),
            false => format!("{place} A real board can still behave differently."),
        };
        return (Tone::Good, passed, detail);
    }
    if wrong > 0 {
        let failed = count(wrong, "test failed", "tests failed");
        let detail = match report.problem.as_str() {
            "" => format!("{} passed. {place}", counts.passed),
            problem => problem.to_owned(),
        };
        return (Tone::Danger, failed, detail);
    }
    let detail = match report.problem.as_str() {
        "" => place,
        problem => problem.to_owned(),
    };
    (Tone::Warning, "Nothing is proven yet".into(), detail)
}

/// What went wrong comes first.
fn order(outcome: TestOutcome) -> u8 {
    match outcome {
        TestOutcome::Failed | TestOutcome::Error => 0,
        TestOutcome::Blocked => 1,
        TestOutcome::Passed => 2,
        TestOutcome::OnlyBuilt => 3,
        TestOutcome::Skipped => 4,
    }
}

impl TestsView {
    fn load(&mut self, cx: &mut Context<Self>) {
        let answer = |this: &mut Self,
                      result: Result<ProjectTests, api::Failure>,
                      cx: &mut Context<Self>| {
            match result {
                Ok(known) => {
                    // What an earlier run said stays, only this was wrong before.
                    if this.known.replace(known).is_none() {
                        this.problem = None;
                    }
                }
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
        };
        crate::debug::ask(&self.session.clone(), ListTests {}, answer, cx);
    }

    pub(crate) fn create(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (handle, workbench) = (window.window_handle(), self.workbench.clone());
        let answer =
            move |this: &mut Self, result: Result<String, api::Failure>, cx: &mut Context<Self>| {
                match result {
                    Ok(source) => this.created = Some(source),
                    Err(failure) => this.problem = Some(failure.message),
                }
                this.load(cx);
                // The file tree has new files.
                cx.defer(move |cx| {
                    let done = handle.update(cx, |_, window, cx| {
                        workbench.update(cx, |this, cx| this.refresh(window, cx))
                    });
                    done.ok();
                });
            };
        self.problem = None;
        crate::debug::ask(&self.session.clone(), CreateTest {}, answer, cx);
        cx.notify();
    }

    pub(crate) fn run(&mut self, window: &Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answer = move |this: &mut Self,
                           result: Result<TestReport, api::Failure>,
                           cx: &mut Context<Self>| {
            (this.runs, this.stops, this.created) = (false, false, None);
            match result {
                Ok(report) => this.report = Some(report),
                Err(failure) => this.problem = Some(failure.message),
            }
            cx.notify();
            let text = this.news();
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, window, cx| tell(text, window, cx))
                    .ok();
            });
        };
        (self.problem, self.report, self.runs) = (None, None, true);
        let request = RunTests {
            tests: Vec::new(),
            board: if self.device {
                String::new()
            } else {
                self.board.clone()
            },
            device: self.device,
            port: String::new(),
        };
        crate::debug::ask(&self.session.clone(), request, answer, cx);
        cx.notify();
    }

    /// For those who closed the page meanwhile.
    fn news(&self) -> (bool, String) {
        match (&self.report, &self.problem) {
            (Some(report), _) => (report.success, summary(report).1),
            (None, problem) => (false, problem.clone().unwrap_or_default()),
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.stops = true;
        self.session
            .update(cx, |session, cx| session.cancel_build(cx));
        cx.notify();
    }

    pub(crate) fn show(&self, place: &SourceLine, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let folder = workbench.read(cx).folder.clone().unwrap_or_default();
        let at = Position::new(place.line.saturating_sub(1), 0);
        let file = folder.join(&place.file);
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            workbench.update(cx, |this, cx| this.open_at(file, at, 0, window, cx));
        });
    }

    /// How things stand, and the one next step.
    fn status(&self, page: Page, known: &ProjectTests, cx: &mut Context<Self>) -> Page {
        let run = |label: &'static str, cx: &mut Context<Self>| {
            Button::new("run-tests")
                .primary()
                .icon(IconName::Play)
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.run(window, cx)))
        };
        if self.runs {
            let stop = Button::new("stop-tests")
                .icon(IconName::Square)
                .label("Stop")
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)));
            let headline = match self.stops {
                true => "Stopping",
                false => "Building and running the tests",
            };
            let detail = "It can take some minutes. You can close this page and work on.";
            let page = page.status(Tone::Busy, headline, detail, cx);
            return match self.stops {
                true => page,
                false => page.button(stop),
            };
        }
        if known.tests.is_empty() {
            let detail = "A test is a small program that checks a part of yours. It runs on this \
                          computer, so you need no board.";
            return page
                .status(Tone::Info, "This project has no tests yet", detail, cx)
                .button(
                    Button::new("create-test")
                        .primary()
                        .icon(Act::Add.icon())
                        .label("Write a first test")
                        .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                );
        }
        if let Some(source) = self.created.clone() {
            let place = SourceLine {
                file: source.clone().into(),
                line: 1,
            };
            let show = Button::new("show-test")
                .label("Show it")
                .on_click(cx.listener(move |this, _, window, cx| this.show(&place, window, cx)));
            let detail =
                format!("It is in {source}. Run it, then change it to check your own code.");
            return page
                .status(Tone::Good, "Your first test is written", detail, cx)
                .button(show)
                .button(run("Run it", cx));
        }
        if let Some(report) = &self.report {
            let (tone, headline, detail) = summary(report);
            return page
                .status(tone, headline, detail, cx)
                .button(run("Run again", cx));
        }
        let headline = match known.tests.len() {
            1 => "1 test is ready".to_owned(),
            number => format!("{number} tests are ready"),
        };
        match &known.board {
            None if self.board.is_empty() && !self.device => page.status(
                Tone::Warning,
                "No board can run the tests",
                known.problem.clone(),
                cx,
            ),
            _ => page
                .status(Tone::Info, headline, self.where_it_runs(known), cx)
                .button(run("Run the tests", cx)),
        }
    }

    fn where_it_runs(&self, known: &ProjectTests) -> String {
        if let Some(board) = known.device.as_ref().filter(|_| self.device) {
            return format!("Tests run on your {board}. Each test replaces the program on it.");
        }
        match (&known.board, self.board.as_str()) {
            (Some(board), "") if !board.note.is_empty() => board.note.clone(),
            (Some(board), "") => format!("They run on {}, which is emulated.", board.name),
            (_, chosen) => format!("They run on {chosen}, which is emulated."),
        }
    }

    /// The computer or the board on the desk. Only if both are possible.
    fn places(&self, known: &ProjectTests, cx: &Context<Self>) -> Option<Div> {
        known.device.as_ref().filter(|_| !self.runs)?;
        let choice = |id: &'static str, label: &'static str, device: bool| {
            Button::new(id)
                .small()
                .outline()
                .label(label)
                .selected(self.device == device)
                .on_click(cx.listener(move |this, _, _, cx| {
                    (this.device, this.report) = (device, None);
                    cx.notify();
                }))
        };
        let choices = ButtonGroup::new("test-place")
            .child(choice("on-computer", "This computer", false))
            .child(choice("on-device", "Connected board", true));
        let line = h_flex().flex_none().gap_3();
        Some(line.child(muted("Run on", cx)).child(choices))
    }

    /// Another emulated board, for those who know why.
    fn boards(&self, known: &ProjectTests, cx: &Context<Self>) -> Option<Div> {
        if known.boards.is_empty() || self.runs || self.device {
            return None;
        }
        let (view, chosen, boards) = (cx.entity(), self.board.clone(), known.boards.clone());
        let label = match chosen.as_str() {
            "" => "Automatic".to_owned(),
            chosen => chosen.to_owned(),
        };
        let menu = Button::new("test-board")
            .small()
            .outline()
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let all = std::iter::once(String::new()).chain(boards.iter().cloned());
                for board in all {
                    let (view, is_chosen) = (view.clone(), board == chosen);
                    let name = match board.as_str() {
                        "" => "Automatic".to_owned(),
                        name => name.to_owned(),
                    };
                    let item = PopupMenuItem::new(name).checked(is_chosen);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| {
                            this.board.clone_from(&board);
                            cx.notify();
                        });
                    }));
                }
                menu.scrollable(true).max_h(px(320.))
            });
        let line = h_flex().flex_none().gap_3();
        Some(line.child(muted("Emulated board", cx)).child(menu))
    }

    /// Before a run, only what there is.
    fn names(&self, known: &ProjectTests, cx: &App) -> Vec<Div> {
        let lines = known.tests.iter().map(|test| {
            h_flex()
                .flex_none()
                .justify_between()
                .text_sm()
                .child(test.name.clone())
                .child(muted(test.folder.clone(), cx))
        });
        lines.collect()
    }

    fn results(&self, report: &TestReport, cx: &mut Context<Self>) -> Vec<Div> {
        let mut suites: Vec<_> = report.suites.iter().enumerate().collect();
        suites.sort_by_key(|(_, suite)| order(suite.outcome));
        let cards = suites
            .into_iter()
            .map(|(index, suite)| self.suite(index, suite, cx));
        cards.collect()
    }

    fn suite(&self, index: usize, suite: &TestSuite, cx: &mut Context<Self>) -> Div {
        let seconds = suite.build_seconds + suite.run_seconds;
        let mut cases: Vec<_> = suite.cases.iter().collect();
        cases.sort_by_key(|case| order(case.outcome));
        // A case tells the same more exactly.
        let explains = cases.iter().any(|case| !case.reason.is_empty());
        let own = (!explains && !suite.reason.is_empty()).then(|| suite.reason.clone());
        let show = suite.place.clone().filter(|_| !explains);
        let details = shows_details(cx).then(|| log(suite, cx));
        v_flex()
            .flex_none()
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(suite.name.clone()),
                    )
                    .when(seconds > 0., |line| {
                        line.child(muted(format!("{seconds:.0} s"), cx))
                    })
                    .child(result(suite.outcome, cx)),
            )
            .children(own.map(|why| div().text_sm().child(why)))
            .children(show.map(|place| self.jump(("suite", index), &place, cx)))
            .children(
                cases
                    .into_iter()
                    .enumerate()
                    .map(|(at, case)| self.case(index * 1000 + at, case, cx)),
            )
            .children(details)
    }

    fn case(&self, id: usize, case: &TestCase, cx: &mut Context<Self>) -> Div {
        let jump = case.place.clone();
        v_flex()
            .gap_1()
            .pt_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().child(case.name.clone()))
                    .child(result(case.outcome, cx)),
            )
            .when(!case.reason.is_empty(), |view| {
                view.child(div().child(case.reason.clone()))
            })
            .children(jump.map(|place| self.jump(("case", id), &place, cx)))
    }

    fn jump(&self, id: impl Into<ElementId>, place: &SourceLine, cx: &mut Context<Self>) -> Div {
        let target = place.clone();
        let file = place.file.file_name().unwrap_or_default().to_string_lossy();
        h_flex().child(
            Button::new(id)
                .small()
                .label(format!("Show {file}, line {}", place.line))
                .on_click(cx.listener(move |this, _, window, cx| this.show(&target, window, cx))),
        )
    }
}

/// Icon and word, so that the colour is not needed.
fn result(outcome: TestOutcome, cx: &App) -> Div {
    let (word, tone) = word(outcome);
    let theme = cx.theme();
    let (icon, color) = match tone {
        Tone::Good | Tone::Safe => (IconName::Check, theme.success),
        Tone::Danger => (IconName::Close, theme.danger),
        Tone::Warning => (IconName::TriangleAlert, theme.warning),
        Tone::Info | Tone::Busy => (IconName::Minus, theme.muted_foreground),
    };
    h_flex()
        .flex_none()
        .gap_1()
        .text_sm()
        .text_color(color)
        .child(Icon::new(icon).small())
        .child(word)
}

/// The end of what the program printed.
fn log(suite: &TestSuite, cx: &App) -> Div {
    let text = div()
        .p_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().sidebar)
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .child(suite.log.clone());
    v_flex()
        .gap_2()
        .child(facts([("Board", suite.board.as_str())], cx))
        .when(!suite.log.is_empty(), |view| view.child(text))
}

fn tell((is_good, text): (bool, String), window: &mut Window, cx: &mut App) {
    // The page says it already.
    if text.is_empty() || window.has_active_dialog(cx) {
        return;
    }
    let text = format!("{text}. See Project → Tests.");
    let message = match is_good {
        true => Notification::success(text),
        false => Notification::warning(text),
    };
    window.push_notification(message, cx);
}

impl Render for TestsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = Page::new("Tests");
        let Some(known) = self.known.clone() else {
            return match &self.problem {
                None => page.busy("Looking for tests"),
                // Mostly Zephyr itself is missing, and it is installed there.
                Some(why) => page
                    .status(Tone::Warning, "Tests cannot run yet", why.clone(), cx)
                    .button(
                        Button::new("open-settings")
                            .primary()
                            .label("Open Project settings")
                            .on_click(|_, window, cx| {
                                window.close_dialog(cx);
                                window.dispatch_action(Box::new(crate::OpenProjectSettings), cx);
                            }),
                    ),
            }
            .show(cx);
        };
        let page = self.status(page, &known, cx).problem(self.problem.clone());
        if known.tests.is_empty() {
            return page.show(cx);
        }
        let body = match &self.report {
            Some(report) if !self.runs => self.results(&report.clone(), cx),
            _ => self.names(&known, cx),
        };
        let instead = self
            .report
            .as_ref()
            .filter(|report| !self.runs && !report.board.note.is_empty())
            .map(|report| note(Tone::Info, "", report.board.note.clone(), cx).flex_none());
        page.body(self.places(&known, cx))
            .body(instead)
            .body(body)
            .body(self.boards(&known, cx).filter(|_| shows_details(cx)))
            .details(cx)
            .show(cx)
    }
}

#[cfg(any(test, feature = "measure"))]
impl TestsView {
    #[cfg(test)]
    pub(crate) fn is_ready(&self) -> bool {
        self.known.is_some() && !self.runs
    }

    #[cfg(feature = "measure")]
    pub(crate) fn use_device(&mut self, cx: &mut Context<Self>) {
        self.device = true;
        cx.notify();
    }

    #[cfg(feature = "measure")]
    pub(crate) fn has_tests(&self) -> bool {
        self.known
            .as_ref()
            .is_some_and(|known| !known.tests.is_empty())
    }

    #[cfg(feature = "measure")]
    pub(crate) fn has_report(&self) -> bool {
        self.report.is_some() || self.problem.is_some()
    }

    #[cfg(test)]
    pub(crate) fn show_for_test(
        &mut self,
        known: ProjectTests,
        report: TestReport,
        cx: &mut Context<Self>,
    ) {
        (self.known, self.report) = (Some(known), Some(report));
        cx.notify();
    }
}

#[cfg(test)]
mod checks {
    use api::{TestBoard, TestCounts, TestReport};

    use super::{Tone, summary};

    fn report(success: bool, passed: u32, failed: u32) -> TestReport {
        TestReport {
            success,
            cancelled: false,
            seconds: 17.9,
            board: TestBoard {
                name: "mps2/an386".into(),
                runs: true,
                real: false,
                note: String::new(),
            },
            counts: TestCounts {
                passed,
                failed,
                ..TestCounts::default()
            },
            suites: Vec::new(),
            problem: String::new(),
            output: String::new(),
        }
    }

    #[core::prelude::v1::test]
    fn nothing_that_ran_is_no_success() {
        let (tone, headline, _) = summary(&report(true, 3, 0));
        assert!(tone == Tone::Good && headline == "3 tests passed");
        let (tone, headline, detail) = summary(&report(false, 2, 1));
        assert!(tone == Tone::Danger && headline == "1 test failed");
        assert!(detail.starts_with("2 passed."), "{detail}");
        let mut none = report(false, 0, 0);
        none.problem = "No test ran".into();
        let (tone, _, detail) = summary(&none);
        assert!(tone == Tone::Warning && detail == "No test ran");
    }
}
