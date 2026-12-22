//! What the window knows about the repository, and the queue for changes.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use git::{
    Branch, Change, Done, Error, Kind, Operation, Programs, Pull, Push, Repository, Snapshot, Stash,
};
use gpui_kit::*;
use versions::Generated;

use super::{
    count,
    sign_in::{Asked, asker},
};

/// Where to go when the branch changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Branch(String),
    /// Creates the branch `name` here, which follows `remote`.
    Remote {
        name: String,
        remote: String,
    },
    New {
        name: String,
        start: Option<String>,
    },
    Commit(String),
}

impl Target {
    pub fn name(&self) -> &str {
        match self {
            Self::Branch(name) | Self::Remote { name, .. } | Self::New { name, .. } => name,
            Self::Commit(id) => id.get(..8).unwrap_or(id),
        }
    }
}

/// Everything that the window changes with Git.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Create,
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    /// Another text of a file for the next commit.
    StageText {
        path: PathBuf,
        shown: String,
        text: String,
    },
    /// Back to the last commit. The files themselves are in the trash already.
    Discard {
        all: Vec<PathBuf>,
        committed: Vec<PathBuf>,
    },
    Commit {
        message: String,
        amend: bool,
        first: Vec<PathBuf>,
        push: Option<Push>,
    },
    SetAuthor {
        name: String,
        email: String,
    },
    Switch(Target),
    /// Puts the changes aside before.
    StashAndSwitch {
        name: String,
        target: Target,
    },
    Rename {
        old: String,
        new: String,
    },
    DeleteBranch(String),
    DeleteRemoteBranch {
        remote: String,
        branch: String,
    },
    Tag {
        name: String,
        commit: String,
    },
    Merge(String),
    Rebase(String),
    CherryPick(String),
    Revert(String),
    Proceed(Operation, Option<String>),
    Abort(Operation),
    /// Ends a conflict with one whole version.
    Take {
        path: PathBuf,
        ours: bool,
    },
    Stash(String),
    Unstash(String),
    DropStash(String),
    /// Brings them to the commits that the project expects.
    UpdateSubmodules(Vec<PathBuf>),
    Fetch,
    Pull(Pull),
    Push(Push),
    /// Also sends the branch there.
    AddRemote {
        address: String,
        branch: String,
    },
}

impl Action {
    /// Shown while it runs.
    pub fn busy(&self) -> &'static str {
        match self {
            Self::Create => "Creating a repository",
            Self::Stage(_) | Self::Unstage(_) | Self::StageText { .. } => "Preparing",
            Self::Discard { .. } => "Discarding",
            Self::Commit { push: None, .. } => "Committing",
            Self::Commit { .. } => "Committing and pushing",
            Self::Switch(_) | Self::StashAndSwitch { .. } => "Switching",
            Self::Merge(_) => "Merging",
            Self::Rebase(_) => "Rebasing",
            Self::Fetch => "Looking for new commits",
            Self::UpdateSubmodules(_) => "Updating submodules",
            Self::Pull(_) => "Pulling",
            Self::Push(_) | Self::AddRemote { .. } => "Pushing",
            _ => "Working",
        }
    }

    /// The sentence before what Git says.
    pub fn failed(&self) -> String {
        match self {
            Self::Create => "The repository was not created".into(),
            Self::Commit { .. } => "Nothing was committed".into(),
            Self::Switch(target) | Self::StashAndSwitch { target, .. } => {
                format!("Cannot switch to {}", target.name())
            }
            Self::Merge(name) => format!("Cannot merge {name}"),
            Self::Rebase(name) => format!("Cannot rebase onto {name}"),
            Self::Fetch => "Cannot reach the server".into(),
            Self::UpdateSubmodules(_) => "Cannot update the submodules".into(),
            Self::Pull(_) => "Cannot pull".into(),
            Self::Push(_) | Self::AddRemote { .. } => "Cannot push".into(),
            _ => "Git refused".into(),
        }
    }

    /// Said after it worked, unless the window already shows it.
    pub fn success(&self) -> Option<String> {
        Some(match self {
            Self::Create => "This project is now under version control.".into(),
            Self::Commit { push: Some(_), .. } => "Committed and pushed.".into(),
            Self::Commit { amend: true, .. } => "The last commit was changed.".into(),
            Self::Commit { .. } => "Committed.".into(),
            Self::Switch(target) | Self::StashAndSwitch { target, .. } => {
                format!("Now on {}.", target.name())
            }
            Self::Merge(name) => format!("Merged {name}."),
            Self::Rebase(name) => format!("Rebased onto {name}."),
            Self::CherryPick(_) => "The commit was copied to this branch.".into(),
            Self::Revert(_) => "A new commit takes the old one back.".into(),
            Self::Proceed(operation, _) => format!("{} finished.", operation.name()),
            Self::Abort(operation) => format!("{} cancelled. All is as before.", operation.name()),
            Self::UpdateSubmodules(_) => "The submodules are as the project expects.".into(),
            Self::Pull(_) => "Up to date with the server.".into(),
            Self::Push(_) | Self::AddRemote { .. } => "Pushed.".into(),
            Self::Tag { name, .. } => format!("Tag {name} created."),
            Self::DeleteBranch(name) => format!("Branch {name} deleted."),
            Self::Stash(_) => {
                "Your changes are put aside. Bring them back from the Git menu.".into()
            }
            _ => return None,
        })
    }

    /// Whether files of the project can be other ones afterwards.
    pub fn changes_files(&self) -> bool {
        !matches!(
            self,
            Self::Create
                | Self::Stage(_)
                | Self::Unstage(_)
                | Self::StageText { .. }
                | Self::SetAuthor { .. }
                | Self::Rename { .. }
                | Self::DeleteBranch(_)
                | Self::DeleteRemoteBranch { .. }
                | Self::Tag { .. }
                | Self::DropStash(_)
                | Self::Fetch
                | Self::Push(_)
                | Self::AddRemote { .. }
        )
    }

    fn perform(&self, git: &Repository) -> git::Result<Done> {
        match self {
            Self::Create => {}
            Self::Stage(paths) => git.stage(paths)?,
            Self::Unstage(paths) => git.unstage(paths)?,
            Self::StageText { path, shown, text } => git.stage_text(path, shown, text)?,
            Self::Discard { all, committed } => {
                git.unstage(all)?;
                git.restore(committed)?;
            }
            Self::Commit {
                message,
                amend,
                first,
                push,
            } => {
                git.stage(first)?;
                git.commit(message, *amend)?;
                if let Some(push) = push {
                    git.push(push).map_err(|error| match error {
                        Error::Cancelled => {
                            Error::Failed("The commit is done, but was not pushed.".into())
                        }
                        Error::Failed(text) => {
                            Error::Failed(format!("The commit is done, but was not pushed. {text}"))
                        }
                        other => other,
                    })?;
                }
            }
            Self::SetAuthor { name, email } => git.set_author(name, email)?,
            Self::Switch(target) => switch(git, target)?,
            Self::StashAndSwitch { name, target } => {
                git.stash(name)?;
                switch(git, target)?;
            }
            Self::Rename { old, new } => git.rename_branch(old, new)?,
            Self::DeleteBranch(name) => git.delete_branch(name)?,
            Self::DeleteRemoteBranch { remote, branch } => {
                git.delete_remote_branch(remote, branch)?
            }
            Self::Tag { name, commit } => git.create_tag(name, commit)?,
            Self::Merge(name) => return git.merge(name),
            Self::Rebase(name) => return git.rebase(name),
            Self::CherryPick(commit) => return git.cherry_pick(commit),
            Self::Revert(commit) => return git.revert(commit),
            Self::Proceed(operation, message) => {
                return git.proceed(*operation, message.as_deref());
            }
            Self::Abort(operation) => git.abort(*operation)?,
            Self::Take { path, ours } => git.take(path, *ours)?,
            Self::Stash(name) => git.stash(name)?,
            Self::Unstash(commit) => return git.unstash(commit),
            Self::DropStash(commit) => git.drop_stash(commit)?,
            Self::UpdateSubmodules(paths) => git.update_submodules(paths)?,
            Self::Fetch => git.fetch()?,
            Self::Pull(how) => return git.pull(*how),
            Self::Push(how) => git.push(how)?,
            Self::AddRemote { address, branch } => {
                git.add_remote("origin", address)?;
                git.push(&Push::New {
                    remote: "origin".into(),
                    branch: branch.clone(),
                })?;
            }
        }
        Ok(Done::Complete)
    }
}

fn switch(git: &Repository, target: &Target) -> git::Result<()> {
    match target {
        Target::Branch(name) => git.switch(name),
        Target::Remote { name, remote } => git.follow(name, remote),
        Target::New { name, start } => git.create_branch(name, start.as_deref(), true),
        Target::Commit(id) => git.visit(id),
    }
}

/// The state was read again.
pub struct Refreshed;
/// An action has ended. The new state is known already.
pub struct Finished(pub Action, pub Done);
pub struct Failure(pub Action, pub Error);
/// The repository would start programs. `Retry` goes on after a yes.
pub struct NeedsApproval(pub Programs, pub Retry);

#[derive(Clone)]
pub struct Retry(pub Action);

/// Everything read at one moment.
#[derive(Default)]
struct Read {
    repository: Option<Repository>,
    snapshot: Snapshot,
    branches: Vec<Branch>,
    stashes: Vec<Stash>,
    generated: Generated,
    stamp: u64,
}

pub struct Git {
    folder: Option<PathBuf>,
    /// Where approvals are kept, if anywhere.
    approvals: Option<PathBuf>,
    approved: BTreeMap<String, String>,
    repository: Option<Repository>,
    snapshot: Arc<Snapshot>,
    branches: Arc<Vec<Branch>>,
    stashes: Arc<Vec<Stash>>,
    generated: Arc<Generated>,
    /// Of the repository when it was read.
    stamp: u64,
    /// Why the repository cannot be read.
    problem: Option<Error>,
    /// Complete paths of changed files, and of the folders around them.
    marks: HashMap<PathBuf, Kind>,
    ignored: HashSet<PathBuf>,
    busy: Option<&'static str>,
    /// The folder was looked at, at least once.
    known: bool,
    reading: Task<()>,
    working: Task<()>,
    /// Questions of the action that runs.
    asking: Task<()>,
}

impl EventEmitter<Refreshed> for Git {}
impl EventEmitter<Finished> for Git {}
impl EventEmitter<Asked> for Git {}
impl EventEmitter<Failure> for Git {}
impl EventEmitter<NeedsApproval> for Git {}

impl Git {
    pub fn new(approvals: Option<PathBuf>) -> Self {
        let approved = approvals.as_deref().and_then(settings::read);
        Self::empty(None, approvals, approved.unwrap_or_default())
    }

    pub fn open(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let (approvals, approved) = (self.approvals.take(), std::mem::take(&mut self.approved));
        *self = Self::empty(Some(folder.to_owned()), approvals, approved);
        self.refresh(cx);
    }

    fn empty(
        folder: Option<PathBuf>,
        approvals: Option<PathBuf>,
        approved: BTreeMap<String, String>,
    ) -> Self {
        Self {
            folder,
            approvals,
            approved,
            repository: None,
            snapshot: Arc::default(),
            branches: Arc::default(),
            stashes: Arc::default(),
            generated: Arc::default(),
            stamp: 0,
            problem: None,
            marks: HashMap::new(),
            ignored: HashSet::new(),
            busy: None,
            known: false,
            reading: Task::ready(()),
            working: Task::ready(()),
            asking: Task::ready(()),
        }
    }

    pub fn repository(&self) -> Option<&Repository> {
        self.repository.as_ref()
    }

    pub fn snapshot(&self) -> &Arc<Snapshot> {
        &self.snapshot
    }

    pub fn branches(&self) -> &Arc<Vec<Branch>> {
        &self.branches
    }

    pub fn stashes(&self) -> &Arc<Vec<Stash>> {
        &self.stashes
    }

    /// What CubeMX has changed.
    pub fn generated(&self) -> &Arc<Generated> {
        &self.generated
    }

    /// Whether another program has changed the repository since it was read.
    /// Nothing is known while an action runs.
    pub fn is_outdated(&self, cx: &App) -> Task<bool> {
        let repository = self.repository.clone().filter(|_| self.busy.is_none());
        let known = self.stamp;
        cx.background_executor()
            .spawn(async move { repository.is_some_and(|git| git.stamp() != known) })
    }

    pub fn problem(&self) -> Option<&Error> {
        self.problem.as_ref()
    }

    pub fn busy(&self) -> Option<&'static str> {
        self.busy
    }

    pub fn is_known(&self) -> bool {
        self.known
    }

    /// The change of a file, or the most important one below a folder.
    pub fn mark(&self, path: &Path) -> Option<Kind> {
        self.marks.get(path).copied()
    }

    pub fn is_ignored(&self, path: &Path) -> bool {
        !self.ignored.is_empty() && path.ancestors().any(|path| self.ignored.contains(path))
    }

    /// The path inside the repository.
    pub fn inside(&self, path: &Path) -> Option<PathBuf> {
        let root = self.repository.as_ref()?.root();
        path.strip_prefix(root).ok().map(Path::to_owned)
    }

    pub fn change(&self, path: &Path) -> Option<&Change> {
        self.snapshot
            .changes
            .iter()
            .find(|change| change.path == path)
    }

    /// The name of the branch, or of the commit without one.
    pub fn branch_name(&self) -> String {
        let head = &self.snapshot.head;
        match (&head.branch, &head.commit) {
            (Some(name), _) => name.clone(),
            (None, Some(commit)) => format!("Commit {}", &commit[..8.min(commit.len())]),
            (None, None) => "No commit".into(),
        }
    }

    /// Reads everything again. An older answer never replaces a newer one,
    /// because a new task ends the one before.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let approved = self.approved.clone();
        let read = cx
            .background_executor()
            .spawn(async move { read(&folder, &approved) });
        self.reading = cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| this.show(read, cx)).ok();
        });
    }

    fn show(&mut self, read: git::Result<Read>, cx: &mut Context<Self>) {
        self.known = true;
        match read {
            Ok(read) => {
                self.problem = None;
                self.repository = read.repository;
                self.snapshot = Arc::new(read.snapshot);
                self.branches = Arc::new(read.branches);
                self.stashes = Arc::new(read.stashes);
                self.generated = Arc::new(read.generated);
                self.stamp = read.stamp;
            }
            Err(error) => {
                self.problem = Some(error);
                self.repository = None;
                self.snapshot = Arc::default();
            }
        }
        self.mark_files();
        cx.emit(Refreshed);
        cx.notify();
    }

    fn mark_files(&mut self) {
        self.marks.clear();
        self.ignored.clear();
        let Some(repository) = &self.repository else {
            return;
        };
        let root = repository.root();
        self.ignored = self
            .snapshot
            .ignored
            .iter()
            .map(|path| root.join(path))
            .collect();
        for change in &self.snapshot.changes {
            let path = root.join(&change.path);
            let kind = change.kind();
            for folder in path.ancestors().skip(1).take_while(|f| f.starts_with(root)) {
                let mark = self
                    .marks
                    .entry(folder.to_owned())
                    .or_insert(Kind::Modified);
                if kind == Kind::Conflict {
                    *mark = kind;
                }
            }
            self.marks.insert(path, kind);
        }
    }

    /// Runs one action. While another one runs, nothing happens.
    pub fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(|_| self.busy.is_none()) else {
            return;
        };
        self.busy = Some(action.busy());
        cx.notify();
        let (repository, approved) = (self.repository.clone(), self.approved.clone());
        let (asker, questions) = asker().unzip();
        if let Some(mut questions) = questions {
            self.asking = cx.spawn(async move |this, cx| {
                while let Ok(asked) = questions.recv().await {
                    this.update(cx, |_, cx| cx.emit(asked)).ok();
                }
            });
        }
        let task = cx.background_executor().spawn({
            let action = action.clone();
            async move {
                let result = match (&action, repository) {
                    (Action::Create, _) => create(&folder).map(|()| Done::Complete),
                    (_, Some(mut repository)) => {
                        repository.approve(approval(&repository, &approved));
                        if let Some(asker) = asker {
                            repository.ask(asker);
                        }
                        action.perform(&repository)
                    }
                    (_, None) => Err(Error::Failed("This folder has no repository.".into())),
                };
                (result, read(&folder, &approved))
            }
        });
        // An answer from before the action would be old.
        self.reading = Task::ready(());
        self.working = cx.spawn(async move |this, cx| {
            let (result, read) = task.await;
            this.update(cx, |this, cx| {
                this.busy = None;
                // A question that is still on its way has nobody waiting.
                this.asking = Task::ready(());
                this.show(read, cx);
                match result {
                    Ok(done) => cx.emit(Finished(action, done)),
                    Err(Error::Untrusted(programs)) => {
                        cx.emit(NeedsApproval(programs, Retry(action)))
                    }
                    Err(error) => cx.emit(Failure(action, error)),
                }
            })
            .ok();
        });
    }

    pub fn cancel(&self) {
        if let Some(repository) = &self.repository {
            repository.cancel();
        }
    }

    /// The user allows exactly these programs on this computer.
    pub fn approve(&mut self, programs: &Programs, retry: Retry, cx: &mut Context<Self>) {
        let Some(repository) = &self.repository else {
            return;
        };
        let root = repository.root().to_string_lossy().into_owned();
        self.approved.insert(root, programs.fingerprint.clone());
        if let Some(path) = &self.approvals {
            // Without the file, the question only comes again.
            settings::write(path, &self.approved).ok();
        }
        self.start(retry.0, cx);
    }
}

fn approval(repository: &Repository, approved: &BTreeMap<String, String>) -> Option<String> {
    approved.get(&*repository.root().to_string_lossy()).cloned()
}

fn read(folder: &Path, approved: &BTreeMap<String, String>) -> git::Result<Read> {
    let Some(mut repository) = Repository::find(folder)? else {
        return Ok(Read::default());
    };
    repository.approve(approval(&repository, approved));
    // Before the rest: a change while reading is noticed the next time.
    let stamp = repository.stamp();
    let snapshot = repository.snapshot()?;
    Ok(Read {
        generated: versions::generated(&repository, &snapshot, folder),
        stamp,
        snapshot,
        branches: repository.branches()?,
        stashes: repository.stashes()?,
        repository: Some(repository),
    })
}

/// Also names the folders that nobody wants in a commit.
fn create(folder: &Path) -> git::Result<()> {
    git::init(folder)?;
    let ignore = folder.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(
            ignore,
            "build/\n.cache/\ncompile_commands.json\n.DS_Store\n",
        )?;
    }
    Ok(())
}

/// What a commit would contain, for the button.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub staged: usize,
    /// Of these, only a part is chosen.
    pub partly: usize,
    /// Files that Git knows, taken if nothing is chosen.
    pub known: Vec<PathBuf>,
    /// New files, which are only taken if they are chosen.
    pub new: usize,
}

impl Selection {
    pub fn of(snapshot: &Snapshot) -> Self {
        let mut selection = Self::default();
        for change in &snapshot.changes {
            if change.staged.is_some() {
                selection.staged += 1;
                selection.partly += usize::from(change.unstaged.is_some());
            } else if !change.is_new() && !change.conflict {
                selection.known.extend(change.paths());
            } else if change.is_new() {
                selection.new += 1;
            }
        }
        selection
    }

    /// What the button leaves out, if one could overlook it.
    pub fn hint(&self, amend: bool) -> Option<String> {
        if self.partly > 0 {
            let files = count(self.partly, "file");
            Some(format!("Only a part of {files} is chosen."))
        } else if self.staged > 0 && !self.known.is_empty() {
            Some(format!("{} not chosen.", count(self.known.len(), "change")))
        } else if self.new > 0 && !amend {
            let files = count(self.new, "new file");
            Some(format!("{files} not chosen. Tick to include."))
        } else {
            None
        }
    }

    pub fn label(&self, amend: bool) -> String {
        let verb = if amend { "Amend with" } else { "Commit" };
        match (self.staged, self.known.len()) {
            (0, 0) if amend => "Change the message".into(),
            (0, 0) => "Nothing to commit".into(),
            (0, _) if amend => "Change the message".into(),
            (0, n) => format!("{verb} all {}", count(n, "change")),
            (n, _) => format!("{verb} {}", count(n, "file")),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.staged == 0 && self.known.is_empty()
    }
}
