use crate::git::parse::Commit;
use crate::graph::{GraphRow, Layout};
use crate::job::{Job, JobOutput, JobRunner};
use crate::ui::graph_view::GraphView;
use eframe::egui;
use std::path::PathBuf;

const PAGE_SIZE: usize = 500;
/// Start loading the next page when the viewport is this close to the end.
const PREFETCH_ROWS: usize = 100;

pub struct App {
    runner: JobRunner,
    repo: Option<PathBuf>,
    generation: u64,
    commits: Vec<Commit>,
    rows: Vec<GraphRow>,
    layout: Layout,
    view: GraphView,
    /// Commit to re-select after a reload replaces the list.
    reselect: Option<String>,
    has_more: bool,
    loading: bool,
    error: Option<String>,
    status: String,
    started: std::time::Instant,
    first_frame_logged: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, repo: Option<PathBuf>, started: std::time::Instant) -> Self {
        let font = crate::fonts::install_japanese_font(&cc.egui_ctx);
        let mut app = Self {
            runner: JobRunner::new(cc.egui_ctx.clone()),
            repo,
            generation: 0,
            commits: Vec::new(),
            rows: Vec::new(),
            layout: Layout::new(),
            view: GraphView::default(),
            reselect: None,
            has_more: false,
            loading: false,
            error: None,
            status: String::new(),
            started,
            first_frame_logged: false,
        };
        if font.is_none() {
            app.status = "No Japanese font found; CJK text may not display.".into();
        }
        app.runner.spawn(None, Job::CheckGit);
        app.reload();
        app
    }

    /// Reloads from the first commit, keeping the old list on screen until the new one arrives.
    /// Bumps the generation so results of in-flight loads are ignored.
    fn reload(&mut self) {
        self.generation += 1;
        self.reselect = self.commits.get(self.view.selected()).map(|c| c.id.clone());
        self.error = None;
        self.request_page(0, true);
    }

    fn request_page(&mut self, offset: usize, reset: bool) {
        let Some(repo) = self.repo.clone() else { return };
        self.loading = true;
        self.runner.spawn(Some(self.generation), Job::LoadLog { repo, offset, page_size: PAGE_SIZE, reset });
    }

    fn add_commits(&mut self, new: Vec<Commit>, reset: bool) {
        if reset {
            self.commits.clear();
            self.rows.clear();
            self.layout = Layout::new();
        }
        for c in &new {
            self.rows.push(self.layout.push(&c.id, &c.parents));
        }
        self.commits.extend(new);
        if reset {
            let index = self
                .reselect
                .take()
                .and_then(|id| self.commits.iter().position(|c| c.id == id))
                .unwrap_or(0);
            self.view.select(index, self.commits.len());
        }
    }

    fn poll_jobs(&mut self) {
        while let Some(res) = self.runner.try_recv() {
            if res.generation.is_some_and(|g| g != self.generation) {
                continue;
            }
            match res.output {
                Ok(JobOutput::Log { page, reset }) => {
                    self.loading = false;
                    self.has_more = page.has_more;
                    self.add_commits(page.commits, reset);
                }
                Ok(JobOutput::GitVersion(v)) => self.status = v,
                Err(e) => {
                    self.loading = false;
                    self.error = Some(e.to_string());
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            if std::env::var_os("TGG_TIMING").is_some() {
                eprintln!("first frame: {:?} after process start", self.started.elapsed());
            }
        }
        self.poll_jobs();

        if let Some(hash) = self.view.handle_keys(ui.ctx(), &self.commits) {
            self.status = format!("Copied {}", &hash[..hash.len().min(12)]);
            ui.ctx().copy_text(hash);
        }
        if ui.input(|i| i.key_pressed(egui::Key::R)) {
            self.reload();
        }

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.repo {
                    Some(r) => ui.label(r.display().to_string()),
                    None => ui.label("No repository (pass a path as an argument)"),
                };
                if self.loading {
                    ui.spinner();
                }
                ui.label(format!("{} commits", self.commits.len()));
                ui.label(&self.status);
            });
        });

        if let Some(err) = self.error.clone() {
            egui::Panel::bottom("error").show(ui, |ui| {
                ui.colored_label(ui.visuals().error_fg_color, err);
            });
        }

        egui::CentralPanel::default_margins().show(ui, |ui| {
            let out = self.view.show(ui, &self.commits, &self.rows, self.layout.max_lanes());
            let total = self.commits.len();
            if self.has_more && !self.loading && out.visible_end + PREFETCH_ROWS >= total {
                self.request_page(total, false);
            }
        });
    }
}
