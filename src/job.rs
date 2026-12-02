//! Runs git work on background threads and hands results back to the UI thread.

use crate::git::diff::{self, CommitFiles};
use crate::git::log::{load_page, Page};
use crate::git::ops::{self, PullOutcome, PushOutcome};
use crate::git::parse::{FileChange, FileDiff};
use crate::git::refs::{checkout, list_branches, Branch};
use crate::git::status::{self, WorkStatus};
use crate::git::{CancelToken, CliGit, Git, GitError};
use crate::repos;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

pub enum Job {
    /// `reset` replaces the list; otherwise the page is appended.
    LoadLog { repo: PathBuf, offset: usize, page_size: usize, reset: bool },
    /// `commit`: flag branches that contain it.
    LoadBranches { repo: PathBuf, commit: Option<String> },
    /// Changed files and message body of a commit.
    LoadCommitFiles { repo: PathBuf, id: String },
    /// The patch of one file of a commit.
    LoadFileDiff { repo: PathBuf, id: String, file: FileChange },
    /// `locals` are the local branch names known when the picker was opened.
    Checkout { repo: PathBuf, branch: Branch, locals: Vec<String> },
    /// `cancel` stops the running git command (Ctrl+C).
    Fetch { repo: PathBuf, cancel: CancelToken },
    Pull { repo: PathBuf, cancel: CancelToken },
    /// `confirmed`: the user agreed to set the upstream (see `ops::push`).
    Push { repo: PathBuf, confirmed: bool, cancel: CancelToken },
    /// Branch and working tree state for the status bar.
    LoadStatus { repo: PathBuf },
    ScanRepos { roots: Vec<PathBuf>, extra: Vec<PathBuf>, depth: usize },
    CheckGit,
}

/// Which job a result belongs to; needed to interpret errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Log,
    Branches,
    CommitFiles,
    FileDiff,
    Checkout,
    Fetch,
    Pull,
    Push,
    Status,
    Scan,
    Git,
}

impl Job {
    fn kind(&self) -> JobKind {
        match self {
            Job::LoadLog { .. } => JobKind::Log,
            Job::LoadBranches { .. } => JobKind::Branches,
            Job::LoadCommitFiles { .. } => JobKind::CommitFiles,
            Job::LoadFileDiff { .. } => JobKind::FileDiff,
            Job::Checkout { .. } => JobKind::Checkout,
            Job::Fetch { .. } => JobKind::Fetch,
            Job::Pull { .. } => JobKind::Pull,
            Job::Push { .. } => JobKind::Push,
            Job::LoadStatus { .. } => JobKind::Status,
            Job::ScanRepos { .. } => JobKind::Scan,
            Job::CheckGit => JobKind::Git,
        }
    }
}

pub enum JobOutput {
    Log { page: Page, reset: bool },
    Branches(Vec<Branch>),
    /// `id` says which commit this is for; the UI drops it if the selection has moved on.
    CommitFiles { id: String, files: CommitFiles },
    FileDiff { id: String, path: String, diff: FileDiff },
    /// Name of the local branch now checked out.
    Switched(String),
    /// A remote operation finished; the text is a short summary for the status bar.
    OpDone(String),
    /// A remote operation was deliberately not run; the text says why.
    OpSkipped(String),
    /// Push needs the user's consent to set an upstream; nothing was run.
    PushNeedsUpstream { branch: String, remote: String },
    Status(WorkStatus),
    Repos(Vec<PathBuf>),
    GitVersion(String),
}

pub struct JobResult {
    pub kind: JobKind,
    /// Repo-bound results carry the generation they were started in; those that differ from the
    /// current one belong to a previous repo and are dropped. None for repo-independent jobs.
    pub generation: Option<u64>,
    pub output: Result<JobOutput, GitError>,
}

pub struct JobRunner {
    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,
    ctx: egui::Context,
}

impl JobRunner {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, ctx }
    }

    pub fn spawn(&self, generation: Option<u64>, job: Job) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let kind = job.kind();
        std::thread::spawn(move || {
            let output = run(&CliGit, job);
            let _ = tx.send(JobResult { kind, generation, output });
            ctx.request_repaint();
        });
    }

    pub fn try_recv(&self) -> Option<JobResult> {
        self.rx.try_recv().ok()
    }
}

fn run(git: &dyn Git, job: Job) -> Result<JobOutput, GitError> {
    match job {
        Job::LoadLog { repo, offset, page_size, reset } => {
            load_page(git, &repo, offset, page_size).map(|page| JobOutput::Log { page, reset })
        }
        Job::LoadBranches { repo, commit } => list_branches(git, &repo, commit.as_deref()).map(JobOutput::Branches),
        Job::LoadCommitFiles { repo, id } => {
            diff::commit_files(git, &repo, &id).map(|files| JobOutput::CommitFiles { id, files })
        }
        Job::LoadFileDiff { repo, id, file } => {
            diff::file_diff(git, &repo, &id, &file).map(|d| JobOutput::FileDiff { id, path: file.path, diff: d })
        }
        Job::Checkout { repo, branch, locals } => checkout(git, &repo, &branch, &locals).map(JobOutput::Switched),
        Job::Fetch { repo, cancel } => ops::fetch(git, &repo, Some(&cancel)).map(JobOutput::OpDone),
        Job::Pull { repo, cancel } => ops::pull(git, &repo, Some(&cancel)).map(|o| match o {
            PullOutcome::FastForwarded => JobOutput::OpDone("Pulled (fast-forward)".to_string()),
            PullOutcome::UpToDate => JobOutput::OpDone("Already up to date".to_string()),
            PullOutcome::NoUpstream => JobOutput::OpSkipped(
                "Pull unavailable: the current branch has no upstream (not pushed yet, or HEAD is detached)".to_string(),
            ),
        }),
        Job::Push { repo, confirmed, cancel } => ops::push(git, &repo, confirmed, Some(&cancel)).map(|o| match o {
            PushOutcome::Pushed(s) => JobOutput::OpDone(s),
            PushOutcome::UpToDate => JobOutput::OpSkipped("Already up to date (nothing to push)".to_string()),
            PushOutcome::NeedsUpstream { branch, remote } => JobOutput::PushNeedsUpstream { branch, remote },
            PushOutcome::Unavailable(why) => JobOutput::OpSkipped(why),
        }),
        Job::LoadStatus { repo } => status::load_status(git, &repo).map(JobOutput::Status),
        Job::ScanRepos { roots, extra, depth } => Ok(JobOutput::Repos(repos::discover(&roots, &extra, depth))),
        Job::CheckGit => {
            let out = git.run(std::path::Path::new("."), &["--version"])?;
            Ok(JobOutput::GitVersion(String::from_utf8_lossy(&out).trim().to_string()))
        }
    }
}
