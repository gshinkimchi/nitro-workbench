use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant},
};

use eframe::egui;
use roadrunner_nitro::rr::{Matrix, RoadRunner, Solver};

use crate::{
    analysis_view::{AnalysisRequest, AnalysisResult, CoefficientKind, MatrixKind},
    scripting::{self, ScriptOutput, ScriptRequest},
    visual::Network,
};

pub const DEMO: &str = include_str!("../assets/branching.ant");
const MAX_CELLS: usize = 10_000_000;

pub enum Source {
    Example,
    File(PathBuf),
    Text {
        name: String,
        text: String,
        base: Option<PathBuf>,
    },
}

pub struct Model {
    pub name: String,
    pub source: String,
    pub base: Option<PathBuf>,
    pub source_kind: &'static str,
    pub example: bool,
    pub sbml: String,
    pub network: Network,
    pub species: Vec<String>,
    pub boundary: Vec<String>,
    pub parameters: Vec<String>,
    pub reactions: Vec<String>,
    pub categories: Vec<(&'static str, Vec<String>)>,
    pub symbols: Vec<Symbol>,
    pub selections: Vec<String>,
    pub time: f64,
    pub conservation: bool,
}

pub struct Symbol {
    pub id: String,
    pub kind: &'static str,
    pub value: Option<f64>,
    pub editable: bool,
}

#[derive(Clone)]
pub struct Settings {
    pub start: f64,
    pub end: f64,
    pub points: usize,
    pub solver: Solver,
    pub reset: bool,
    pub steady: bool,
    pub selections: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 24.0,
            points: 241,
            solver: Solver::integrator("cvode").expect("built-in integrator"),
            reset: true,
            steady: false,
            selections: vec!["time".into()],
        }
    }
}

pub struct Run {
    pub matrix: Matrix,
    pub label: String,
    pub solver: String,
    pub elapsed: Duration,
    pub details: crate::course::Details,
}

pub enum Command {
    Load(Source),
    Simulate(Settings),
    Analyze(AnalysisRequest),
    SetValue(String, f64, bool),
    Reset,
    Conservation(bool),
    SaveState(PathBuf),
    SnapshotProject,
    RestoreProject {
        title: String,
        model: crate::projects::ProjectModel,
    },
    OpenState(PathBuf),
    ExportSbml(PathBuf, bool),
    Script {
        source: String,
        path: Option<PathBuf>,
        cancel: Arc<AtomicBool>,
        solver: Solver,
    },
}

pub enum Event {
    Loaded(Box<Model>),
    ProjectSnapshot(String),
    Values(Vec<Symbol>, f64, bool),
    Simulated(Run),
    Analyzed(AnalysisResult),
    ScriptOutput(ScriptOutput),
    Finished(Result<String, String>),
}

pub fn start(ctx: egui::Context) -> (mpsc::Sender<Command>, mpsc::Receiver<Event>) {
    let (requests, commands) = mpsc::channel();
    let (events, responses) = mpsc::channel();
    thread::Builder::new()
        .name("nitro-engine".into())
        .spawn(move || {
            let mut worker = Engine {
                rr: RoadRunner::new(),
                model: None,
            };
            let send = |event| {
                let _ = events.send(event);
                ctx.request_repaint();
            };
            for command in commands {
                let result = worker.process(command, &send);
                if worker.rr.is_model_loaded() {
                    let symbols = symbols(&mut worker.rr);
                    send(Event::Values(
                        symbols,
                        worker.rr.time(),
                        worker.rr.conservation_laws(),
                    ));
                }
                send(Event::Finished(result));
            }
        })
        .expect("start Nitro worker");
    (requests, responses)
}

struct Engine {
    rr: RoadRunner,
    model: Option<ScriptModel>,
}

struct ScriptModel {
    sbml: String,
    base: Option<PathBuf>,
}

impl Engine {
    fn load(&mut self, source: Source, send: &impl Fn(Event)) -> Result<String, String> {
        let example = matches!(source, Source::Example);
        let (mut name, text, base) = match source {
            Source::Example => ("Branching pathway".into(), DEMO.into(), None),
            Source::File(path) => {
                let path = path.canonicalize().map_err(|error| error.to_string())?;
                let text = fs::read_to_string(&path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                (
                    file_title(&path),
                    text,
                    path.parent().map(Path::to_path_buf),
                )
            }
            Source::Text { name, text, base } => (name, text, base),
        };
        let input = text.trim_start_matches('\u{feff}').trim_start();
        if input.is_empty() {
            return Err("The model source is empty.".into());
        }
        let (kind, mut sbml) = if input.starts_with('<') {
            ("SBML", input.to_owned())
        } else {
            let parsed = antimony::parse(input);
            if parsed.has_errors() {
                return Err(parsed.diagnostics.to_string());
            }
            ("Antimony", antimony::sbml::write_sbml(&parsed.document))
        };
        if sbml.contains("/comp/") {
            sbml = sbml_io::comp::flatten(&sbml, base.as_deref())?;
        }
        let network = Network::from_sbml(&sbml)?;
        if name.trim().is_empty() {
            name = sbml_title(&sbml).unwrap_or_else(|| "Untitled model".into());
        }
        let mut rr = RoadRunner::new();
        rr.load_sbml(&sbml, base.as_deref())?;
        self.model = Some(ScriptModel {
            sbml: sbml.clone(),
            base: base.clone(),
        });
        let model = model_info(&mut rr, name, text, kind, base, sbml, network, example);
        self.rr = rr;
        send(Event::Loaded(Box::new(model)));
        Ok("Model loaded.".into())
    }

    fn restore(
        &mut self,
        path: &Path,
        from_script: bool,
        send: &impl Fn(Event),
    ) -> Result<(), String> {
        let state = fs::read_to_string(path).map_err(|error| error.to_string())?;
        if !state.starts_with("roadrunner_nitro state 1\n") {
            return Err("This file is not a Nitro state file.".into());
        }
        let (_, sbml) = state
            .split_once("\nsbml\n")
            .ok_or("State file has no model.")?;
        let network = Network::from_sbml(sbml)?;
        let mut rr = RoadRunner::new();
        rr.load_state(path)?;
        let base = if from_script {
            self.model.as_ref().and_then(|model| model.base.clone())
        } else {
            path.parent().map(Path::to_path_buf)
        };
        let title = if from_script {
            sbml_title(sbml).unwrap_or_else(|| "Python model".into())
        } else {
            file_title(path)
        };
        self.model = Some(ScriptModel {
            sbml: sbml.into(),
            base: base.clone(),
        });
        let model = model_info(
            &mut rr,
            title,
            sbml.into(),
            "SBML",
            base,
            sbml.into(),
            network,
            false,
        );
        self.rr = rr;
        send(Event::Loaded(Box::new(model)));
        Ok(())
    }

    fn process(&mut self, command: Command, send: &impl Fn(Event)) -> Result<String, String> {
        match command {
            Command::Load(source) => self.load(source, send),
            Command::SnapshotProject => {
                let file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
                self.rr.save_state(file.path())?;
                let state = fs::read_to_string(file.path()).map_err(|error| error.to_string())?;
                send(Event::ProjectSnapshot(state));
                Ok("Project saved.".into())
            }
            Command::RestoreProject { title, model } => {
                if let Some(state) = &model.state {
                    let file = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
                    fs::write(file.path(), state).map_err(|error| error.to_string())?;
                    self.restore(file.path(), false, &|event| {
                        if let Event::Loaded(mut loaded) = event {
                            loaded.name.clone_from(&title);
                            loaded.source.clone_from(&model.source);
                            loaded.base.clone_from(&model.base);
                            loaded.source_kind = if model.format == "Antimony" {
                                "Antimony"
                            } else {
                                "SBML"
                            };
                            send(Event::Loaded(loaded));
                        }
                    })?;
                    if let Some(script_model) = &mut self.model {
                        script_model.base.clone_from(&model.base);
                    }
                    Ok("Project opened.".into())
                } else {
                    self.load(
                        Source::Text {
                            name: title,
                            text: model.source,
                            base: model.base,
                        },
                        send,
                    )
                }
            }
            Command::OpenState(path) => {
                self.restore(&path, false, send)?;
                Ok("Nitro state loaded.".into())
            }
            Command::Simulate(settings) => {
                let started = Instant::now();
                let (matrix, details) = crate::course::run(&mut self.rr, &settings)?;
                let rows = matrix.nr;
                send(Event::Simulated(Run {
                    matrix,
                    label: if settings.steady {
                        "Approach to steady state"
                    } else {
                        "Time course"
                    }
                    .into(),
                    solver: settings.solver.name.into(),
                    elapsed: started.elapsed(),
                    details,
                }));
                Ok(format!("Simulation complete · {rows} samples"))
            }
            Command::Analyze(request) => {
                send(Event::Analyzed(analyze(&mut self.rr, request)?));
                Ok("Analysis complete.".into())
            }
            Command::SetValue(id, value, initial) => {
                if !value.is_finite() {
                    return Err("Enter a finite value.".into());
                }
                if initial {
                    let key = id.trim_start_matches('[').trim_end_matches(']');
                    self.rr.set_init(key, true, value)?;
                } else {
                    self.rr.set_value(&id, value)?;
                }
                Ok(format!(
                    "Updated {id}. Run again to update the time course."
                ))
            }
            Command::Reset => {
                self.rr.reset_all()?;
                Ok("Model state reset to its initial values.".into())
            }
            Command::Conservation(on) => {
                self.rr.set_conservation_laws(on)?;
                Ok(if on {
                    "Conserved moieties enabled."
                } else {
                    "Conserved moieties disabled."
                }
                .into())
            }
            Command::SaveState(path) => {
                self.rr.save_state(&path)?;
                Ok(format!("Saved {}", path.display()))
            }
            Command::ExportSbml(path, current) => {
                let text = if current {
                    self.rr.get_current_sbml()?
                } else {
                    self.rr.get_sbml()?
                };
                fs::write(&path, text).map_err(|error| error.to_string())?;
                Ok(format!("Saved {}", path.display()))
            }
            Command::Script {
                source,
                path,
                cancel,
                solver,
            } => {
                let model = self
                    .model
                    .as_ref()
                    .ok_or("Open a model before running a script.")?;
                let state_file =
                    tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
                self.rr.save_state(state_file.path())?;
                let bytes = fs::read(state_file.path()).map_err(|error| error.to_string())?;
                let started = Instant::now();
                let result = scripting::run(
                    ScriptRequest {
                        source,
                        sbml: model.sbml.clone(),
                        base: model.base.clone(),
                        state: Some(bytes),
                        script_path: path,
                    },
                    cancel,
                    |output| send(Event::ScriptOutput(output)),
                )?;
                if let Some(state) = result.state {
                    let file = tempfile::Builder::new()
                        .prefix("script-model")
                        .suffix(".nitrostate")
                        .tempfile()
                        .map_err(|error| error.to_string())?;
                    fs::write(file.path(), state).map_err(|error| error.to_string())?;
                    self.restore(file.path(), true, send)?;
                    self.rr.set_integrator(solver.name)?;
                }
                if let Some(matrix) = result.published {
                    send(Event::Simulated(Run {
                        matrix,
                        label: "Python time course".into(),
                        solver: "Python".into(),
                        elapsed: started.elapsed(),
                        details: Default::default(),
                    }));
                }
                Ok("Script finished.".into())
            }
        }
    }
}

fn sbml_title(sbml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(sbml).ok()?;
    let model = doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name("model"))?;
    model
        .attribute("name")
        .filter(|name| !name.is_empty())
        .or_else(|| model.attribute("id"))
        .map(str::to_owned)
}

fn file_title(path: &Path) -> String {
    path.file_stem().map_or_else(
        || "Untitled model".into(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn model_info(
    rr: &mut RoadRunner,
    name: String,
    source: String,
    source_kind: &'static str,
    base: Option<PathBuf>,
    sbml: String,
    network: Network,
    example: bool,
) -> Model {
    Model {
        name,
        source,
        source_kind,
        base,
        sbml,
        network,
        example,
        species: rr.floating_ids(),
        boundary: rr.boundary_ids(),
        parameters: rr.global_parameter_ids(),
        reactions: rr.reaction_ids(),
        categories: rr.available_time_course_symbols(),
        symbols: symbols(rr),
        selections: rr.selections().to_vec(),
        time: rr.time(),
        conservation: rr.conservation_laws(),
    }
}

fn symbols(rr: &mut RoadRunner) -> Vec<Symbol> {
    [
        ("Species", rr.floating_ids()),
        ("Boundary species", rr.boundary_ids()),
        ("Parameters", rr.global_parameter_ids()),
        ("Compartments", rr.compartment_ids()),
        ("Reactions", rr.reaction_ids()),
    ]
    .into_iter()
    .flat_map(|(kind, ids)| ids.into_iter().map(move |id| (kind, id)))
    .map(|(kind, id)| {
        let selection = match kind {
            "Species" | "Boundary species" => format!("[{id}]"),
            _ => id.clone(),
        };
        Symbol {
            id: selection.clone(),
            kind,
            value: rr.get_value(&selection).ok(),
            editable: kind != "Reactions",
        }
    })
    .collect()
}

pub(crate) fn simulate(rr: &mut RoadRunner, settings: &Settings) -> Result<Matrix, String> {
    if !settings.start.is_finite() || !settings.end.is_finite() || settings.end <= settings.start {
        return Err("End time must be greater than start time. Use finite values.".into());
    }
    if !(2..=100_001).contains(&settings.points) {
        return Err("Choose between 2 and 100,001 output points.".into());
    }
    let mut seen = HashSet::new();
    let selections: Vec<_> = std::iter::once("time".to_string())
        .chain(settings.selections.iter().cloned())
        .filter(|name| seen.insert(name.clone()))
        .collect();
    if selections.len() < 2 {
        return Err("Choose at least one output symbol.".into());
    }
    if settings.points.saturating_mul(selections.len()) > MAX_CELLS {
        return Err(
            "Reduce the output points or selection count. This time course is too large.".into(),
        );
    }
    let mut solver = settings.solver.clone();
    if solver.get("variable_step_size").is_ok() {
        solver.set(
            "variable_step_size",
            roadrunner_nitro::rr::Value::Bool(false),
        )?;
    }
    rr.set_selections(&selections)?;
    rr.set_integrator(settings.solver.name)?;
    *rr.integrator_mut() = solver;
    if settings.reset {
        rr.reset()?;
    }
    rr.start = settings.start;
    rr.end = settings.end;
    rr.points = settings.points;
    rr.times = None;
    rr.simulate().cloned()
}

fn analyze(rr: &mut RoadRunner, request: AnalysisRequest) -> Result<AnalysisResult, String> {
    use AnalysisRequest::*;
    let mut note = None;
    let title = request.title();
    let scan = matches!(request, ParameterScan(_));
    let (_label, matrix) = match request {
        SteadyState { solver } => {
            rr.set_steady_state_solver(&solver)?;
            let residual = rr.steady_state()?;
            note = Some(format!("Residual {residual:.6e} · {solver}"));
            let selections = rr.steady_state_selections().to_vec();
            let vals = rr.values(&selections)?;
            ("Steady state", make_matrix(selections, &["Value"], vals))
        }
        ParameterScan(request) => {
            let (matrix, result_note) = crate::parameter_scan::run(rr, &request)?;
            note = Some(result_note);
            ("Parameter scan", matrix)
        }
        Matrix(kind) => match kind {
            MatrixKind::Stoichiometry => ("Stoichiometry", rr.stoichiometry_matrix()?),
            MatrixKind::ReducedStoichiometry => {
                ("Reduced stoichiometry", rr.reduced_stoichiometry_matrix()?)
            }
            MatrixKind::ExtendedStoichiometry => (
                "Extended stoichiometry",
                rr.extended_stoichiometry_matrix()?,
            ),
            MatrixKind::Reactants => ("Reactants", rr.reactants_products_matrix(true, true)?),
            MatrixKind::Products => ("Products", rr.reactants_products_matrix(false, true)?),
            MatrixKind::Link => ("Link matrix", rr.link_matrix()?),
            MatrixKind::L0 => ("L0 matrix", rr.l0_matrix()?),
            MatrixKind::K => ("K matrix", rr.k_matrix()?),
            MatrixKind::Conservation => ("Conservation matrix", rr.conservation_matrix()?),
            MatrixKind::Jacobian => ("Full Jacobian", rr.full_jacobian()?),
            MatrixKind::ReducedJacobian => ("Reduced Jacobian", rr.reduced_jacobian()?),
            MatrixKind::Elasticity { scaled } => ("Elasticity", rr.elasticity_matrix(scaled)?),
            MatrixKind::ConcentrationControl { scaled } => {
                ("Concentration control", rr.cc_matrix(scaled)?)
            }
            MatrixKind::FluxControl { scaled } => ("Flux control", rr.fcc_matrix(scaled)?),
        },
        Eigenvalues { reduced } => {
            let eig = if reduced {
                rr.reduced_eigenvalues()?
            } else {
                rr.full_eigenvalues()?
            };
            let rows = (1..=eig.len()).map(|i| i.to_string()).collect();
            let values = eig.into_iter().flat_map(|(r, i)| [r, i]).collect();
            (
                if reduced {
                    "Reduced eigenvalues"
                } else {
                    "Full eigenvalues"
                },
                make_matrix(rows, &["Real", "Imaginary"], values),
            )
        }
        Coefficient {
            kind,
            scaled,
            target,
            parameter,
        } => {
            let (label, value) = match (kind, scaled) {
                (CoefficientKind::Control, true) => (
                    "Scaled control coefficient",
                    rr.get_cc(&target, &parameter)?,
                ),
                (CoefficientKind::Control, false) => (
                    "Unscaled control coefficient",
                    rr.get_ucc(&target, &parameter)?,
                ),
                (CoefficientKind::Elasticity, true) => {
                    ("Scaled elasticity", rr.get_ee(&target, &parameter, false)?)
                }
                (CoefficientKind::Elasticity, false) => (
                    "Unscaled elasticity",
                    rr.get_uee(&target, &parameter, false)?,
                ),
            };
            (
                label,
                make_matrix(
                    vec![format!("{target} / {parameter}")],
                    &["Value"],
                    vec![value],
                ),
            )
        }
        Frequency {
            target,
            parameter,
            start,
            decades,
            points,
            decibels,
            hertz,
        } => {
            if !(1..=10_000).contains(&points) {
                return Err("Choose between 1 and 10,000 frequency points.".into());
            }
            let values = rr
                .frequency_response(start, decades, points, &parameter, &target, decibels, hertz)?;
            note = Some(format!("Response of {target} to {parameter}"));
            let rows = (1..=points).map(|i| i.to_string()).collect();
            (
                "Frequency response",
                make_matrix(
                    rows,
                    &[
                        if hertz {
                            "Frequency (Hz)"
                        } else {
                            "Angular frequency"
                        },
                        if decibels { "Gain (dB)" } else { "Gain" },
                        "Phase (degrees)",
                    ],
                    values,
                ),
            )
        }
    };
    Ok(AnalysisResult {
        title,
        note,
        matrix,
        scan,
    })
}

fn make_matrix(rows: Vec<String>, columns: &[&str], data: Vec<f64>) -> Matrix {
    Matrix {
        nr: rows.len(),
        nc: columns.len(),
        rows,
        cols: columns.iter().map(ToString::to_string).collect(),
        data,
    }
}

pub fn export_csv(path: &Path, matrix: &Matrix) -> Result<(), String> {
    let mut file = csv::Writer::from_path(path).map_err(|error| error.to_string())?;
    let labeled = matrix.nr != 0 && matrix.rows.len() == matrix.nr;
    let header = labeled
        .then_some("id".to_string())
        .into_iter()
        .chain(matrix.cols.iter().cloned());
    file.write_record(header)
        .map_err(|error| error.to_string())?;
    for row in 0..matrix.nr {
        let values = (0..matrix.nc).map(|col| matrix.get(row, col).to_string());
        let fields = labeled
            .then(|| matrix.rows[row].clone())
            .into_iter()
            .chain(values);
        file.write_record(fields)
            .map_err(|error| error.to_string())?;
    }
    file.flush().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn example() -> (Engine, Settings) {
        let mut engine = Engine {
            rr: RoadRunner::new(),
            model: None,
        };
        engine
            .load(Source::Example, &|event| {
                if let Event::Loaded(model) = event {
                    assert!(model.example);
                    assert_eq!(model.network.species.len(), 4);
                    assert!(
                        model
                            .network
                            .reactions
                            .iter()
                            .all(|reaction| !reaction.reversible)
                    );
                }
            })
            .unwrap();
        let settings = Settings {
            selections: engine.rr.selections().to_vec(),
            ..Default::default()
        };
        (engine, settings)
    }

    #[test]
    fn bundled_model_runs_and_failed_load_preserves_the_model() {
        let (mut engine, settings) = example();
        let matrix = simulate(&mut engine.rr, &settings).unwrap();
        assert_eq!((matrix.nr, matrix.nc), (241, 5));
        let substrate = matrix.cols.iter().position(|name| name == "[S]").unwrap();
        let expected = 10.0 * (-0.36_f64 * settings.end).exp();
        assert!((matrix.get(matrix.nr - 1, substrate) - expected).abs() < 5e-5);

        let invalid = Source::Text {
            name: "Bad".into(),
            text: "<broken".into(),
            base: None,
        };
        assert!(
            engine
                .load(invalid, &|_| panic!("invalid model sent a load event"))
                .is_err()
        );
        assert_eq!(engine.rr.floating_ids(), ["S", "I", "P", "Q"]);
        let analysis = analyze(
            &mut engine.rr,
            AnalysisRequest::Matrix(MatrixKind::Stoichiometry),
        )
        .unwrap();
        assert_eq!((analysis.matrix.nr, analysis.matrix.nc), (4, 3));
    }

    #[test]
    #[ignore = "requires the packaged runtime; run after scripts/prepare-runtime.sh"]
    fn python_publishes_data_and_explicitly_applies_edited_state() {
        let (mut engine, settings) = example();
        assert!(scripting::python_available());
        engine.rr.set_value("k_convert", 0.8).unwrap();
        let course = RefCell::new(None);
        let output = RefCell::new(String::new());
        engine.process(Command::Script {
            source: "assert abs(rr['k_convert'] - 0.8) < 1e-12\nrr['k_convert'] = 0.42\nrr.reset()\npublish(rr.simulate(0, 4, 11))\napply_model()\nprint('completed')".into(),
            path: None,
            cancel: Arc::new(AtomicBool::new(false)),
            solver: settings.solver,
        }, &|event| match event {
            Event::Simulated(run) => *course.borrow_mut() = Some(run.matrix),
            Event::ScriptOutput(chunk) => output.borrow_mut().push_str(&chunk.text),
            _ => {}
        }).unwrap();
        assert!((engine.rr.get_value("k_convert").unwrap() - 0.42).abs() < 1e-12);
        assert_eq!(course.into_inner().unwrap().nr, 11);
        assert!(output.into_inner().contains("completed"));
    }
}
