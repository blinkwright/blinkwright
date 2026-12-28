//! Passes the questions of Git and SSH to the user. Nothing that is typed here
//! is kept: Git gives it to the password store that the user has set up.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Mutex, PoisonError, mpsc},
};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use git::ask::{Asker, Kind, Question};
use gpui_kit::{
    component::{
        ActiveTheme as _, WindowExt as _,
        input::{Input, InputState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{preferences::controls::muted, question::error_note, workbench::Workbench};

/// What the user has typed. The password goes with a name, so that there is
/// one dialog for both.
#[derive(Debug, PartialEq)]
pub struct Reply {
    text: String,
    password: Option<String>,
}

/// A question that waits for its answer. Dropping it means no.
#[derive(Clone)]
pub struct Asked {
    question: Question,
    /// SSH repeats a question after a wrong answer.
    again: bool,
    reply: mpsc::Sender<Reply>,
}

/// For one command of Git. The questions arrive at the other end.
pub fn asker() -> Option<(Asker, UnboundedReceiver<Asked>)> {
    let program = std::env::current_exe().ok()?;
    let (sender, questions) = unbounded();
    Some((Asker::new(&program, answers(sender)), questions))
}

/// What one command was asked before.
#[derive(Default)]
struct Before {
    /// The password of a server that Git asks for right after the name.
    password: Option<(String, String)>,
    text: Option<String>,
}

fn answers(sender: UnboundedSender<Asked>) -> impl Fn(Question) -> Option<String> {
    let before = Mutex::new(Before::default());
    move |question| {
        let server = question.address().map(|(server, _)| server);
        let (known, last) = {
            let mut before = before.lock().unwrap_or_else(PoisonError::into_inner);
            let last = before.text.replace(question.text.clone());
            (before.password.take(), last)
        };
        if question.kind == Kind::Secret
            && let Some((place, password)) = known
            && server.as_ref() == Some(&place)
        {
            return Some(password);
        }
        let (reply, answer) = mpsc::channel();
        let asked = Asked {
            again: server.is_none() && last.as_ref() == Some(&question.text),
            question,
            reply,
        };
        sender.unbounded_send(asked).ok()?;
        let reply = answer.recv().ok()?;
        let mut before = before.lock().unwrap_or_else(PoisonError::into_inner);
        before.password = server.zip(reply.password);
        Some(reply.text)
    }
}

/// The words of the dialog.
#[derive(Debug, PartialEq)]
struct Words {
    title: String,
    text: String,
    /// To compare letter by letter.
    facts: Option<String>,
    /// The labels of the fields.
    name: Option<&'static str>,
    secret: Option<&'static str>,
    button: &'static str,
}

impl Words {
    fn of(question: &Question) -> Self {
        let text = question.text.as_str();
        if question.kind == Kind::Confirm {
            return Self::of_server(text).unwrap_or_else(|| Self {
                title: "SSH has a question".into(),
                text: text.into(),
                facts: None,
                name: None,
                secret: None,
                button: "Yes",
            });
        }
        if let Some((server, name)) = question.address() {
            let host = server.split_once("://").map_or(&*server, |(_, host)| host);
            let mut text = match name {
                Some(name) if question.kind == Kind::Secret => format!("As {name}. "),
                _ => String::new(),
            };
            text.push_str("Most servers want an access token instead of your password.");
            if server.starts_with("http://") {
                text.push_str(" This connection is not encrypted: others can read what you type.");
            }
            return Self {
                title: format!("Sign in to {host}"),
                text,
                facts: None,
                name: (question.kind == Kind::Name).then_some("User name"),
                secret: Some("Password or token"),
                button: "Sign in",
            };
        }
        let key = text
            .strip_prefix("Enter passphrase for key '")
            .and_then(|rest| rest.split('\'').next());
        match key {
            Some(key) => Self {
                title: "Unlock your SSH key".into(),
                text: key.into(),
                facts: None,
                name: None,
                secret: Some("Passphrase"),
                button: "Unlock",
            },
            None => Self {
                title: "Sign in".into(),
                text: text.into(),
                facts: None,
                name: (question.kind == Kind::Name).then_some("User name"),
                secret: (question.kind == Kind::Secret).then_some("Answer"),
                button: "Sign in",
            },
        }
    }

    /// Only what helps to decide. A question that is not understood is shown
    /// as it is.
    fn of_server(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("The authenticity of host '")?;
        let host = rest.split([' ', '\'']).next()?;
        let fingerprint = text
            .split_whitespace()
            .map(|word| word.trim_end_matches('.'))
            .find(|word| word.starts_with("SHA256:"))?;
        let mut words = format!(
            "You connect to {host} for the first time. Compare its fingerprint with the one that \
             the owner of the server has published."
        );
        if text.contains("known by the following") {
            words.push_str(" This computer knows the same key from another address.");
        }
        Some(Self {
            title: "Trust this server?".into(),
            text: words,
            facts: Some(fingerprint.into()),
            name: None,
            secret: None,
            button: "Trust it",
        })
    }
}

impl Workbench {
    /// Shows a question of Git. It is closed again when the command ends.
    pub(crate) fn git_asked(&mut self, asked: &Asked, window: &mut Window, cx: &mut Context<Self>) {
        if asked.question.kind == Kind::Notice {
            window.push_notification(Notification::info(asked.question.text.clone()), cx);
            return;
        }
        let mut words = Words::of(&asked.question);
        if asked.again {
            words.text = format!(
                "SSH asks again. The last answer was probably wrong.\n{}",
                words.text
            );
        }
        let words = Rc::new(words);
        let name = words.name.map(|_| cx.new(|cx| InputState::new(window, cx)));
        let secret = words.secret.map(|_| {
            cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_masked(true, window, cx);
                input
            })
        });
        let reply = Rc::new(RefCell::new(Some(asked.reply.clone())));
        let needs_focus = Cell::new(true);
        let id = crate::pages::open_alert(window, cx, move |dialog, window, cx| {
            if needs_focus.replace(false)
                && let Some(input) = name.as_ref().or(secret.as_ref())
            {
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            let row = |label: &'static str, input: Input| {
                v_flex().gap_1().text_sm().child(label).child(input)
            };
            let theme = cx.theme();
            let facts = words.facts.clone().map(|facts| {
                div()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.muted)
                    .font_family(theme.mono_font_family.clone())
                    .text_xs()
                    .child(facts)
            });
            let fields = v_flex()
                .gap_3()
                .children(facts)
                .children(
                    words
                        .name
                        .zip(name.as_ref())
                        .map(|(label, input)| row(label, Input::new(input))),
                )
                .children(
                    words
                        .secret
                        .zip(secret.as_ref())
                        .map(|(label, input)| row(label, Input::new(input).mask_toggle())),
                )
                .when(secret.is_some(), |fields| {
                    fields.child(muted("Blinkwright does not store it.", cx))
                });
            let (name, secret) = (name.clone(), secret.clone());
            let (reply, closed) = (reply.clone(), reply.clone());
            dialog
                .confirm()
                .title(words.title.clone())
                .description(words.text.clone())
                .ok_text(words.button)
                .child(fields)
                .on_ok(move |_, window, cx| {
                    let read = |input: &Entity<InputState>| input.read(cx).value().to_string();
                    let typed_name = name.as_ref().map(read);
                    let typed_secret = secret.as_ref().map(read);
                    if typed_name
                        .as_ref()
                        .is_some_and(|name| name.trim().is_empty())
                    {
                        window.push_notification(error_note("Type your user name."), cx);
                        return false;
                    }
                    let answer = match (typed_name, typed_secret) {
                        (Some(name), password) => Reply {
                            text: name.trim().into(),
                            // Without one, Git asks for it alone.
                            password: password.filter(|password| !password.is_empty()),
                        },
                        (None, Some(text)) => Reply {
                            text,
                            password: None,
                        },
                        (None, None) => Reply {
                            text: "yes".into(),
                            password: None,
                        },
                    };
                    if let Some(reply) = reply.take() {
                        reply.send(answer).ok();
                    }
                    true
                })
                .on_close(move |_, _, _| drop(closed.take()))
        });
        self.git_question = Some(id);
    }

    /// The command that has asked does not wait any more.
    pub(crate) fn close_git_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.git_question.take() {
            window.close_dialog_by_id(id, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use futures_channel::mpsc::{UnboundedReceiver, unbounded};
    use git::ask::{Kind, Question};
    use gpui_kit::{TestAppContext, component::WindowExt as _};

    use super::{Asked, Words, answers};
    use crate::workbench::tests::{Project, open};

    fn words(kind: Kind, text: &str) -> Words {
        let text = text.into();
        Words::of(&Question { kind, text })
    }

    #[test]
    fn explains_what_is_asked() {
        let name = words(Kind::Name, "Username for 'https://example.com':");
        assert_eq!(name.title, "Sign in to example.com");
        assert!(name.name.is_some() && name.secret.is_some());
        assert!(!name.text.contains("not encrypted"));
        let secret = words(Kind::Secret, "Password for 'http://me@example.com':");
        assert!(secret.name.is_none() && secret.text.starts_with("As me."));
        assert!(secret.text.contains("not encrypted"));
        let key = words(Kind::Secret, "Enter passphrase for key '/home/me/.ssh/id':");
        assert_eq!(
            (&*key.title, &*key.text),
            ("Unlock your SSH key", "/home/me/.ssh/id")
        );
        // A text of the server itself is shown as it is.
        let other = words(Kind::Secret, "(me@example.com) Verification code:");
        assert_eq!(other.text, "(me@example.com) Verification code:");
        let server = words(
            Kind::Confirm,
            "The authenticity of host 'x' can't be established.\nED25519 key fingerprint is: \
             SHA256:abc\nAre you sure you want to continue connecting (yes/no/[fingerprint])?",
        );
        assert_eq!(server.title, "Trust this server?");
        assert!(
            server
                .text
                .starts_with("You connect to x for the first time.")
        );
        assert_eq!(
            (server.facts.as_deref(), server.secret),
            (Some("SHA256:abc"), None)
        );
        let strange = words(Kind::Confirm, "The authenticity of host 'x' is unknown.");
        assert_eq!(strange.text, "The authenticity of host 'x' is unknown.");
    }

    fn question(kind: Kind, text: &str) -> Question {
        let text = text.into();
        Question { kind, text }
    }

    fn next(questions: &mut UnboundedReceiver<Asked>) -> Asked {
        let begin = Instant::now();
        loop {
            if let Ok(asked) = questions.try_recv() {
                return asked;
            }
            assert!(
                begin.elapsed() < Duration::from_secs(5),
                "nothing was asked"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[gpui_kit::test]
    fn asks_once_for_name_and_password(cx: &mut TestAppContext) {
        let project = Project::new("sign-in");
        let (workbench, mut cx) = open(&project, cx);
        let (sender, mut questions) = unbounded();
        let git = thread::spawn(move || {
            let answer = answers(sender);
            let ask = |kind, text: &str| answer(question(kind, text));
            [
                ask(Kind::Name, "Username for 'https://example.com':"),
                ask(Kind::Secret, "Password for 'https://me@example.com':"),
                ask(Kind::Secret, "Enter passphrase for key '/id':"),
                ask(Kind::Secret, "Enter passphrase for key '/id':"),
                ask(Kind::Confirm, "The authenticity of host 'x' is unknown."),
            ]
        });
        // `None` closes the dialog.
        let answers: [Option<&[&str]>; 4] =
            [Some(&["me", "open"]), Some(&["wrong"]), None, Some(&[])];
        for (index, typed) in answers.into_iter().enumerate() {
            let asked = next(&mut questions);
            assert_eq!(asked.again, index == 2);
            cx.update(|window, cx| {
                workbench.update(cx, |w, cx| w.git_asked(&asked, window, cx));
            });
            drop(asked);
            cx.run_until_parked();
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            for (index, text) in typed.unwrap_or_default().iter().enumerate() {
                if index > 0 {
                    cx.simulate_keystrokes("tab");
                }
                cx.simulate_input(text);
            }
            cx.simulate_keystrokes(if typed.is_some() { "enter" } else { "escape" });
            cx.run_until_parked();
            assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        }
        let some = |text: &str| Some(text.to_owned());
        let expected = [some("me"), some("open"), some("wrong"), None, some("yes")];
        assert_eq!(git.join().unwrap(), expected);
    }
}
