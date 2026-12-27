//! Looks for mistakes with clang-tidy or Cppcheck, and lists them with the other problems.

use crate::busy::working;
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

use api::Problem;
use client::analysis::{Report, Rules};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
    },
    *,
};

use crate::workbench::{Lower, Mode, Workbench};

#[derive(Default)]
pub struct Analysis {
    /// Ends the one that runs.
    stop: Option<Arc<AtomicBool>>,
    summary: Option<SharedString>,
    problems: Vec<Problem>,
    /// Lines of files that changed later are no longer right.
    begin: Option<SystemTime>,
}

impl Analysis {
    pub fn is_running(&self) -> bool {
        self.stop.is_some()
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// Another folder is open.
    pub fn forget(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Release);
        }
        *self = Self::default();
    }

    /// Leaves out the files that changed since then.
    pub fn leave_out_changed(&mut self) {
        let Some(begin) = self.begin else {
            return;
        };
        let time = |path: &Path| fs::metadata(path).ok()?.modified().ok();
        self.problems
            .retain(|problem| time(&problem.file).is_some_and(|time| time <= begin));
    }

    fn show(&mut self, folder: &Path, report: &Report) {
        let mut summary = format!("{} · {}", report.summary(), report.tool);
        if report.skipped > 0 {
            summary += &format!(" · {} files of vendors left out", report.skipped);
        }
        for note in &report.notes {
            summary += &format!(" · {note}");
        }
        self.summary = Some(summary.into());
        let found = report.findings.iter().map(|finding| Problem {
            error: finding.error,
            file: folder.join(&finding.file),
            line: finding.line,
            column: finding.column,
            message: format!("{} [{}]", finding.message, finding.rules.join(", ")),
        });
        let unread = report.unread.iter().map(|unread| Problem {
            error: false,
            file: folder.join(&unread.file),
            line: 1,
            column: 1,
            message: format!("Not analyzed: {}", unread.why),
        });
        self.problems = found.chain(unread).collect();
    }
}

impl Workbench {
    /// MISRA C is only for those who need it, so nothing shows it otherwise.
    pub(crate) fn wants_misra(&self, cx: &App) -> bool {
        self.folder.is_some() && self.project.read(cx).get().analysis.wants_misra()
    }

    /// Checks all own files of the last build, or stops that.
    pub fn analyze(&mut self, rules: Rules, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(stop) = &self.analysis.stop {
            stop.store(true, Ordering::Release);
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if !self.save_all(window, cx) {
            return;
        }
        let stop = Arc::<AtomicBool>::default();
        self.analysis = Analysis {
            stop: Some(stop.clone()),
            begin: Some(SystemTime::now()),
            ..Analysis::default()
        };
        let (root, flag) = (folder.clone(), stop.clone());
        let work = cx.background_executor().spawn(async move {
            client::analysis::run(&root, &[], rules, &|| flag.load(Ordering::Acquire))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                // Another folder can be open, with an analysis of its own.
                let is_mine = this.analysis.stop.as_ref();
                if !is_mine.is_some_and(|mine| Arc::ptr_eq(mine, &stop)) {
                    return;
                }
                this.analysis.stop = None;
                match result {
                    Ok(report) => {
                        this.analysis.show(&folder, &report);
                        this.lower = Lower::Problems;
                        this.set_mode(Mode::Edit, cx);
                    }
                    Err(_) if stop.load(Ordering::Acquire) => {}
                    Err(why) => window.push_notification(Notification::error(why), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Those of the last build, then those of the analysis.
    pub fn found_problems(&self, cx: &App) -> Vec<Problem> {
        let build = self.session.read(cx).last_build();
        let build = build.into_iter().flat_map(|report| &report.problems);
        build.chain(self.analysis.problems()).cloned().collect()
    }

    /// Above the list of problems.
    pub(crate) fn analysis_line(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = self.analysis.is_running();
        let text: SharedString = match &self.analysis.summary {
            _ if is_running => "Analyzing the source".into(),
            Some(summary) => summary.clone(),
            None => "The analysis finds mistakes that the compiler does not report.".into(),
        };
        let has_folder = self.folder.is_some();
        let button = |name: &'static str, label: &'static str, rules: Rules| {
            Button::new(name)
                .xsmall()
                .ghost()
                .icon(match is_running {
                    true => IconName::Square,
                    false => IconName::Search,
                })
                .label(label)
                .disabled(!has_folder)
                .on_click(cx.listener(move |this, _, window, cx| this.analyze(rules, window, cx)))
        };
        let buttons = match is_running {
            true => vec![button("analyze", "Stop", Rules::Mistakes)],
            false => vec![button("analyze", "Analyze", Rules::Mistakes)],
        };
        let misra = self.wants_misra(cx).then(|| {
            let check = button("misra", "MISRA C", Rules::Misra)
                .tooltip("Checks the rules of MISRA C that Cppcheck knows");
            let choose = Button::new("misra-rules")
                .xsmall()
                .ghost()
                .icon(IconName::Settings2)
                .tooltip("Choose the rules of MISRA C")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.choose_misra_rules(window, cx);
                }));
            (!is_running).then_some(check).into_iter().chain([choose])
        });
        h_flex()
            .flex_none()
            .px_4()
            .gap_3()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(match is_running {
                true => working(text).flex_1(),
                false => div().flex_1().truncate().child(text),
            })
            .children(buttons)
            .children(misra.into_iter().flatten())
    }
}
