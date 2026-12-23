//! Suggestions, explanations and problems for `prj.conf` and the devicetree.
//! The engine knows the names, and this finds the right ones for a place.

mod devicetree;
mod options;

use std::{collections::BTreeMap, path::Path, path::PathBuf, time::Duration};

use api::{CheckZephyr, KnownDevices, KnownOption, ListKnownDevices, ListOptions, Problem};
use gpui_kit::*;
use language::lsp_types::{
    CompletionItem, CompletionTextEdit, Diagnostic, Documentation, MarkupContent, MarkupKind,
    Position, Range, TextEdit,
};

use crate::{
    debug::{Session, ask},
    problems,
};

/// More than anybody reads.
const MOST_SUGGESTIONS: usize = 60;
/// A list with a wrong name is asked for again only after a while.
const ASK_AGAIN: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Options,
    Devices,
}

/// What a file of Zephyr is about, if this module can help with it.
pub fn kind(path: &Path) -> Option<Kind> {
    if crate::devices_view::belongs(path) {
        return Some(Kind::Devices);
    }
    let name = path.file_name()?.to_str()?;
    let is_options = name.ends_with(".conf") || name.ends_with("_defconfig");
    is_options.then_some(Kind::Options)
}

pub struct Changed(pub Vec<PathBuf>);

impl EventEmitter<Changed> for ZephyrHelp {}

pub struct ZephyrHelp {
    session: WeakEntity<Session>,
    /// `None` in other projects.
    folder: Option<PathBuf>,
    options: Vec<KnownOption>,
    devices: KnownDevices,
    /// Names after `compatible` that were asked for.
    asked: Vec<String>,
    /// Counts the projects and builds. Older answers are dropped.
    round: u64,
    asked_options: bool,
    asked_devices: bool,
    /// A check runs, and whether another one must follow.
    checking: Option<bool>,
    problems: BTreeMap<PathBuf, Vec<Diagnostic>>,
    waits: Task<()>,
}

impl ZephyrHelp {
    pub fn new(session: &Entity<Session>) -> Self {
        Self {
            session: session.downgrade(),
            folder: None,
            options: Vec::new(),
            devices: KnownDevices::default(),
            asked: Vec::new(),
            round: 0,
            asked_options: false,
            asked_devices: false,
            checking: None,
            problems: BTreeMap::new(),
            waits: Task::ready(()),
        }
    }

    pub fn problems(&self) -> &BTreeMap<PathBuf, Vec<Diagnostic>> {
        &self.problems
    }

    /// Another folder is open.
    pub fn open(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let is_zephyr = project::system(folder) == project::System::Zephyr;
        self.folder = is_zephyr.then(|| folder.to_owned());
        self.options.clear();
        self.devices = KnownDevices::default();
        self.asked.clear();
        self.forget();
        self.show(Vec::new(), cx);
    }

    /// The names may be others after a build. The old ones stay until then.
    pub fn built(&mut self, cx: &mut Context<Self>) {
        let was_used = self.asked_options || self.asked_devices;
        self.forget();
        if was_used {
            self.check(cx);
        }
    }

    fn forget(&mut self) {
        self.round += 1;
        self.asked_options = false;
        self.asked_devices = false;
        self.checking = None;
    }

    /// A file is on screen or its text changed. Asks for the names that it needs.
    pub fn look_at(&mut self, path: &Path, text: impl FnOnce() -> String, cx: &mut Context<Self>) {
        let (Some(_), Some(kind)) = (&self.folder, kind(path)) else {
            return;
        };
        let is_first = !self.asked_options && !self.asked_devices;
        match kind {
            Kind::Options if !self.asked_options => {
                self.asked_options = true;
                let store = |this: &mut Self, options| this.options = options;
                self.ask(ListOptions {}, store, cx);
            }
            Kind::Options => {}
            Kind::Devices => self.look_at_devices(&text(), cx),
        }
        if is_first {
            self.check(cx);
        }
    }

    fn look_at_devices(&mut self, text: &str, cx: &mut Context<Self>) {
        let knows = |name: &String| self.devices.kinds.iter().any(|one| one.compatible == *name);
        let new: Vec<_> = devicetree::compatibles(text)
            .into_iter()
            .filter(|name| !knows(name) && !self.asked.contains(name))
            // Half a name is no name yet.
            .filter(|name| {
                self.devices.names.is_empty()
                    || self.devices.names.iter().any(|one| one.compatible == *name)
            })
            .collect();
        if self.asked_devices && new.is_empty() {
            return;
        }
        self.asked_devices = true;
        self.asked.extend(new);
        let request = ListKnownDevices {
            compatible: self.asked.clone(),
        };
        self.ask(request, |this, devices| this.devices = devices, cx);
    }

    fn ask<R: api::Request + 'static>(
        &mut self,
        request: R,
        store: impl FnOnce(&mut Self, R::Reply) + 'static,
        cx: &mut Context<Self>,
    ) where
        R::Reply: Send + 'static,
    {
        let Some(session) = self.session.upgrade() else {
            return;
        };
        let round = self.round;
        let on_answer = move |this: &mut Self, answer, _: &mut Context<Self>| {
            // Without a build there are no names. The next one brings them.
            if let (true, Ok(reply)) = (this.round == round, answer) {
                store(this, reply);
            }
        };
        ask(&session, request, on_answer, cx);
    }

    pub fn saved(&mut self, path: &Path, cx: &mut Context<Self>) {
        if kind(path).is_some() {
            self.check(cx);
        }
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        if self.folder.is_none() {
            return;
        }
        if let Some(again) = &mut self.checking {
            *again = true;
            return;
        }
        let Some(session) = self.session.upgrade() else {
            return;
        };
        self.checking = Some(false);
        let round = self.round;
        let on_answer = move |this: &mut Self,
                              answer: Result<Vec<Problem>, api::Failure>,
                              cx: &mut Context<Self>| {
            if this.round != round {
                return;
            }
            let again = this.checking.take() == Some(true);
            this.show(answer.unwrap_or_default(), cx);
            if again {
                this.waits = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(ASK_AGAIN / 3).await;
                    this.update(cx, |this, cx| this.check(cx)).ok();
                });
            }
        };
        ask(&session, CheckZephyr {}, on_answer, cx);
    }

    fn show(&mut self, found: Vec<Problem>, cx: &mut Context<Self>) {
        let mut files: Vec<_> = self.problems.keys().cloned().collect();
        self.problems.clear();
        for (path, mut problem) in found.iter().map(problems::from_build) {
            // The rest of the line. The editor ends where the text does.
            problem.range.end.character = u32::MAX;
            self.problems.entry(path).or_default().push(problem);
        }
        files.extend(self.problems.keys().cloned());
        files.sort();
        files.dedup();
        cx.emit(Changed(files));
        cx.notify();
    }

    pub fn suggest(&self, path: &Path, text: &str, offset: usize) -> Vec<CompletionItem> {
        let mut found = match (&self.folder, kind(path)) {
            (Some(_), Some(Kind::Options)) => options::suggest(&self.options, text, offset),
            (Some(_), Some(Kind::Devices)) => devicetree::suggest(&self.devices, text, offset),
            _ => Vec::new(),
        };
        found.truncate(MOST_SUGGESTIONS);
        let range = |length: usize| {
            let end = position(text, offset);
            let start = position(text, offset - length);
            Range::new(start, end)
        };
        found
            .into_iter()
            .map(|one| one.into_item(range(one_length(text, offset))))
            .collect()
    }

    /// Markdown about the name at this place.
    pub fn explain(&self, path: &Path, text: &str, offset: usize) -> Option<String> {
        self.folder.as_ref()?;
        match kind(path)? {
            Kind::Options => options::explain(&self.options, text, offset),
            Kind::Devices => devicetree::explain(&self.devices, text, offset),
        }
    }
}

/// Whether a character can begin the list of suggestions.
pub fn starts_suggestions(kind: Kind, new: &str) -> bool {
    let mut characters = new.chars();
    let (Some(new), None) = (characters.next(), characters.next()) else {
        return false;
    };
    match kind {
        _ if new.is_ascii_alphanumeric() || new == '_' => true,
        Kind::Options => new == '=',
        Kind::Devices => matches!(new, '&' | '"' | ',' | '-' | '#'),
    }
}

/// One line of the list.
struct Suggestion {
    name: String,
    detail: String,
    help: String,
    /// What is written, if it is more than the name.
    text: Option<String>,
    /// How much of the beginning was typed.
    typed: String,
}

impl Suggestion {
    fn into_item(self, range: Range) -> CompletionItem {
        let help = self.help;
        CompletionItem {
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: self.text.unwrap_or_else(|| self.name.clone()),
            })),
            // The list colours as many letters as this has.
            filter_text: Some(self.typed),
            label: self.name,
            detail: (!self.detail.is_empty()).then_some(self.detail),
            documentation: (!help.is_empty()).then_some({
                Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: help,
                })
            }),
            ..Default::default()
        }
    }
}

/// Letters of names of the devicetree and of Kconfig.
fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ',' | '#' | '.' | '+' | '?')
}

/// The length of the name before a place.
fn one_length(text: &str, offset: usize) -> usize {
    let before = &text[..offset];
    before.len() - before.trim_end_matches(is_name).len()
}

/// The name around a place, with where it begins.
fn name_at(text: &str, offset: usize) -> (usize, &str) {
    let start = offset - one_length(text, offset);
    let rest = &text[start..];
    let end = rest.find(|c| !is_name(c)).unwrap_or(rest.len());
    (start, &rest[..end])
}

fn position(text: &str, offset: usize) -> Position {
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    let column = before[start..].chars().count();
    Position::new(line as u32, column as u32)
}

/// How well a name fits what was typed: its beginning first, then any part.
fn rank(name: &str, typed: &str) -> Option<u8> {
    let (name, typed) = (name.to_ascii_lowercase(), typed.to_ascii_lowercase());
    match name.find(&typed)? {
        0 => Some(0),
        _ => Some(1),
    }
}
