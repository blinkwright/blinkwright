//! What AI assistants need to work with Blinkwright: a skill that explains it,
//! a command that they find, and the line that connects them.

use std::path::{Path, PathBuf};

use ::assistants::{
    path,
    skill::{Place, Skill, State},
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{
    change,
    controls::{choice, heading, muted, row},
    get,
};
use settings::Assistant;

use crate::{
    pages::{Act, details_button, shows_details},
    question::{Tone, note},
};

/// In the order of the alphabet.
const ASSISTANTS: [(Assistant, &str); 5] = [
    (Assistant::ClaudeCode, "Claude Code"),
    (Assistant::Codex, "Codex"),
    (Assistant::Cursor, "Cursor"),
    (Assistant::VsCode, "VS Code"),
    (Assistant::Other, "Other"),
];

/// The names of the levels, and what each adds in words of the user.
const LEVELS: [(&str, &str, &str); 3] = [
    (
        "Look",
        "observe",
        "It only reads. You start debugging in the window.",
    ),
    (
        "Debug",
        "control",
        "It also builds, halts and starts the program.",
    ),
    (
        "Change",
        "modify",
        "It also writes files and the chip. You are asked before it erases.",
    ),
];

pub struct AssistantsView {
    /// The open project.
    folder: Option<PathBuf>,
    places: Vec<Place>,
    command: path::State,
    level: usize,
    is_busy: bool,
    problem: Option<String>,
}

impl AssistantsView {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            places: places(),
            command: path::state(),
            level: 0,
            is_busy: false,
            problem: None,
        }
    }

    fn install(&mut self, replace: bool, cx: &mut Context<Self>) {
        let result = Skill::of_the_user()
            .ok_or_else(|| "This user has no home folder.".to_owned())
            .and_then(|skill| {
                let result = skill.install(replace);
                result.map_err(|error| storage::explain(&error))
            });
        self.problem = result.err();
        self.places = places();
        cx.notify();
    }

    /// macOS can ask for a password, which takes as long as the user needs.
    fn add_command(&mut self, cx: &mut Context<Self>) {
        self.is_busy = true;
        self.problem = None;
        cx.notify();
        let adding = cx.background_spawn(async { path::add() });
        cx.spawn(async move |this, cx| {
            let result = adding.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                this.problem = result.err().map(|why| crate::debug::sentence(&why));
                this.command = path::state();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn skill(&self, cx: &mut Context<Self>) -> Div {
        let is = |state| self.places.iter().any(|place| place.state == state);
        let (tone, headline, about, button) = if is(State::Missing) || is(State::Old) {
            (
                Tone::Info,
                "Your assistants do not know Blinkwright yet",
                "The skill, a small text file, explains it to them. It also tells what only you \
                 decide.",
                Some(("Install the skill", false)),
            )
        } else if is(State::Changed) {
            (
                Tone::Warning,
                "Somebody has changed the skill",
                "Blinkwright leaves it as it is. To replace it loses these changes.",
                Some(("Replace it", true)),
            )
        } else {
            (
                Tone::Good,
                "Your assistants know Blinkwright",
                "They read the skill when they start. Blinkwright keeps it up to date.",
                None,
            )
        };
        let button = button.map(|(label, replace)| {
            let button = Button::new("install-skill")
                .debug_selector(|| "install-skill".into())
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.install(replace, cx)));
            match replace {
                true => button.danger(),
                false => button.primary().icon(Act::Install.icon()),
            }
        });
        let is_shown = shows_details(cx);
        let files = self.places.iter().filter(|_| is_shown).map(|place| {
            let file = short(&place.file);
            muted(format!("{} for {}", file.display(), place.readers), cx)
        });
        v_flex()
            .gap_2()
            .child(note(tone, headline, about, cx))
            .child(h_flex().gap_2().children(button).child(details_button(cx)))
            .children(files)
    }

    fn terminal(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (about, label) = match &self.command {
            path::State::Here(_) => ("Every terminal finds it, and so does an assistant.", None),
            path::State::Other(_) => (
                "Terminals find another copy of Blinkwright.",
                Some("Use this one"),
            ),
            path::State::Missing => (
                "Terminals do not find it yet. macOS may ask for your password.",
                Some("Add the command"),
            ),
        };
        // The packages of the other systems do it.
        if !cfg!(target_os = "macos") {
            return None;
        }
        let control = match label {
            Some(label) => Button::new("add-command")
                .debug_selector(|| "add-command".into())
                .small()
                .label(label)
                .disabled(self.is_busy)
                .on_click(cx.listener(|this, _, _, cx| this.add_command(cx)))
                .into_any_element(),
            None => ready(cx).into_any_element(),
        };
        Some(row(
            "The command blinkwright in terminals",
            Some(about),
            control,
            cx,
        ))
    }

    fn connection(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity();
        let (_, level, about) = LEVELS[self.level];
        let assistant = get(cx).assistant;
        let chosen = ASSISTANTS.iter().position(|(one, _)| *one == assistant);
        let programs = choice(
            "assistant-program",
            ASSISTANTS.map(|(_, name)| name),
            chosen.unwrap_or(0),
            |index, window, cx| change(window, cx, |s| s.assistant = ASSISTANTS[index].0),
        );
        let levels = choice(
            "assistant-level",
            LEVELS.map(|(name, ..)| name),
            self.level,
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.level = index;
                    cx.notify();
                });
            },
        );
        let (title, about_it) = match self.folder {
            Some(_) => (
                "Connect one to this project",
                "Through MCP, which lets assistants use other programs.",
            ),
            None => (
                "Connect one to a project",
                "No project is open. In an empty folder, an assistant needs Change to create one.",
            ),
        };
        let part = v_flex()
            .child(
                h_flex().justify_between().child(heading(title, cx)).child(
                    Button::new("connection-help")
                        .small()
                        .ghost()
                        .icon(Act::Website.icon())
                        .label("How to connect it")
                        .on_click(move |_, _, cx| cx.open_url(&help(assistant))),
                ),
            )
            .child(muted(about_it, cx))
            .child(row("Your assistant", None, programs, cx))
            .child(row("What it may do", Some(about), levels, cx));
        let program = match &self.command {
            path::State::Here(_) => "blinkwright".into(),
            _ => path::program().unwrap_or_else(|| "blinkwright".into()),
        };
        let theme = cx.theme();
        let (what_to_do, text) = connects(assistant, &program, self.folder.as_deref(), level);
        let copied = text.clone();
        // The button stands above the text, which can be longer than the page.
        part.child(
            h_flex()
                .pt_1()
                .gap_4()
                .justify_between()
                .child(div().min_w_0().text_sm().child(what_to_do))
                .child(
                    Button::new("copy-connection")
                        .small()
                        .label("Copy")
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            window.push_notification(Notification::success("Copied."), cx);
                        }),
                ),
        )
        .child(
            div()
                .mt_2()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .bg(theme.muted)
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .child(text),
        )
    }
}

impl Render for AssistantsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone();
        v_flex()
            .gap_3()
            .child(self.skill(cx))
            .children(problem.map(|why| note(Tone::Danger, "That did not work", why, cx)))
            .children(self.terminal(cx))
            .when(self.is_busy, |page| {
                page.child(crate::busy::working("Adding the command").text_sm())
            })
            .child(self.connection(cx))
    }
}

fn ready(cx: &App) -> Div {
    h_flex()
        .gap_1()
        .text_sm()
        .text_color(cx.theme().success)
        .child(gpui_kit::component::Icon::new(gpui_kit::component::IconName::CircleCheck).small())
        .child("Ready")
}

fn places() -> Vec<Place> {
    Skill::of_the_user().map_or_else(Vec::new, |skill| skill.places())
}

/// As everybody writes it who uses a terminal.
fn short(file: &Path) -> PathBuf {
    let home = std::env::home_dir();
    let inside = home.and_then(|home| Some(file.strip_prefix(home).ok()?.to_owned()));
    inside.map_or_else(|| file.to_owned(), |inside| Path::new("~").join(inside))
}

/// What the user does with the text, and the text itself. Without a folder, it
/// fits every project: whoever begins with an empty folder has none to open.
fn connects(
    assistant: Assistant,
    program: &Path,
    folder: Option<&Path>,
    level: &str,
) -> (&'static str, String) {
    let command = |start: &str| {
        let folder = folder.map_or_else(|| "\"$PWD\"".into(), quoted);
        let program = quoted(program);
        format!("{start} mcp add blinkwright -- {program} -C {folder} mcp --allow {level}")
    };
    let file = |servers: &str, kind: &str| {
        let program = serde_json::json!(program);
        let any = match assistant {
            Assistant::Other => "/path/to/your/project",
            _ => "${workspaceFolder}",
        };
        let folder = folder.unwrap_or(Path::new(any));
        let arguments = serde_json::json!(["-C", folder, "mcp", "--allow", level]);
        format!(
            "{{\n  \"{servers}\": {{\n    \"blinkwright\": {{\n{kind}      \"command\": {program},\n      \
             \"args\": {arguments}\n    }}\n  }}\n}}"
        )
    };
    match assistant {
        // It keeps the connection only for the folder where the command runs.
        Assistant::ClaudeCode => (
            "Run this once in a terminal, in the folder where you start Claude Code:",
            command("claude"),
        ),
        Assistant::Codex => (
            "Run this once in a terminal, in the folder of the project:",
            command("codex"),
        ),
        Assistant::Cursor => (
            "Put this into .cursor/mcp.json in the project:",
            file("mcpServers", ""),
        ),
        Assistant::VsCode => (
            "Put this into .vscode/mcp.json in the project:",
            file("servers", "      \"type\": \"stdio\",\n"),
        ),
        Assistant::Other => (
            "Put this into the MCP settings of your assistant. Most of them take this form:",
            file("mcpServers", ""),
        ),
    }
}

/// The page of our website that tells more, where it speaks of this one.
fn help(assistant: Assistant) -> String {
    let place = match assistant {
        Assistant::ClaudeCode => "claude",
        Assistant::Codex => "codex",
        Assistant::Cursor => "cursor",
        Assistant::VsCode => "vscode",
        Assistant::Other => "other",
    };
    format!("https://www.blinkwright.com/docs/ai/#{place}")
}

/// For the shell of this system, whatever is in the path.
fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    let is_plain = |letter: char| letter.is_alphanumeric() || "/._-+:\\".contains(letter);
    match text.chars().all(is_plain) {
        // A backslash is an ordinary letter only on Windows.
        true if cfg!(windows) || !text.contains('\\') => text,
        _ if cfg!(windows) => format!("\"{text}\""),
        _ => format!("'{}'", text.replace('\'', "'\\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::{ASSISTANTS, Assistant, Path, connects};

    #[cfg(unix)]
    #[test]
    fn the_command_survives_any_folder() {
        let folder = Path::new("/work/it's a $HOME");
        let command = |assistant| connects(assistant, Path::new("/a/b"), Some(folder), "control").1;
        assert_eq!(
            command(Assistant::ClaudeCode),
            "claude mcp add blinkwright -- /a/b -C '/work/it'\\''s a $HOME' mcp --allow control"
        );
        assert!(command(Assistant::Codex).starts_with("codex mcp add blinkwright -- /a/b -C '"));
    }

    #[test]
    fn each_file_has_the_form_that_its_program_reads() {
        let folder = Path::new("/a \"b\"");
        for (assistant, servers) in [
            (Assistant::Cursor, "mcpServers"),
            (Assistant::VsCode, "servers"),
            (Assistant::Other, "mcpServers"),
        ] {
            let (_, text) = connects(assistant, Path::new("blinkwright"), Some(folder), "modify");
            let file: serde_json::Value = serde_json::from_str(&text).unwrap();
            let server = &file[servers]["blinkwright"];
            assert_eq!(server["command"], "blinkwright", "{text}");
            let arguments = serde_json::json!(["-C", folder, "mcp", "--allow", "modify"]);
            assert_eq!(server["args"], arguments, "{text}");
            assert_eq!(server["type"] == "stdio", assistant == Assistant::VsCode);
        }
    }

    /// Who begins with an empty folder saw nothing here.
    #[test]
    fn connects_without_an_open_project() {
        let text = |assistant| connects(assistant, Path::new("blinkwright"), None, "modify").1;
        for (assistant, name) in [
            (Assistant::ClaudeCode, "claude"),
            (Assistant::Codex, "codex"),
        ] {
            assert_eq!(
                text(assistant),
                format!("{name} mcp add blinkwright -- blinkwright -C \"$PWD\" mcp --allow modify")
            );
        }
        // Both programs put the folder of the project in its place.
        for assistant in [Assistant::Cursor, Assistant::VsCode] {
            assert!(text(assistant).contains("[\"-C\",\"${workspaceFolder}\","));
        }
        assert!(text(Assistant::Other).contains("/path/to/your/project"));
    }

    #[test]
    fn no_assistant_is_preferred() {
        let names = ASSISTANTS.map(|(_, name)| name);
        let (others, last) = (&names[..names.len() - 1], names[names.len() - 1]);
        assert!(others.is_sorted() && last == "Other", "{names:?}");
    }
}
