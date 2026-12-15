use crate::config::{self, Config, Dirs, Theme};
use crate::git::parse::{Commit, RefLabel};
use crate::git::{CancelToken, GitError};
use crate::git::refs::{Branch, BranchKind};
use crate::git::status::{Upstream, WorkStatus};
use crate::graph::{GraphRow, Layout};
use crate::job::{Job, JobKind, JobOutput, JobRunner};
use crate::repos::{self, Cache};
use crate::state::State;
use crate::ui::diff_view::DiffView;
use crate::ui::graph_view::GraphView;
use crate::ui::help;
use crate::ui::nav::{Focus, NavKeys};
use crate::ui::search::{self, Query, SearchState};
use crate::ui::status_popup::{self, Content};
use crate::ui::picker::{Picker, PickerEvent, PickerItem};
#[cfg(test)]
use crate::ui::picker::PickerFocus;
use eframe::egui;
use std::path::{Path, PathBuf};

/// Start loading the next page when the viewport is this close to the end.
const PREFETCH_ROWS: usize = 100;

/// What the open picker is choosing from; indices of `Picker` events refer into these.
enum PickerKind {
    Repo(Vec<PathBuf>),
    Branch(Vec<Branch>),
    /// Names offered by `Shift+Y` when the selected commit carries several branches.
    CopyBranch(Vec<String>),
}

struct ActivePicker {
    kind: PickerKind,
    picker: Picker,
}

pub struct App {
    ctx: egui::Context,
    runner: JobRunner,
    config: Config,
    dirs: Option<Dirs>,
    state: State,
    home: Option<PathBuf>,
    /// Repositories found by scanning (unordered).
    repo_list: Vec<PathBuf>,
    scanning: bool,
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
    /// A repository-changing operation in progress (only one at a time).
    op: Option<String>,
    /// Stops the running fetch / pull / push (Ctrl+C).
    cancel: Option<CancelToken>,
    /// The `s` overlay; None while it is closed.
    status_view: Option<StatusView>,
    /// (branch, remote) of a push waiting for the user to agree to set an upstream.
    pending_push: Option<(String, String)>,
    picker: Option<ActivePicker>,
    help_open: bool,
    /// The diff area under the graph; None while it is closed (nothing is loaded then).
    diff: Option<DiffView>,
    focus: Focus,
    /// `/` search state per area, in `Focus` order (graph, files, patch).
    searches: [SearchState; 3],
    /// Commit whose file list is being loaded. At most one such job runs; when it ends, `sync_diff` asks for
    /// whatever is selected by then, so held-down keys do not pile up git processes.
    files_req: Option<String>,
    /// (commit, path) of the patch being loaded; same rule.
    diff_req: Option<(String, String)>,
    error: Option<String>,
    status: String,
    started: std::time::Instant,
    first_frame_logged: bool,
    /// Font file registered for Japanese text (for the `TGG_DEBUG_FONTS` report).
    font_used: Option<crate::fonts::Japanese>,
    /// Baseline gap measured on the first frame (before the correction), for the report.
    font_gap: f32,
}

/// Whether a commit matches a search: subject, author, hash or the name of a branch / tag on it.
/// The `s` overlay: loading, the state read when it was opened, or why that failed.
enum StatusView {
    Loading,
    Ready(WorkStatus),
    Failed(String),
}

/// Rows of the `s` overlay (label, text). Plain ASCII on purpose: no glyphs that a font might lack.
fn status_rows(s: &WorkStatus) -> Vec<(&'static str, String)> {
    let (upstream, sync) = match &s.upstream {
        Upstream::None => ("none".to_string(), "-".to_string()),
        Upstream::Gone(name) => (format!("gone: {name}"), "-".to_string()),
        Upstream::Tracking { name, ahead: 0, behind: 0 } => (name.clone(), "up to date".to_string()),
        Upstream::Tracking { name, ahead, behind } => {
            let parts: Vec<String> = [(*ahead, "ahead"), (*behind, "behind")].iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}")).collect();
            (name.clone(), parts.join(", "))
        }
    };
    let work = if s.is_clean() {
        "clean".to_string()
    } else {
        let parts: Vec<String> = [(s.changed, "changed"), (s.untracked, "untracked"), (s.conflicted, "conflicted")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, w)| format!("{n} {w}"))
            .collect();
        parts.join(", ")
    };
    vec![
        ("Branch", s.branch.clone().unwrap_or_else(|| "detached HEAD".to_string())),
        ("Upstream", upstream),
        ("Sync", sync),
        ("Working tree", work),
    ]
}

/// A branch name on a commit; `remote` for `origin/x`.
#[derive(Debug, PartialEq, Eq)]
struct BranchName {
    name: String,
    remote: bool,
}

/// Branches on `commit`, local ones first. HEAD and tags are not branches (`origin/HEAD` is already left out by the parser).
fn branch_names(commit: &Commit) -> Vec<BranchName> {
    let pick = |remote: bool| {
        commit.refs.iter().filter_map(move |r| match r {
            RefLabel::LocalBranch(n) if !remote => Some(BranchName { name: n.clone(), remote }),
            RefLabel::RemoteBranch(n) if remote => Some(BranchName { name: n.clone(), remote }),
            _ => None,
        })
    };
    pick(false).chain(pick(true)).collect()
}

fn remote_op_label(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Fetch => "Fetch",
        JobKind::Push => "Push",
        _ => "Pull",
    }
}

fn commit_matches(c: &Commit, q: &Query) -> bool {
    q.is_match(&c.subject)
        || q.is_match(&c.author)
        || q.is_match(&c.id)
        || c.refs.iter().any(|r| match r {
            RefLabel::LocalBranch(n) | RefLabel::RemoteBranch(n) | RefLabel::Tag(n) => q.is_match(n),
            RefLabel::Head => false,
        })
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl App {
    pub fn new(
        ctx: egui::Context,
        dirs: Option<Dirs>,
        arg_repo: Option<PathBuf>,
        started: std::time::Instant,
    ) -> Self {
        let (config, config_error) = match &dirs {
            Some(d) => config::load(&d.config),
            None => (Config::default(), None),
        };
        let state = dirs.as_ref().map(|d| State::load(&d.state)).unwrap_or_default();
        let cached = dirs.as_ref().and_then(|d| Cache::load(&d.cache));
        let max_graph_lanes = config.max_graph_lanes;

        let mut app = Self {
            runner: JobRunner::new(ctx.clone()),
            ctx,
            config,
            dirs,
            state,
            home: config::home_dir(),
            repo_list: cached.clone().unwrap_or_default(),
            scanning: false,
            repo: None,
            generation: 0,
            commits: Vec::new(),
            rows: Vec::new(),
            layout: Layout::new(),
            view: GraphView::new(max_graph_lanes),
            reselect: None,
            has_more: false,
            loading: false,
            op: None,
            cancel: None,
            picker: None,
            help_open: false,
            pending_push: None,
            status_view: None,
            diff: None,
            focus: Focus::Graph,
            searches: Default::default(),
            files_req: None,
            diff_req: None,
            error: None,
            status: String::new(),
            started,
            first_frame_logged: false,
            font_used: None,
            font_gap: 0.0,
        };
        if let Some(e) = config_error {
            app.error = Some(format!("Invalid config, using defaults: {e}"));
        }
        app.runner.spawn(None, Job::CheckGit);
        // An empty list is scanned again: it is what is cached before `roots` has been set up.
        if app.repo_list.is_empty() {
            app.start_scan();
        }

        let initial = match &arg_repo {
            Some(p) => repos::find_root(p),
            None => app.state.last_repo.as_deref().and_then(|p| repos::find_root(Path::new(p))),
        };
        match (initial, &arg_repo) {
            (Some(r), _) => app.open_repo(r),
            (None, Some(p)) => {
                app.error = Some(format!("Not a git repository: {}", p.display()));
                app.open_repo_picker();
            }
            (None, None) => app.open_repo_picker(),
        }
        app
    }

    /// Applies theme, text size and the Japanese font from the config. Not part of `new` so tests
    /// do not load a large font file for every app instance.
    pub fn apply_appearance(&mut self, ctx: &egui::Context) {
        ctx.set_theme(match self.config.theme {
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::Light => egui::ThemePreference::Light,
        });
        let size = self.config.font_size;
        ctx.all_styles_mut(|style| {
            for (text_style, font) in style.text_styles.iter_mut() {
                font.size = match text_style {
                    egui::TextStyle::Heading => size * 1.3,
                    egui::TextStyle::Small => size * 0.85,
                    _ => size,
                };
            }
        });
        self.font_used = crate::fonts::install_japanese_font(ctx, &self.config.font_path);
        if self.font_used.is_none() {
            self.status = "No Japanese font found; CJK text may not display.".into();
        }
    }

    /// egui centres the Japanese font's box on the line, so its baseline can sit off the Latin one.
    /// Measure the gap once the fonts are in effect and shift the Japanese glyphs by that much.
    fn align_japanese_font(&mut self) {
        let Some(font) = &self.font_used else { return };
        let size = self.config.font_size;
        self.font_gap = crate::fonts::baseline_gap(&self.ctx, size);
        if self.font_gap.abs() >= 0.5 {
            font.apply(&self.ctx, self.font_gap / size);
            self.ctx.request_repaint();
        }
    }

    /// `TGG_DEBUG_FONTS=1`: writes glyph baselines/ascents to `fonts-debug.log` next to `state.toml`
    /// (the Windows build has no console, so stderr is not usable).
    fn write_font_report(&self) {
        let report = crate::fonts::report(&self.ctx, self.font_used.as_ref().map(|f| f.path.as_str()), self.config.font_size, self.font_gap);
        if let Some(path) = self.dirs.as_ref().and_then(|d| d.state.parent()).map(|p| p.join("fonts-debug.log")) {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
            let _ = std::fs::write(path, report);
        }
    }

    fn start_scan(&mut self) {
        let roots = self.config.roots.iter().map(|r| config::expand_tilde(r)).collect();
        let extra = self.config.repos.iter().map(|r| config::expand_tilde(r)).collect();
        self.scanning = true;
        self.runner.spawn(None, Job::ScanRepos { roots, extra, depth: self.config.scan_depth });
    }

    fn short_path(&self, p: &Path) -> String {
        match self.home.as_deref().and_then(|h| p.strip_prefix(h).ok()) {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Some(rest) => format!("~/{}", rest.display()),
            None => p.display().to_string(),
        }
    }

    /// Switches to `path`, discarding everything shown for the previous repository.
    fn open_repo(&mut self, path: PathBuf) {
        self.generation += 1;
        self.commits.clear();
        self.rows.clear();
        self.layout = Layout::new();
        self.view = GraphView::new(self.config.max_graph_lanes);
        self.reselect = None;
        self.has_more = false;
        self.error = None;
        self.op = None;
        self.pending_push = None;
        self.status_view = None;
        if let Some(d) = &mut self.diff {
            d.reset("");
        }
        self.searches = Default::default();
        self.state.touch(&path, now_secs());
        self.save_state();
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("tgg - {name}")));
        self.repo = Some(path);
        self.request_page(0, true);
    }

    fn save_state(&mut self) {
        if let Some(d) = &self.dirs {
            if let Err(e) = self.state.save(&d.state) {
                self.status = format!("Could not save state: {e}");
            }
        }
    }

    /// Reloads from the first commit, keeping the old list on screen until the new one arrives.
    /// Bumps the generation so results of in-flight loads are ignored.
    fn reload(&mut self) {
        self.generation += 1;
        self.reselect = self.commits.get(self.view.selected()).map(|c| c.id.clone());
        self.error = None;
        self.request_page(0, true);
    }

    fn copy_branch_name(&mut self, name: &str) {
        self.ctx.copy_text(name.to_string());
        self.status = format!("Copied: {name}");
    }

    /// `Shift+Y`: copies the name of the branch on the selected commit; with several, asks which.
    fn start_copy_branch(&mut self) {
        let Some(commit) = self.commits.get(self.view.selected()) else { return };
        let mut names = branch_names(commit);
        match names.len() {
            0 => self.status = "No branch on this commit".to_string(),
            1 => {
                let only = names.remove(0);
                self.copy_branch_name(&only.name);
            }
            _ => {
                let items = names
                    .iter()
                    .map(|n| PickerItem {
                        text: n.name.clone(),
                        badge: Some(if n.remote { "remote" } else { "local" }),
                        marked: false,
                        priority: false,
                    })
                    .collect();
                let picker = Picker::new("Copy branch name", items, false);
                self.picker = Some(ActivePicker { kind: PickerKind::CopyBranch(names.into_iter().map(|n| n.name).collect()), picker });
            }
        }
    }

    /// `s`: opens the overlay and reads the state now, so it is never older than the key press.
    fn open_status(&mut self) {
        let Some(repo) = self.repo.clone() else { return };
        self.status_view = Some(StatusView::Loading);
        self.runner.spawn(Some(self.generation), Job::LoadStatus { repo });
    }

    fn request_page(&mut self, offset: usize, reset: bool) {
        let Some(repo) = self.repo.clone() else { return };
        self.loading = true;
        self.runner.spawn(Some(self.generation), Job::LoadLog { repo, offset, page_size: self.config.page_size, reset });
    }

    fn repo_picker_items(&self, ordered: &[PathBuf]) -> Vec<PickerItem> {
        ordered
            .iter()
            .map(|p| PickerItem {
                text: self.short_path(p),
                badge: None,
                marked: self.repo.as_deref() == Some(p.as_path()),
                priority: false,
            })
            .collect()
    }

    /// Where the user has to edit the settings, as shown in messages.
    fn config_label(&self) -> String {
        self.dirs.as_ref().map_or_else(|| "config.toml".to_string(), |d| self.short_path(&d.config))
    }

    fn repo_picker_note(&self) -> Option<String> {
        if self.scanning {
            Some("Scanning for repositories...".into())
        } else if self.config.roots.is_empty() && self.config.repos.is_empty() {
            Some(format!("No folders to search. Set `roots` in {}, then restart tgg.", self.config_label()))
        } else {
            Some(format!("No repositories found. Check `roots` in {}.", self.config_label()))
        }
    }

    fn open_repo_picker(&mut self) {
        let ordered = repos::order(&self.repo_list, &self.state.recent);
        let mut picker = Picker::new("Open repository", self.repo_picker_items(&ordered), true);
        picker.set_note(self.repo_picker_note());
        self.picker = Some(ActivePicker { kind: PickerKind::Repo(ordered), picker });
    }

    fn open_branch_picker(&mut self) {
        let Some(repo) = self.repo.clone() else { return };
        let mut picker = Picker::new("Switch branch", Vec::new(), false);
        picker.set_note(Some("Loading branches...".into()));
        self.picker = Some(ActivePicker { kind: PickerKind::Branch(Vec::new()), picker });
        let commit = self.commits.get(self.view.selected()).map(|c| c.id.clone());
        self.runner.spawn(Some(self.generation), Job::LoadBranches { repo, commit });
    }

    /// Starts fetch, pull or push on the current repository. Only one repository-changing operation runs at a time.
    /// `confirmed` is only meaningful for push: the user agreed to set an upstream.
    fn start_remote_op(&mut self, kind: JobKind, confirmed: bool) {
        let Some(repo) = self.repo.clone() else { return };
        if self.is_busy() {
            return;
        }
        let cancel = CancelToken::new();
        let (name, status, job) = match kind {
            JobKind::Fetch => ("fetch", "Fetching...", Job::Fetch { repo, cancel: cancel.clone() }),
            JobKind::Push => ("push", "Pushing...", Job::Push { repo, confirmed, cancel: cancel.clone() }),
            _ => ("pull", "Pulling...", Job::Pull { repo, cancel: cancel.clone() }),
        };
        self.status = if CancelToken::SUPPORTED { format!("{status} (Ctrl+C to cancel)") } else { status.to_string() };
        self.op = Some(name.to_string());
        self.cancel = Some(cancel);
        self.runner.spawn(Some(self.generation), job);
    }

    /// Ctrl+C: stops the running fetch / pull / push. The job then ends with `Cancelled`.
    fn cancel_remote_op(&mut self) {
        if !CancelToken::SUPPORTED || !matches!(self.op.as_deref(), Some("fetch" | "pull" | "push")) {
            return;
        }
        if let Some(c) = &self.cancel {
            c.cancel();
            self.status = "Cancelling...".to_string();
        }
    }

    /// While a push waits for consent to set an upstream, only Enter and Esc do anything.
    fn handle_push_confirm(&mut self, ui: &mut egui::Ui) {
        let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if enter {
            self.pending_push = None;
            self.start_remote_op(JobKind::Push, true);
        } else if esc {
            self.pending_push = None;
            self.status = "Push not started".to_string();
        }
    }

    /// Reports a running operation in the status bar; true if one is running.
    fn is_busy(&mut self) -> bool {
        match &self.op {
            Some(op) => {
                self.status = format!("Busy: {op} in progress");
                true
            }
            None => false,
        }
    }

    fn checkout(&mut self, branch: Branch, locals: Vec<String>) {
        let Some(repo) = self.repo.clone() else { return };
        if self.is_busy() {
            return;
        }
        if branch.kind == BranchKind::Local && branch.is_head {
            self.status = format!("Already on {}", branch.name);
            return;
        }
        self.status = format!("Switching to {}...", branch.name);
        self.op = Some("checkout".into());
        self.runner.spawn(Some(self.generation), Job::Checkout { repo, branch, locals });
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

    /// Opens the diff area (focus on the graph) or closes it, dropping what it showed.
    fn toggle_diff(&mut self) {
        self.focus = Focus::Graph;
        self.diff = if self.diff.is_some() { None } else { Some(DiffView::new()) };
        if self.diff.is_none() {
            // The file list and the patch are gone, and so are their searches.
            self.searches[Focus::Files.index()].clear();
            self.searches[Focus::Patch.index()].clear();
        }
    }

    /// The area the keys act on: the graph unless the diff is open and has the focus.
    fn area(&self) -> Focus {
        if self.diff.is_some() {
            self.focus
        } else {
            Focus::Graph
        }
    }

    /// Row the cursor is on in `area` (commit, file or patch line).
    fn area_position(&self, area: Focus) -> usize {
        match (area, &self.diff) {
            (Focus::Files, Some(d)) => d.selected_index(),
            (Focus::Patch, Some(d)) => d.patch_cursor(),
            _ => self.view.selected(),
        }
    }

    /// Moves the cursor of `area` to `row`.
    fn goto(&mut self, area: Focus, row: usize) {
        match (area, &mut self.diff) {
            (Focus::Files, Some(d)) => d.select_file(row),
            (Focus::Patch, Some(d)) => d.set_patch_cursor(row),
            _ => self.view.select(row, self.commits.len()),
        }
    }

    fn start_search(&mut self) {
        let area = self.area();
        let origin = self.area_position(area);
        self.searches[area.index()].start(origin);
    }

    /// `n` / `N`: the next or previous match in the focused area.
    fn search_step(&mut self, forward: bool) {
        let area = self.area();
        let pos = self.area_position(area);
        if let Some(row) = self.searches[area.index()].step(pos, forward) {
            self.goto(area, row);
        }
    }

    /// Keys while the search bar has the keyboard: `Enter` keeps the search, `Esc` cancels it and goes back.
    /// Typing is handled by the text field itself; nothing else is a command now.
    fn handle_search_keys(&mut self, ui: &mut egui::Ui) {
        let (enter, esc) = ui.input_mut(|i| {
            (i.consume_key(egui::Modifiers::NONE, egui::Key::Enter), i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        });
        let area = self.area();
        let search = &mut self.searches[area.index()];
        if esc {
            let origin = search.origin();
            search.clear();
            self.goto(area, origin);
        } else if enter {
            if search.query.is_empty() {
                search.clear();
            } else {
                search.commit();
            }
        }
    }

    /// Recomputes the matches of every visible search whose query or data changed, and while typing moves to
    /// the first match from where the search started.
    fn refresh_search(&mut self) {
        for area in Focus::ALL {
            let i = area.index();
            if !self.searches[i].visible() {
                continue;
            }
            let mut st = std::mem::take(&mut self.searches[i]);
            let moved = match (area, &self.diff) {
                (Focus::Graph, _) => {
                    let commits = &self.commits;
                    let stamp = (self.generation << 40) ^ commits.len() as u64;
                    st.refresh(stamp, |q| (0..commits.len()).filter(|&c| commit_matches(&commits[c], q)).collect())
                }
                (Focus::Files, Some(d)) => st.refresh(d.files_stamp(), |q| d.file_matches(q)),
                (Focus::Patch, Some(d)) => st.refresh(d.patch_stamp(), |q| d.patch_matches(q)),
                _ => false,
            };
            let target = (moved && st.editing).then(|| st.first_from(st.origin()).unwrap_or(st.origin()));
            self.searches[i] = st;
            if let Some(row) = target {
                self.goto(area, row);
            }
        }
    }

    /// Keeps the diff area on the selected commit: starts the next load that is missing, if none of that
    /// kind is running.
    fn sync_diff(&mut self) {
        let (Some(repo), Some(d)) = (self.repo.clone(), self.diff.as_mut()) else { return };
        let Some(commit) = self.commits.get(self.view.selected()) else { return };
        if d.commit() != commit.id {
            d.reset(&commit.id);
        }
        if d.needs_files() && self.files_req.is_none() {
            self.files_req = Some(commit.id.clone());
            self.runner.spawn(Some(self.generation), Job::LoadCommitFiles { repo, id: commit.id.clone() });
        } else if self.diff_req.is_none() {
            if let Some(file) = d.needs_diff().cloned() {
                self.diff_req = Some((commit.id.clone(), file.path.clone()));
                self.runner.spawn(Some(self.generation), Job::LoadFileDiff { repo, id: commit.id.clone(), file });
            }
        }
    }

    fn poll_jobs(&mut self) {
        while let Some(res) = self.runner.try_recv() {
            if res.generation.is_some_and(|g| g != self.generation) {
                // The request is over even though its result is unused; `sync_diff` asks again.
                match res.kind {
                    JobKind::CommitFiles => self.files_req = None,
                    JobKind::FileDiff => self.diff_req = None,
                    _ => {}
                }
                continue;
            }
            match res.output {
                Ok(JobOutput::Log { page, reset }) => {
                    self.loading = false;
                    self.has_more = page.has_more;
                    self.add_commits(page.commits, reset);
                }
                Ok(JobOutput::CommitFiles { id, files }) => {
                    self.files_req = None;
                    if let Some(d) = &mut self.diff {
                        d.set_files(&id, files);
                    }
                }
                Ok(JobOutput::FileDiff { id, path, diff }) => {
                    self.diff_req = None;
                    if let Some(d) = &mut self.diff {
                        d.set_diff(&id, &path, diff);
                    }
                }
                Ok(JobOutput::Status(s)) => {
                    // Dropped if the overlay was closed meanwhile.
                    if self.status_view.is_some() {
                        self.status_view = Some(StatusView::Ready(s));
                    }
                }
                Ok(JobOutput::GitVersion(v)) => self.status = v,
                Ok(JobOutput::Repos(found)) => {
                    self.scanning = false;
                    if let Some(d) = &self.dirs {
                        if let Err(e) = Cache::save(&d.cache, &found) {
                            self.status = format!("Could not save repository cache: {e}");
                        }
                    }
                    self.repo_list = found;
                    self.refresh_repo_picker();
                }
                Ok(JobOutput::Branches(branches)) => {
                    if let Some(ActivePicker { kind: kind @ PickerKind::Branch(_), picker }) = &mut self.picker {
                        let items = branches
                            .iter()
                            .map(|b| PickerItem {
                                text: b.name.clone(),
                                badge: Some(if b.kind == BranchKind::Local { "local" } else { "remote" }),
                                marked: b.is_head,
                                priority: b.contains,
                            })
                            .collect();
                        picker.set_legend(branches.iter().any(|b| b.contains).then(|| "\u{2022} contains the selected commit".to_string()));
                        picker.set_items(items);
                        picker.set_note(Some("No branches".into()));
                        *kind = PickerKind::Branch(branches);
                    }
                }
                Ok(JobOutput::OpDone(summary)) => {
                    let what = match self.op.as_deref() {
                        Some("fetch") => "Fetch",
                        Some("push") => "Push",
                        _ => "Pull",
                    };
                    self.op = None;
                    self.status = format!("{what}: {summary}");
                    self.reload();
                }
                Ok(JobOutput::OpSkipped(why)) => {
                    // Nothing changed, so there is nothing to reload and no error to show.
                    self.op = None;
                    self.status = why;
                }
                Ok(JobOutput::PushNeedsUpstream { branch, remote }) => {
                    // Nothing ran yet; wait for Enter / Esc in `handle_push_confirm`.
                    self.op = None;
                    self.status = String::new();
                    self.pending_push = Some((branch, remote));
                }
                Ok(JobOutput::Switched(name)) => {
                    self.op = None;
                    self.status = format!("Switched to {name}");
                    self.reload();
                }
                Err(e) => match res.kind {
                    JobKind::Fetch | JobKind::Pull | JobKind::Push if matches!(e, GitError::Cancelled) => {
                        // Asked for by the user: not an error, but the repository may have changed.
                        let what = remote_op_label(res.kind);
                        self.op = None;
                        self.status = format!("{what} cancelled");
                        self.reload();
                    }
                    JobKind::Checkout | JobKind::Fetch | JobKind::Pull | JobKind::Push => {
                        let what = if res.kind == JobKind::Checkout { "Checkout" } else { remote_op_label(res.kind) };
                        self.op = None;
                        self.status = format!("{what} failed");
                        // Reload first: it clears the error, which is set right after.
                        self.reload();
                        self.error = Some(e.user_message());
                    }
                    JobKind::CommitFiles => {
                        let req = self.files_req.take();
                        if let Some(d) = self.diff.as_mut().filter(|d| req.as_deref() == Some(d.commit())) {
                            d.set_error(e.to_string());
                        }
                    }
                    JobKind::FileDiff => {
                        let req = self.diff_req.take();
                        if let Some(d) = self.diff.as_mut().filter(|d| req.as_ref().is_some_and(|(id, _)| id == d.commit())) {
                            d.set_error(e.to_string());
                        }
                    }
                    JobKind::Scan => self.scanning = false,
                    JobKind::Status => {
                        if self.status_view.is_some() {
                            self.status_view = Some(StatusView::Failed(e.to_string()));
                        }
                    }
                    JobKind::Branches => {
                        if let Some(p) = &mut self.picker {
                            p.picker.set_note(Some(format!("Could not list branches: {e}")));
                        }
                    }
                    JobKind::Log | JobKind::Git => {
                        self.loading = false;
                        self.error = Some(e.user_message());
                    }
                },
            }
        }
    }

    /// Re-fills an open repository picker after the repository list changed.
    fn refresh_repo_picker(&mut self) {
        let ordered = repos::order(&self.repo_list, &self.state.recent);
        let items = self.repo_picker_items(&ordered);
        let note = self.repo_picker_note();
        if let Some(ActivePicker { kind: kind @ PickerKind::Repo(_), picker }) = &mut self.picker {
            picker.set_items(items);
            picker.set_note(note);
            *kind = PickerKind::Repo(ordered);
        }
    }

    fn handle_picker(&mut self) {
        let Some(active) = &mut self.picker else { return };
        let event = active.picker.show(&self.ctx);
        match event {
            PickerEvent::None => {}
            PickerEvent::Cancel => self.picker = None,
            PickerEvent::Rescan => {
                if !self.scanning {
                    self.start_scan();
                }
                self.refresh_repo_picker();
            }
            PickerEvent::Chosen(i) => {
                let Some(active) = self.picker.take() else { return };
                match active.kind {
                    PickerKind::Repo(paths) => {
                        if let Some(p) = paths.get(i).cloned() {
                            if repos::find_root(&p).is_some() {
                                self.open_repo(p);
                            } else {
                                self.error = Some(format!("Not a git repository: {}", p.display()));
                            }
                        }
                    }
                    PickerKind::CopyBranch(names) => {
                        if let Some(name) = names.get(i) {
                            self.copy_branch_name(name);
                        }
                    }
                    PickerKind::Branch(branches) => {
                        if let Some(b) = branches.get(i).cloned() {
                            let locals = branches
                                .iter()
                                .filter(|b| b.kind == BranchKind::Local)
                                .map(|b| b.name.clone())
                                .collect();
                            self.checkout(b, locals);
                        }
                    }
                }
            }
        }
    }
}

impl App {
    /// Keys of the main screen (no picker, help or search bar has the keyboard).
    fn handle_main_keys(&mut self, ui: &mut egui::Ui) {
        // The app tracks which area has the keyboard itself. egui's own widget focus must stay empty: it moves
        // on every `Tab`, and a focused widget (row, resize handle) would also react to `Space` and the arrows.
        ui.ctx().memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        // Ctrl+C reaches egui as `Event::Copy` (measured on X11: no `Key(C)` press); a `Key` press is accepted too.
        let cancel = ui.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Copy)) || (i.modifiers.ctrl && i.key_pressed(egui::Key::C))
        });
        if cancel {
            self.cancel_remote_op();
        }
        let (repo_picker, branch_picker, reload, esc, fetch, pull, push, status, copy_branch, show_help, toggle_diff, step) = ui.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::P),
                i.modifiers.ctrl && i.key_pressed(egui::Key::B),
                (i.modifiers.is_none() || i.modifiers.matches_exact(egui::Modifiers::CTRL)) && i.key_pressed(egui::Key::R),
                i.key_pressed(egui::Key::Escape),
                i.modifiers.is_none() && i.key_pressed(egui::Key::F),
                i.modifiers.is_none() && i.key_pressed(egui::Key::P),
                i.modifiers.matches_exact(egui::Modifiers::SHIFT) && i.key_pressed(egui::Key::P),
                i.modifiers.is_none() && i.key_pressed(egui::Key::S),
                i.modifiers.matches_exact(egui::Modifiers::SHIFT) && i.key_pressed(egui::Key::Y),
                // `?` needs Shift on most layouts, so modifiers are not checked here.
                i.key_pressed(egui::Key::Questionmark) || i.key_pressed(egui::Key::F1),
                i.modifiers.is_none() && i.key_pressed(egui::Key::D),
                // `n` / `N`: the next / previous search match (forward unless Shift is held).
                (i.key_pressed(egui::Key::N) && !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.command).then_some(!i.modifiers.shift),
            )
        });
        // `/` starts a search. The same keypress also arrives as text and must not end up in the search field.
        let slash = ui.input_mut(|i| {
            let hit = i.consume_key(egui::Modifiers::NONE, egui::Key::Slash);
            if hit {
                i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/"));
            }
            hit
        });
        if show_help {
            self.help_open = true;
        } else if repo_picker {
            self.open_repo_picker();
        } else if branch_picker {
            self.open_branch_picker();
        } else if reload {
            self.reload();
        } else if fetch {
            self.start_remote_op(JobKind::Fetch, false);
        } else if pull {
            self.start_remote_op(JobKind::Pull, false);
        } else if push {
            self.start_remote_op(JobKind::Push, false);
        } else if status {
            self.open_status();
        } else if copy_branch {
            self.start_copy_branch();
        } else if toggle_diff {
            self.toggle_diff();
        } else if slash {
            self.start_search();
        } else if let Some(forward) = step {
            self.search_step(forward);
        } else if esc {
            let area = self.area();
            if self.error.is_some() {
                self.error = None;
            } else if self.searches[area.index()].visible() {
                self.searches[area.index()].clear();
            } else if self.diff.is_some() {
                self.toggle_diff();
            }
        }
        // Tab / Shift+Tab move the focus graph -> files -> patch (and back) only while the diff area is open;
        // they are consumed so egui does not use them to move widget focus. Shift+Tab is taken first because
        // `consume_key` ignores an extra Shift.
        if self.diff.is_some() {
            let (back, forward) = ui.input_mut(|i| {
                let back = i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab);
                (back, !back && i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
            });
            if back || forward {
                self.focus = self.focus.cycle(forward);
            }
        }
        let nav = NavKeys::read(ui.ctx());
        match (&mut self.diff, self.focus) {
            (Some(d), Focus::Files) => d.navigate_files(&nav),
            (Some(d), Focus::Patch) => d.navigate_patch(&nav),
            _ => self.view.navigate(&nav, self.commits.len()),
        }
        if nav.copy {
            if let Some(c) = self.commits.get(self.view.selected()) {
                let hash = c.id.clone();
                self.status = format!("Copied {}", &hash[..hash.len().min(12)]);
                ui.ctx().copy_text(hash);
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.update(ui);
    }
}

impl App {
    /// One UI pass. Separate from `eframe::App::ui` so tests can drive it without an eframe window.
    pub fn update(&mut self, ui: &mut egui::Ui) {
        if !self.first_frame_logged {
            self.first_frame_logged = true;
            if std::env::var_os("TGG_TIMING").is_some() {
                eprintln!("first frame: {:?} after process start", self.started.elapsed());
            }
            self.align_japanese_font();
            if std::env::var_os("TGG_DEBUG_FONTS").is_some() {
                self.write_font_report();
            }
        }
        self.poll_jobs();

        if self.help_open {
            let close = ui.input(|i| {
                i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Questionmark) || i.key_pressed(egui::Key::F1)
            });
            if close {
                self.help_open = false;
            } else {
                help::show(ui.ctx());
            }
        } else if let Some(view) = &self.status_view {
            let close = ui.input(|i| i.key_pressed(egui::Key::Escape) || (i.modifiers.is_none() && i.key_pressed(egui::Key::S)));
            if close {
                self.status_view = None;
            } else {
                match view {
                    StatusView::Loading => status_popup::show(ui.ctx(), Content::Loading),
                    StatusView::Failed(why) => status_popup::show(ui.ctx(), Content::Failed(why)),
                    StatusView::Ready(s) => status_popup::show(ui.ctx(), Content::Rows { rows: &status_rows(s), dirty: !s.is_clean() }),
                }
            }
        } else if self.pending_push.is_some() {
            self.handle_push_confirm(ui);
        } else if self.picker.is_some() {
            self.handle_picker();
        } else if self.searches[self.area().index()].editing {
            self.handle_search_keys(ui);
        } else {
            self.handle_main_keys(ui);
        }
        self.refresh_search();
        // Ctrl+P / Ctrl+B also work while the other picker is open.
        if self.picker.is_some() {
            let (repo_picker, branch_picker) = ui.input(|i| {
                (i.modifiers.ctrl && i.key_pressed(egui::Key::P), i.modifiers.ctrl && i.key_pressed(egui::Key::B))
            });
            if repo_picker {
                self.open_repo_picker();
            } else if branch_picker {
                self.open_branch_picker();
            }
        }

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.repo {
                    Some(r) => ui.label(self.short_path(r)),
                    None => ui.label("No repository (Ctrl+P to open one)"),
                };
                if self.loading || self.op.is_some() {
                    ui.spinner();
                }
                ui.label(format!("{} commits", self.commits.len()));
                ui.label(&self.status);
            });
        });

        let area = self.area();
        if self.searches[area.index()].visible() {
            let pos = self.area_position(area);
            let (label, note) = match area {
                Focus::Graph => (
                    "Commits",
                    Some(format!(
                        "{} loaded commits searched{}",
                        self.commits.len(),
                        if self.has_more { " (more are not loaded yet)" } else { "" }
                    )),
                ),
                Focus::Files => ("Files", None),
                Focus::Patch => ("Patch", None),
            };
            egui::Panel::bottom("search")
                .show(ui, |ui| search::show_bar(ui, label, &mut self.searches[area.index()], pos, note.as_deref()));
        }

        if let Some((branch, remote)) = &self.pending_push {
            egui::Panel::bottom("push_confirm").show(ui, |ui| {
                ui.label(format!("Push '{branch}' to '{remote}' and set it as upstream?"));
                ui.weak("Enter: push    Esc: cancel");
            });
        }

        if let Some(err) = self.error.clone() {
            egui::Panel::bottom("error").show(ui, |ui| {
                ui.weak("(Esc to dismiss)");
                ui.colored_label(ui.visuals().error_fg_color, err);
            });
        }

        self.sync_diff();
        if let Some(d) = &mut self.diff {
            // The graph keeps 5 rows by default (3 at the least) and the diff gets the rest.
            let avail = ui.available_height();
            let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
            let frame = 24.0;
            let max = (avail - (row_h * 3.0 + frame)).max(120.0);
            let default = (avail - (row_h * 5.0 + frame)).clamp(120.0_f32.min(max), max);
            let commit = self.commits.get(self.view.selected());
            let (focus, files_hits, patch_hits) = (self.focus, self.searches[1].matches(), self.searches[2].matches());
            egui::Panel::bottom("diff")
                .resizable(true)
                .default_size(default)
                .min_size(120.0_f32.min(avail * 0.5))
                .max_size(max)
                .show(ui, |ui| d.show(ui, commit, focus, files_hits, patch_hits));
        }

        egui::CentralPanel::default_margins().show(ui, |ui| {
            let out = self.view.show(ui, &self.commits, &self.rows, self.layout.max_lanes(), self.searches[0].matches());
            if self.diff.is_some() && self.focus == Focus::Graph {
                // Outline the whole graph, like the focused areas of the diff.
                let outline = egui::Stroke::new(2.0, ui.visuals().selection.stroke.color);
                ui.painter().rect_stroke(ui.max_rect().expand(3.0), 0.0, outline, egui::StrokeKind::Inside);
            }
            let total = self.commits.len();
            if self.has_more && !self.loading && out.visible_end + PREFETCH_ROWS >= total {
                self.request_page(total, false);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::{commit, git};
    use crate::config::Dirs;
    use egui::{Event, Key, Modifiers};
    use std::time::{Duration, Instant};

    /// Temporary repositories and a private TGG_HOME-style settings folder.
    struct Fixture {
        _tmp: tempfile::TempDir,
        dirs: Dirs,
        work: PathBuf,
        other: PathBuf,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = crate::repos::strip_verbatim(&tmp.path().canonicalize().unwrap());
        let proj = root.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        git(&proj, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&proj, &["clone", "-q", "remote.git", "work"]);
        let work = proj.join("work");
        commit(&work, "base");
        git(&work, &["push", "-q", "origin", "main"]);
        git(&work, &["switch", "-q", "-c", "feat/x"]);
        std::fs::write(work.join("f.txt"), "one\n").unwrap();
        git(&work, &["add", "f.txt"]);
        git(&work, &["commit", "-q", "-m", "feat: add f.txt"]);
        git(&work, &["push", "-q", "origin", "feat/x"]);
        git(&work, &["switch", "-q", "main"]);
        git(&work, &["branch", "-q", "-D", "feat/x"]);
        git(&work, &["fetch", "-q", "--all"]);
        let other = proj.join("other");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["init", "-q", "-b", "main"]);
        commit(&other, "日本語の件名");

        let dirs = Dirs::under(&root.join("tgg-home"));
        std::fs::create_dir_all(root.join("tgg-home")).unwrap();
        std::fs::write(&dirs.config, format!("roots = [{:?}]\nscan_depth = 2\n", proj.to_string_lossy())).unwrap();
        Fixture { _tmp: tmp, dirs, work, other }
    }

    struct Harness {
        ctx: egui::Context,
        app: App,
        /// Everything the app asked the clipboard to hold, oldest first.
        copied: Vec<String>,
    }

    impl Harness {
        fn new(dirs: &Dirs, arg: Option<PathBuf>) -> Self {
            let ctx = egui::Context::default();
            let app = App::new(ctx.clone(), Some(dirs.clone()), arg, Instant::now());
            let mut h = Self { ctx, app, copied: Vec::new() };
            h.frame(vec![]);
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let mut out = self.ctx.run_ui(input, |ui| app.update(ui));
            // Nothing paints in tests; egui panics if pending texture uploads are dropped unhandled.
            out.textures_delta.clear();
            for c in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(t) = c {
                    self.copied.push(t.clone());
                }
            }
        }

        /// Runs frames until `cond` holds (background jobs finish between frames).
        fn settle(&mut self, what: &str, cond: impl Fn(&App) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !cond(&self.app) {
                assert!(Instant::now() < deadline, "timed out waiting for: {what}");
                self.frame(vec![]);
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn press(&mut self, key: Key, modifiers: Modifiers) {
            let ev = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers };
            // Held modifiers reach egui as their own event (winit sends it before the key).
            self.frame(vec![Event::ModifiersChanged(modifiers), ev(true), ev(false)]);
            self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }

        /// `/` as a real keyboard delivers it: the key and the text it produces.
        fn press_slash(&mut self) {
            let ev = |pressed| Event::Key {
                key: Key::Slash,
                physical_key: Some(Key::Slash),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![ev(true), Event::Text("/".to_string()), ev(false)]);
            self.frame(vec![]);
        }

        fn type_text(&mut self, text: &str) {
            self.frame(vec![Event::Text(text.to_string())]);
            self.frame(vec![]);
        }
    }

    fn head_branch(repo: &Path) -> String {
        git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).trim().to_string()
    }

    fn picker_branches(app: &App) -> usize {
        match &app.picker {
            Some(ActivePicker { kind: PickerKind::Branch(b), .. }) => b.len(),
            _ => 0,
        }
    }

    #[test]
    fn first_run_scans_and_lists_repositories_in_a_picker() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, None);
        assert!(h.app.picker.is_some(), "the repository picker opens when there is nothing to restore");
        h.settle("scan result", |a| a.repo_list.len() == 2);
        assert!(!h.app.scanning);
        assert!(f.dirs.cache.exists(), "scan result is cached");
        h.settle("picker filled", |a| matches!(&a.picker, Some(ActivePicker { kind: PickerKind::Repo(p), .. }) if p.len() == 2));
    }

    #[test]
    fn without_roots_nothing_is_searched_until_they_are_set_and_tgg_restarted() {
        let f = fixture();
        let configured = std::fs::read_to_string(&f.dirs.config).unwrap();
        std::fs::remove_file(&f.dirs.config).unwrap();

        let mut h = Harness::new(&f.dirs, None);
        h.settle("empty scan", |a| !a.scanning);
        assert!(h.app.repo_list.is_empty());
        let note = h.app.repo_picker_note().unwrap();
        assert!(note.starts_with("No folders to search. Set `roots` in "), "{note}");
        assert!(note.contains("config.toml"), "{note}");

        // The empty result is cached, but must not keep the new roots from being searched.
        std::fs::write(&f.dirs.config, configured).unwrap();
        let mut h2 = Harness::new(&f.dirs, None);
        h2.settle("scan result", |a| a.repo_list.len() == 2);
    }

    #[test]
    fn choosing_a_repository_opens_it_and_is_remembered() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, None);
        h.settle("picker filled", |a| matches!(&a.picker, Some(ActivePicker { kind: PickerKind::Repo(p), .. }) if p.len() == 2));
        h.press_slash();
        h.type_text("work");
        h.press(Key::Enter, Modifiers::NONE);
        assert_eq!(h.app.repo.as_deref(), Some(f.work.as_path()));
        assert!(h.app.picker.is_none());
        h.settle("history loaded", |a| !a.commits.is_empty());
        assert!(h.app.commits.iter().any(|c| c.subject == "base"));
        assert_eq!(State::load(&f.dirs.state).last_repo.as_deref(), Some(f.work.to_str().unwrap()));

        // Restarting restores the repository and reads the cache instead of scanning again.
        let h2 = Harness::new(&f.dirs, None);
        assert_eq!(h2.app.repo.as_deref(), Some(f.work.as_path()));
        assert!(h2.app.picker.is_none());
        assert!(!h2.app.scanning);
    }

    #[test]
    fn argument_wins_over_last_repository_and_bad_argument_reports_error() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.other.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        assert_eq!(h.app.repo.as_deref(), Some(f.other.as_path()));
        assert_eq!(h.app.commits[0].subject, "日本語の件名");

        let bad = f.dirs.config.parent().unwrap().to_path_buf();
        let h2 = Harness::new(&f.dirs, Some(bad));
        assert!(h2.app.error.as_deref().is_some_and(|e| e.contains("Not a git repository")));
        assert!(h2.app.picker.is_some());
    }

    #[test]
    fn switching_repositories_drops_results_of_the_previous_one() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.app.open_repo(f.other.clone()); // before work's history has been applied
        h.settle("history loaded", |a| !a.commits.is_empty() && !a.loading);
        assert_eq!(h.app.repo.as_deref(), Some(f.other.as_path()));
        assert_eq!(h.app.commits.len(), 1);
        assert_eq!(h.app.commits[0].subject, "日本語の件名");
    }

    #[test]
    fn checkout_failure_shows_git_message_then_success_tracks_the_remote_branch() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        // An untracked file that the target branch would overwrite makes git refuse.
        std::fs::write(f.work.join("f.txt"), "local edit\n").unwrap();

        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        h.press_slash();
        h.type_text("origin/feat");
        h.press(Key::Enter, Modifiers::NONE);
        h.settle("checkout finished", |a| a.op.is_none() && a.error.is_some());
        let err = h.app.error.clone().unwrap();
        assert!(err.contains("f.txt"), "{err}");
        assert_eq!(head_branch(&f.work), "main");

        // Esc dismisses the error panel.
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.error.is_none());

        std::fs::remove_file(f.work.join("f.txt")).unwrap();
        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        h.press_slash();
        h.type_text("origin/feat");
        h.press(Key::Enter, Modifiers::NONE);
        h.settle("switched", |a| a.op.is_none() && a.status.starts_with("Switched to"));
        assert_eq!(head_branch(&f.work), "feat/x");
        assert!(h.app.error.is_none());
        h.settle("history reloaded", |a| a.commits.iter().any(|c| c.subject == "feat: add f.txt" && c.is_head()));
        assert_eq!(git(&f.work, &["rev-parse", "--abbrev-ref", "feat/x@{upstream}"]).trim(), "origin/feat/x");
    }

    #[test]
    fn escape_closes_a_picker_without_side_effects() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::P, Modifiers::CTRL);
        assert!(h.app.picker.is_some());
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.picker.is_none());
        assert_eq!(h.app.repo.as_deref(), Some(f.work.as_path()));
    }

    #[test]
    fn reload_picks_up_a_branch_switched_by_another_tool() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        let on = |a: &App, name: &str| {
            a.commits.iter().any(|c| c.is_head() && c.refs.contains(&crate::git::parse::RefLabel::LocalBranch(name.into())))
        };
        assert!(on(&h.app, "main"));

        git(&f.work, &["switch", "-q", "-c", "external-a"]);
        h.press(Key::R, Modifiers::CTRL);
        h.settle("Ctrl+R reload", |a| on(a, "external-a"));

        git(&f.work, &["switch", "-q", "-c", "external-b"]);
        h.press(Key::R, Modifiers::NONE);
        h.settle("r reload", |a| on(a, "external-b"));
    }

    /// Another clone of the fixture's remote, used to advance it behind the app's back.
    fn peer_pushes(f: &Fixture, subject: &str) {
        let proj = f.work.parent().unwrap();
        let peer = proj.join("peer-clone");
        if !peer.exists() {
            git(proj, &["clone", "-q", "remote.git", "peer-clone"]);
        }
        git(&peer, &["pull", "-q", "--ff-only"]);
        commit(&peer, subject);
        git(&peer, &["push", "-q", "origin", "main"]);
    }

    fn has_subject(a: &App, subject: &str) -> bool {
        a.commits.iter().any(|c| c.subject == subject)
    }

    #[test]
    fn f_fetches_and_shows_the_new_remote_commit() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        peer_pushes(&f, "from peer");
        assert!(!has_subject(&h.app, "from peer"));

        h.press(Key::F, Modifiers::NONE);
        assert!(h.app.op.is_some(), "an operation is shown as running right after the key");
        h.settle("fetch finished", |a| a.op.is_none() && a.status.starts_with("Fetch:"));
        h.settle("graph reloaded", |a| has_subject(a, "from peer"));
        assert_eq!(head_branch(&f.work), "main");
        assert!(h.app.error.is_none());
        // fetch alone leaves the checked out branch where it was
        assert!(!h.app.commits.iter().any(|c| c.subject == "from peer" && c.is_head()));
    }

    /// A git:// server that accepts connections and never answers, like a network that went silent.
    /// The receiver gets a message for every connection git makes.
    #[cfg(unix)]
    fn silent_server() -> (u16, std::sync::mpsc::Receiver<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for conn in listener.incoming().flatten() {
                held.push(conn);
                let _ = tx.send(());
            }
        });
        (port, rx)
    }

    #[cfg(unix)]
    #[test]
    fn ctrl_c_cancels_a_fetch_that_never_gets_an_answer() {
        use std::time::Duration;
        let f = fixture();
        let (port, connected) = silent_server();
        git(&f.work, &["remote", "add", "silent", &format!("git://127.0.0.1:{port}/x.git")]);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());

        // Nothing is running: Ctrl+C is not a command.
        let before = h.app.status.clone();
        h.frame(vec![Event::Copy]);
        assert_eq!(h.app.status, before);

        h.press(Key::F, Modifiers::NONE);
        assert!(h.app.status.contains("Ctrl+C to cancel"), "{}", h.app.status);
        connected.recv_timeout(Duration::from_secs(20)).expect("git connected to the silent server");
        assert!(h.app.op.is_some(), "still running while the server is silent");

        // Ctrl+C arrives as `Event::Copy` (measured on X11).
        h.frame(vec![Event::Copy]);
        assert_eq!(h.app.status, "Cancelling...");
        h.settle("fetch cancelled", |a| a.op.is_none() && a.status == "Fetch cancelled");
        assert!(h.app.error.is_none(), "cancelling is not an error: {:?}", h.app.error);
        h.settle("graph reloaded", |a| !a.commits.is_empty() && !a.loading);

        // A new fetch can be started afterwards.
        h.press(Key::F, Modifiers::NONE);
        assert!(h.app.op.is_some());
        connected.recv_timeout(Duration::from_secs(20)).expect("second connection");
        h.frame(vec![Event::Copy]);
        h.settle("second fetch cancelled", |a| a.op.is_none() && a.status == "Fetch cancelled");
    }

    #[test]
    fn p_fast_forwards_the_current_branch() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        peer_pushes(&f, "from peer");

        h.press(Key::P, Modifiers::NONE);
        h.settle("pull finished", |a| a.op.is_none() && a.status.starts_with("Pull:"));
        h.settle("graph reloaded", |a| a.commits.iter().any(|c| c.subject == "from peer" && c.is_head()));
        assert!(h.app.error.is_none());
    }

    #[test]
    fn p_on_diverged_history_shows_git_error_and_changes_nothing() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        commit(&f.work, "local side");
        peer_pushes(&f, "remote side");
        let before = git(&f.work, &["rev-parse", "HEAD"]);

        h.press(Key::P, Modifiers::NONE);
        h.settle("pull finished", |a| a.op.is_none() && a.status == "Pull failed");
        let err = h.app.error.clone().expect("an error is shown");
        assert!(err.contains("fast-forward"), "{err}");
        assert_eq!(git(&f.work, &["rev-parse", "HEAD"]), before);
        assert!(!f.work.join(".git/MERGE_HEAD").exists());

        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.error.is_none());
    }

    fn remote_main(f: &Fixture) -> String {
        git(&f.work, &["ls-remote", "origin", "refs/heads/main"]).split_whitespace().next().unwrap_or("").to_string()
    }

    #[test]
    fn shift_p_pushes_the_current_branch_and_plain_p_does_not() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        commit(&f.work, "to push");
        h.press(Key::R, Modifiers::NONE);
        h.settle("reloaded", |a| has_subject(a, "to push"));

        h.press(Key::P, Modifiers::SHIFT);
        h.settle("push finished", |a| a.op.is_none() && a.status.starts_with("Push:"));
        assert_eq!(remote_main(&f), git(&f.work, &["rev-parse", "HEAD"]).trim());
        assert!(h.app.error.is_none());
        // Nothing left to send.
        h.press(Key::P, Modifiers::SHIFT);
        h.settle("push skipped", |a| a.op.is_none() && a.status.starts_with("Already up to date"));
    }

    #[test]
    fn push_without_upstream_waits_for_enter_and_esc_starts_nothing() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        git(&f.work, &["switch", "-q", "-c", "topic"]);
        commit(&f.work, "on topic");
        h.press(Key::R, Modifiers::NONE);
        h.settle("reloaded", |a| has_subject(a, "on topic"));

        h.press(Key::P, Modifiers::SHIFT);
        h.settle("confirmation asked", |a| a.pending_push.is_some());
        assert_eq!(h.app.pending_push, Some(("topic".to_string(), "origin".to_string())));
        assert!(git(&f.work, &["ls-remote", "origin", "refs/heads/topic"]).trim().is_empty());
        // Other keys are ignored while the question is open.
        h.press(Key::F, Modifiers::NONE);
        assert!(h.app.op.is_none());

        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.pending_push.is_none());
        assert_eq!(h.app.status, "Push not started");
        assert!(git(&f.work, &["ls-remote", "origin", "refs/heads/topic"]).trim().is_empty());

        h.press(Key::P, Modifiers::SHIFT);
        h.settle("confirmation asked again", |a| a.pending_push.is_some());
        h.press(Key::Enter, Modifiers::NONE);
        h.settle("push finished", |a| a.op.is_none() && a.pending_push.is_none() && a.status.starts_with("Push:"));
        assert!(!git(&f.work, &["ls-remote", "origin", "refs/heads/topic"]).trim().is_empty());
        assert_eq!(git(&f.work, &["rev-parse", "--abbrev-ref", "topic@{upstream}"]).trim(), "origin/topic");
    }

    #[test]
    fn a_rejected_push_shows_git_error_and_leaves_the_remote_alone() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        peer_pushes(&f, "remote side");
        let theirs = remote_main(&f);
        commit(&f.work, "local side");
        h.press(Key::R, Modifiers::NONE);
        h.settle("reloaded", |a| has_subject(a, "local side"));

        h.press(Key::P, Modifiers::SHIFT);
        h.settle("push failed", |a| a.op.is_none() && a.status == "Push failed");
        assert!(h.app.error.is_some());
        assert_eq!(remote_main(&f), theirs);
    }

    fn ready(a: &App) -> Option<WorkStatus> {
        match &a.status_view {
            Some(StatusView::Ready(s)) => Some(s.clone()),
            _ => None,
        }
    }

    #[test]
    fn s_opens_the_overlay_with_the_state_read_at_that_moment_and_esc_or_s_closes_it() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        assert!(h.app.status_view.is_none(), "nothing is read until asked");

        h.press(Key::S, Modifiers::NONE);
        assert!(matches!(h.app.status_view, Some(StatusView::Loading)));
        h.settle("state read", |a| ready(a).is_some());
        let s = ready(&h.app).unwrap();
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert!(s.is_clean());
        h.press(Key::S, Modifiers::NONE);
        assert!(h.app.status_view.is_none());

        // Changes made elsewhere show up without a reload, because it is read again on each `s`.
        std::fs::write(f.work.join("scratch.txt"), "x").unwrap();
        commit(&f.work, "local");
        h.press(Key::S, Modifiers::NONE);
        h.settle("state read again", |a| {
            ready(a).is_some_and(|s| s.untracked == 1 && s.upstream == Upstream::Tracking { name: "origin/main".into(), ahead: 1, behind: 0 })
        });
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.status_view.is_none());
    }

    #[test]
    fn other_keys_do_nothing_while_the_status_overlay_is_open() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::S, Modifiers::NONE);
        h.settle("state read", |a| ready(a).is_some());
        h.press(Key::F, Modifiers::NONE);
        h.press(Key::P, Modifiers::SHIFT);
        h.press(Key::P, Modifiers::CTRL);
        assert!(h.app.op.is_none() && h.app.picker.is_none() && h.app.pending_push.is_none());
        assert!(h.app.status_view.is_some());
    }

    #[test]
    fn a_result_that_arrives_after_the_overlay_was_closed_is_dropped() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::S, Modifiers::NONE);
        h.press(Key::Escape, Modifiers::NONE);
        std::thread::sleep(Duration::from_millis(300));
        h.frame(vec![]);
        assert!(h.app.status_view.is_none(), "a late result must not reopen it");
    }

    #[test]
    fn switching_repository_closes_the_status_overlay() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::S, Modifiers::NONE);
        h.settle("state read", |a| ready(a).is_some());
        h.app.open_repo(f.other.clone());
        assert!(h.app.status_view.is_none());
    }

    #[test]
    fn status_rows_read_as_a_table() {
        let s = |branch: Option<&str>, upstream, changed, untracked, conflicted| WorkStatus {
            branch: branch.map(String::from),
            upstream,
            changed,
            untracked,
            conflicted,
        };
        let t = |ahead, behind| Upstream::Tracking { name: "origin/main".into(), ahead, behind };
        let rows = |s: &WorkStatus| status_rows(s).into_iter().map(|(_, v)| v).collect::<Vec<_>>();
        assert_eq!(rows(&s(Some("main"), t(0, 0), 0, 0, 0)), ["main", "origin/main", "up to date", "clean"]);
        assert_eq!(rows(&s(Some("main"), t(2, 1), 3, 2, 0)), ["main", "origin/main", "2 ahead, 1 behind", "3 changed, 2 untracked"]);
        assert_eq!(rows(&s(Some("main"), t(0, 4), 0, 0, 0))[2], "4 behind");
        assert_eq!(rows(&s(Some("x"), Upstream::None, 0, 0, 1)), ["x", "none", "-", "1 conflicted"]);
        assert_eq!(rows(&s(Some("x"), Upstream::Gone("origin/x".into()), 0, 0, 0))[1], "gone: origin/x");
        assert_eq!(rows(&s(None, Upstream::None, 0, 1, 0)), ["detached HEAD", "none", "-", "1 untracked"]);
    }

    fn branch_commit(refs: Vec<RefLabel>) -> Commit {
        Commit { id: "a".repeat(40), parents: vec![], refs, author: String::new(), date: String::new(), subject: String::new() }
    }

    #[test]
    fn branch_names_lists_local_first_and_leaves_out_head_and_tags() {
        let c = branch_commit(vec![
            RefLabel::Head,
            RefLabel::Tag("v1".into()),
            RefLabel::RemoteBranch("origin/main".into()),
            RefLabel::LocalBranch("main".into()),
            RefLabel::LocalBranch("topic".into()),
        ]);
        let got: Vec<(String, bool)> = branch_names(&c).into_iter().map(|b| (b.name, b.remote)).collect();
        assert_eq!(got, [("main".into(), false), ("topic".into(), false), ("origin/main".into(), true)]);
        assert!(branch_names(&branch_commit(vec![RefLabel::Head, RefLabel::Tag("v1".into())])).is_empty());
    }

    #[test]
    fn shift_y_copies_a_single_branch_name_at_once_and_does_not_copy_the_hash() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        select_subject(&mut h, "feat: add f.txt"); // only origin/feat/x points here
        h.press(Key::Y, Modifiers::SHIFT);
        assert_eq!(h.copied, ["origin/feat/x"]);
        assert_eq!(h.app.status, "Copied: origin/feat/x");
        assert!(h.app.picker.is_none());
    }

    #[test]
    fn shift_y_with_several_branches_asks_and_enter_copies_the_chosen_one() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        select_subject(&mut h, "base"); // main and origin/main
        h.press(Key::Y, Modifiers::SHIFT);
        assert!(h.copied.is_empty(), "nothing is copied before choosing");
        assert!(matches!(h.app.picker.as_ref().map(|p| &p.kind), Some(PickerKind::CopyBranch(n)) if n == &["main", "origin/main"]));
        // Other keys go to the picker, not to the main screen.
        h.press(Key::J, Modifiers::NONE);
        h.press(Key::Enter, Modifiers::NONE);
        assert_eq!(h.copied, ["origin/main"], "j moved to the second entry");
        assert_eq!(h.app.status, "Copied: origin/main");
        assert!(h.app.picker.is_none());

        h.press(Key::Y, Modifiers::SHIFT);
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.picker.is_none());
        assert_eq!(h.copied.len(), 1, "Esc copies nothing");
    }

    #[test]
    fn shift_y_on_a_commit_without_a_branch_only_says_so_and_plain_y_still_copies_the_hash() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        commit(&f.work, "middle");
        commit(&f.work, "tip");
        h.press(Key::R, Modifiers::NONE);
        h.settle("reloaded", |a| has_subject(a, "tip"));
        select_subject(&mut h, "middle");
        h.press(Key::Y, Modifiers::SHIFT);
        assert_eq!(h.app.status, "No branch on this commit");
        assert!(h.copied.is_empty() && h.app.picker.is_none());

        h.press(Key::Y, Modifiers::NONE);
        assert_eq!(h.copied.len(), 1);
        assert_eq!(h.copied[0].len(), 40, "y copies the commit hash");
    }

    #[test]
    fn a_second_operation_is_refused_while_one_is_running() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.app.op = Some("fetch".to_string());
        h.press(Key::P, Modifiers::NONE);
        assert_eq!(h.app.status, "Busy: fetch in progress");
        assert_eq!(h.app.op.as_deref(), Some("fetch"), "no new operation was started");
    }

    #[test]
    fn f_and_p_typed_into_a_picker_do_not_trigger_operations() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::P, Modifiers::CTRL);
        h.type_text("fp");
        assert!(h.app.op.is_none());
        assert!(h.app.picker.is_some());
    }

    #[test]
    fn p_on_a_branch_without_upstream_only_explains_why() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        git(&f.work, &["switch", "-q", "-c", "unpushed"]);
        h.press(Key::R, Modifiers::NONE);
        h.settle("reloaded", |a| a.commits.iter().any(|c| c.is_head() && c.refs.contains(&crate::git::parse::RefLabel::LocalBranch("unpushed".into()))));

        h.press(Key::P, Modifiers::NONE);
        h.settle("pull skipped", |a| a.op.is_none() && a.status.starts_with("Pull unavailable"));
        assert!(h.app.error.is_none(), "no error panel for a skipped pull");
        assert_eq!(head_branch(&f.work), "unpushed");
    }

    #[test]
    fn question_mark_toggles_the_key_list_and_blocks_other_keys_meanwhile() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        h.press(Key::Questionmark, Modifiers::SHIFT);
        assert!(h.app.help_open);
        // While the list is open, `f` must not start a fetch.
        h.press(Key::F, Modifiers::NONE);
        assert!(h.app.op.is_none());
        h.press(Key::Escape, Modifiers::NONE);
        assert!(!h.app.help_open);
        h.press(Key::F1, Modifiers::NONE);
        assert!(h.app.help_open);
        h.press(Key::Questionmark, Modifiers::SHIFT);
        assert!(!h.app.help_open);
    }

    #[test]
    fn configured_limits_reach_the_app() {
        let f = fixture();
        std::fs::write(&f.dirs.config, "roots = []\npage_size = 100\nmax_graph_lanes = 4\n").unwrap();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| !a.commits.is_empty());
        assert_eq!(h.app.config.page_size, 100);
        assert_eq!(h.app.view.max_graph_lanes(), 4);
    }

    fn picker_of(app: &App) -> &Picker {
        &app.picker.as_ref().expect("a picker is open").picker
    }

    #[test]
    fn picker_cursor_starts_in_the_list_and_text_does_not_filter_there() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, None);
        h.settle("picker filled", |a| matches!(&a.picker, Some(ActivePicker { kind: PickerKind::Repo(p), .. }) if p.len() == 2));
        assert_eq!(picker_of(&h.app).focus(), PickerFocus::List);
        h.type_text("work");
        assert_eq!(picker_of(&h.app).query(), "", "typing in the list must not reach the search box");
        assert_eq!(picker_of(&h.app).visible_texts().len(), 2);
    }

    #[test]
    fn slash_goes_to_search_without_typing_a_slash_then_tab_returns_to_the_list() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, None);
        h.settle("picker filled", |a| matches!(&a.picker, Some(ActivePicker { kind: PickerKind::Repo(p), .. }) if p.len() == 2));
        h.press_slash();
        assert_eq!(picker_of(&h.app).focus(), PickerFocus::Search);
        assert_eq!(picker_of(&h.app).query(), "", "the / that opened the search must not be typed into it");
        h.type_text("wor");
        assert_eq!(picker_of(&h.app).query(), "wor");
        // (fuzzy matching also lets "wor" match the other repository's longer path; the best match is first)
        assert!(picker_of(&h.app).visible_texts()[0].ends_with("work"), "{:?}", picker_of(&h.app).visible_texts());
        // j / k are plain text in the search box
        h.type_text("k");
        assert_eq!(picker_of(&h.app).query(), "work");
        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(picker_of(&h.app).focus(), PickerFocus::List);
        // back in the list the query stays, and typing no longer changes it
        h.type_text("zzz");
        assert_eq!(picker_of(&h.app).query(), "work");
        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(picker_of(&h.app).focus(), PickerFocus::Search);
        // Esc closes the picker from the search box too
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.picker.is_none());
    }

    #[test]
    fn j_and_k_move_the_cursor_in_the_list_and_enter_opens_that_row() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, None);
        h.settle("picker filled", |a| matches!(&a.picker, Some(ActivePicker { kind: PickerKind::Repo(p), .. }) if p.len() == 2));
        let rows = picker_of(&h.app).visible_texts().iter().map(|s| s.to_string()).collect::<Vec<_>>();
        h.press(Key::J, Modifiers::NONE);
        h.press(Key::Enter, Modifiers::NONE);
        let opened = h.app.repo.clone().expect("a repository was opened");
        assert!(rows[1].ends_with(opened.file_name().unwrap().to_str().unwrap()), "{rows:?} -> {opened:?}");
    }

    #[test]
    fn g_and_space_keys_navigate_the_graph_and_are_ignored_while_a_picker_is_open() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 2);
        let last = h.app.commits.len() - 1;
        h.frame(vec![]);

        h.press(Key::G, Modifiers::SHIFT);
        assert_eq!(h.app.view.selected(), last, "G jumps to the last commit");
        h.press(Key::B, Modifiers::NONE);
        assert!(h.app.view.selected() < last, "b pages back");
        h.press(Key::G, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), 0, "g jumps to the first commit");
        h.press(Key::Space, Modifiers::NONE);
        assert!(h.app.view.selected() > 0, "Space pages forward");
        h.press(Key::G, Modifiers::SHIFT);
        h.press(Key::Space, Modifiers::SHIFT);
        assert!(h.app.view.selected() < last, "Shift+Space pages back");

        // With a picker open the keys act on the picker, not on the graph.
        h.press(Key::G, Modifiers::NONE);
        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        h.press(Key::G, Modifiers::SHIFT);
        assert_eq!(h.app.view.selected(), 0);
        let rows = picker_of(&h.app).visible_texts().len();
        assert!(rows >= 2);
        h.press(Key::Slash, Modifiers::NONE);
        h.type_text("g");
        assert_eq!(picker_of(&h.app).query(), "g", "in the search box g is text");
    }

    #[test]
    fn branch_picker_lists_branches_containing_the_selected_commit_first() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.iter().any(|c| c.subject == "base"));
        // Select the commit only origin/feat/x has.
        let i = h.app.commits.iter().position(|c| c.subject == "feat: add f.txt").expect("feat commit in the graph");
        let total = h.app.commits.len();
        h.app.view.select(i, total);

        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        let texts = picker_of(&h.app).visible_texts().iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(texts[0], "origin/feat/x", "{texts:?}");

        // With the base commit selected every branch contains it, so the normal order (local first) holds.
        h.press(Key::Escape, Modifiers::NONE);
        let base = h.app.commits.iter().position(|c| c.subject == "base").unwrap();
        h.app.view.select(base, total);
        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        let texts = picker_of(&h.app).visible_texts().iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(texts[0], "main", "{texts:?}");
    }

    /// Two commits on top of the fixture history: "two files" (a.txt, b.txt) and "one file" (c.txt).
    fn add_file_commits(f: &Fixture) {
        for (names, msg) in [(&["a.txt", "b.txt"][..], "two files"), (&["c.txt"][..], "one file")] {
            for n in names {
                std::fs::write(f.work.join(n), format!("{n}\nline\n")).unwrap();
                git(&f.work, &["add", n]);
            }
            git(&f.work, &["commit", "-q", "-m", msg]);
        }
    }

    /// The diff area shows the selected commit and its first patch has arrived.
    fn diff_ready(a: &App) -> bool {
        a.diff.as_ref().is_some_and(|d| {
            a.commits.get(a.view.selected()).is_some_and(|c| c.id == d.commit()) && d.selected_file().is_some() && d.needs_diff().is_none()
        })
    }

    /// Selects the commit with this subject (history order depends on commit dates, so no fixed index).
    fn select_subject(h: &mut Harness, subject: &str) {
        let i = h.app.commits.iter().position(|c| c.subject == subject).unwrap();
        let total = h.app.commits.len();
        h.app.view.select(i, total);
        h.frame(vec![]);
    }

    fn diff_file(a: &App) -> String {
        a.diff.as_ref().and_then(|d| d.selected_file()).map(|f| f.path.clone()).unwrap_or_default()
    }

    #[test]
    fn d_opens_the_diff_of_the_selected_commit_follows_the_selection_and_esc_closes_it() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);
        assert!(h.app.diff.is_none(), "closed at start, nothing loaded");

        h.press(Key::D, Modifiers::NONE);
        h.settle("diff of the first commit", diff_ready);
        assert_eq!(h.app.commits[0].subject, "one file");
        assert_eq!(diff_file(&h.app), "c.txt");
        assert_eq!(h.app.focus, Focus::Graph, "the focus starts on the graph");

        h.press(Key::J, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), 1, "j in the graph moves the commit");
        h.settle("diff follows", diff_ready);
        assert_ne!(diff_file(&h.app), "c.txt", "it shows the second commit now");
        select_subject(&mut h, "two files");
        h.settle("diff of 'two files'", diff_ready);
        assert_eq!(diff_file(&h.app), "a.txt");

        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.diff.is_none(), "Esc closes the diff");
        h.press(Key::J, Modifiers::NONE);
        h.frame(vec![]);
        assert!(h.app.files_req.is_none() && h.app.diff_req.is_none(), "nothing is loaded while it is closed");
        h.press(Key::D, Modifiers::NONE);
        h.settle("reopened on the selected commit", |a| {
            let sel = a.commits.get(a.view.selected()).map(|c| c.id.as_str());
            a.diff.as_ref().is_some_and(|d| Some(d.commit()) == sel && !d.needs_files()) && a.files_req.is_none()
        });
        h.press(Key::D, Modifiers::NONE);
        assert!(h.app.diff.is_none(), "d closes it as well");
    }

    #[test]
    fn tab_cycles_through_graph_files_and_patch_and_each_area_gets_the_movement_keys() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);
        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Graph, "Tab does nothing while the diff is closed");

        select_subject(&mut h, "two files");
        h.press(Key::D, Modifiers::NONE);
        h.settle("diff of 'two files'", diff_ready);
        assert_eq!(diff_file(&h.app), "a.txt");
        let commit = h.app.view.selected();

        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Files);
        h.press(Key::J, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), commit, "j in the file list does not move the commit");
        assert_eq!(diff_file(&h.app), "b.txt", "it chooses the next file");
        h.settle("patch of b.txt", diff_ready);
        h.press(Key::K, Modifiers::NONE);
        assert_eq!(diff_file(&h.app), "a.txt");
        h.press(Key::G, Modifiers::SHIFT);
        assert_eq!(diff_file(&h.app), "b.txt", "G jumps to the last file");
        h.press(Key::G, Modifiers::NONE);
        assert_eq!(diff_file(&h.app), "a.txt");
        h.settle("patch of a.txt", diff_ready);
        h.press(Key::Y, Modifiers::NONE);
        assert!(h.app.status.starts_with("Copied "), "y copies the commit hash whichever area has the focus");

        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Patch);
        let cursor = |h: &Harness| h.app.diff.as_ref().unwrap().patch_cursor();
        assert_eq!(cursor(&h), 0);
        h.press(Key::J, Modifiers::NONE);
        assert_eq!(cursor(&h), 1, "j in the patch moves the cursor line");
        assert_eq!(diff_file(&h.app), "a.txt");
        h.press(Key::G, Modifiers::SHIFT);
        let last = h.app.diff.as_ref().unwrap().patch_len() - 1;
        assert_eq!(cursor(&h), last);
        h.press(Key::G, Modifiers::NONE);
        assert_eq!(cursor(&h), 0);
        h.press(Key::Space, Modifiers::NONE);
        assert!(cursor(&h) > 0, "Space moves the cursor by a page");

        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Graph, "Tab from the patch goes back to the graph");
        h.press(Key::K, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), commit - 1, "back on the graph, k moves the commit");

        h.press(Key::Tab, Modifiers::SHIFT);
        assert_eq!(h.app.focus, Focus::Patch, "Shift+Tab goes the other way round");
        h.press(Key::Tab, Modifiers::SHIFT);
        assert_eq!(h.app.focus, Focus::Files);
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.diff.is_none() && h.app.focus == Focus::Graph, "closing resets the focus");
    }

    #[test]
    fn diff_keys_are_ignored_while_a_picker_or_the_help_is_open_and_esc_dismisses_an_error_first() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);

        h.press(Key::B, Modifiers::CTRL);
        h.press(Key::D, Modifiers::NONE);
        assert!(h.app.diff.is_none(), "d in a picker is not a command");
        h.press(Key::Escape, Modifiers::NONE);
        h.press(Key::Questionmark, Modifiers::NONE);
        h.press(Key::D, Modifiers::NONE);
        assert!(h.app.diff.is_none(), "d while the help is open is not a command");
        h.press(Key::Escape, Modifiers::NONE);

        h.press(Key::D, Modifiers::NONE);
        h.settle("diff", diff_ready);
        h.app.error = Some("boom".into());
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.error.is_none() && h.app.diff.is_some(), "the first Esc dismisses the error");
        h.press(Key::Escape, Modifiers::NONE);
        assert!(h.app.diff.is_none(), "the second closes the diff");
    }

    #[test]
    fn holding_a_key_keeps_at_most_one_load_per_kind_and_ends_on_the_selected_commit() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);
        h.press(Key::D, Modifiers::NONE);
        h.settle("diff", diff_ready);
        // Many selection changes in a row without waiting for git.
        for _ in 0..2 {
            h.press(Key::J, Modifiers::NONE);
            h.press(Key::K, Modifiers::NONE);
        }
        h.press(Key::J, Modifiers::NONE);
        let want = h.app.commits[h.app.view.selected()].id.clone();
        h.settle("diff shows the final commit", diff_ready);
        assert_eq!(h.app.diff.as_ref().unwrap().commit(), want);
        assert_eq!(h.app.commits[h.app.view.selected()].id, want);
    }

    #[test]
    fn switching_repository_with_the_diff_open_shows_the_other_repository() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);
        h.press(Key::D, Modifiers::NONE);
        h.settle("diff", diff_ready);

        h.app.open_repo(f.other.clone());
        h.settle("other repository loaded", |a| a.commits.iter().any(|c| c.subject == "日本語の件名"));
        h.frame(vec![]);
        assert!(h.app.diff.is_some(), "the area stays open");
        h.settle("no changes shown for the empty commit", |a| {
            a.diff.as_ref().is_some_and(|d| a.commits.first().is_some_and(|c| c.id == d.commit()) && d.needs_files() == false)
        });
        assert!(h.app.diff.as_ref().unwrap().selected_file().is_none(), "the empty commit has no files");
    }

    fn searches(h: &Harness, area: Focus) -> &SearchState {
        &h.app.searches[area.index()]
    }

    fn type_query(h: &mut Harness, text: &str) {
        h.press_slash();
        h.type_text(text);
    }

    #[test]
    fn slash_searches_the_graph_without_a_diff_moves_to_a_match_and_keeps_the_text_out_of_commands() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 4);
        assert_eq!(h.app.view.selected(), 0);
        let want = h.app.commits.iter().position(|c| c.subject == "two files").unwrap();

        h.press_slash();
        assert!(searches(&h, Focus::Graph).editing);
        assert_eq!(searches(&h, Focus::Graph).query, "", "the / itself is not typed into the field");
        // While typing, command keys are text: `d` must not open the diff, `j` must not move.
        h.type_text("two");
        assert_eq!(searches(&h, Focus::Graph).query, "two");
        assert_eq!(h.app.view.selected(), want, "moves to the first match as you type");
        h.type_text("d");
        assert!(h.app.diff.is_none(), "d while typing is a letter");
        assert_eq!(searches(&h, Focus::Graph).query, "twod");
        assert_eq!(searches(&h, Focus::Graph).summary(want), "No match");
        h.press(Key::Backspace, Modifiers::NONE);
        assert_eq!(searches(&h, Focus::Graph).matches(), &[want]);

        h.press(Key::Enter, Modifiers::NONE);
        assert!(!searches(&h, Focus::Graph).editing && searches(&h, Focus::Graph).visible(), "Enter keeps the search");
        h.press(Key::D, Modifiers::NONE);
        assert!(h.app.diff.is_some(), "after Enter the keys are commands again");
        h.press(Key::D, Modifiers::NONE);

        // Esc clears a kept search first; the origin is restored only by cancelling while typing.
        h.press(Key::Escape, Modifiers::NONE);
        assert!(!searches(&h, Focus::Graph).visible());
        assert_eq!(h.app.view.selected(), want, "clearing does not move");
    }

    #[test]
    fn esc_while_typing_goes_back_to_where_the_search_started_and_n_walks_the_matches() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 4);
        let start = h.app.view.selected();
        type_query(&mut h, "two");
        assert_ne!(h.app.view.selected(), start);
        h.press(Key::Escape, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), start, "Esc cancels and returns");
        assert!(!searches(&h, Focus::Graph).visible());

        // A letter that several subjects contain ("one file", "two files", "feat: ...", "base").
        type_query(&mut h, "e");
        let hits = searches(&h, Focus::Graph).matches().to_vec();
        assert!(hits.len() >= 3, "{hits:?}");
        h.press(Key::Enter, Modifiers::NONE);
        let first = h.app.view.selected();
        assert_eq!(first, hits[0], "from the origin the first match is taken");
        h.press(Key::N, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), hits[1]);
        h.press(Key::N, Modifiers::SHIFT);
        assert_eq!(h.app.view.selected(), hits[0], "N goes back");
        h.press(Key::N, Modifiers::SHIFT);
        assert_eq!(h.app.view.selected(), *hits.last().unwrap(), "and wraps around");
        h.press(Key::N, Modifiers::NONE);
        assert_eq!(h.app.view.selected(), hits[0]);
    }

    #[test]
    fn a_search_with_no_match_stays_where_it_started_and_smart_case_applies() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 4);
        let start = h.app.view.selected();
        type_query(&mut h, "zzzz");
        assert!(searches(&h, Focus::Graph).matches().is_empty());
        assert_eq!(h.app.view.selected(), start);
        h.press(Key::Escape, Modifiers::NONE);

        type_query(&mut h, "TWO");
        assert!(searches(&h, Focus::Graph).matches().is_empty(), "an upper-case query is case-sensitive");
        h.press(Key::Escape, Modifiers::NONE);
        type_query(&mut h, "two");
        assert_eq!(searches(&h, Focus::Graph).matches().len(), 1);
        h.press(Key::Escape, Modifiers::NONE);
        // Author and ref names are searched as well.
        type_query(&mut h, "origin/feat");
        assert_eq!(searches(&h, Focus::Graph).matches().len(), 1, "remote branch names match");
    }

    #[test]
    fn each_area_has_its_own_search_and_closing_the_diff_drops_the_file_and_patch_searches() {
        let f = fixture();
        add_file_commits(&f);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 4);
        select_subject(&mut h, "two files");
        h.press(Key::D, Modifiers::NONE);
        h.settle("diff", diff_ready);

        h.press(Key::Tab, Modifiers::NONE);
        type_query(&mut h, "b.tx");
        assert_eq!(searches(&h, Focus::Files).matches(), &[1]);
        assert_eq!(diff_file(&h.app), "b.txt", "the file search moves the file selection");
        h.press(Key::Escape, Modifiers::NONE);
        assert_eq!(diff_file(&h.app), "a.txt", "cancelling goes back to the first file");
        h.settle("patch of a.txt", diff_ready);

        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Patch);
        type_query(&mut h, "line");
        assert_eq!(h.app.diff.as_ref().unwrap().patch_cursor(), 2, "the patch cursor goes to the matching line");
        h.press(Key::Enter, Modifiers::NONE);
        assert_eq!(searches(&h, Focus::Patch).matches().len(), 1);

        // The graph search is separate.
        h.press(Key::Tab, Modifiers::NONE);
        assert_eq!(h.app.focus, Focus::Graph);
        assert!(!searches(&h, Focus::Graph).visible());

        // Esc in the patch clears its search first, and only the next Esc closes the diff.
        h.press(Key::Tab, Modifiers::SHIFT);
        h.press(Key::Escape, Modifiers::NONE);
        assert!(!searches(&h, Focus::Patch).visible() && h.app.diff.is_some());
        type_query(&mut h, "line");
        h.press(Key::Enter, Modifiers::NONE);
        h.press(Key::D, Modifiers::NONE);
        assert!(h.app.diff.is_none());
        assert!(!searches(&h, Focus::Patch).visible() && !searches(&h, Focus::Files).visible(), "closing the diff drops them");
    }

    #[test]
    fn the_search_bar_counts_the_loaded_commits_and_a_new_repository_starts_clean() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 2);
        type_query(&mut h, "base");
        h.press(Key::Enter, Modifiers::NONE);
        assert_eq!(searches(&h, Focus::Graph).matches().len(), 1);
        h.app.open_repo(f.other.clone());
        h.settle("other repository", |a| a.commits.iter().any(|c| c.subject == "日本語の件名"));
        assert!(!searches(&h, Focus::Graph).visible(), "the search does not carry over to another repository");
        // New data re-runs the search without moving the cursor.
        type_query(&mut h, "日本");
        assert_eq!(searches(&h, Focus::Graph).matches().len(), 1, "Japanese text is searched");
    }

    #[test]
    fn slash_in_a_picker_still_goes_to_its_own_search_box() {
        let f = fixture();
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 2);
        h.press(Key::B, Modifiers::CTRL);
        h.settle("branches listed", |a| picker_branches(a) >= 2);
        h.press_slash();
        assert_eq!(picker_of(&h.app).focus(), PickerFocus::Search);
        assert!(!searches(&h, Focus::Graph).visible(), "the graph search did not start");
    }

    /// `Tab` also moves egui's own widget focus, and a focused widget treats `Space` as a click. No row may
    /// take that focus, or paging the patch jumps to whichever file row got it.
    #[test]
    fn space_pages_the_focused_area_however_often_tab_was_pressed() {
        let f = fixture();
        for i in 0..6 {
            let text: String = (0..200).map(|n| format!("{i}-{n}\n")).collect();
            std::fs::write(f.work.join(format!("m{i}.txt")), text).unwrap();
        }
        git(&f.work, &["add", "."]);
        git(&f.work, &["commit", "-q", "-m", "many files"]);
        let mut h = Harness::new(&f.dirs, Some(f.work.clone()));
        h.settle("history loaded", |a| a.commits.len() >= 3);
        select_subject(&mut h, "many files");
        h.press(Key::D, Modifiers::NONE);
        h.settle("diff", diff_ready);
        let commit = h.app.view.selected();

        // Go round the areas many times, so egui's focus visits every focusable widget.
        for round in 0..40 {
            h.press(Key::Tab, Modifiers::NONE);
            if h.app.focus != Focus::Patch {
                continue;
            }
            h.settle("patch", diff_ready);
            let before = h.app.diff.as_ref().unwrap().patch_cursor();
            h.press(Key::Space, Modifiers::NONE);
            assert_eq!(diff_file(&h.app), "m0.txt", "round {round}: Space in the patch moved the file selection");
            assert_eq!(h.app.view.selected(), commit, "round {round}: Space in the patch moved the commit");
            assert!(h.app.diff.as_ref().unwrap().patch_cursor() > before, "round {round}: Space did not page");
            h.press(Key::G, Modifiers::NONE);
        }
        assert_eq!(h.ctx.memory(|m| m.focused()), None, "no widget holds egui's focus on the main screen");
    }
}
