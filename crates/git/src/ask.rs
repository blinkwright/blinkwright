//! Lets Git and SSH ask the user for a password.
//!
//! Both start a program with the question as its argument, and read the answer
//! from it. This program is Blinkwright itself, see [`answer`]. It passes the
//! question on to the Blinkwright that has started Git, over a connection
//! inside this computer. Only a program that knows a secret from the
//! environment of Git can ask. Answers are never written to a file.

use std::{
    fmt,
    io::{self, Read, Write as _},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::Result;

const PLACE: &str = "BLINKWRIGHT_ASK";
/// A connection that says nothing must not keep the others waiting.
const PATIENCE: Duration = Duration::from_secs(5);
const LONGEST: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A user name.
    Name,
    /// A password, a passphrase or a code.
    Secret,
    /// Such as whether to trust a server that is not known yet. The answer is
    /// `yes`.
    Confirm,
    /// Only tells something, such as to touch a security key.
    Notice,
}

/// What Git or SSH wants to know, in its own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub kind: Kind,
    pub text: String,
}

impl Question {
    fn new(text: &str, hint: &str) -> Self {
        let kind = if hint == "none" {
            Kind::Notice
        } else if text.starts_with("Username for ") {
            Kind::Name
        } else if hint == "confirm"
            || text.starts_with("The authenticity of host ")
            || text.starts_with("Please type 'yes'")
        {
            Kind::Confirm
        } else {
            Kind::Secret
        };
        let text = text.trim().to_owned();
        Self { kind, text }
    }

    /// `https://example.com` of `Password for 'https://me@example.com': `, and
    /// the name `me` as it is in the address.
    pub fn address(&self) -> Option<(String, Option<String>)> {
        let rest = self
            .text
            .strip_prefix("Username for '")
            .or_else(|| self.text.strip_prefix("Password for '"))?;
        let (address, _) = rest.rsplit_once('\'')?;
        let (scheme, rest) = address.split_once("://")?;
        Some(match rest.rsplit_once('@') {
            Some((name, host)) => (format!("{scheme}://{host}"), Some(name.to_owned())),
            None => (address.to_owned(), None),
        })
    }
}

type Answer = dyn Fn(Question) -> Option<String> + Send + Sync;

/// Answers the questions of Git, on a thread of its own. `None` means that the
/// user does not want to answer.
#[derive(Clone)]
pub struct Asker {
    program: PathBuf,
    answer: Arc<Answer>,
}

impl fmt::Debug for Asker {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Asker").finish_non_exhaustive()
    }
}

impl Asker {
    /// `program` has to call [`answer`] first when it starts.
    pub fn new(
        program: &Path,
        answer: impl Fn(Question) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            program: program.to_owned(),
            answer: Arc::new(answer),
        }
    }

    /// Accepts questions of this command until the result is dropped.
    pub(crate) fn listen(&self, command: &mut Command) -> Result<Listening> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|error| io::Error::other(error.to_string()))?;
        let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
        command.env(PLACE, format!("{}:{secret}", address.port()));
        let is_set = |name| std::env::var_os(name).is_some();
        // Git uses it too, after `GIT_ASKPASS` and `core.askPass` of the user.
        if !is_set("SSH_ASKPASS") {
            command.env("SSH_ASKPASS", &self.program);
        }
        if !is_set("SSH_ASKPASS_REQUIRE") {
            // Otherwise it asks in the terminal that started Blinkwright.
            command.env("SSH_ASKPASS_REQUIRE", "force");
        }
        if cfg!(unix) && !is_set("DISPLAY") {
            // Versions before 8.4 want one, and do not look at it.
            command.env("DISPLAY", ":0");
        }
        let state = Arc::new(State::default());
        let (seen, answer) = (state.clone(), self.answer.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                if seen.ended.load(Ordering::Acquire) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                if serve(stream, &secret, &*answer).is_ok_and(|answered| !answered) {
                    seen.refused.store(true, Ordering::Release);
                }
            }
        });
        Ok(Listening { address, state })
    }
}

#[derive(Default)]
struct State {
    ended: AtomicBool,
    refused: AtomicBool,
}

pub(crate) struct Listening {
    address: SocketAddr,
    state: Arc<State>,
}

impl Listening {
    /// The user did not want to answer.
    pub(crate) fn refused(&self) -> bool {
        self.state.refused.load(Ordering::Acquire)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.state.ended.store(true, Ordering::Release);
        // Wakes the thread up. If it waits for the user, it ends after that.
        TcpStream::connect_timeout(&self.address, PATIENCE).ok();
    }
}

/// Whether the user has answered. Fails for a stranger.
fn serve(mut stream: TcpStream, secret: &str, answer: &Answer) -> io::Result<bool> {
    stream.set_read_timeout(Some(PATIENCE))?;
    let mut text = Vec::new();
    Read::by_ref(&mut stream)
        .take(LONGEST)
        .read_to_end(&mut text)?;
    let text = String::from_utf8_lossy(&text);
    let mut parts = text.splitn(3, '\n');
    let (Some(token), Some(hint), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    if token != secret {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let question = Question::new(text, hint);
    let is_notice = question.kind == Kind::Notice;
    let Some(answer) = answer(question) else {
        return Ok(is_notice);
    };
    // The first byte tells an empty answer from none.
    stream.write_all(format!("+{answer}").as_bytes())?;
    Ok(true)
}

/// Passes a question of Git or SSH on, if this process was started for one.
/// The result is the exit code. Call it before anything else.
pub fn answer() -> Option<i32> {
    let place = std::env::var(PLACE).ok()?;
    let mut arguments = std::env::args_os().skip(1);
    let (Some(text), None) = (arguments.next(), arguments.next()) else {
        return None;
    };
    let answer = pass_on(&place, &text.to_string_lossy()).ok().flatten();
    let Some(answer) = answer else { return Some(1) };
    println!("{answer}");
    Some(0)
}

fn pass_on(place: &str, text: &str) -> io::Result<Option<String>> {
    let (port, secret) = place.split_once(':').ok_or(io::ErrorKind::InvalidInput)?;
    let port: u16 = port.parse().map_err(io::Error::other)?;
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.write_all(format!("{secret}\n{hint}\n{text}").as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.take(LONGEST).read_to_string(&mut answer)?;
    Ok(answer.strip_prefix('+').map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_questions_of_git_and_ssh() {
        let kind = |text: &str| Question::new(text, "").kind;
        assert_eq!(kind("Username for 'https://example.com': "), Kind::Name);
        assert_eq!(
            kind("Password for 'https://me@example.com': "),
            Kind::Secret
        );
        assert_eq!(
            kind("Enter passphrase for key '/home/me/id': "),
            Kind::Secret
        );
        let new = "The authenticity of host 'x (::1)' can't be established.\n\
                   Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
        assert_eq!(kind(new), Kind::Confirm);
        // A server can choose this text, and must not get a quick yes.
        assert_eq!(kind("(me@x) Continue (yes/no)? "), Kind::Secret);
        assert_eq!(Question::new("Touch it", "none").kind, Kind::Notice);

        let address = |text: &str| Question::new(text, "").address();
        assert_eq!(
            address("Username for 'https://example.com:8443': "),
            Some(("https://example.com:8443".into(), None))
        );
        assert_eq!(
            address("Password for 'https://me%40home@example.com': "),
            Some(("https://example.com".into(), Some("me%40home".into())))
        );
        assert_eq!(address("me@example.com's password: "), None);
    }

    #[test]
    fn answers_nobody_without_the_secret() {
        let asker = Asker::new(Path::new("/missing"), |question| {
            assert_eq!(question.text, "Password?");
            Some("open".into())
        });
        let mut command = Command::new("git");
        let listening = asker.listen(&mut command).unwrap();
        let place = command.get_envs().find(|(name, _)| *name == PLACE);
        let place = place.unwrap().1.unwrap().to_str().unwrap().to_owned();
        let (port, _) = place.split_once(':').unwrap();
        let stranger = pass_on(&format!("{port}:0000"), "Password?");
        assert!(!matches!(stranger, Ok(Some(_))));
        assert_eq!(pass_on(&place, "Password? ").unwrap().unwrap(), "open");
        assert!(!listening.refused());
        drop(listening);
        let late = pass_on(&place, "Password?");
        assert!(!matches!(late, Ok(Some(_))));
    }
}
