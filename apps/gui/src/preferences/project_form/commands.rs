//! What runs before and after a build, one command in each line. Nothing here
//! starts a program, and nothing runs before the user has allowed it: what is
//! stored is only what stood in the window at that moment.

use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use settings::{
    command_line::{join, split},
    hooks::{FailurePolicy, Hooks, Program, Stage},
};

use crate::{
    pages::Act,
    preferences::controls::{muted, text_field},
    project_file::ProjectFile,
    question::{Tone, note, notice},
};

const NAMES: [&str; 2] = ["Before build", "After successful build"];
const HINTS: [&str; 2] = [
    "Runs before every build, from top to bottom, like python3 generate.py.",
    "Runs only when the build has no errors, from top to bottom.",
];

/// A command as it is typed, and what is stored with it.
struct Line {
    id: usize,
    input: Entity<InputState>,
    /// As it was read. A changed line keeps its folder and its limits.
    program: Program,
}

pub(crate) struct Commands {
    project: Entity<ProjectFile>,
    /// `None` without a folder, or if it is not there.
    root: Option<PathBuf>,
    saved: Hooks,
    lines: [Vec<Line>; 2],
    /// The same as JSON, for those who want to set all of it.
    text: Option<[Entity<InputState>; 2]>,
    problem: Option<String>,
    was_saved: bool,
    next_id: usize,
}

impl Commands {
    pub fn new(project: Entity<ProjectFile>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let folder = project.read(cx).folder();
        let root = folder.and_then(|folder| dunce::canonicalize(folder).ok());
        let mut this = Self {
            project,
            root,
            saved: Hooks::default(),
            lines: [Vec::new(), Vec::new()],
            text: None,
            problem: None,
            was_saved: false,
            next_id: 0,
        };
        match this.root.as_deref().map(Hooks::load) {
            Some(Ok(hooks)) => this.saved = hooks,
            Some(Err(error)) => this.problem = Some(storage::explain(&error)),
            None => {}
        }
        this.show(&this.saved.clone(), window, cx);
        this
    }

    fn show(&mut self, hooks: &Hooks, window: &mut Window, cx: &mut Context<Self>) {
        self.lines = [&hooks.before, &hooks.after].map(|stage| {
            let programs = stage.programs().into_iter();
            programs.map(|one| self.line(one, window, cx)).collect()
        });
        cx.notify();
    }

    fn line(&mut self, program: Program, window: &mut Window, cx: &mut Context<Self>) -> Line {
        self.next_id += 1;
        let input = self.input(join(&program.args), "python3 generate.py", window, cx);
        Line {
            id: self.next_id,
            input,
            program,
        }
    }

    fn input(
        &self,
        text: String,
        example: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(example)
                .default_value(text)
        });
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.changed(cx);
            }
        })
        .detach();
        input
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.was_saved = false;
        cx.notify();
    }

    pub(crate) fn add(&mut self, stage: usize, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.line(Program::new(Vec::new()), window, cx);
        line.input.read(cx).focus_handle(cx).focus(window, cx);
        self.lines[stage].push(line);
        self.changed(cx);
    }

    fn remove(&mut self, stage: usize, id: usize, cx: &mut Context<Self>) {
        self.lines[stage].retain(|line| line.id != id);
        self.changed(cx);
    }

    fn move_up(&mut self, stage: usize, index: usize, cx: &mut Context<Self>) {
        self.lines[stage].swap(index - 1, index);
        self.changed(cx);
    }

    /// What the window says now. Lines without text do not count.
    fn draft(&self, cx: &App) -> Result<Hooks, String> {
        if let Some(text) = &self.text {
            let [before, after] = text.each_ref().map(|one| one.read(cx).value());
            let read = |text: &str, name| {
                let stage = Hooks::parse(text);
                stage
                    .map(|stage| Stage::from_programs(stage.programs()))
                    .map_err(|why| format!("{name}: {}", Self::plain(why)))
            };
            return Ok(Hooks {
                before: read(&before, NAMES[0])?,
                after: read(&after, NAMES[1])?,
            });
        }
        let stage = |place: usize| -> Result<Stage, String> {
            let mut programs = Vec::new();
            for line in &self.lines[place] {
                let text = line.input.read(cx).value();
                programs.extend(edited(&line.program, &text, self.root.as_deref())?);
            }
            Ok(Stage::from_programs(programs))
        };
        Ok(Hooks {
            before: stage(0)?,
            after: stage(1)?,
        })
    }

    fn plain(why: String) -> String {
        // The words of the command line, which names the fields too.
        match why.starts_with("Use a JSON") {
            true => "This is not complete JSON. Check the brackets, quotes and commas.".into(),
            false => why,
        }
    }

    fn differs(&self, cx: &App) -> bool {
        if self.text.is_some() {
            let same = |a: &Stage, b: &Stage| a.programs() == b.programs();
            return !self.draft(cx).is_ok_and(|draft| {
                same(&draft.before, &self.saved.before) && same(&draft.after, &self.saved.after)
            });
        }
        let saved = [&self.saved.before, &self.saved.after];
        let saved = saved.map(|stage| stage.programs());
        let mut all = self.lines.iter().zip(&saved);
        all.any(|(lines, programs)| {
            let shown = lines.iter().map(|line| (line.input.read(cx).value(), line));
            let shown: Vec<_> = shown.filter(|(text, _)| !text.trim().is_empty()).collect();
            shown.len() != programs.len()
                || shown.iter().zip(programs).any(|((text, line), program)| {
                    line.program != *program || **text != *join(&program.args)
                })
        })
    }

    /// Only this button stores what builds may run, and only on this computer.
    pub(crate) fn allow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.store(cx) {
            Ok(hooks) => {
                self.saved = hooks.clone();
                self.problem = None;
                self.was_saved = true;
                match &self.text {
                    Some(_) => self.show_text(window, cx),
                    // Also shows which program a short name means.
                    None => self.show(&hooks, window, cx),
                }
            }
            Err(why) => self.problem = Some(why),
        }
        cx.notify();
    }

    fn store(&self, cx: &App) -> Result<Hooks, String> {
        let root = self.root.as_ref().ok_or("Open a project folder first.")?;
        let now = self.project.read(cx).folder();
        if now
            .and_then(|folder| dunce::canonicalize(folder).ok())
            .as_ref()
            != Some(root)
        {
            return Err(
                "Another project is open now. Close these settings and open them again.".into(),
            );
        }
        let hooks = self.draft(cx)?;
        hooks.save(root).map_err(|error| storage::explain(&error))?;
        Ok(hooks)
    }

    fn show_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hooks = match self.draft(cx) {
            Ok(hooks) => hooks,
            Err(why) => {
                self.problem = Some(why);
                return cx.notify();
            }
        };
        let text = [&hooks.before, &hooks.after].map(|stage| match stage.is_empty() {
            true => String::new(),
            // Always with the fields that can be set.
            false => serde_json::to_string(&stage.programs()).unwrap_or_default(),
        });
        self.text = Some(text.map(|text| self.input(text, "Nothing runs", window, cx)));
        self.problem = None;
        cx.notify();
    }

    fn show_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.draft(cx) {
            Ok(hooks) => {
                self.text = None;
                self.problem = None;
                self.show(&hooks, window, cx);
            }
            Err(why) => self.problem = Some(why),
        }
        cx.notify();
    }

    fn row(&self, stage: usize, index: usize, line: &Line, cx: &mut Context<Self>) -> Div {
        let id = line.id;
        let up = (index > 0).then(|| {
            Button::new(("command-up", id))
                .ghost()
                .small()
                .icon(IconName::ArrowUp)
                .tooltip("Run it earlier")
                .on_click(cx.listener(move |this, _, _, cx| this.move_up(stage, index, cx)))
        });
        let remove = Button::new(("command-remove", id))
            .debug_selector(move || format!("command-remove-{stage}-{index}"))
            .ghost()
            .small()
            .icon(Act::Remove.icon())
            .label("Remove")
            .on_click(cx.listener(move |this, _, _, cx| this.remove(stage, id, cx)));
        let field = Input::new(&line.input).small();
        let field = field.font_family(cx.theme().mono_font_family.clone());
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(field))
                    .children(up)
                    .child(remove),
            )
            .children(extras(&line.program).map(|words| muted(words, cx).px_2()))
    }

    fn list(&self, stage: usize, cx: &mut Context<Self>) -> Div {
        let rows = self.lines[stage].iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(index, line)| self.row(stage, index, line, cx))
            .collect();
        let add = Button::new(("command-add", stage))
            .debug_selector(move || format!("command-add-{stage}"))
            .small()
            .icon(Act::Add.icon())
            .label("Add a command")
            .on_click(cx.listener(move |this, _, window, cx| this.add(stage, window, cx)));
        v_flex()
            .py_2()
            .gap_2()
            .text_sm()
            .child(
                v_flex()
                    .gap_1()
                    .child(NAMES[stage])
                    .child(muted(HINTS[stage], cx)),
            )
            .children(rows)
            .child(h_flex().child(add))
    }

    /// Whether builds may run this, with the one next step.
    fn state(&self, cx: &mut Context<Self>) -> Div {
        let differs = self.root.is_some() && self.differs(cx);
        let is_empty = self.saved.before.is_empty() && self.saved.after.is_empty();
        let text = match () {
            () if differs => None,
            () if self.was_saved && is_empty => Some("Saved. Builds run no commands of yours."),
            () if self.was_saved => Some("Saved on this computer. They run with the next build."),
            () if !is_empty => Some("Allowed on this computer."),
            () => None,
        };
        v_flex()
            .gap_2()
            .py_1()
            .children(
                self.problem
                    .clone()
                    .map(|why| notice(Tone::Danger, why, cx)),
            )
            .when(differs, |view| {
                let allow = Button::new("save-hooks")
                    .debug_selector(|| "save-hooks".into())
                    .primary()
                    .small()
                    .label("Allow these commands")
                    .on_click(cx.listener(|this, _, window, cx| this.allow(window, cx)));
                view.child(note(
                    Tone::Warning,
                    "Your changes are not in use yet",
                    "Allow only commands that you know. They can do everything that you can.",
                    cx,
                ))
                .child(h_flex().child(allow))
            })
            .children(text.map(|text| muted(text, cx)))
    }

    fn switch(&self, cx: &mut Context<Self>) -> Div {
        let is_text = self.text.is_some();
        let label = match is_text {
            true => "Back to the list",
            false => "Edit as text",
        };
        let about = match is_text {
            true => "args, and if needed cwd, timeout_seconds, on_failure: stop or continue-stage",
            false => "For a folder, a time limit, or to go on after a failure",
        };
        let button = Button::new("commands-as-text")
            .debug_selector(|| "commands-as-text".into())
            .ghost()
            .small()
            .label(label)
            .on_click(cx.listener(move |this, _, window, cx| match is_text {
                true => this.show_lines(window, cx),
                false => this.show_text(window, cx),
            }));
        h_flex().gap_2().child(button).child(muted(about, cx))
    }
}

impl Render for Commands {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let parts = match &self.text {
            Some([before, after]) => [
                text_field(NAMES[0], "A list of programs as JSON.", before, cx),
                text_field(NAMES[1], "A list of programs as JSON.", after, cx),
            ],
            None => [self.list(0, cx), self.list(1, cx)],
        };
        v_flex()
            .children(parts)
            .child(self.state(cx))
            .child(self.switch(cx))
    }
}

/// The program of a line after it was edited, with its folder and its limits.
/// `None` if nothing is left of it.
fn edited(old: &Program, text: &str, root: Option<&Path>) -> Result<Option<Program>, String> {
    if text == join(&old.args) {
        return Ok((!old.args.is_empty()).then(|| old.clone()));
    }
    let mut args = split(text).map_err(|why| format!("{}: {why}", text.trim()))?;
    let Some(name) = args.first_mut() else {
        return Ok(None);
    };
    *name = whole_path(name, root)?;
    Ok(Some(Program {
        args,
        ..old.clone()
    }))
}

/// A build runs exactly the program that was allowed, so a short name becomes
/// the path of what it means now.
fn whole_path(name: &str, root: Option<&Path>) -> Result<String, String> {
    let path = Path::new(name);
    let is_short = path.components().count() == 1 && !name.starts_with('.');
    let found = match is_short {
        true => tools::by_name(name),
        // A link stays one: the Python of an environment is found through it.
        false if path.is_absolute() => Some(path.to_owned()),
        false => root.and_then(|root| std::path::absolute(root.join(path)).ok()),
    };
    let found = found.filter(|path| path.is_file());
    let found = found.ok_or_else(|| match is_short {
        true => format!(
            "The program {name} was not found on this computer. Install it, or write its whole \
             path."
        ),
        false => format!("There is no program {name}. Check its path."),
    })?;
    Ok(found.display().to_string())
}

/// What a line has beside its command, in words.
fn extras(program: &Program) -> Option<String> {
    let usual = Program::new(Vec::new());
    let folder = program.cwd.as_ref();
    let folder = folder.map(|folder| format!("Runs in {}", folder.display()));
    let limit = (program.timeout_seconds != usual.timeout_seconds)
        .then(|| format!("Stops after {} s", program.timeout_seconds));
    let goes_on = (program.on_failure == FailurePolicy::ContinueStage)
        .then(|| "The next command runs also if this one fails".to_owned());
    let words: Vec<_> = [folder, limit, goes_on].into_iter().flatten().collect();
    (!words.is_empty()).then(|| words.join(" · "))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use settings::{
        command_line::join,
        hooks::{FailurePolicy, Program},
    };

    use super::{edited, extras};

    fn program() -> (PathBuf, String) {
        let path = std::env::current_exe().unwrap();
        let line = join(&[path.display().to_string()]);
        (path, line)
    }

    #[test]
    fn an_edited_command_keeps_its_folder_and_limits() {
        let (path, line) = program();
        let old = Program {
            args: vec![path.display().to_string(), "old".into()],
            cwd: Some("generated".into()),
            timeout_seconds: 5,
            on_failure: FailurePolicy::ContinueStage,
        };
        let new = edited(&old, &format!("{line} \"new one\""), None);
        let new = new.unwrap().unwrap();
        assert_eq!(new.args.last().unwrap(), "new one");
        assert_eq!(new.cwd, old.cwd);
        assert_eq!((new.timeout_seconds, new.on_failure), (5, old.on_failure));
        let words = extras(&new).unwrap();
        assert!(words.contains("generated") && words.contains("5 s") && words.contains("fails"));
        assert_eq!(
            edited(&old, &join(&old.args), None).unwrap(),
            Some(old.clone())
        );
        assert_eq!(edited(&old, "  ", None).unwrap(), None);
        assert_eq!(extras(&Program::new(Vec::new())), None);
    }

    #[test]
    fn a_short_name_becomes_the_program_that_it_means() {
        let new = Program::new(Vec::new());
        let missing = edited(&new, "no-such-program-here x", None).unwrap_err();
        assert!(missing.contains("no-such-program-here") && missing.contains("Install"));
        let (path, _) = program();
        let folder = path.parent().unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let near = edited(&new, &format!("./{name} a"), Some(folder)).unwrap();
        assert_eq!(near.unwrap().args, [path.display().to_string(), "a".into()]);
        let git = edited(&new, "git status", None).unwrap().unwrap();
        assert!(std::path::Path::new(&git.args[0]).is_absolute());
        assert!(edited(&new, "git status && git log", None).is_err());
    }
}
