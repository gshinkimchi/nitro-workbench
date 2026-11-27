use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use eframe::egui::{
    self, Align, Color32, Context, FontId, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Ui,
    Vec2,
};
use elegance::{Accent, Button, ButtonSize, TabBar, Theme};
use roadrunner_nitro::rr::{INTEGRATORS, Solver, Value};

use crate::{
    analysis_view::{AnalysisAction, AnalysisResult, AnalysisSymbols, AnalysisView, show_matrix},
    assistant_view::AssistantView,
    engine::{self, Command, Event, Model, Run, Settings, Source},
    legacy, plot_export,
    project_files::{self, FilesView},
    project_search,
    projects::{self, Library, Project, ProjectModel},
    run_report,
    scripting::{self, ScriptStream},
    visual::{self, NetworkView, Pick},
};

const APP_BG: Color32 = Color32::from_rgb(255, 255, 255);
const RAIL: Color32 = Color32::from_rgb(247, 249, 252);
const FIELD: Color32 = Color32::from_rgb(242, 245, 249);
const BORDER: Color32 = Color32::from_rgb(209, 218, 229);
const TEXT: Color32 = Color32::from_rgb(30, 40, 55);
const MUTED: Color32 = Color32::from_rgb(83, 98, 117);
const SIGNAL: Color32 = Color32::from_rgb(13, 112, 104);
const ERROR: Color32 = Color32::from_rgb(164, 40, 57);
const PYTHON_VIEW: usize = 2;
const SOURCE_VIEW: usize = 3;
const FILES_VIEW: usize = 4;
const ASSISTANT_VIEW: usize = 5;
const FIND_VIEW: usize = 6;
const CONSOLE_LIMIT: usize = 400_000;

pub struct Workbench {
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
    model: Option<Box<Model>>,
    settings: Settings,
    run: Option<Run>,
    view: usize,
    inspector: usize,
    results_view: usize,
    network: NetworkView,
    selected: Option<Pick>,
    analysis_view: AnalysisView,
    analysis: Option<AnalysisResult>,
    source_draft: String,
    draft_base: Option<PathBuf>,
    script: String,
    script_path: Option<PathBuf>,
    python_available: bool,
    output: String,
    cancel: Option<Arc<AtomicBool>>,
    busy: Option<&'static str>,
    message: String,
    error: bool,
    run_example: bool,
    output_filter: String,
    custom_output: String,
    symbol_filter: String,
    value_editor: Option<(String, String, bool)>,
    choose_outputs: bool,
    expanded_network: bool,
    library: Library,
    files: FilesView,
    assistant: AssistantView,
    legacy_import: Option<mpsc::Receiver<Result<legacy::Summary, String>>>,
    example_network: Option<visual::Network>,
    home: bool,
    active_project: Option<PathBuf>,
    opening_project: Option<PathBuf>,
    importing: bool,
    snapshot_to_home: bool,
    snapshot_error: Option<String>,
    queued_import: Option<PathBuf>,
    project_query: String,
    find_query: String,
    find_focus: bool,
    find_files: project_search::FileMatches,
    new_title: Option<String>,
    rename_title: Option<String>,
    close_after_saving: bool,
    closing: bool,
}

impl Workbench {
    pub fn new(context: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        install_theme(&context.egui_ctx);
        let (commands, events) = engine::start(context.egui_ctx.clone());

        let mut app = Self {
            commands,
            events,
            model: None,
            settings: Settings::default(),
            run: None,
            view: 0,
            inspector: 0,
            results_view: 0,
            network: NetworkView::default(),
            selected: None,
            analysis_view: AnalysisView::default(),
            analysis: None,
            source_draft: String::new(),
            draft_base: None,
            script: scripting::EXAMPLE.into(),
            script_path: None,
            python_available: scripting::python_available(),
            output: String::new(),
            cancel: None,
            busy: None,
            message: String::new(),
            error: false,
            run_example: false,
            output_filter: String::new(),
            custom_output: String::new(),
            symbol_filter: String::new(),
            value_editor: None,
            choose_outputs: false,
            expanded_network: false,
            library: Library::open(projects::directory()),
            files: FilesView::default(),
            assistant: AssistantView::new(projects::directory().with_extension("assistant.json")),
            legacy_import: None,
            example_network: visual::Network::example(),
            home: true,
            active_project: None,
            opening_project: None,
            importing: false,
            snapshot_to_home: false,
            snapshot_error: None,
            queued_import: None,
            project_query: String::new(),
            find_query: String::new(),
            find_focus: false,
            find_files: project_search::FileMatches::default(),
            new_title: None,
            rename_title: None,
            close_after_saving: false,
            closing: false,
        };
        if let Some(path) = initial {
            app.import_path(path);
        }
        app
    }

    fn import_path(&mut self, path: PathBuf) {
        if !self.home && self.active_project.is_some() && self.model.is_some() {
            self.queued_import = Some(path);
            self.save_project(true);
            return;
        }
        self.importing = true;
        let command = if has_extension(&path, "nitrostate") {
            Command::OpenState(path)
        } else {
            Command::Load(Source::File(path))
        };
        self.send(command, "Importing model");
    }

    fn load_example(&mut self) {
        self.run_example = true;
        self.send(Command::Load(Source::Example), "Loading example");
    }

    fn open_project(&mut self, path: PathBuf) {
        if self.active_project.as_ref() == Some(&path) {
            self.home = false;
            return;
        }
        let Some(project) = self.library.get(&path).cloned() else {
            return;
        };
        if let Some(model) = project.model {
            self.opening_project = Some(path);
            self.send(
                Command::RestoreProject {
                    title: project.title,
                    model,
                },
                "Opening project",
            );
        } else {
            self.clear_document();
            self.attach_project(path);
            self.view = SOURCE_VIEW;
        }
    }

    fn attach_project(&mut self, path: PathBuf) {
        if let Some(project) = self.library.get(&path) {
            self.assistant.attach(project.conversations.clone());
            self.script.clone_from(&project.script);
            self.script_path.clone_from(&project.script_path);
            self.source_draft.clone_from(&project.draft);
            self.draft_base.clone_from(&project.draft_base);
            if let Some(settings) = &project.settings {
                let selections = self.settings.selections.clone();
                self.settings = settings.restore();
                if self.settings.selections.is_empty() {
                    self.settings.selections = selections;
                }
            }
        }
        self.active_project = Some(path);
        self.find_query.clear();
        self.find_files = project_search::FileMatches::default();
        self.home = false;
        self.output.clear();
    }

    fn clear_document(&mut self) {
        self.model = None;
        self.run = None;
        self.analysis = None;
        self.selected = None;
        self.settings = Settings::default();
    }

    fn create_project(&mut self, title: String) {
        match self.library.create(Project::new(title)) {
            Ok(path) => {
                self.clear_document();
                self.attach_project(path);
                self.view = SOURCE_VIEW;
                self.feedback(Ok("Project created.".into()));
            }
            Err(error) => self.feedback(Err(format!("Could not create the project. {error}"))),
        }
    }

    fn persist_project(&mut self, state: Option<String>) -> Result<(), String> {
        let path = if let Some(path) = &self.active_project {
            path.clone()
        } else {
            let title = self
                .model
                .as_ref()
                .ok_or("Open a model first.")?
                .name
                .clone();
            let path = self
                .library
                .create(Project::new(title))
                .map_err(|error| error.to_string())?;
            self.active_project = Some(path.clone());
            path
        };
        let mut project = self
            .library
            .get(&path)
            .cloned()
            .ok_or("The project is missing from the library.")?;
        if let Some(model) = &self.model {
            let previous = project.model.take();
            let state = state.or_else(|| {
                previous
                    .filter(|old| old.source == model.source)
                    .and_then(|old| old.state)
            });
            project.model = Some(ProjectModel {
                source: model.source.clone(),
                format: model.source_kind.into(),
                base: model.base.clone(),
                species: model.network.species.len(),
                reactions: model.network.reactions.len(),
                state,
            });
        }
        project.draft.clone_from(&self.source_draft);
        project.draft_base.clone_from(&self.draft_base);
        project.script.clone_from(&self.script);
        project
            .conversations
            .clone_from(&self.assistant.conversations);
        project.script_path.clone_from(&self.script_path);
        project.settings = Some((&self.settings).into());
        self.library
            .save(&path, project)
            .map_err(|error| error.to_string())
    }

    fn save_project(&mut self, go_home: bool) {
        if self.model.is_some() && (self.active_project.is_some() || !go_home) {
            self.snapshot_to_home = go_home;
            self.send(Command::SnapshotProject, "Saving project");
            return;
        }
        if self.active_project.is_some() {
            let result = self.persist_project(None).map(|()| "Project saved.".into());
            let failed = result.is_err();
            self.feedback(result);
            if failed {
                return;
            }
        }
        if go_home {
            self.home = true;
            self.rename_title = None;
        }
    }

    fn send(&mut self, command: Command, status: &'static str) {
        if self.busy.is_some() {
            return;
        }
        match self.commands.send(command) {
            Ok(()) => {
                self.busy = Some(status);
                self.message = format!("{status}…");
                self.error = false;
            }
            Err(_) => self.feedback(Err(
                "The simulation worker stopped. Reopen Nitro Workbench to continue.".into(),
            )),
        }
    }

    fn feedback(&mut self, result: Result<String, String>) {
        self.error = result.is_err();
        self.message = result.unwrap_or_else(|error| error);
    }

    fn collect_events(&mut self, ctx: &Context) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Loaded(model) => {
                    visual::invalidate_time_course(ctx);
                    if self.opening_project.is_some()
                        || (self.importing && (self.home || self.active_project.is_none()))
                    {
                        self.settings = Settings::default();
                    }
                    self.settings.selections = model.selections.clone();
                    if self.settings.selections.len() < 2 {
                        if let Some(symbol) = model
                            .categories
                            .iter()
                            .flat_map(|(_, items)| items)
                            .find(|item| item.as_str() != "time")
                        {
                            self.settings.selections.push(symbol.clone());
                        }
                    }
                    self.source_draft.clone_from(&model.source);
                    self.draft_base = None;
                    let first_model = self.model.is_none();
                    self.model = Some(model);
                    if let Some(path) = self.opening_project.take() {
                        self.attach_project(path);
                        self.view = 0;
                    } else if self.importing {
                        if self.home || self.active_project.is_none() {
                            self.active_project = None;
                            self.assistant.attach(Vec::new());
                            self.script = scripting::EXAMPLE.into();
                            self.script_path = None;
                        }
                        self.home = false;
                        self.view = 0;
                        self.output.clear();
                    } else if self.run_example {
                        self.active_project = None;
                        self.home = false;
                        self.view = 0;
                        self.assistant.attach(Vec::new());
                        self.script = scripting::EXAMPLE.into();
                        self.script_path = None;
                        self.output.clear();
                    }
                    if first_model && self.busy == Some("Compiling model source") {
                        self.view = 0;
                    }
                    self.expanded_network = false;
                    self.run = None;
                    self.analysis = None;
                    self.analysis_view = AnalysisView::default();
                    self.network = NetworkView::default();
                    self.selected = None;
                    self.value_editor = None;
                    self.output_filter.clear();
                    self.custom_output.clear();
                    self.symbol_filter.clear();
                }
                Event::ProjectSnapshot(state) => {
                    self.snapshot_error = self.persist_project(Some(state)).err();
                }
                Event::Values(symbols, time, conservation) => {
                    if let Some(model) = &mut self.model {
                        model.symbols = symbols;
                        model.time = time;
                        model.conservation = conservation;
                    }
                }
                Event::Simulated(run) => {
                    visual::invalidate_time_course(ctx);
                    self.run = Some(run);
                    self.results_view = 0;
                }
                Event::Analyzed(result) => self.analysis = Some(result),
                Event::ScriptOutput(output) => {
                    if matches!(output.stream, ScriptStream::Stderr) && self.output.is_empty() {
                        self.output.push_str("Standard error\n");
                    }
                    self.output.push_str(&output.text);
                    if self.output.len() > CONSOLE_LIMIT {
                        let start = self
                            .output
                            .ceil_char_boundary(self.output.len() - CONSOLE_LIMIT);
                        self.output.drain(..start);
                    }
                }
                Event::Finished(result) => {
                    let operation = self.busy.take();
                    let result = match self.snapshot_error.take() {
                        Some(error) => Err(format!("Could not save the project. {error}")),
                        None => result,
                    };
                    let imported = std::mem::take(&mut self.importing) && result.is_ok();
                    if let Some(path) = self.opening_project.take()
                        && result.is_err()
                    {
                        self.clear_document();
                        self.attach_project(path);
                        self.view = SOURCE_VIEW;
                    }
                    let script_finished = self.cancel.take().is_some();
                    if script_finished && let Err(error) = &result {
                        if !self.output.ends_with('\n') {
                            self.output.push('\n');
                        }
                        self.output.push_str(error);
                    }
                    self.feedback(result);
                    if operation == Some("Saving project") {
                        let go_home = std::mem::take(&mut self.snapshot_to_home);
                        let next_import = self.queued_import.take();
                        if !self.error {
                            if self.close_after_saving {
                                self.closing = true;
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            } else if go_home {
                                self.home = true;
                                self.rename_title = None;
                                if let Some(path) = next_import {
                                    self.import_path(path);
                                }
                            }
                        }
                        self.close_after_saving = false;
                    }
                    if imported
                        || (!self.error
                            && operation == Some("Compiling model source")
                            && self.active_project.is_some())
                    {
                        self.save_project(false);
                    }
                    if std::mem::take(&mut self.run_example) && !self.error {
                        self.settings = Settings {
                            selections: self.settings.selections.clone(),
                            ..Default::default()
                        };
                        self.simulate();
                    }
                }
            }
        }
    }

    fn simulate(&mut self) {
        if self.model.is_none() {
            return;
        }
        let status = if self.settings.steady {
            "Finding steady state"
        } else {
            "Simulating"
        };
        self.send(Command::Simulate(self.settings.clone()), status);
    }

    fn run_script(&mut self) {
        if self.busy.is_some()
            || !self.python_available
            || self.model.is_none()
            || self.script.trim().is_empty()
        {
            return;
        }
        self.output.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.send(
            Command::Script {
                source: self.script.clone(),
                path: self.script_path.clone(),
                cancel: cancel.clone(),
                solver: self.settings.solver.clone(),
            },
            "Running Python",
        );
        if self.busy.is_some() {
            self.cancel = Some(cancel);
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.busy.is_some() {
            return;
        }
        let open = ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
        if !self.home
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            self.view = FIND_VIEW;
            self.find_focus = true;
        }
        let save = ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
        let run =
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        if open {
            self.open_model();
        }
        if save && !self.home {
            self.save_project(false);
        }
        if run && !self.home {
            match self.view {
                0 => self.simulate(),
                PYTHON_VIEW => self.run_script(),
                SOURCE_VIEW => self.load_draft(),
                _ => {}
            }
        }
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            if has_extension(&path, "py") {
                if self.home {
                    self.feedback(Err(
                        "Open a project before dropping in a Python script.".into()
                    ));
                } else {
                    self.load_script(path);
                }
            } else {
                self.import_path(path);
            }
        }
    }

    fn open_model(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(
                "Models and Nitro states",
                &["xml", "sbml", "ant", "antimony", "txt", "nitrostate"],
            )
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.import_path(path);
        }
    }

    fn start_legacy_import(&mut self, ctx: &Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import SB-modeling-agent workspace")
            .pick_folder()
        else {
            return;
        };
        let root = self.library.root.clone();
        let ctx = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        self.legacy_import = Some(receiver);
        self.busy = Some("Importing workspace");
        self.feedback(Ok("Importing workspace…".into()));
        std::thread::spawn(move || {
            let result = legacy::import(&path, root);
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    fn collect_legacy_import(&mut self) {
        let Some(result) = self.legacy_import.as_ref().map(mpsc::Receiver::try_recv) else {
            return;
        };
        let feedback = match result {
            Ok(Ok(summary)) => {
                self.library = Library::open(self.library.root.clone());
                if !summary.errors.is_empty() {
                    Err(summary.explanation())
                } else {
                    Ok(summary.explanation())
                }
            }
            Ok(Err(error)) => Err(error),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("The workspace import stopped.".into()),
        };
        self.legacy_import = None;
        self.busy = None;
        self.feedback(feedback);
    }

    fn find_page(&mut self, ui: &mut Ui) {
        let folder = self
            .active_project
            .as_ref()
            .and_then(|path| path.parent())
            .map(|path| path.join("files"));
        let action = project_search::show(
            ui,
            &mut self.find_query,
            std::mem::take(&mut self.find_focus),
            &self.source_draft,
            &self.script,
            &self.assistant.conversations,
            folder.as_deref(),
            &mut self.find_files,
        );
        match action {
            Some(project_search::Target::Model) => self.view = SOURCE_VIEW,
            Some(project_search::Target::Script) => self.view = PYTHON_VIEW,
            Some(project_search::Target::Conversation(index)) => {
                self.assistant.select(index);
                self.view = ASSISTANT_VIEW;
            }
            Some(project_search::Target::File(path)) => {
                if let Some(folder) = folder {
                    self.files.open_relative(folder, path);
                    self.view = FILES_VIEW;
                }
            }
            None => {}
        }
    }

    fn assistant_page(&mut self, ui: &mut Ui) {
        let summary = self
            .run
            .as_ref()
            .filter(|run| run.matrix.nr > 0)
            .map(|run| {
                let matrix = &run.matrix;
                let rows = matrix.nr;
                let final_values = matrix
                    .cols
                    .iter()
                    .take(30)
                    .enumerate()
                    .map(|(column, name)| format!("{name}={:.6e}", matrix.get(rows - 1, column)))
                    .collect::<Vec<_>>()
                    .join("; ");
                format!(
                    "{} using {} with {rows} output rows. Final row: {final_values}. {}",
                    run.label,
                    run.solver,
                    run.details.notes.join(" ")
                )
            });
        let source = (!self.source_draft.trim().is_empty()).then_some(self.source_draft.as_str());
        let action = self.assistant.show(ui, source, summary.as_deref());
        if action.changed
            && self.active_project.is_some()
            && let Err(error) = self.persist_project(None)
        {
            self.feedback(Err(error));
        }
        if let Some(proposal) = action.proposal {
            self.source_draft = proposal;
            self.view = SOURCE_VIEW;
            self.feedback(Ok("Review the proposed source before loading it.".into()));
        }
    }

    fn project_files(&mut self, ui: &mut Ui) {
        let folder = self
            .active_project
            .as_ref()
            .and_then(|path| path.parent())
            .map(|path| path.join("files"));
        match self.files.show(ui, folder) {
            Some(project_files::Action::EditModel { path, source }) => {
                self.source_draft = source;
                self.draft_base = path.parent().map(Path::to_path_buf);
                self.view = SOURCE_VIEW;
            }
            Some(project_files::Action::EditPython(path)) => self.load_script(path),
            None => {}
        }
    }

    fn projects_page(&mut self, ui: &mut Ui) {
        let ready = self.busy.is_none();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width().min(1080.0);
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.add_space(37.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Projects").size(34.0).color(TEXT));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if primary(ui, "New project", ready).clicked() {
                                        self.new_title = Some(String::new());
                                    }
                                    ui.add_enabled_ui(ready, |ui| {
                                        ui.menu_button("Import", |ui| {
                                            if ui
                                                .button("Model file…")
                                                .on_hover_text("Cmd/Ctrl+O")
                                                .clicked()
                                            {
                                                ui.close();
                                                self.open_model();
                                            }
                                            if ui.button("SB-modeling-agent workspace…").clicked()
                                            {
                                                ui.close();
                                                self.start_legacy_import(ui.ctx());
                                            }
                                        });
                                    });
                                });
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Open a saved model workspace or start a new one.")
                                    .color(MUTED),
                            );
                            ui.add_space(24.0);
                            ui.separator();
                            ui.add_space(15.0);
                            if let Some(title) = &mut self.new_title {
                                let mut cancel = false;
                                let mut create = false;
                                ui.horizontal(|ui| {
                                    ui.label("Project name");
                                    let response = ui.add(
                                        egui::TextEdit::singleline(title)
                                            .hint_text("Untitled project")
                                            .desired_width(260.0),
                                    );
                                    if !ui.memory(|memory| memory.focused().is_some()) {
                                        response.request_focus();
                                    }
                                    create = primary(ui, "Create project", ready).clicked()
                                        || (response.lost_focus()
                                            && ui.input(|input| {
                                                input.key_pressed(egui::Key::Enter)
                                            }));
                                    cancel = quiet(ui, "Cancel", true).clicked();
                                });
                                if create {
                                    let title = self.new_title.take().unwrap_or_default();
                                    let title = title.trim();
                                    self.create_project(if title.is_empty() {
                                        "Untitled project".into()
                                    } else {
                                        title.into()
                                    });
                                } else if cancel {
                                    self.new_title = None;
                                }
                                ui.add_space(17.0);
                            }
                            ui.horizontal_top(|ui| {
                                let left_width = if width > 800.0 {
                                    width - 292.0
                                } else {
                                    width - 228.0
                                };
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_width, 0.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(left_width);
                                        self.project_list(ui, ready);
                                    },
                                );
                                ui.add_space(12.0);
                                ui.vertical(|ui| {
                                    ui.set_width((width - left_width - 20.0).max(188.0));
                                    section(ui, "Example model");
                                    ui.add_space(8.0);
                                    Frame::new().fill(RAIL).inner_margin(14).show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new("Branching pathway").size(17.0).strong(),
                                        );
                                        ui.label(
                                            RichText::new("Antimony · 4 species · 3 reactions")
                                                .color(MUTED),
                                        );
                                        ui.add_space(9.0);
                                        if let Some(network) = &self.example_network {
                                            network.preview(ui);
                                            ui.add_space(7.0);
                                        }
                                        if quiet(ui, "Open example", ready).clicked() {
                                            self.load_example();
                                        }
                                    });
                                    ui.add_space(18.0);
                                    ui.label(
                                        RichText::new("Projects are saved on this device.")
                                            .size(12.0)
                                            .color(MUTED),
                                    )
                                    .on_hover_text(self.library.root.display().to_string());
                                });
                            });
                        },
                    );
                });
            });
    }

    fn project_list(&mut self, ui: &mut Ui, ready: bool) {
        ui.horizontal(|ui| {
            section(ui, "All projects");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.project_query)
                        .hint_text("Search projects")
                        .desired_width(190.0),
                );
            });
        });
        ui.add_space(8.0);
        ui.separator();
        let query = self.project_query.trim().to_lowercase();
        let mut open = None;
        let mut matching = 0;
        for entry in &self.library.entries {
            if !entry.project.title.to_lowercase().contains(&query) {
                continue;
            }
            matching += 1;
            let details = entry.project.model.as_ref().map_or_else(
                || "No model loaded".into(),
                |model| {
                    format!(
                        "{}  ·  {}",
                        model.format,
                        model_counts(model.species, model.reactions)
                    )
                },
            );
            let row_width = ui.available_width();
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(row_width, 57.0), egui::Sense::click());
            let response = response.on_hover_text(&entry.project.title);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::accesskit::Role::Button,
                    ready,
                    format!("Open {}", entry.project.title),
                )
            });
            let painter = ui.painter_at(rect);
            if response.hovered() || response.has_focus() {
                painter.rect_filled(rect, 3.0, RAIL);
            }
            if response.has_focus() {
                painter.rect_stroke(
                    rect,
                    3.0,
                    Stroke::new(1.0, SIGNAL),
                    egui::StrokeKind::Inside,
                );
            }
            let age = project_age(entry.project.updated);
            let trailing = (row_width * 0.27).clamp(96.0, 140.0);
            let text_rect = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.right() - trailing, rect.bottom()),
            );
            let label_painter = painter.with_clip_rect(text_rect);
            label_painter.text(
                rect.left_top() + egui::vec2(9.0, 9.0),
                egui::Align2::LEFT_TOP,
                &entry.project.title,
                FontId::proportional(16.0),
                TEXT,
            );
            label_painter.text(
                rect.left_bottom() + egui::vec2(9.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                details,
                FontId::proportional(12.0),
                MUTED,
            );
            painter.text(
                rect.right_center() - egui::vec2(32.0, 0.0),
                egui::Align2::RIGHT_CENTER,
                age,
                FontId::proportional(12.0),
                MUTED,
            );
            let tip = rect.right_center() - egui::vec2(11.0, 0.0);
            painter.add(egui::Shape::line(
                vec![
                    tip + egui::vec2(-4.0, -4.0),
                    tip,
                    tip + egui::vec2(-4.0, 4.0),
                ],
                Stroke::new(1.2, MUTED),
            ));
            if ready && response.clicked() {
                open = Some(entry.path.clone());
            }
            ui.separator();
        }
        if matching == 0 {
            ui.add_space(17.0);
            if query.is_empty() {
                ui.label(RichText::new("No projects yet").size(16.0).strong());
                ui.label(
                    RichText::new(
                        "Create a project to write a model, or import an existing model file.",
                    )
                    .color(MUTED),
                );
            } else {
                ui.label("No matching projects.");
                if quiet(ui, "Clear search", true).clicked() {
                    self.project_query.clear();
                }
            }
        }
        if self.library.problems != 0 {
            ui.add_space(10.0);
            ui.label(
                RichText::new(format!(
                    "Could not read {} project entries.",
                    self.library.problems
                ))
                .color(ERROR),
            );
        }
        if let Some(path) = open {
            self.open_project(path);
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let ready = self.busy.is_none();
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(25.0), egui::Sense::hover());
            draw_mark(ui, rect);
            ui.label(RichText::new("Nitro Workbench").size(17.0).strong());
            ui.add_space(9.0);
            if !self.home && quiet(ui, "Projects", ready).clicked() {
                self.save_project(true);
            }
            if self.home {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.busy.is_some() {
                        ui.spinner();
                        ui.label(RichText::new(self.busy.unwrap_or_default()).color(MUTED));
                    }
                });
                return;
            }
            ui.add_enabled_ui(ready, |ui| {
                ui.menu_button("Model", |ui| {
                    if ui.button("Import model…").clicked() {
                        ui.close();
                        self.open_model();
                    }
                    if ui
                        .add_enabled(
                            self.active_project.is_some(),
                            egui::Button::new("Rename project…"),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.rename_title = self
                            .active_project
                            .as_ref()
                            .and_then(|path| self.library.get(path))
                            .map(|project| project.title.clone());
                    }
                    if ui.button("Paste or edit model source").clicked() {
                        self.view = SOURCE_VIEW;
                        ui.close();
                    }
                    ui.separator();
                    let enabled = self.model.is_some();
                    if ui
                        .add_enabled(enabled, egui::Button::new("Save Nitro state…"))
                        .clicked()
                    {
                        ui.close();
                        if let Some(path) =
                            save_dialog("Nitro state", "model.nitrostate", "nitrostate")
                        {
                            self.send(Command::SaveState(path), "Saving state");
                        }
                    }
                    if ui
                        .add_enabled(enabled, egui::Button::new("Export run report…"))
                        .clicked()
                    {
                        ui.close();
                        if let Some(model) = self.model.as_ref()
                            && let Some(path) = save_dialog("Markdown", "run-report.md", "md")
                        {
                            let report = run_report::markdown(
                                model,
                                &self.settings,
                                self.run.as_ref(),
                                self.analysis.as_ref(),
                            );
                            let status = fs::write(&path, report)
                                .map(|()| format!("Saved {}", path.display()))
                                .map_err(|error| error.to_string());
                            self.feedback(status);
                        }
                    }
                    if ui
                        .add_enabled(
                            self.model
                                .as_ref()
                                .is_some_and(|model| model.source_kind == "Antimony"),
                            egui::Button::new("Export Antimony…"),
                        )
                        .clicked()
                    {
                        ui.close();
                        if let Some(model) = &self.model
                            && let Some(path) = save_dialog("Antimony", "model.ant", "ant")
                        {
                            let status = fs::write(&path, &model.source)
                                .map(|()| format!("Saved {}", path.display()))
                                .map_err(|error| error.to_string());
                            self.feedback(status);
                        }
                    }
                    for (label, current) in [
                        ("Export SBML…", false),
                        ("Export current values as SBML…", true),
                    ] {
                        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                            ui.close();
                            if let Some(path) = save_dialog("SBML", "model.xml", "xml") {
                                self.send(Command::ExportSbml(path, current), "Exporting SBML");
                            }
                        }
                    }
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.busy.is_some() {
                    ui.spinner();
                    ui.label(RichText::new(self.busy.unwrap_or_default()).color(MUTED));
                } else if primary(
                    ui,
                    "Save project",
                    self.active_project.is_some() || self.model.is_some(),
                )
                .on_hover_text("Cmd/Ctrl+S")
                .clicked()
                {
                    self.save_project(false);
                }
            });
        });
    }

    fn heading(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                let title = self
                    .active_project
                    .as_ref()
                    .and_then(|path| self.library.get(path))
                    .map(|project| project.title.as_str())
                    .or_else(|| self.model.as_ref().map(|model| model.name.as_str()))
                    .unwrap_or("Untitled project");
                ui.add(
                    egui::Label::new(RichText::new(title).size(30.0).strong().color(TEXT))
                        .truncate(),
                )
                .on_hover_text(title);
                if let Some(model) = &self.model {
                    ui.label(
                        RichText::new(format!(
                            "{}{}   ·   {}",
                            if model.example { "Example  ·  " } else { "" },
                            model.source_kind,
                            model_counts(
                                model.network.species.len(),
                                model.network.reactions.len()
                            )
                        ))
                        .color(MUTED),
                    );
                } else {
                    ui.label(
                        RichText::new("Open an SBML or Antimony model to get started.")
                            .color(MUTED),
                    );
                }
            });
        });
        if let Some(title) = &mut self.rename_title {
            let mut rename = false;
            let mut cancel = false;
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(title).desired_width(240.0));
                rename = primary(ui, "Rename", !title.trim().is_empty()).clicked();
                cancel = quiet(ui, "Cancel", true).clicked();
            });
            if rename
                && let Some(path) = &self.active_project
                && let Some(mut project) = self.library.get(path).cloned()
            {
                project.title = self
                    .rename_title
                    .take()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                let result = self
                    .library
                    .save(path, project)
                    .map(|()| "Project renamed.".into())
                    .map_err(|error| error.to_string());
                self.feedback(result);
            } else if cancel {
                self.rename_title = None;
            }
        }
        ui.add_space(10.0);
        ui.add(TabBar::new(
            &mut self.view,
            [
                "Workspace",
                "Analysis",
                "Python",
                "Model source",
                "Files",
                "Assistant",
                "Find",
            ],
        ));
    }

    fn workspace(&mut self, ui: &mut Ui) {
        if self.model.is_none() {
            ui.add_space(50.0);
            ui.heading("Open a model to start");
            ui.label("Load SBML or Antimony from disk, or try a branching pathway.");
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if primary(ui, "Open model…", self.busy.is_none()).clicked() {
                    self.open_model();
                }
                if quiet(ui, "Paste model source", self.busy.is_none()).clicked() {
                    self.view = SOURCE_VIEW;
                }
            });
            return;
        }
        let compact = ui.available_width() < 820.0;
        egui::Panel::right("model_controls")
            .exact_size(if compact { 222.0 } else { 278.0 })
            .frame(
                Frame::new()
                    .fill(RAIL)
                    .inner_margin(Margin::symmetric(14, 12)),
            )
            .show(ui, |ui| self.controls(ui));
        self.plate(ui, compact);
    }

    fn plate(&mut self, ui: &mut Ui, compact: bool) {
        let Some(model) = &self.model else { return };
        let height = ui.available_height();
        let graph_height =
            ((height - 98.0) * if compact { 0.45 } else { 0.52 }).clamp(130.0, 340.0);
        let mut export = None;
        Frame::new()
            .inner_margin(Margin {
                left: 0,
                top: 10,
                right: 18,
                bottom: 0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    section(ui, "Reaction network");
                    if let Some(pick) = &self.selected {
                        let name = match pick {
                            Pick::Species(id) | Pick::Reaction(id) => id,
                        };
                        let color = match pick {
                            Pick::Species(id) => model
                                .network
                                .species
                                .iter()
                                .position(|species| &species.id == id)
                                .map_or(SIGNAL, |index| model.network.species_color(index)),
                            Pick::Reaction(_) => SIGNAL,
                        };
                        ui.add(
                            egui::Label::new(RichText::new(name).monospace().color(color))
                                .truncate(),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.expanded_network {
                            "Show time course"
                        } else {
                            "Expand network"
                        };
                        if quiet(ui, label, true).clicked() {
                            self.expanded_network = !self.expanded_network;
                        }
                    });
                });
                ui.add_space(5.0);
                self.network.show(
                    ui,
                    &model.network,
                    &mut self.selected,
                    if self.expanded_network {
                        (height - 45.0).max(200.0)
                    } else {
                        graph_height
                    },
                );
                if self.expanded_network {
                    return;
                }

                ui.add_space(9.0);
                ui.horizontal(|ui| {
                    section(
                        ui,
                        self.run.as_ref().map_or("Time course", |run| &run.label),
                    );
                    if let Some(run) = &self.run {
                        ui.label(
                            RichText::new(format!("{} samples · {}", run.matrix.nr, run.solver))
                                .color(MUTED)
                                .size(12.0),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(run) = &self.run {
                            ui.menu_button("Export", |ui| {
                                if ui.button("Time course as CSV…").clicked() {
                                    ui.close();
                                    if let Some(path) = save_dialog("CSV", "time-course.csv", "csv")
                                    {
                                        export = Some(
                                            engine::export_csv(&path, &run.matrix)
                                                .map(|()| format!("Saved {}", path.display())),
                                        );
                                    }
                                }
                                for (suffix, format) in [
                                    ("png", plot_export::Format::Png),
                                    ("svg", plot_export::Format::Svg),
                                ] {
                                    let kind = suffix.to_uppercase();
                                    if ui.button(format!("Chart as {kind}…")).clicked() {
                                        ui.close();
                                        if let Some(path) = save_dialog(
                                            &kind,
                                            &format!("time-course.{suffix}"),
                                            suffix,
                                        ) {
                                            export = Some(
                                                plot_export::write(
                                                    &path,
                                                    format,
                                                    &model.name,
                                                    run,
                                                    &model.network,
                                                )
                                                .map(|()| format!("Saved {}", path.display())),
                                            );
                                        }
                                    }
                                }
                            });
                        }
                    });
                });
                let Some(run) = &self.run else {
                    ui.add_space(16.0);
                    ui.label("Run a simulation to plot the selected outputs.");
                    return;
                };
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.results_view, 0, "Chart");
                    ui.selectable_value(&mut self.results_view, 1, "Data");
                });
                if !run.details.notes.is_empty() {
                    let details = run.details.notes.join(" ");
                    let tint = if run.details.settling_time.is_some() {
                        SIGNAL
                    } else {
                        MUTED
                    };
                    ui.add(
                        egui::Label::new(RichText::new(&details).size(12.0).color(tint)).truncate(),
                    )
                    .on_hover_text(details);
                }
                let plot_height = ui.available_height().max(110.0);
                if self.results_view == 0 {
                    visual::time_course(
                        ui,
                        &run.matrix,
                        &self.model.as_ref().unwrap().network,
                        &mut self.selected,
                        plot_height,
                        run.details.settling_time,
                    );
                } else {
                    show_matrix(ui, &run.matrix, &Theme::current(ui.ctx()));
                }
            });
        if let Some(result) = export {
            self.feedback(result);
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .show(ui, |ui| self.inspector_contents(ui));
    }

    fn inspector_contents(&mut self, ui: &mut Ui) {
        ui.set_min_width(ui.available_width());
        ui.add(TabBar::new(&mut self.inspector, ["Run setup", "Symbols"]));
        ui.add_space(12.0);
        if self.inspector == 0 {
            self.run_settings(ui);
        } else {
            self.symbols(ui);
        }
    }

    fn run_settings(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none();
        section(ui, "Simulation");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.settings.steady, false, "Time course");
            ui.selectable_value(&mut self.settings.steady, true, "Steady state")
                .on_hover_text("Find a fixed point and plot how the model approaches it.");
        });
        ui.add_space(6.0);
        egui::Grid::new("time_grid")
            .num_columns(2)
            .spacing([12.0, 7.0])
            .show(ui, |ui| {
                ui.label("Start time");
                ui.add_enabled(
                    !self.settings.steady,
                    egui::DragValue::new(&mut self.settings.start)
                        .speed(0.1)
                        .max_decimals(9),
                );
                ui.end_row();
                ui.label(if self.settings.steady {
                    "Initial horizon"
                } else {
                    "End time"
                })
                .on_hover_text("The steady-state search can extend this horizon if needed.");
                ui.add(
                    egui::DragValue::new(&mut self.settings.end)
                        .speed(0.1)
                        .max_decimals(9),
                );
                ui.end_row();
                ui.label("Output points");
                ui.add(egui::DragValue::new(&mut self.settings.points).range(2..=100_001));
                ui.end_row();
                ui.label("Integrator");
                let mut selected = self.settings.solver.name;
                egui::ComboBox::from_id_salt("integrator")
                    .selected_text(solver_label(selected))
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for name in INTEGRATORS {
                            ui.selectable_value(&mut selected, name, solver_label(name));
                        }
                    });
                if selected != self.settings.solver.name {
                    self.settings.solver =
                        Solver::integrator(selected).expect("registered integrator");
                }
                ui.end_row();
            });
        ui.add_space(5.0);
        if self.settings.steady {
            ui.label(
                RichText::new("Starts from initial conditions.")
                    .color(MUTED)
                    .size(12.0),
            );
        } else {
            ui.checkbox(&mut self.settings.reset, "Start from initial state")
                .on_hover_text(
                    "Reset the species and time before each run. Edited parameters stay in effect.",
                );
        }
        let button_label = if self.settings.steady {
            "Run to steady state"
        } else {
            "Run simulation"
        };
        if primary(ui, button_label, idle)
            .on_hover_text("Cmd/Ctrl+Enter")
            .clicked()
        {
            self.simulate();
        }
        if let Some(run) = &self.run {
            ui.label(
                RichText::new(format!(
                    "Last run · {:.1} ms",
                    run.elapsed.as_secs_f64() * 1000.0
                ))
                .color(MUTED)
                .size(12.0),
            );
        }
        if let Some(model) = &self.model
            && let Some(Pick::Species(id)) = &self.selected
            && let Some((index, species)) = model
                .network
                .species
                .iter()
                .enumerate()
                .find(|(_, species)| species.id == *id)
        {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!("{} · {}", species.id, species.compartment))
                    .color(model.network.species_color(index))
                    .monospace(),
            );
            if !species.name.is_empty() && species.name != species.id {
                ui.label(RichText::new(&species.name).color(MUTED));
            }
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(5.0);

        section(ui, "Outputs");
        let count = self
            .settings
            .selections
            .iter()
            .filter(|name| name.as_str() != "time")
            .count();
        ui.label(
            RichText::new(format!("{count} selected plus time"))
                .color(MUTED)
                .size(12.0),
        );
        if let Some(model) = &self.model {
            let columns = model
                .selections
                .iter()
                .filter(|name| name.as_str() != "time")
                .take(12);
            ui.horizontal_wrapped(|ui| {
                for name in columns {
                    let mut active = self.settings.selections.contains(name);
                    if ui
                        .checkbox(&mut active, RichText::new(name).monospace())
                        .changed()
                    {
                        set_selection(&mut self.settings.selections, name, active);
                    }
                }
            });
        }
        if quiet(
            ui,
            if self.choose_outputs {
                "Hide outputs"
            } else {
                "Choose outputs"
            },
            true,
        )
        .clicked()
        {
            self.choose_outputs = !self.choose_outputs;
        }
        if self.choose_outputs {
            self.outputs(ui);
        }

        ui.add_space(10.0);
        egui::CollapsingHeader::new("Advanced settings").show(ui, |ui| {
            self.solver_settings(ui);
        });
    }

    fn outputs(&mut self, ui: &mut Ui) {
        let Some(model) = &self.model else { return };
        ui.add(
            egui::TextEdit::singleline(&mut self.output_filter)
                .hint_text("Filter outputs")
                .desired_width(f32::INFINITY),
        );
        ui.horizontal(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.custom_output)
                    .hint_text("Selection expression")
                    .desired_width((ui.available_width() - 68.0).max(80.0)),
            );
            let add = quiet(ui, "Add", !self.custom_output.trim().is_empty()).clicked()
                || (input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)));
            if add {
                let value = self.custom_output.trim();
                if !value.is_empty() && value != "time" {
                    set_selection(&mut self.settings.selections, value, true);
                }
                self.custom_output.clear();
            }
        });
        let listed: std::collections::HashSet<_> = model
            .categories
            .iter()
            .flat_map(|(_, names)| names.iter())
            .collect();
        let custom: Vec<_> = self
            .settings
            .selections
            .iter()
            .filter(|name| !listed.contains(name))
            .cloned()
            .collect();
        for name in custom {
            let mut active = true;
            if ui
                .checkbox(&mut active, RichText::new(&name).monospace())
                .changed()
            {
                set_selection(&mut self.settings.selections, &name, active);
            }
        }
        let query = self.output_filter.to_ascii_lowercase();
        ScrollArea::vertical()
            .id_salt("output_list")
            .max_height(220.0)
            .show(ui, |ui| {
                for (category, names) in &model.categories {
                    if names.is_empty()
                        || !names.iter().any(|name| {
                            name != "time" && name.to_ascii_lowercase().contains(&query)
                        })
                    {
                        continue;
                    }
                    ui.label(RichText::new(*category).size(12.0).color(MUTED));
                    for name in names {
                        if name == "time" || !name.to_ascii_lowercase().contains(&query) {
                            continue;
                        }
                        let mut active = self.settings.selections.contains(name);
                        if ui
                            .checkbox(&mut active, RichText::new(name).monospace())
                            .changed()
                        {
                            set_selection(&mut self.settings.selections, name, active);
                        }
                    }
                }
            });
    }

    fn solver_settings(&mut self, ui: &mut Ui) {
        let mut conservation = self.model.as_ref().is_some_and(|model| model.conservation);
        if ui
            .add_enabled(
                self.busy.is_none(),
                egui::Checkbox::new(&mut conservation, "Conserved moieties"),
            )
            .changed()
        {
            self.send(Command::Conservation(conservation), "Updating model");
        }
        if quiet(ui, "Reset model state", self.busy.is_none())
            .on_hover_text("Restore initial species, parameters, and time.")
            .clicked()
        {
            self.send(Command::Reset, "Resetting model");
        }
        for param in &mut self.settings.solver.params {
            if param.name == "variable_step_size" {
                continue;
            }
            ui.push_id(param.name, |ui| {
                ui.label(param.display).on_hover_text(param.hint);
                match &mut param.value {
                    Value::Bool(value) => {
                        ui.checkbox(value, "Enabled").on_hover_text(param.hint);
                    }
                    Value::Int(value) => {
                        ui.add(egui::DragValue::new(value))
                            .on_hover_text(param.hint);
                    }
                    Value::UInt(value) => {
                        let mut buffer = value.to_string();
                        let response =
                            ui.add(egui::TextEdit::singleline(&mut buffer).desired_width(130.0));
                        if response.changed()
                            && let Ok(parsed) = buffer.parse()
                        {
                            *value = parsed;
                        }
                    }
                    Value::Double(value) => {
                        let speed = (value.abs() / 10.0).clamp(1e-12, 0.01);
                        ui.add(egui::DragValue::new(value).speed(speed).max_decimals(14))
                            .on_hover_text(param.hint);
                    }
                    Value::Str(value) => {
                        ui.text_edit_singleline(value);
                    }
                    Value::Doubles(values) => {
                        ui.label(
                            RichText::new(format!("{} values · edit in Python", values.len()))
                                .color(MUTED),
                        );
                    }
                }
            });
        }
        if quiet(ui, "Restore solver defaults", true).clicked() {
            self.settings.solver =
                Solver::integrator(self.settings.solver.name).expect("registered integrator");
        }
    }

    fn symbols(&mut self, ui: &mut Ui) {
        let Some(model) = self.model.as_ref() else {
            return;
        };
        section(ui, "Model symbols");
        ui.label(
            RichText::new(format!("Current state at t = {}", number(model.time))).color(MUTED),
        );
        ui.add_space(7.0);
        if let Some(Pick::Reaction(id)) = &self.selected
            && let Some(reaction) = model
                .network
                .reactions
                .iter()
                .find(|reaction| &reaction.id == id)
        {
            ui.label(
                RichText::new(&reaction.id)
                    .monospace()
                    .strong()
                    .color(SIGNAL),
            );
            if !reaction.name.is_empty() {
                ui.label(&reaction.name);
            }
            if !reaction.modifiers.is_empty() {
                ui.label(format!("Modifiers · {}", reaction.modifiers.join(", ")));
            }
            ui.separator();
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.symbol_filter)
                .hint_text("Find a symbol")
                .desired_width(f32::INFINITY),
        );
        let mut kind = "";
        let mut update = None;
        for symbol in &model.symbols {
            if !symbol
                .id
                .to_ascii_lowercase()
                .contains(&self.symbol_filter.to_ascii_lowercase())
            {
                continue;
            }
            if kind != symbol.kind {
                kind = symbol.kind;
                ui.add_space(7.0);
                ui.label(RichText::new(kind).color(MUTED).size(12.0));
            }
            ui.push_id(&symbol.id, |ui| {
                ui.horizontal(|ui| {
                    let id = symbol.id.trim_start_matches('[').trim_end_matches(']');
                    let is_reaction = kind == "Reactions";
                    let pick = if is_reaction {
                        Pick::Reaction(id.into())
                    } else {
                        Pick::Species(id.into())
                    };
                    if matches!(kind, "Species" | "Boundary species" | "Reactions") {
                        if ui
                            .selectable_label(
                                self.selected.as_ref() == Some(&pick),
                                RichText::new(&symbol.id).monospace().color(
                                    model
                                        .network
                                        .species
                                        .iter()
                                        .position(|species| species.id == id)
                                        .map_or(TEXT, |index| model.network.species_color(index)),
                                ),
                            )
                            .clicked()
                        {
                            self.selected = if self.selected.as_ref() == Some(&pick) {
                                None
                            } else {
                                Some(pick)
                            };
                        }
                    } else {
                        ui.label(RichText::new(&symbol.id).monospace());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(value) = symbol.value {
                            if ui
                                .add_enabled(
                                    symbol.editable && self.busy.is_none(),
                                    egui::Button::new(RichText::new(number(value)).monospace()),
                                )
                                .on_hover_text("Edit current value")
                                .clicked()
                            {
                                self.value_editor =
                                    Some((symbol.id.clone(), value.to_string(), false));
                            }
                        } else {
                            ui.label("—");
                        }
                    });
                });
                if let Some((id, value, initial)) = &mut self.value_editor
                    && id == &symbol.id
                {
                    let response =
                        ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
                    if matches!(kind, "Species" | "Boundary species") {
                        ui.checkbox(initial, "Use as initial value")
                            .on_hover_text("Set the starting concentration for subsequent runs.");
                    }
                    if !response.has_focus() && ui.memory(|memory| memory.focused().is_none()) {
                        response.request_focus();
                    }
                    ui.horizontal(|ui| {
                        let parsed = value.parse::<f64>().ok().filter(|value| value.is_finite());
                        let submit = primary(ui, "Apply", self.busy.is_none() && parsed.is_some())
                            .clicked()
                            || (response.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                        if submit && let Some(value) = parsed {
                            update = Some(Some(Command::SetValue(id.clone(), value, *initial)));
                        }
                        if quiet(ui, "Cancel", true).clicked() {
                            update = Some(None);
                        }
                    });
                }
            });
        }
        if let Some(update) = update {
            self.value_editor = None;
            if let Some(command) = update {
                self.send(command, "Updating model");
            }
        }
    }

    fn analysis(&mut self, ui: &mut Ui) {
        let symbols = self.model.as_ref().map(|model| AnalysisSymbols {
            species: &model.species,
            parameters: &model.parameters,
            reactions: &model.reactions,
            boundary: &model.boundary,
        });
        match self
            .analysis_view
            .show(ui, self.busy.is_some(), self.analysis.as_ref(), symbols)
        {
            Some(AnalysisAction::Run(request)) => self.send(Command::Analyze(request), "Analyzing"),
            Some(AnalysisAction::Export) => {
                if let Some(result) = self.analysis.as_ref()
                    && let Some(path) = save_dialog("CSV", "analysis.csv", "csv")
                {
                    let result = engine::export_csv(&path, &result.matrix)
                        .map(|()| format!("Saved {}", path.display()));
                    self.feedback(result);
                }
            }
            None => {}
        }
    }

    fn scripts(&mut self, ui: &mut Ui) {
        ui.add_space(13.0);
        let ready = self.busy.is_none();
        ui.horizontal_wrapped(|ui| {
            section(ui, "Python script");
            if quiet(ui, "Open script…", ready).clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Python", &["py"])
                    .pick_file()
            {
                self.load_script(path);
            }
            if quiet(ui, "Save script…", ready).clicked()
                && let Some(path) = save_dialog("Python", "simulation.py", "py")
            {
                self.feedback(
                    fs::write(&path, &self.script)
                        .map(|()| format!("Saved {}", path.display()))
                        .map_err(|error| error.to_string()),
                );
            }
            if self.cancel.is_some() {
                if quiet(ui, "Stop", true).clicked()
                    && let Some(cancel) = &self.cancel
                {
                    cancel.store(true, Ordering::Relaxed);
                }
            } else if primary(
                ui,
                "Run script",
                ready
                    && self.python_available
                    && self.model.is_some()
                    && !self.script.trim().is_empty(),
            )
            .on_hover_text("Cmd/Ctrl+Enter")
            .clicked()
            {
                self.run_script();
            }
        });
        ui.add_space(5.0);
        ui.label(RichText::new("rr starts from the current model. Use publish(result) to send a time course to Workspace.").color(MUTED));
        ui.label(RichText::new("Use apply_model() to replace the workspace model after a successful run. Run Python files you trust.").color(MUTED));
        if !self.python_available {
            ui.label(RichText::new("The Python runtime is missing. Open the packaged app or run scripts/prepare-runtime.sh from the source checkout.").color(ERROR));
        }
        if let Some(path) = &self.script_path {
            ui.add(
                egui::Label::new(
                    RichText::new(path.display().to_string())
                        .size(12.0)
                        .color(MUTED),
                )
                .truncate(),
            );
        }
        ui.add_space(9.0);
        let body = ui.available_height();
        code_editor(
            ui,
            "script_source",
            &mut self.script,
            (body * 0.53).max(130.0),
        );
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            section(ui, "Console");
            if quiet(ui, "Clear", !self.output.is_empty() && ready).clicked() {
                self.output.clear();
            }
            if self.run.as_ref().is_some_and(|run| run.solver == "Python")
                && quiet(ui, "View time course", true).clicked()
            {
                self.view = 0;
            }
        });
        Frame::new()
            .fill(FIELD)
            .stroke(Stroke::new(1.0, BORDER))
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ScrollArea::both()
                    .id_salt("script_console")
                    .max_height(ui.available_height().max(60.0) - 12.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if self.output.is_empty() {
                            ui.label(RichText::new("Script output will appear here.").color(MUTED));
                        } else {
                            ui.add(
                                egui::Label::new(RichText::new(&self.output).monospace())
                                    .selectable(true),
                            );
                        }
                    });
            });
    }

    fn load_script(&mut self, path: PathBuf) {
        match fs::read_to_string(&path) {
            Ok(script) => {
                self.script = script;
                self.script_path = Some(path);
                self.view = PYTHON_VIEW;
                self.feedback(Ok("Script opened.".into()));
            }
            Err(error) => self.feedback(Err(error.to_string())),
        }
    }

    fn source(&mut self, ui: &mut Ui) {
        ui.add_space(13.0);
        ui.horizontal_wrapped(|ui| {
            section(ui, "Model source");
            if primary(
                ui,
                "Load from editor",
                !self.source_draft.trim().is_empty() && self.busy.is_none(),
            )
            .on_hover_text("Compile the draft  ·  Cmd/Ctrl+Enter")
            .clicked()
            {
                self.load_draft();
            }
            if let Some(model) = &self.model {
                if quiet(ui, "Show SBML", true).clicked() {
                    self.source_draft.clone_from(&model.sbml);
                }
                if quiet(
                    ui,
                    "Restore loaded source",
                    self.source_draft != model.source,
                )
                .clicked()
                {
                    self.source_draft.clone_from(&model.source);
                }
            }
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Paste or edit SBML or Antimony, then load it to update the workspace.")
                .color(MUTED),
        );
        ui.add_space(9.0);
        code_editor(
            ui,
            "model_editor",
            &mut self.source_draft,
            (ui.available_height() - 15.0).max(130.0),
        );
    }

    fn load_draft(&mut self) {
        let base = self
            .draft_base
            .clone()
            .or_else(|| self.model.as_ref().and_then(|model| model.base.clone()));
        self.send(
            Command::Load(Source::Text {
                name: String::new(),
                text: self.source_draft.clone(),
                base,
            }),
            "Compiling model source",
        );
    }

    fn status(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
            let color = if self.error {
                ERROR
            } else if self.busy.is_some() {
                Color32::from_rgb(143, 91, 24)
            } else {
                SIGNAL
            };
            ui.painter().circle_filled(rect.center(), 3.0, color);
            let status = if self.message.is_empty() {
                "Ready"
            } else {
                &self.message
            };
            ui.add(
                egui::Label::new(RichText::new(status).size(12.0).color(if self.error {
                    ERROR
                } else {
                    MUTED
                }))
                .truncate(),
            )
            .on_hover_text(status);
            if self.error && quiet(ui, "Details", true).clicked() {
                self.error_details(ui.ctx());
            }
        });
        if ui.ctx().data(|data| {
            data.get_temp::<bool>(egui::Id::unique("error_details"))
                .unwrap_or(false)
        }) {
            let mut open = true;
            egui::Window::new("Operation details")
                .open(&mut open)
                .resizable(true)
                .default_width(560.0)
                .show(ui.ctx(), |ui| {
                    ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                        ui.add(egui::Label::new(&self.message).selectable(true).wrap());
                    });
                });
            if !open {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(egui::Id::unique("error_details"), false));
            }
        }
    }

    fn error_details(&self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::unique("error_details"), true));
    }
}

impl eframe::App for Workbench {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.collect_events(ui.ctx());
        self.collect_legacy_import();
        if self.assistant.poll()
            && self.active_project.is_some()
            && let Err(error) = self.persist_project(None)
        {
            self.feedback(Err(error));
        }
        if !self.closing
            && !self.home
            && self.active_project.is_some()
            && ui.input(|input| input.viewport().close_requested())
        {
            if self.busy.is_some() || self.model.is_some() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_after_saving = true;
            } else if let Err(error) = self.persist_project(None) {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.feedback(Err(error));
            }
        }
        if self.close_after_saving && !self.closing && self.busy.is_none() {
            self.save_project(false);
            if self.busy.is_none() {
                self.close_after_saving = false;
                if !self.error {
                    self.closing = true;
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        self.shortcuts(ui.ctx());
        egui::Panel::top("application_toolbar")
            .frame(
                Frame::new()
                    .fill(RAIL)
                    .inner_margin(Margin::symmetric(18, 8)),
            )
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status_footer")
            .frame(
                Frame::new()
                    .fill(RAIL)
                    .inner_margin(Margin::symmetric(16, 3)),
            )
            .show(ui, |ui| self.status(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(APP_BG)
                    .inner_margin(Margin::symmetric(21, 14)),
            )
            .show(ui, |ui| {
                if self.home {
                    self.projects_page(ui);
                    return;
                }
                self.heading(ui);
                match self.view {
                    0 => self.workspace(ui),
                    1 => self.analysis(ui),
                    PYTHON_VIEW => self.scripts(ui),
                    SOURCE_VIEW => self.source(ui),
                    FILES_VIEW => self.project_files(ui),
                    ASSISTANT_VIEW => self.assistant_page(ui),
                    FIND_VIEW => self.find_page(ui),
                    _ => {}
                }
            });
    }
}

impl Drop for Workbench {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn install_theme(ctx: &Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.add_font(egui::FontInsert::new(
        "Figtree",
        egui::FontData::from_static(include_bytes!("../assets/Figtree-Variable.ttf")),
        vec![egui::InsertFontFamily {
            family: egui::FontFamily::Proportional,
            priority: egui::FontPriority::Highest,
        }],
    ));
    let mut theme = Theme::frost();
    theme.palette.bg = APP_BG;
    theme.palette.card = RAIL;
    theme.palette.input_bg = FIELD;
    theme.palette.border = BORDER;
    theme.palette.focus = SIGNAL;
    theme.palette.text = TEXT;
    theme.palette.text_muted = MUTED;
    theme.palette.text_faint = Color32::from_rgb(92, 107, 126);
    theme.palette.blue = Color32::from_rgb(38, 52, 68);
    theme.palette.blue_hover = Color32::from_rgb(56, 74, 91);
    theme.install(ctx);
    ctx.global_style_mut(|style| {
        style
            .text_styles
            .insert(egui::TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, FontId::proportional(13.0));
        style.spacing.item_spacing = Vec2::new(8.0, 5.0);
        style.spacing.interact_size.y = 25.0;
    });
}

fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(17.0).strong().color(TEXT));
}

fn primary(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add(Button::new(label).accent(Accent::Blue).enabled(enabled))
}

fn quiet(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    ui.add(
        Button::new(label)
            .outline()
            .size(ButtonSize::Small)
            .enabled(enabled),
    )
}

fn draw_mark(ui: &Ui, rect: egui::Rect) {
    let x = rect.left();
    let y = rect.center().y;
    let p = [
        egui::pos2(x + 3.0, y),
        egui::pos2(x + 12.0, y),
        egui::pos2(x + 22.0, y - 6.0),
        egui::pos2(x + 22.0, y + 6.0),
    ];
    for endpoint in [0, 2, 3] {
        ui.painter()
            .line_segment([p[1], p[endpoint]], Stroke::new(1.4, SIGNAL));
        ui.painter().circle_filled(p[endpoint], 2.0, SIGNAL);
    }
    ui.painter().circle_filled(p[1], 2.6, SIGNAL);
}

fn code_editor(ui: &mut Ui, id: &str, text: &mut String, height: f32) {
    Frame::new()
        .fill(FIELD)
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(8)
        .show(ui, |ui| {
            ScrollArea::both()
                .id_salt(id)
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_sized(
                        [ui.available_width(), height],
                        egui::TextEdit::multiline(text)
                            .code_editor()
                            .frame(Frame::new())
                            .desired_width(f32::INFINITY)
                            .id_source(id),
                    );
                });
        });
}

fn solver_label(name: &str) -> &str {
    match name {
        "cvode" => "CVODE",
        "gillespie" => "Gillespie",
        "rk4" => "RK4",
        "rk45" => "RK45",
        "euler" => "Euler",
        _ => name,
    }
}

fn save_dialog(title: &str, file_name: &str, extension: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(title, &[extension])
        .set_file_name(file_name)
        .save_file()
}

fn set_selection(selections: &mut Vec<String>, id: &str, active: bool) {
    if active && !selections.iter().any(|name| name == id) {
        selections.push(id.into());
    } else if !active {
        selections.retain(|name| name != id);
    }
}

fn model_counts(species: usize, reactions: usize) -> String {
    let suffix = if reactions == 1 { "" } else { "s" };
    format!("{species} species · {reactions} reaction{suffix}")
}

fn project_age(updated: u64) -> String {
    let elapsed = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_millis() as u64;
    match elapsed.saturating_sub(updated) / 60_000 {
        0 => "Just now".into(),
        minutes @ 1..60 => format!("{minutes} min ago"),
        minutes @ 60..1440 => format!("{} h ago", minutes / 60),
        minutes => format!("{} d ago", minutes / 1440),
    }
}
fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
}

fn number(value: f64) -> String {
    if value == 0.0 {
        "0".into()
    } else if !value.is_finite() || !(0.0001..1_000_000.0).contains(&value.abs()) {
        format!("{value:.5e}")
    } else {
        format!("{value:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}
