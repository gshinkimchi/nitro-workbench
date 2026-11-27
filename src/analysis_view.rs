use eframe::egui::{self, Align, FontId, Layout, Pos2, Rect, RichText, Stroke, vec2};
use elegance::{Button, ButtonSize, Checkbox, Select, TabBar, Theme, glyphs};
use roadrunner_nitro::rr::{Matrix, STEADY_STATE_SOLVERS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatrixKind {
    Stoichiometry,
    ReducedStoichiometry,
    ExtendedStoichiometry,
    Reactants,
    Products,
    Link,
    L0,
    K,
    Conservation,
    Jacobian,
    ReducedJacobian,
    Elasticity { scaled: bool },
    ConcentrationControl { scaled: bool },
    FluxControl { scaled: bool },
}

impl MatrixKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Stoichiometry => "Stoichiometry",
            Self::ReducedStoichiometry => "Reduced stoichiometry (Nr)",
            Self::ExtendedStoichiometry => "Extended stoichiometry",
            Self::Reactants => "Reactant stoichiometry",
            Self::Products => "Product stoichiometry",
            Self::Link => "Link matrix (L)",
            Self::L0 => "Dependent species link (L0)",
            Self::K => "Flux null space (K)",
            Self::Conservation => "Conservation matrix (Γ)",
            Self::Jacobian => "Full Jacobian",
            Self::ReducedJacobian => "Reduced Jacobian",
            Self::Elasticity { scaled: true } => "Scaled elasticity matrix",
            Self::Elasticity { scaled: false } => "Unscaled elasticity matrix",
            Self::ConcentrationControl { scaled: true } => "Scaled concentration control",
            Self::ConcentrationControl { scaled: false } => "Unscaled concentration control",
            Self::FluxControl { scaled: true } => "Scaled flux control",
            Self::FluxControl { scaled: false } => "Unscaled flux control",
        }
    }
}

const STRUCTURE: [MatrixKind; 9] = [
    MatrixKind::Stoichiometry,
    MatrixKind::ReducedStoichiometry,
    MatrixKind::ExtendedStoichiometry,
    MatrixKind::Reactants,
    MatrixKind::Products,
    MatrixKind::Link,
    MatrixKind::L0,
    MatrixKind::K,
    MatrixKind::Conservation,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoefficientKind {
    Control,
    Elasticity,
}

#[derive(Debug)]
pub enum AnalysisRequest {
    SteadyState {
        solver: String,
    },
    Matrix(MatrixKind),
    ParameterScan(crate::parameter_scan::Scan),
    Eigenvalues {
        reduced: bool,
    },
    Coefficient {
        kind: CoefficientKind,
        scaled: bool,
        target: String,
        parameter: String,
    },
    Frequency {
        target: String,
        parameter: String,
        start: f64,
        decades: f64,
        points: usize,
        decibels: bool,
        hertz: bool,
    },
}

impl AnalysisRequest {
    pub fn title(&self) -> String {
        match self {
            Self::SteadyState { .. } => "Steady state".into(),
            Self::Matrix(kind) => kind.title().into(),
            Self::ParameterScan(scan) => format!("{} vs {}", scan.observable, scan.parameter),
            Self::Eigenvalues { reduced: false } => "Full-system eigenvalues".into(),
            Self::Eigenvalues { reduced: true } => "Reduced-system eigenvalues".into(),
            Self::Coefficient {
                kind,
                scaled,
                target,
                parameter,
            } => {
                let name = match kind {
                    CoefficientKind::Control => "control coefficient",
                    CoefficientKind::Elasticity => "elasticity coefficient",
                };
                let scale = if *scaled { "Scaled" } else { "Unscaled" };
                format!("{scale} {name} for {target} with respect to {parameter}")
            }
            Self::Frequency {
                target, parameter, ..
            } => {
                format!("Frequency response of {target} to {parameter}")
            }
        }
    }
}

pub struct AnalysisResult {
    pub title: String,
    pub note: Option<String>,
    pub matrix: Matrix,
    pub scan: bool,
}

pub enum AnalysisAction {
    Run(AnalysisRequest),
    Export,
}

#[derive(Clone, Copy, Default)]
pub struct AnalysisSymbols<'a> {
    pub species: &'a [String],
    pub parameters: &'a [String],
    pub reactions: &'a [String],
    pub boundary: &'a [String],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dynamics {
    Jacobian,
    ReducedJacobian,
    Eigenvalues,
    ReducedEigenvalues,
    Frequency,
}

impl Dynamics {
    const OPTIONS: [(Self, &'static str); 5] = [
        (Self::Jacobian, "Full Jacobian"),
        (Self::ReducedJacobian, "Reduced Jacobian"),
        (Self::Eigenvalues, "Full-system eigenvalues"),
        (Self::ReducedEigenvalues, "Reduced-system eigenvalues"),
        (Self::Frequency, "Frequency response"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Elasticity,
    Concentration,
    Flux,
    SingleControl,
    SingleElasticity,
}

impl Control {
    const OPTIONS: [(Self, &'static str); 5] = [
        (Self::Elasticity, "Elasticity matrix"),
        (Self::Concentration, "Concentration control matrix"),
        (Self::Flux, "Flux control matrix"),
        (Self::SingleControl, "Single control coefficient"),
        (Self::SingleElasticity, "Single elasticity coefficient"),
    ];
}

pub struct AnalysisView {
    section: usize,
    solver: String,
    structure: MatrixKind,
    dynamics: Dynamics,
    control: Control,
    scaled: bool,
    coefficient_target: String,
    coefficient_parameter: String,
    frequency_target: String,
    frequency_parameter: String,
    start: f64,
    decades: f64,
    points: usize,
    decibels: bool,
    hertz: bool,
    scan_parameter: String,
    scan_observable: String,
    scan_low: f64,
    scan_high: f64,
    scan_points: usize,
}

impl Default for AnalysisView {
    fn default() -> Self {
        Self {
            section: 0,
            solver: "nleq2".into(),
            structure: MatrixKind::Stoichiometry,
            dynamics: Dynamics::Jacobian,
            control: Control::Elasticity,
            scaled: true,
            coefficient_target: String::new(),
            coefficient_parameter: String::new(),
            frequency_target: String::new(),
            frequency_parameter: String::new(),
            start: 0.01,
            decades: 3.0,
            points: 81,
            decibels: true,
            hertz: false,
            scan_parameter: String::new(),
            scan_observable: String::new(),
            scan_low: 0.25,
            scan_high: 4.0,
            scan_points: 25,
        }
    }
}

impl AnalysisView {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        result: Option<&AnalysisResult>,
        symbols: Option<AnalysisSymbols<'_>>,
    ) -> Option<AnalysisAction> {
        let theme = Theme::current(ui.ctx());
        ui.add_space(12.0);
        ui.add(TabBar::new(
            &mut self.section,
            [
                "Steady state",
                "Structure",
                "Dynamics",
                "Control",
                "Parameter scan",
            ],
        ));
        ui.add_space(14.0);

        let mut request = None;
        let mut action = None;
        let mut current_title = None;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!busy && symbols.is_some(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    request = match self.section {
                        0 => Some(self.steady_state_controls(ui)),
                        1 => Some(self.structure_controls(ui)),
                        2 => self.dynamics_controls(ui, symbols.unwrap_or_default()),
                        3 => self.control_controls(ui, symbols.unwrap_or_default()),
                        _ => self.scan_controls(ui, symbols.unwrap_or_default()),
                    };
                });
            });
            current_title = request.as_ref().map(AnalysisRequest::title);
            let disabled_reason = if symbols.is_none() {
                Some("Open a model to run an analysis.")
            } else if request.is_none() {
                Some("Choose valid variables and analysis settings.")
            } else {
                None
            };
            let label = if self.section == 0 {
                "Find steady state"
            } else {
                "Run analysis"
            };
            if ui
                .add(
                    Button::icon_text(glyphs::PLAY, label)
                        .enabled(!busy)
                        .loading(busy)
                        .disabled_reason(disabled_reason),
                )
                .clicked()
                && let Some(request) = request.take()
            {
                action = Some(AnalysisAction::Run(request));
            }
        });

        if let Some(hint) = self.hint() {
            ui.add_space(5.0);
            ui.label(RichText::new(hint).color(theme.palette.text_muted));
        }

        ui.add_space(18.0);
        ui.separator();
        ui.add_space(12.0);

        match result {
            Some(result) => {
                let headline = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&result.title).size(19.0).strong());
                    if current_title.as_deref() != Some(result.title.as_str()) {
                        ui.label(RichText::new("Previous result").color(theme.palette.text_muted));
                    }
                    ui.add_space(8.0);
                    ui.add(
                        Button::icon_text(glyphs::DOWNLOAD, "Export CSV")
                            .outline()
                            .size(ButtonSize::Small),
                    )
                    .clicked()
                });
                if headline.inner && action.is_none() {
                    action = Some(AnalysisAction::Export);
                }
                if let Some(note) = &result.note {
                    ui.label(RichText::new(note).color(theme.palette.text_muted));
                }
                ui.add_space(10.0);
                if result.scan && result.matrix.nr > 0 {
                    let matrix = &result.matrix;
                    let series = (0..matrix.nr)
                        .map(|row| {
                            egui_plot::PlotPoint::new(matrix.get(row, 0), matrix.get(row, 2))
                        })
                        .collect::<Vec<_>>();
                    let name = matrix.cols.get(2).map_or("Observable", String::as_str);
                    let center_y = series.first().map_or(0.0, |point| point.y);
                    let padding = center_y.abs().max(1.0) * 1e-7;
                    egui_plot::Plot::new(("parameter scan", &result.title))
                        .height(ui.available_height().mul_add(0.56, 0.0).clamp(125.0, 260.0))
                        .x_axis_label("Baseline multiplier")
                        .y_axis_label(name)
                        .include_y(center_y - padding)
                        .include_y(center_y + padding)
                        .grid_color(theme.palette.border)
                        .grid_spacing(13.0..=74.0)
                        .show(ui, |plot| {
                            plot.vline(
                                egui_plot::VLine::new("Baseline", 1.0)
                                    .style(egui_plot::LineStyle::dashed_dense())
                                    .color(theme.palette.text_muted),
                            );
                            plot.line(
                                egui_plot::Line::new(name, series.as_slice())
                                    .width(2.0)
                                    .color(theme.palette.focus),
                            );
                            plot.points(
                                egui_plot::Points::new(name, series.as_slice())
                                    .radius(2.8)
                                    .color(theme.palette.focus),
                            );
                        });
                    ui.add_space(10.0);
                }
                show_matrix(ui, &result.matrix, &theme);
            }
            None => {
                ui.label(RichText::new("Results").size(19.0).strong());
                ui.label(
                    RichText::new(if symbols.is_none() {
                        "Open a model to run a calculation."
                    } else if busy {
                        "Waiting for the engine…"
                    } else {
                        "Choose an analysis and run it to see its results here."
                    })
                    .color(theme.palette.text_muted),
                );
            }
        }
        action
    }

    fn steady_state_controls(&mut self, ui: &mut egui::Ui) -> AnalysisRequest {
        ui.label("Solver");
        ui.add(
            Select::strings(
                "steady-state-solver",
                &mut self.solver,
                STEADY_STATE_SOLVERS,
            )
            .width(180.0),
        );
        AnalysisRequest::SteadyState {
            solver: self.solver.clone(),
        }
    }

    fn structure_controls(&mut self, ui: &mut egui::Ui) -> AnalysisRequest {
        ui.label("Matrix");
        ui.add(
            Select::new("structure-analysis", &mut self.structure)
                .options(STRUCTURE.map(|kind| (kind, kind.title())))
                .width(220.0),
        );
        AnalysisRequest::Matrix(self.structure)
    }

    fn dynamics_controls(
        &mut self,
        ui: &mut egui::Ui,
        symbols: AnalysisSymbols<'_>,
    ) -> Option<AnalysisRequest> {
        ui.label("Calculation");
        ui.add(
            Select::new("dynamic-analysis", &mut self.dynamics)
                .options(Dynamics::OPTIONS)
                .width(220.0),
        );
        Some(match self.dynamics {
            Dynamics::Jacobian => AnalysisRequest::Matrix(MatrixKind::Jacobian),
            Dynamics::ReducedJacobian => AnalysisRequest::Matrix(MatrixKind::ReducedJacobian),
            Dynamics::Eigenvalues => AnalysisRequest::Eigenvalues { reduced: false },
            Dynamics::ReducedEigenvalues => AnalysisRequest::Eigenvalues { reduced: true },
            Dynamics::Frequency => {
                choose_symbol(
                    ui,
                    "frequency-target",
                    "Response species",
                    &mut self.frequency_target,
                    &[symbols.species],
                );
                choose_symbol(
                    ui,
                    "frequency-input",
                    "Input parameter",
                    &mut self.frequency_parameter,
                    &[symbols.parameters, symbols.boundary],
                );
                if self.frequency_target.is_empty() || self.frequency_parameter.is_empty() {
                    ui.small("Frequency response needs a floating species and an input parameter or boundary species.");
                }
                ui.label("Start (rad / time unit)");
                ui.add(
                    egui::DragValue::new(&mut self.start)
                        .speed(0.001)
                        .range(f64::MIN_POSITIVE..=f64::MAX),
                );
                ui.label("Decades");
                ui.add(egui::DragValue::new(&mut self.decades).speed(0.1));
                ui.label("Points");
                ui.add(egui::DragValue::new(&mut self.points).range(1..=10_000));
                ui.add(Checkbox::new(&mut self.decibels, "Gain in dB"));
                ui.add(Checkbox::new(
                    &mut self.hertz,
                    "Frequency in cycles / time unit",
                ));
                if self.frequency_target.is_empty()
                    || self.frequency_parameter.is_empty()
                    || !self.start.is_finite()
                    || self.start <= 0.0
                    || !self.decades.is_finite()
                {
                    return None;
                }
                AnalysisRequest::Frequency {
                    target: self.frequency_target.clone(),
                    parameter: self.frequency_parameter.clone(),
                    start: self.start,
                    decades: self.decades,
                    points: self.points,
                    decibels: self.decibels,
                    hertz: self.hertz,
                }
            }
        })
    }

    fn control_controls(
        &mut self,
        ui: &mut egui::Ui,
        symbols: AnalysisSymbols<'_>,
    ) -> Option<AnalysisRequest> {
        ui.label("Calculation");
        ui.add(
            Select::new("control-analysis", &mut self.control)
                .options(Control::OPTIONS)
                .width(230.0),
        );
        ui.add(Checkbox::new(&mut self.scaled, "Scaled"));
        let scaled = self.scaled;
        Some(match self.control {
            Control::Elasticity => AnalysisRequest::Matrix(MatrixKind::Elasticity { scaled }),
            Control::Concentration => {
                AnalysisRequest::Matrix(MatrixKind::ConcentrationControl { scaled })
            }
            Control::Flux => AnalysisRequest::Matrix(MatrixKind::FluxControl { scaled }),
            Control::SingleControl | Control::SingleElasticity => {
                let kind = if self.control == Control::SingleControl {
                    choose_symbol(
                        ui,
                        "control-target",
                        "Response symbol",
                        &mut self.coefficient_target,
                        &[symbols.species, symbols.reactions],
                    );
                    choose_symbol(
                        ui,
                        "control-input",
                        "Input parameter",
                        &mut self.coefficient_parameter,
                        &[symbols.parameters, symbols.boundary],
                    );
                    CoefficientKind::Control
                } else {
                    choose_symbol(
                        ui,
                        "elasticity-reaction",
                        "Reaction",
                        &mut self.coefficient_target,
                        &[symbols.reactions],
                    );
                    choose_symbol(
                        ui,
                        "elasticity-input",
                        "With respect to",
                        &mut self.coefficient_parameter,
                        &[symbols.species, symbols.boundary, symbols.parameters],
                    );
                    CoefficientKind::Elasticity
                };
                if self.coefficient_target.is_empty() || self.coefficient_parameter.is_empty() {
                    return None;
                }
                AnalysisRequest::Coefficient {
                    kind,
                    scaled,
                    target: self.coefficient_target.clone(),
                    parameter: self.coefficient_parameter.clone(),
                }
            }
        })
    }

    fn scan_controls(
        &mut self,
        ui: &mut egui::Ui,
        symbols: AnalysisSymbols<'_>,
    ) -> Option<AnalysisRequest> {
        choose_symbol(
            ui,
            "scan parameter",
            "Parameter",
            &mut self.scan_parameter,
            &[symbols.parameters, symbols.boundary],
        );
        choose_symbol(
            ui,
            "scan observable",
            "Observable",
            &mut self.scan_observable,
            &[symbols.species, symbols.reactions],
        );
        ui.label("Factors");
        ui.add(
            egui::DragValue::new(&mut self.scan_low)
                .speed(0.02)
                .range(0.00001..=1e8),
        );
        ui.label("to");
        ui.add(
            egui::DragValue::new(&mut self.scan_high)
                .speed(0.05)
                .range(0.00001..=1e8),
        );
        ui.label("Points");
        ui.add(egui::DragValue::new(&mut self.scan_points).range(2..=101));
        if self.scan_parameter.is_empty()
            || self.scan_observable.is_empty()
            || self.scan_high <= self.scan_low
        {
            return None;
        }
        let observable = if symbols.species.contains(&self.scan_observable) {
            format!("[{}]", self.scan_observable)
        } else {
            self.scan_observable.clone()
        };
        Some(AnalysisRequest::ParameterScan(
            crate::parameter_scan::Scan {
                parameter: self.scan_parameter.clone(),
                observable,
                low: self.scan_low,
                high: self.scan_high,
                points: self.scan_points,
            },
        ))
    }

    fn hint(&self) -> Option<&'static str> {
        match self.section {
            0 => Some("The solver starts from the model’s current values."),
            1 if self.structure == MatrixKind::Conservation => {
                Some("Enable conserved moieties in Workspace, under Advanced settings.")
            }
            2 if self.dynamics == Dynamics::Frequency => {
                Some("Measures the response to a periodic change in the input near steady state.")
            }
            2 => Some("Evaluated at the model’s current values."),
            3 if self.control == Control::Elasticity
                || self.control == Control::SingleElasticity =>
            {
                Some("Measures how reaction rates respond to changes in species or parameters.")
            }
            3 => Some("Control coefficients measure response near steady state."),
            4 => Some("Factors are sampled logarithmically. Each point solves the steady state."),
            _ => None,
        }
    }
}

fn choose_symbol(
    ui: &mut egui::Ui,
    id: &'static str,
    label: &'static str,
    selected: &mut String,
    groups: &[&[String]],
) {
    let mut choices = groups.iter().flat_map(|group| group.iter());
    if !choices.clone().any(|symbol| symbol == selected) {
        *selected = choices.next().cloned().unwrap_or_default();
    }
    ui.label(label);
    egui::ComboBox::from_id_salt(id)
        .selected_text(if selected.is_empty() {
            "No symbols"
        } else {
            selected.as_str()
        })
        .width(136.0)
        .show_ui(ui, |ui| {
            for symbol in groups.iter().flat_map(|group| group.iter()) {
                ui.selectable_value(selected, symbol.clone(), symbol);
            }
        });
}

pub fn show_matrix(ui: &mut egui::Ui, matrix: &Matrix, theme: &Theme) {
    if matrix.nr == 0 || matrix.nc == 0 {
        ui.label(
            RichText::new("This calculation returned an empty matrix.")
                .color(theme.palette.text_muted),
        );
        return;
    }

    let row_height = 30.0;
    let column_width = 126.0;
    let has_row_names = !matrix.rows.is_empty();
    let columns = matrix.nc + usize::from(has_row_names);
    let rows = matrix.nr + 1;
    let total_width = columns as f32 * column_width;
    let total_height = rows as f32 * row_height;
    let visible_height = ui.available_height().max(90.0).min(total_height + 8.0);
    egui::Frame::new()
        .fill(theme.palette.input_bg)
        .stroke(Stroke::new(1.0, theme.palette.border))
        .corner_radius(5)
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("analysis-matrix")
                .max_height(visible_height)
                .auto_shrink([true, true])
                .show_viewport(ui, |ui, viewport| {
                    let origin = ui.min_rect().min;
                    ui.set_min_size(vec2(total_width, total_height));
                    let stop_row = ((viewport.bottom() / row_height).ceil() as usize).min(rows);
                    let start_column = (viewport.left() / column_width).floor() as usize;
                    let stop_column =
                        ((viewport.right() / column_width).ceil() as usize).min(columns);
                    let header_top =
                        (viewport.top().max(0.0)).min((total_height - row_height).max(0.0));
                    let start_row = (header_top / row_height).floor() as usize + 1;
                    for row in start_row..stop_row {
                        let y = origin.y + row as f32 * row_height;
                        let row_rect = Rect::from_min_size(
                            Pos2::new(origin.x, y),
                            vec2(total_width, row_height),
                        );
                        if row % 2 == 0 {
                            ui.painter().rect_filled(row_rect, 0.0, theme.palette.card);
                        }
                        for column in start_column..stop_column {
                            let rect = matrix_cell(origin.x, y, column, column_width, row_height);
                            let is_row_name = has_row_names && column == 0;
                            let value = if is_row_name {
                                matrix
                                    .rows
                                    .get(row - 1)
                                    .cloned()
                                    .unwrap_or_else(|| row.to_string())
                            } else {
                                let data_column = column - usize::from(has_row_names);
                                matrix
                                    .data
                                    .get((row - 1) * matrix.nc + data_column)
                                    .map_or_else(|| "—".into(), |&value| display_number(value))
                            };
                            let color = if is_row_name {
                                theme.palette.text_muted
                            } else {
                                theme.palette.text
                            };
                            matrix_label(
                                ui,
                                (row, column),
                                rect,
                                &value,
                                color,
                                false,
                                !is_row_name,
                            );
                        }
                    }
                    let header_y = origin.y + header_top;
                    let header = Rect::from_min_size(
                        Pos2::new(origin.x, header_y),
                        vec2(total_width, row_height),
                    );
                    ui.painter().rect_filled(header, 0.0, theme.palette.card);
                    ui.painter().hline(
                        header.x_range(),
                        header.bottom(),
                        Stroke::new(1.0, theme.palette.border),
                    );
                    for column in start_column..stop_column {
                        let rect =
                            matrix_cell(origin.x, header_y, column, column_width, row_height);
                        let is_row_name = has_row_names && column == 0;
                        let name = if is_row_name {
                            String::new()
                        } else {
                            let data_column = column - usize::from(has_row_names);
                            matrix
                                .cols
                                .get(data_column)
                                .cloned()
                                .unwrap_or_else(|| (data_column + 1).to_string())
                        };
                        matrix_label(
                            ui,
                            (0, column),
                            rect,
                            &name,
                            theme.palette.text_muted,
                            true,
                            !is_row_name,
                        );
                    }
                });
        });
}

fn matrix_cell(x: f32, y: f32, column: usize, width: f32, height: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(x + column as f32 * width + 10.0, y),
        vec2(width - 20.0, height),
    )
}

fn matrix_label(
    ui: &mut egui::Ui,
    id: (usize, usize),
    rect: Rect,
    text: &str,
    color: egui::Color32,
    header: bool,
    right_align: bool,
) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("analysis-cell", id))
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut label = RichText::new(text)
        .font(FontId::monospace(13.0))
        .color(color);
    if header {
        label = label.strong();
    }
    let align = if right_align { Align::Max } else { Align::Min };
    child.add_sized(
        rect.size(),
        egui::Label::new(label)
            .halign(align)
            .truncate()
            .selectable(!header),
    );
}

fn display_number(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if !value.is_finite() {
        return value.to_string();
    }
    let absolute = value.abs();
    if !(1e-4..1e6).contains(&absolute) {
        return format!("{value:.5e}");
    }
    format!("{value:.7}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}
