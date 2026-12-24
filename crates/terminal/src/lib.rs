//! A shell in the folder of the project, and what it shows.
//!
//! Knows nothing about windows: the caller draws a [`Screen`] and sends keys.

mod keys;
mod screen;

use std::{
    borrow::Cow,
    cell::Cell,
    collections::HashMap,
    env, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use alacritty_terminal::{
    event::{Event as Inner, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::Side,
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, Osc52, Term, TermMode, viewport_to_point},
    tty,
};

pub use keys::{Modifiers, encode};
pub use screen::{Color, Cursor, Run, Screen, Shape, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// There is something new. Comes once until [`Terminal::screen`] is called.
    Changed,
    /// The shell has ended.
    Ended,
}

/// In characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub lines: u16,
}

impl Size {
    const FIRST: Self = Self {
        columns: 80,
        lines: 24,
    };

    /// Programs count on some space, and a grid without lines has no cursor.
    fn usable(self) -> Self {
        Self {
            columns: self.columns.max(2),
            lines: self.lines.max(1),
        }
    }

    fn window(self) -> WindowSize {
        WindowSize {
            num_lines: self.lines,
            num_cols: self.columns,
            // Only for programs that draw pictures.
            cell_width: 0,
            cell_height: 0,
        }
    }
}

/// Some programs start others with Ctrl-C switched off, and each new process
/// takes that over. It would then stop nothing in the terminal.
#[cfg(windows)]
fn allow_ctrl_c() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: Without a function, this only changes a mark of this process.
    unsafe { SetConsoleCtrlHandler(None, 0) };
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        self.lines.into()
    }

    fn columns(&self) -> usize {
        self.columns.into()
    }
}

/// How much a click selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    Characters,
    Words,
    Lines,
}

/// A place on the screen, from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub line: usize,
    pub column: usize,
    /// On the right half of the character.
    pub right: bool,
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    listener: Listener,
    size: Cell<Size>,
}

impl Terminal {
    /// Starts the shell of the user.
    pub fn start(
        folder: &Path,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::start_program(None, folder, on_event)
    }

    fn start_program(
        shell: Option<tty::Shell>,
        folder: &Path,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let size = Size::FIRST;
        let listener = Listener(Arc::new(Shared {
            on_event: Box::new(on_event),
            announced: AtomicBool::new(false),
            answers: FairMutex::new(None),
        }));
        let config = Config {
            // Programs, also those on another computer, must not read or change
            // the clipboard.
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let term = Term::new(config, &size, listener.clone());
        let term = Arc::new(FairMutex::new(term));
        let options = tty::Options {
            shell,
            working_directory: Some(folder.to_owned()),
            drain_on_exit: true,
            env: environment(),
            #[cfg(windows)]
            escape_args: true,
        };
        #[cfg(windows)]
        allow_ctrl_c();
        let pty = tty::new(&options, size.window(), 0)?;
        let events = EventLoop::new(term.clone(), listener.clone(), pty, true, false)?;
        let sender = events.channel();
        *listener.0.answers.lock() = Some(sender.clone());
        events.spawn();
        Ok(Self {
            term,
            sender,
            listener,
            size: Cell::new(size),
        })
    }

    /// Sends what the user types, and shows the newest lines again.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if bytes.is_empty() {
            return;
        }
        let mut term = self.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        drop(term);
        // Fails only after the shell has ended.
        self.sender.send(Msg::Input(bytes)).ok();
    }

    /// Sends a key without text, for example an arrow. False if it has no
    /// meaning in a terminal.
    pub fn key(&self, key: &str, modifiers: Modifiers) -> bool {
        let application = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let bytes = encode(key, modifiers, application);
        let known = bytes.is_some();
        self.write(bytes.unwrap_or_default());
        known
    }

    /// Sends text from the clipboard.
    pub fn paste(&self, text: &str) {
        let marked = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.write(keys::pasted(text, marked));
    }

    pub fn resize(&self, size: Size) {
        let size = size.usable();
        if self.size.replace(size) != size {
            self.term.lock().resize(size);
            self.sender.send(Msg::Resize(size.window())).ok();
        }
    }

    /// Moves through earlier lines, up if positive. In a program that fills the
    /// screen, moves inside of the program.
    pub fn scroll(&self, lines: i32) {
        let mode = *self.term.lock().mode();
        if !mode.contains(TermMode::ALT_SCREEN) {
            return self.term.lock().scroll_display(Scroll::Delta(lines));
        }
        if mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = if lines > 0 { "up" } else { "down" };
            let application = mode.contains(TermMode::APP_CURSOR);
            let bytes = encode(key, Modifiers::default(), application).unwrap_or_default();
            self.write(bytes.repeat(lines.unsigned_abs() as usize));
        }
    }

    pub fn select(&self, from: Place, what: Select) {
        let kind = match what {
            Select::Characters => SelectionType::Simple,
            Select::Words => SelectionType::Semantic,
            Select::Lines => SelectionType::Lines,
        };
        let mut term = self.term.lock();
        let (point, side) = locate(&term, from);
        term.selection = Some(Selection::new(kind, point, side));
    }

    /// Selects up to here, from where [`Self::select`] began.
    pub fn select_to(&self, to: Place) {
        let mut term = self.term.lock();
        let (point, side) = locate(&term, to);
        if let Some(selection) = &mut term.selection {
            selection.update(point, side);
        }
    }

    pub fn selected(&self) -> Option<String> {
        let text = self.term.lock().selection_to_string();
        text.filter(|text| !text.is_empty())
    }

    pub fn screen(&self) -> Screen {
        // Before reading, so that nothing that comes now is missed.
        self.listener.0.announced.store(false, Ordering::SeqCst);
        Screen::read(&self.term.lock())
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // The thread then hangs up, which ends the shell and its programs.
        self.sender.send(Msg::Shutdown).ok();
    }
}

fn locate<T>(term: &Term<T>, place: Place) -> (alacritty_terminal::index::Point, Side) {
    let line = place.line.min(term.screen_lines() - 1);
    let column = place.column.min(term.columns() - 1);
    let point = alacritty_terminal::index::Point::new(line, column.into());
    let side = if place.right { Side::Right } else { Side::Left };
    (viewport_to_point(term.grid().display_offset(), point), side)
}

fn environment() -> HashMap<String, String> {
    let mut variables = HashMap::from([
        ("TERM".to_owned(), "xterm-256color".to_owned()),
        ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ("TERM_PROGRAM".to_owned(), "Blinkwright".to_owned()),
    ]);
    // An app started from the Finder has no language, and then shells break
    // letters with accents. The Terminal of macOS sets the same.
    let has_language = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| env::var_os(name).is_some());
    if cfg!(target_os = "macos") && !has_language {
        variables.insert("LC_CTYPE".to_owned(), "UTF-8".to_owned());
    }
    let own = env::current_exe()
        .ok()
        .and_then(|program| command_line(&program));
    let path = env::var_os("PATH").unwrap_or_default();
    // At the end, so that one that the user has installed comes first.
    let folders = env::split_paths(&path).chain(own);
    if let Some(path) = env::join_paths(folders)
        .ok()
        .and_then(|path| path.into_string().ok())
    {
        variables.insert("PATH".to_owned(), path);
    }
    variables
}

/// The folder of the command line that comes with this window. In an app of
/// macOS it has its own, because there both have the same name.
fn command_line(window: &Path) -> Option<PathBuf> {
    let name = format!("blinkwright{}", env::consts::EXE_SUFFIX);
    let beside = window.parent()?;
    if window.file_name()?.eq_ignore_ascii_case(&name) {
        let helpers = beside.parent()?.join("Helpers");
        return helpers.join(name).is_file().then_some(helpers);
    }
    beside.join(name).is_file().then(|| beside.to_owned())
}

struct Shared {
    on_event: Box<dyn Fn(Event) + Send + Sync>,
    /// `Changed` was sent, and nobody has looked at the screen since.
    announced: AtomicBool,
    /// Programs ask the terminal, for example where the cursor is.
    answers: FairMutex<Option<EventLoopSender>>,
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: Inner) {
        match event {
            Inner::Wakeup if !self.0.announced.swap(true, Ordering::SeqCst) => {
                (self.0.on_event)(Event::Changed);
            }
            Inner::PtyWrite(text) => {
                if let Some(sender) = &*self.0.answers.lock() {
                    sender.send(Msg::Input(text.into_bytes().into())).ok();
                }
            }
            Inner::Exit => (self.0.on_event)(Event::Ended),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
