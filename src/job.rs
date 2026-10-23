//! Runs git work on background threads and hands results back to the UI thread.

use crate::git::log::{load_page, Page};
use crate::git::{CliGit, Git, GitError};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

pub enum Job {
    /// `reset` replaces the list; otherwise the page is appended.
    LoadLog { repo: PathBuf, offset: usize, page_size: usize, reset: bool },
    CheckGit,
}

pub enum JobOutput {
    Log { page: Page, reset: bool },
    GitVersion(String),
}

pub struct JobResult {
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
        std::thread::spawn(move || {
            let output = run(&CliGit, job);
            let _ = tx.send(JobResult { generation, output });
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
        Job::CheckGit => {
            let out = git.run(std::path::Path::new("."), &["--version"])?;
            Ok(JobOutput::GitVersion(String::from_utf8_lossy(&out).trim().to_string()))
        }
    }
}
