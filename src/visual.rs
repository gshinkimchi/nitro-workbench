use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use eframe::egui::{
    self, Align2, Color32, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use egui::epaint::CubicBezierShape;
use egui::text::LayoutJob;
use egui_plot::{
    AxisHints, GridInput, GridMark, HoverPosition, ItemId, Line, LineStyle, Plot, PlotPoint,
    Points, VLine,
};
use elegance::{Button, ButtonSize, glyphs};
use roadrunner_nitro::rr::Matrix;
use roxmltree::{Document, Node};

const GRAPH_BG: Color32 = Color32::from_rgb(250, 252, 254);
const MUTED: Color32 = Color32::from_rgb(83, 98, 117);
const SPECIES_SIZE: Vec2 = vec2(106.0, 40.0);
const REACTION_RADIUS: f32 = 5.5;
const GRAPH_INK: Color32 = Color32::from_rgb(37, 48, 57);
const GRAPH_EDGE: Color32 = Color32::from_rgb(81, 99, 112);
const LANE_WIDTH: f32 = 144.0;
const ROW_HEIGHT: f32 = 82.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    Species(String),
    Reaction(String),
}

#[derive(Clone, Debug)]
pub struct Species {
    pub id: String,
    pub name: String,
    pub boundary: bool,
    pub compartment: String,
}

#[derive(Clone, Debug)]
pub struct Reference {
    pub species: String,
    pub stoichiometry: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Reaction {
    pub id: String,
    pub name: String,
    pub reactants: Vec<Reference>,
    pub products: Vec<Reference>,
    pub modifiers: Vec<String>,
    pub reversible: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Network {
    pub species: Vec<Species>,
    pub reactions: Vec<Reaction>,
    time_units: Option<String>,
    layout: Layout,
}

impl Network {
    pub fn example() -> Option<Self> {
        let parsed = antimony::parse(crate::engine::DEMO);
        if parsed.has_errors() {
            return None;
        }
        Self::from_sbml(&antimony::sbml::write_sbml(&parsed.document)).ok()
    }

    pub fn preview(&self, ui: &mut Ui) {
        let Some(bounds) = self.layout.bounds else {
            return;
        };
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 110.0), Sense::hover());
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 3.0, GRAPH_BG);
        let scale =
            ((area.width() - 17.0) / bounds.width()).min((area.height() - 14.0) / bounds.height());
        let project = |point: Pos2| area.center() + (point - bounds.center()) * scale;
        let nodes: Vec<_> = self
            .layout
            .positions
            .iter()
            .map(|&point| project(point))
            .collect();
        for edge in &self.layout.edges {
            let from = nodes[edge.from];
            let to = nodes[edge.to];
            let half = |index| {
                if index < self.species.len() {
                    vec2(9.0, 7.0)
                } else {
                    Vec2::splat(2.6)
                }
            };
            let a = graph_port(Rect::from_center_size(from, half(edge.from) * 2.0), to);
            let b = graph_port(Rect::from_center_size(to, half(edge.to) * 2.0), from);
            painter.line_segment([a, b], Stroke::new(1.0, GRAPH_EDGE));
            if edge.from >= self.species.len() {
                arrowhead(&painter, b, b - a, GRAPH_EDGE, 3.4);
            }
        }
        for (index, point) in nodes.into_iter().enumerate() {
            if let Some(species) = self.species.get(index) {
                let rect = Rect::from_center_size(point, vec2(19.0, 15.0));
                let color = self.species_color(index);
                painter.rect_filled(rect, 3.0, GRAPH_BG.lerp_to_gamma(color, 0.14));
                painter.rect_stroke(rect, 3.0, Stroke::new(1.0, color), StrokeKind::Inside);
                painter.text(
                    point,
                    Align2::CENTER_CENTER,
                    &species.id,
                    FontId::proportional(10.0),
                    GRAPH_INK,
                );
            } else {
                painter.rect_stroke(
                    Rect::from_center_size(point, Vec2::splat(5.1)),
                    1.0,
                    Stroke::new(1.0, GRAPH_EDGE),
                    StrokeKind::Inside,
                );
            }
        }
    }

    pub fn species_color(&self, index: usize) -> Color32 {
        self.layout
            .colors
            .get(index)
            .copied()
            .flatten()
            .unwrap_or_else(|| species_color(index))
    }

    pub fn from_sbml(sbml: &str) -> Result<Self, String> {
        let doc =
            Document::parse(sbml).map_err(|err| format!("Cannot read the SBML network: {err}"))?;
        let root = doc.root_element();
        let model = children(root, "model")
            .next()
            .ok_or("SBML model element is missing")?;
        let species = items(model, "listOfSpecies", "species")
            .filter_map(|node| {
                Some(Species {
                    id: node.attribute("id")?.to_owned(),
                    name: node.attribute("name").unwrap_or_default().into(),
                    boundary: flag(node, "boundaryCondition", false),
                    compartment: node.attribute("compartment").unwrap_or_default().into(),
                })
            })
            .collect::<Vec<_>>();
        let reactions = items(model, "listOfReactions", "reaction")
            .enumerate()
            .map(|(index, node)| Reaction {
                id: node
                    .attribute("id")
                    .map_or_else(|| format!("Reaction {}", index + 1), str::to_owned),
                name: node.attribute("name").unwrap_or_default().into(),
                reactants: references(node, "listOfReactants"),
                products: references(node, "listOfProducts"),
                modifiers: items(node, "listOfModifiers", "modifierSpeciesReference")
                    .filter_map(|reference| reference.attribute("species").map(str::to_owned))
                    .collect(),
                reversible: flag(node, "reversible", true),
            })
            .collect::<Vec<_>>();
        let time_units = model.attribute("timeUnits").map(|unit| {
            if unit == "second" {
                return "s".into();
            }
            items(model, "listOfUnitDefinitions", "unitDefinition")
                .find(|definition| definition.attribute("id") == Some(unit))
                .and_then(|definition| definition.attribute("name"))
                .unwrap_or(unit)
                .into()
        });
        let layout =
            Layout::new(&species, &reactions).with_pathway_designer(sbml, &species, &reactions);
        Ok(Self {
            species,
            reactions,
            time_units,
            layout,
        })
    }
}

fn children<'a, 'input>(
    parent: Node<'a, 'input>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    let namespace = parent.tag_name().namespace();
    parent.children().filter(move |node| {
        node.is_element() && node.has_tag_name(name) && node.tag_name().namespace() == namespace
    })
}

fn items<'a, 'input>(
    parent: Node<'a, 'input>,
    list: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    children(parent, list).flat_map(move |node| children(node, name))
}

fn flag(node: Node<'_, '_>, attribute: &str, default: bool) -> bool {
    node.attribute(attribute)
        .map_or(default, |value| matches!(value, "true" | "1"))
}

fn references(reaction: Node<'_, '_>, list: &'static str) -> Vec<Reference> {
    items(reaction, list, "speciesReference")
        .filter_map(|node| {
            let species = node.attribute("species")?.to_owned();
            let stoichiometry = if !flag(node, "constant", true)
                || children(node, "stoichiometryMath").next().is_some()
            {
                None
            } else {
                node.attribute("stoichiometry").unwrap_or("1").parse().ok()
            };
            Some(Reference {
                species,
                stoichiometry,
            })
        })
        .collect()
}

fn species_color(index: usize) -> Color32 {
    const PALETTE: [Color32; 10] = [
        Color32::from_rgb(18, 113, 103),
        Color32::from_rgb(155, 81, 25),
        Color32::from_rgb(43, 86, 172),
        Color32::from_rgb(160, 55, 99),
        Color32::from_rgb(80, 107, 29),
        Color32::from_rgb(103, 68, 158),
        Color32::from_rgb(164, 61, 48),
        Color32::from_rgb(33, 104, 140),
        Color32::from_rgb(132, 98, 24),
        Color32::from_rgb(45, 112, 68),
    ];
    PALETTE[index % PALETTE.len()]
}

#[derive(Clone, Copy, Debug)]
enum EdgeKind {
    Flow {
        stoichiometry: Option<f64>,
        reversible: bool,
    },
    Modifier,
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    from: usize,
    to: usize,
    kind: EdgeKind,
}

#[derive(Clone, Debug)]
struct Route {
    cubic: [Pos2; 4],
    points: Vec<Pos2>,
    product: bool,
    curved: bool,
    arrow: Option<(Pos2, Vec2)>,
}

#[derive(Clone, Debug, Default)]
struct Layout {
    positions: Vec<Pos2>,
    edges: Vec<Edge>,
    bounds: Option<Rect>,
    sizes: Vec<Vec2>,
    colors: Vec<Option<Color32>>,
    routes: HashMap<(usize, usize), Route>,
    stems: Vec<[Pos2; 3]>,
    compartments: Vec<(String, Rect)>,
    source: &'static str,
}

impl Layout {
    fn with_pathway_designer(
        mut self,
        sbml: &str,
        species: &[Species],
        reactions: &[Reaction],
    ) -> Self {
        use pd_core::{
            antimony::ImportOptions,
            bezier::{cut_leg, leg_curve, leg_run},
            geometry::Pt,
            layout::{LayoutMethod, LayoutParams, LayoutRun},
            model::{ReactionMode, Role},
            render::draw::stem_line,
        };

        // The original layout remains available for oversized or unsupported documents.
        if self.bounds.is_none() || self.positions.len() > 1_200 {
            return self;
        }
        let Some(imported) = pd_core::sbml::import(sbml, &ImportOptions { seed: 1 }).ok() else {
            return self;
        };
        let authored = imported.had_layout && imported.unplaced == 0;
        let mut model = imported.model;
        if !authored {
            let settings = LayoutParams {
                method: LayoutMethod::Layered,
                ..LayoutParams::default()
            };
            LayoutRun::new(&model, settings, 1).finish(&mut model);
        }
        let to_pos = |point: Pt| {
            if authored {
                pos2(point.x as f32, point.y as f32)
            } else {
                pos2(point.y as f32 * 1.24, point.x as f32 * 0.75)
            }
        };
        let mut positions = Vec::with_capacity(self.positions.len());
        let mut sizes = Vec::with_capacity(self.positions.len());
        let mut bounds = Rect::NOTHING;
        let mut species_ids = HashMap::new();
        let mut colors = Vec::with_capacity(species.len());
        for (index, spec) in species.iter().enumerate() {
            let Some(node) = model.find_species(&spec.id) else {
                return self;
            };
            let p = to_pos(node.center);
            let size = if authored {
                vec2(node.width as f32, node.height as f32)
            } else {
                vec2(76.0, 29.0)
            };
            if !p.is_finite() || !size.is_finite() || size.x <= 0.0 || size.y <= 0.0 {
                return self;
            }
            positions.push(p);
            sizes.push(size);
            bounds = bounds.union(Rect::from_center_size(p, size));
            species_ids.insert(spec.id.as_str(), index);
            let style = node.style;
            let color = [style.fill_color, style.border_color]
                .into_iter()
                .find_map(|rgba| {
                    let [r, g, b, a] = rgba.0;
                    let range = r.max(g).max(b) - r.min(g).min(b);
                    (style.has_custom_style && a >= 90 && range >= 25)
                        .then(|| Color32::from_rgb(r, g, b).lerp_to_gamma(GRAPH_INK, 0.47))
                });
            colors.push(color);
        }
        let mut compartments = Vec::new();
        if authored {
            for compartment in &model.compartments {
                if let Some(frame) = compartment.drawn_frame() {
                    let rect = Rect::from_min_max(to_pos(frame.min()), to_pos(frame.max()));
                    if rect.is_finite() && rect.is_positive() {
                        bounds = bounds.union(rect);
                        compartments.push((compartment.label().to_owned(), rect));
                    }
                }
            }
            compartments.sort_by(|a, b| b.1.area().total_cmp(&a.1.area()));
        }
        let mut stems = Vec::new();
        let mut routes = HashMap::new();
        for (index, reaction) in reactions.iter().enumerate() {
            let Some(node) = model.find_reaction(&reaction.id) else {
                return self;
            };
            let p = to_pos(node.junction);
            if !p.is_finite() {
                return self;
            }
            positions.push(p);
            let size = vec2(74.0, 44.0);
            sizes.push(size);
            bounds = bounds.union(Rect::from_center_size(p, size));
            if reaction.reactants.is_empty() {
                bounds.extend_with(p - vec2(62.0, 0.0));
            }
            if reaction.products.is_empty() {
                bounds.extend_with(p + vec2(62.0, 0.0));
            }
            if !authored {
                continue;
            }
            if let Some(stem) = stem_line(node) {
                let stem = stem.map(to_pos);
                if stem.iter().all(|p| p.is_finite()) {
                    bounds = bounds.union(Rect::from_points(&stem));
                    stems.push(stem);
                }
            }
            for role in [Role::Reactant, Role::Product] {
                for (leg, participant) in node.participants(role).iter().enumerate() {
                    let Some((&spec, species_node)) = species_ids
                        .get(participant.species.as_str())
                        .zip(model.find_species(&participant.species))
                    else {
                        continue;
                    };
                    let Some(curve) = leg_curve(&model, node, role, leg) else {
                        continue;
                    };
                    let (from, to) = if role == Role::Reactant {
                        (spec, species.len() + index)
                    } else {
                        (species.len() + index, spec)
                    };
                    let clipped = cut_leg(&curve, species_node, role);
                    let curve = clipped.curve;
                    let mut points = leg_run(node, role, participant)
                        .into_iter()
                        .map(to_pos)
                        .collect::<Vec<_>>();
                    let cubic = [curve.p0, curve.p1, curve.p2, curve.p3].map(to_pos);
                    if role == Role::Product {
                        points.reverse();
                    }
                    if !cubic.iter().chain(&points).all(|p| p.is_finite()) {
                        continue;
                    }
                    bounds = bounds
                        .union(Rect::from_points(&cubic))
                        .union(Rect::from_points(&points));
                    routes.insert(
                        (from, to),
                        Route {
                            cubic,
                            points,
                            product: role == Role::Product,
                            curved: node.mode == ReactionMode::Bezier,
                            arrow: clipped.arrow.map(|(tip, tangent)| {
                                (to_pos(tip), vec2(tangent.x as f32, tangent.y as f32))
                            }),
                        },
                    );
                }
            }
        }
        self.positions = positions;
        self.sizes = sizes;
        self.colors = colors;
        self.bounds = Some(bounds);
        self.routes = routes;
        self.stems = stems;
        self.compartments = compartments;
        self.source = if authored {
            "SBML layout"
        } else {
            "Automatic layout"
        };
        self
    }

    fn new(species: &[Species], reactions: &[Reaction]) -> Self {
        let species_ids: HashMap<&str, usize> = species
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.as_str(), index))
            .collect();
        let n = species.len() + reactions.len();
        let mut edges = Vec::new();
        for (reaction_index, reaction) in reactions.iter().enumerate() {
            let node = species.len() + reaction_index;
            for (refs, is_input) in [(&reaction.reactants, true), (&reaction.products, false)] {
                for reference in refs {
                    if let Some(&species_node) = species_ids.get(reference.species.as_str()) {
                        let (from, to) = if is_input {
                            (species_node, node)
                        } else {
                            (node, species_node)
                        };
                        edges.push(Edge {
                            from,
                            to,
                            kind: EdgeKind::Flow {
                                stoichiometry: reference.stoichiometry,
                                reversible: reaction.reversible,
                            },
                        });
                    }
                }
            }
            for modifier in &reaction.modifiers {
                if let Some(&species_node) = species_ids.get(modifier.as_str()) {
                    edges.push(Edge {
                        from: species_node,
                        to: node,
                        kind: EdgeKind::Modifier,
                    });
                }
            }
        }
        if n == 0 {
            return Self::default();
        }

        let mut outgoing = vec![Vec::new(); n];
        let mut incoming = vec![Vec::new(); n];
        for edge in &edges {
            if matches!(edge.kind, EdgeKind::Flow { .. }) {
                outgoing[edge.from].push(edge.to);
                incoming[edge.to].push(edge.from);
            }
        }
        let ranks = ranks(&outgoing, &incoming);
        let mut columns = vec![Vec::new(); ranks.iter().copied().max().unwrap_or(0) + 1];
        for (index, rank) in ranks.into_iter().enumerate() {
            columns[rank].push(index);
        }
        let mut positions = vec![Pos2::ZERO; n];
        let mut positioned = vec![false; n];
        for (column_index, column) in columns.iter_mut().enumerate() {
            // Keep reactions and products in their upstream vertical order.
            column.sort_by_cached_key(|&node| {
                let (sum, count) = incoming[node]
                    .iter()
                    .filter_map(|&source| positioned[source].then_some(positions[source].y))
                    .fold((0.0, 0usize), |(sum, count), y| (sum + y, count + 1));
                (sum / count.max(1) as f32 * 100.0) as i32
            });
            let middle = (column.len() - 1) as f32 * 0.5;
            for (row, &node) in column.iter().enumerate() {
                positions[node] = pos2(
                    column_index as f32 * LANE_WIDTH,
                    (row as f32 - middle) * ROW_HEIGHT,
                );
                positioned[node] = true;
            }
        }
        let mut bounds = Rect::NOTHING;
        for (index, &position) in positions.iter().enumerate() {
            let size = if index < species.len() {
                SPECIES_SIZE
            } else {
                vec2(100.0, 50.0)
            };
            bounds = bounds.union(Rect::from_center_size(position, size));
        }
        for (index, reaction) in reactions.iter().enumerate() {
            let p = positions[species.len() + index];
            if reaction.reactants.is_empty() {
                bounds.extend_with(p - vec2(62.0, 0.0));
            }
            if reaction.products.is_empty() {
                bounds.extend_with(p + vec2(62.0, 0.0));
            }
        }
        Self {
            positions,
            edges,
            bounds: Some(bounds),
            source: "Nitro layout",
            ..Self::default()
        }
    }
}

fn ranks(outgoing: &[Vec<usize>], incoming: &[Vec<usize>]) -> Vec<usize> {
    let mut remaining: Vec<_> = incoming.iter().map(Vec::len).collect();
    let mut queue: VecDeque<_> = remaining
        .iter()
        .enumerate()
        .filter_map(|(node, &count)| (count == 0).then_some(node))
        .collect();
    let mut ranks = vec![0; incoming.len()];
    let mut placed = vec![false; incoming.len()];
    let mut unplaced = 0;
    for _ in 0..incoming.len() {
        let node = queue.pop_front().unwrap_or_else(|| {
            // Break a directed cycle at the first unplaced node in document order.
            while placed[unplaced] {
                unplaced += 1;
            }
            unplaced
        });
        placed[node] = true;
        for &target in &outgoing[node] {
            if !placed[target] {
                ranks[target] = ranks[target].max(ranks[node] + 1);
                remaining[target] -= 1;
                if remaining[target] == 0 {
                    queue.push_back(target);
                }
            }
        }
    }
    ranks
}

#[derive(Debug)]
pub struct NetworkView {
    zoom: f32,
    offset: Vec2,
}

impl Default for NetworkView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset: Vec2::ZERO,
        }
    }
}

impl NetworkView {
    pub fn show(&mut self, ui: &mut Ui, network: &Network, pick: &mut Option<Pick>, height: f32) {
        let width = ui.available_width();
        let (area, surface) = ui.allocate_exact_size(
            vec2(width, (height - 34.0).max(100.0)),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 3.0, GRAPH_BG);
        painter.rect_stroke(
            area,
            3.0,
            Stroke::new(1.0, Color32::from_rgb(209, 218, 229)),
            StrokeKind::Inside,
        );

        let Some(bounds) = network.layout.bounds else {
            painter.text(
                area.center(),
                Align2::CENTER_CENTER,
                "This model has no species or reactions to draw.",
                FontId::proportional(14.0),
                GRAPH_EDGE,
            );
            return;
        };

        if surface.double_clicked() {
            *self = Self::default();
        } else if surface.dragged() {
            self.offset += surface.drag_delta();
        } else if surface.clicked() {
            *pick = None;
        }
        let center = area.center();
        if let Some(pointer) = ui
            .input(|input| input.pointer.hover_pos())
            .filter(|point| area.contains(*point))
        {
            self.zoom_by(ui.input(|input| input.zoom_delta()), pointer - center);
        }
        if surface.has_focus() {
            let motion = ui.input(|input| {
                let pressed = |key| i32::from(input.key_pressed(key));
                vec2(
                    (pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft)) as f32,
                    (pressed(egui::Key::ArrowDown) - pressed(egui::Key::ArrowUp)) as f32,
                ) * 35.0
            });
            self.offset += motion;
            if ui.input(|input| input.key_pressed(egui::Key::Home)) {
                *self = Self::default();
            }
        }
        surface.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::accesskit::Role::Button,
                true,
                "Clear network selection. Arrow keys pan. Home fits the entire network.",
            )
        });
        if surface.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if surface.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }

        let fit = ((area.width() - 58.0) / bounds.width())
            .min((area.height() - 42.0) / bounds.height())
            .clamp(0.015, 1.75);
        let scale = fit * self.zoom;
        let project = |p: Pos2| center + self.offset + (p - bounds.center()) * scale;

        let species_count = network.species.len();
        let mut node_rects = Vec::with_capacity(network.layout.positions.len());
        for (index, &position) in network.layout.positions.iter().enumerate() {
            let center = project(position);
            let size = network.layout.sizes.get(index).copied().unwrap_or_else(|| {
                if index < species_count {
                    SPECIES_SIZE
                } else {
                    vec2(78.0, 42.0)
                }
            });
            node_rects.push(Rect::from_center_size(center, size * scale));
        }

        let selected_node = match pick {
            Some(Pick::Species(id)) => network.species.iter().position(|species| species.id == *id),
            Some(Pick::Reaction(id)) => network
                .reactions
                .iter()
                .position(|reaction| reaction.id == *id)
                .map(|index| species_count + index),
            None => None,
        };
        for (name, frame) in &network.layout.compartments {
            let frame = Rect::from_min_max(project(frame.min), project(frame.max));
            if !frame.intersects(area) {
                continue;
            }
            painter.rect_stroke(
                frame,
                5.0,
                Stroke::new(1.0, GRAPH_EDGE.linear_multiply(0.65)),
                StrokeKind::Inside,
            );
            let label = frame.left_top() + vec2(7.0, 6.0);
            if frame.width() > 35.0 && area.contains(label) {
                painter.text(
                    label,
                    Align2::LEFT_TOP,
                    name,
                    FontId::proportional(11.0),
                    GRAPH_EDGE,
                );
            }
        }
        for stem in &network.layout.stems {
            painter.add(Shape::line(
                stem.map(project).to_vec(),
                Stroke::new(1.1, GRAPH_EDGE),
            ));
        }
        for edge in &network.layout.edges {
            let connected = selected_node.is_some_and(|node| edge.from == node || edge.to == node);
            let color = match (connected, selected_node, edge.kind) {
                (true, Some(node), _) if node < species_count => network.species_color(node),
                (true, _, _) => GRAPH_INK,
                (false, Some(_), _) => GRAPH_EDGE.lerp_to_gamma(GRAPH_BG, 0.56),
                _ => GRAPH_EDGE,
            };
            let paint = Stroke::new(if connected { 2.15 } else { 1.2 }, color);
            let product = edge.from >= species_count;
            let (from, to) = (node_rects[edge.from], node_rects[edge.to]);
            if let Some(route) = network.layout.routes.get(&(edge.from, edge.to)) {
                draw_route(&painter, route, project, edge.kind, paint, scale);
            } else {
                draw_edge(&painter, from, to, edge.kind, product, paint, scale);
            }
        }

        let node_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("network nodes")
                .max_rect(area),
        );
        for (index, species) in network.species.iter().enumerate() {
            let rect = node_rects[index];
            if !rect.intersects(area) {
                continue;
            }
            let color = network.species_color(index);
            let selected = selected_node == Some(index);
            let title = if species.name.is_empty() {
                species.id.clone()
            } else {
                format!("{} ({})", species.name, species.id)
            };
            let node = Pick::Species(species.id.clone());
            let response = interact_node(
                &node_ui,
                rect,
                area,
                &node,
                selected,
                format!("Species {title}"),
            );
            update_pick(pick, &response, node);
            draw_species(&painter, rect, species, color, scale, selected, &response);
        }
        for (index, reaction) in network.reactions.iter().enumerate() {
            let index = species_count + index;
            let rect = node_rects[index];
            if !rect.intersects(area) {
                continue;
            }
            let selected = selected_node == Some(index);
            let title = if reaction.name.is_empty() {
                reaction.id.clone()
            } else {
                format!("{} ({})", reaction.name, reaction.id)
            };
            let node = Pick::Reaction(reaction.id.clone());
            let response = interact_node(
                &node_ui,
                rect,
                area,
                &node,
                selected,
                format!("Reaction {title}"),
            );
            update_pick(pick, &response, node);
            draw_reaction(&painter, rect, reaction, scale, selected, &response);
        }

        ui.horizontal(|ui| {
            if ui
                .add(
                    Button::icon(glyphs::ZOOM_OUT, "Zoom out")
                        .outline()
                        .size(ButtonSize::Small),
                )
                .on_hover_text("Zoom out")
                .clicked()
            {
                self.zoom_by(1.0 / 1.25, Vec2::ZERO);
            }
            if ui
                .add(
                    Button::icon(glyphs::ZOOM_IN, "Zoom in")
                        .outline()
                        .size(ButtonSize::Small),
                )
                .on_hover_text("Zoom in")
                .clicked()
            {
                self.zoom_by(1.25, Vec2::ZERO);
            }
            if ui
                .add(Button::new("Fit network").outline().size(ButtonSize::Small))
                .clicked()
            {
                *self = Self::default();
            }
            if ui.available_width() >= 180.0 {
                ui.label(
                    RichText::new(network.layout.source)
                        .small()
                        .color(MUTED),
                ).on_hover_text("Drag to pan, pinch to zoom. Rounded nodes are species. Square species are boundary species. Small squares are reactions. Dashed lines are modifiers.");
            }
        });
    }

    fn zoom_by(&mut self, factor: f32, anchor: Vec2) {
        if !factor.is_finite() || (factor - 1.0).abs() < 0.0001 {
            return;
        }
        let next = (self.zoom * factor).clamp(0.25, 80.0);
        self.offset = anchor + (self.offset - anchor) * (next / self.zoom);
        self.zoom = next;
    }
}

fn interact_node(
    ui: &Ui,
    rect: Rect,
    area: Rect,
    node: &Pick,
    selected: bool,
    title: String,
) -> Response {
    let touch_rect =
        Rect::from_center_size(rect.center(), rect.size().max(vec2(28.0, 28.0))).intersect(area);
    let response = ui.interact(touch_rect, ui.make_persistent_id(node), Sense::click());
    if response.clicked_by(egui::PointerButton::Primary) {
        response.request_focus();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::accesskit::Role::Button, true, selected, &title)
    });
    response
        .on_hover_text(title)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn update_pick(pick: &mut Option<Pick>, response: &Response, node: Pick) {
    if response.clicked() {
        *pick = if pick.as_ref() == Some(&node) {
            None
        } else {
            Some(node)
        };
        response.ctx.request_repaint();
    }
}

fn draw_species(
    painter: &Painter,
    rect: Rect,
    species: &Species,
    color: Color32,
    scale: f32,
    selected: bool,
    response: &Response,
) {
    let active = selected || response.has_focus();
    let border = if active {
        color
    } else {
        GRAPH_BG.lerp_to_gamma(color, 0.77)
    };
    let tint = if active {
        0.24
    } else if response.hovered() {
        0.19
    } else {
        0.12
    };
    let fill = GRAPH_BG.lerp_to_gamma(color, tint);
    let radius = if species.boundary {
        0.0
    } else {
        (rect.height() * 0.25).min(6.0)
    };
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(if active { 2.0 } else { 1.0 }, border),
        StrokeKind::Inside,
    );
    if scale >= 0.25 && rect.width() >= 18.0 {
        bounded_text(
            painter,
            rect.center(),
            &species.id,
            (13.0 * scale).clamp(9.0, 17.0),
            (rect.width() - 8.0).max(5.0),
            GRAPH_INK,
        );
    }
}

fn draw_reaction(
    painter: &Painter,
    rect: Rect,
    reaction: &Reaction,
    scale: f32,
    selected: bool,
    response: &Response,
) {
    let center = rect.center();
    let radius = (REACTION_RADIUS * scale).max(2.0);
    let active = selected || response.has_focus();
    let border = if active { GRAPH_INK } else { GRAPH_EDGE };
    let node = Rect::from_center_size(center, Vec2::splat(2.0 * radius));
    painter.rect_filled(
        node,
        1.0,
        if active || response.hovered() {
            GRAPH_EDGE
        } else {
            GRAPH_BG
        },
    );
    painter.rect_stroke(
        node,
        1.0,
        Stroke::new(if active { 2.0 } else { 1.2 }, border),
        StrokeKind::Inside,
    );
    if scale >= 0.40 {
        bounded_text(
            painter,
            center + vec2(0.0, 16.0 * scale),
            &reaction.id,
            (11.0 * scale).clamp(9.0, 17.0),
            rect.width() + 8.0 * scale,
            border,
        );
    }
    for (missing, side) in [
        (reaction.reactants.is_empty(), -1.0),
        (reaction.products.is_empty(), 1.0),
    ] {
        if !missing {
            continue;
        }
        let empty_center = center + vec2(side * 49.0 * scale, 0.0);
        let inner = center + vec2(side * radius, 0.0);
        let outer = empty_center - vec2(side * 9.0 * scale, 0.0);
        let (start, end) = if side < 0.0 {
            (outer, inner)
        } else {
            (inner, outer)
        };
        painter.line_segment([start, end], Stroke::new(1.0, GRAPH_EDGE));
        arrowhead(painter, end, end - start, GRAPH_EDGE, 5.0 * scale);
        if reaction.reversible {
            arrowhead(painter, start, start - end, GRAPH_EDGE, 5.0 * scale);
        }
        if scale >= 0.42 {
            painter.text(
                empty_center,
                Align2::CENTER_CENTER,
                "∅",
                FontId::proportional((14.0 * scale).min(24.0)),
                GRAPH_EDGE,
            );
        }
    }
}

fn bounded_text(
    painter: &Painter,
    center: Pos2,
    text: &str,
    size: f32,
    width: f32,
    color: Color32,
) {
    let mut job = LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, width);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let pos = center - galley.size() * 0.5;
    painter.galley(pos, galley, color);
}

fn graph_port(rect: Rect, toward: Pos2) -> Pos2 {
    let direction = toward - rect.center();
    let half = rect.size() / 2.0;
    let ratio = (direction.x.abs() / half.x).max(direction.y.abs() / half.y);
    if ratio > 0.0 {
        rect.center() + direction / ratio
    } else {
        rect.center()
    }
}

fn draw_route(
    painter: &Painter,
    route: &Route,
    project: impl Fn(Pos2) -> Pos2,
    kind: EdgeKind,
    stroke: Stroke,
    scale: f32,
) {
    let cubic = route.cubic.map(&project);
    let points: Vec<_> = route.points.iter().copied().map(&project).collect();
    if !points.is_empty() {
        painter.add(Shape::line(points, stroke));
    }
    if route.curved {
        painter.add(CubicBezierShape::from_points_stroke(
            cubic,
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    } else {
        painter.line_segment([cubic[0], cubic[3]], stroke);
    }
    if let EdgeKind::Flow {
        stoichiometry,
        reversible,
    } = kind
    {
        let size = (6.0 * scale).clamp(2.5, 9.0);
        if route.product {
            if let Some((tip, direction)) = route.arrow {
                arrowhead(painter, project(tip), direction, stroke.color, size);
            }
        } else if reversible {
            arrowhead(painter, cubic[0], cubic[0] - cubic[1], stroke.color, size);
        }
        graph_stoich(
            painter,
            bezier_point(cubic, 0.5),
            stoichiometry,
            stroke.color,
            scale,
        );
    }
}

fn draw_edge(
    painter: &Painter,
    from: Rect,
    to: Rect,
    kind: EdgeKind,
    product: bool,
    stroke: Stroke,
    scale: f32,
) {
    let glyph = Vec2::splat((REACTION_RADIUS * scale * 2.0).max(4.0));
    let (from, to) = match (product, kind) {
        (true, _) => (Rect::from_center_size(from.center(), glyph), to),
        (false, _) => (from, Rect::from_center_size(to.center(), glyph)),
    };
    let start = graph_port(from, to.center());
    let end = graph_port(to, from.center());
    let delta = end - start;
    let (c1, c2) = if delta.x < -5.0 * scale {
        // Return paths are routed above forward flows.
        let height = 23.0 * scale;
        (
            start + vec2(delta.x * 0.21, -height),
            end - vec2(delta.x * 0.21, height),
        )
    } else if delta.x.abs() > delta.y.abs() {
        (
            start + vec2(delta.x * 0.44, 0.0),
            end - vec2(delta.x * 0.44, 0.0),
        )
    } else {
        (
            start + vec2(0.0, delta.y * 0.35),
            end - vec2(0.0, delta.y * 0.35),
        )
    };
    let points = [start, c1, c2, end];
    if !Rect::from_points(&points)
        .expand(5.0)
        .intersects(painter.clip_rect())
    {
        return;
    }
    match kind {
        EdgeKind::Modifier => {
            let points = (0..=24)
                .map(|i| bezier_point(points, i as f32 / 24.0))
                .collect::<Vec<_>>();
            painter.extend(Shape::dashed_line(&points, stroke, 3.5, 3.5));
            painter.circle_filled(end, (3.0 * scale).max(2.0), GRAPH_BG);
            painter.circle_stroke(end, (3.0 * scale).max(2.0), stroke);
        }
        EdgeKind::Flow {
            stoichiometry,
            reversible,
        } => {
            painter.add(CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
            let size = (6.0 * scale).clamp(2.5, 9.0);
            if product {
                arrowhead(painter, end, end - c2, stroke.color, size);
            }
            if reversible && !product {
                arrowhead(painter, start, start - c1, stroke.color, size);
            }
            graph_stoich(
                painter,
                bezier_point(points, 0.5),
                stoichiometry,
                stroke.color,
                scale,
            );
        }
    }
}

fn graph_stoich(
    painter: &Painter,
    center: Pos2,
    stoichiometry: Option<f64>,
    color: Color32,
    scale: f32,
) {
    if scale < 0.55 || stoichiometry == Some(1.0) {
        return;
    }
    let label = stoichiometry.map_or_else(|| "ν".to_owned(), |n| format!("{n}"));
    let galley = painter.layout_no_wrap(
        label,
        FontId::monospace((11.0 * scale).clamp(10.0, 15.0)),
        color,
    );
    let rect = Rect::from_center_size(center - vec2(0.0, 9.0), galley.size());
    painter.rect_filled(rect.expand(2.0), 2.0, GRAPH_BG);
    painter.galley(rect.min, galley, color);
}

fn bezier_point([start, c1, c2, end]: [Pos2; 4], t: f32) -> Pos2 {
    let q = 1.0 - t;
    (start.to_vec2() * q.powi(3)
        + c1.to_vec2() * (3.0 * q * q * t)
        + c2.to_vec2() * (3.0 * q * t * t)
        + end.to_vec2() * t.powi(3))
    .to_pos2()
}

fn arrowhead(painter: &Painter, tip: Pos2, direction: Vec2, color: Color32, size: f32) {
    let along = direction.normalized();
    let across = vec2(-along.y, along.x);
    let base = tip - along * size;
    painter.add(Shape::convex_polygon(
        vec![
            tip,
            base + across * size * 0.43,
            base - across * size * 0.43,
        ],
        color,
        Stroke::NONE,
    ));
}

pub(crate) struct Trace<'a> {
    column: usize,
    name: &'a str,
    pub(crate) color: Color32,
    target: Option<Pick>,
}

type SampledRun = Arc<HashMap<usize, Vec<Vec<PlotPoint>>>>;

fn trace_cache_id() -> egui::Id {
    egui::Id::unique("nitro time-course samples")
}

pub fn invalidate_time_course(ctx: &egui::Context) {
    ctx.data_mut(|data| data.remove::<SampledRun>(trace_cache_id()));
}

pub(crate) fn time_axis(matrix: &Matrix, network: &Network) -> (Option<usize>, String) {
    let sample_index = matrix.nc > 0
        && matrix
            .cols
            .first()
            .is_some_and(|name| name == "Sample index");
    let domain_column = if sample_index {
        Some(0)
    } else {
        matrix
            .cols
            .iter()
            .take(matrix.nc)
            .position(|name| name.trim().eq_ignore_ascii_case("time"))
    };
    let domain_label = if sample_index {
        "Sample index".into()
    } else if domain_column.is_some() {
        network
            .time_units
            .as_deref()
            .filter(|unit| !unit.is_empty())
            .map_or_else(|| "Time".into(), |unit| format!("Time ({unit})"))
    } else {
        "Row".into()
    };
    (domain_column, domain_label)
}

pub(crate) fn trace_dash(index: usize) -> Option<f32> {
    (index >= 8).then(|| 3.0 + (index / 8) as f32 * 1.7)
}

pub fn time_course(
    ui: &mut Ui,
    matrix: &Matrix,
    network: &Network,
    pick: &mut Option<Pick>,
    height: f32,
    settling_time: Option<f64>,
) {
    let (domain_column, domain_label) = time_axis(matrix, network);
    let traces: Vec<_> = matrix
        .cols
        .iter()
        .enumerate()
        .filter(|(column, _)| Some(*column) != domain_column && *column < matrix.nc)
        .map(|(column, name)| trace(network, column, name))
        .collect();
    let empty_message = if matrix.nr == 0 {
        Some("The simulation returned no samples.")
    } else if traces.is_empty() {
        Some("Choose an output variable to display a time course.")
    } else {
        None
    };
    if let Some(message) = empty_message {
        chart_message(ui, height, message);
        return;
    }

    let cached = ui.data(|data| data.get_temp::<SampledRun>(trace_cache_id()));
    let new_plot = cached.is_none();
    let samples = cached.unwrap_or_else(|| {
        let samples = Arc::new(
            traces
                .iter()
                .map(|trace| {
                    let segments = trace_segments(matrix, domain_column, trace.column)
                        .into_iter()
                        .map(|points| points.into_iter().map(PlotPoint::from).collect())
                        .collect();
                    (trace.column, segments)
                })
                .collect(),
        );
        ui.data_mut(|data| data.insert_temp(trace_cache_id(), Arc::clone(&samples)));
        samples
    });
    if samples.values().all(Vec::is_empty) {
        chart_message(ui, height, "The selected outputs contain no finite values.");
        return;
    }

    let reset = ui
        .horizontal(|ui| {
            let reset = ui
                .add(Button::new("Reset axes").outline().size(ButtonSize::Small))
                .clicked();
            egui::ScrollArea::horizontal()
                .id_salt("trace keys")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for trace in &traces {
                            trace_key(ui, trace, pick);
                        }
                    });
                });
            reset
        })
        .inner;
    let focused = pick.as_ref().filter(|target| {
        traces
            .iter()
            .any(|trace| trace.target.as_ref() == Some(target))
    });
    let range_label = if traces
        .iter()
        .all(|trace| trace.name.starts_with('[') && trace.name.ends_with(']'))
    {
        "Concentration"
    } else {
        "Value"
    };

    let width = ui.available_width();
    let response = ui
        .scope(|ui| {
            let visuals = &mut ui.style_mut().visuals;
            visuals.extreme_bg_color = GRAPH_BG;
            visuals.override_text_color = Some(GRAPH_EDGE);
            visuals.widgets.noninteractive.bg_stroke =
                Stroke::new(1.0, Color32::from_rgb(167, 179, 190));
            visuals.widgets.noninteractive.weak_bg_fill = GRAPH_BG;
            let x_axis = AxisHints::new_x()
                .label(domain_label.clone())
                .formatter(|mark, _| format_tick(mark))
                .label_spacing(38.0..=49.0)
                .tick_label_font(FontId::monospace(11.0))
                .tick_label_color(GRAPH_EDGE);
            let y_axis = AxisHints::new_y()
                .label(range_label)
                .formatter(|mark, _| format_tick(mark))
                .label_spacing(12.0..=17.0)
                .tick_label_font(FontId::monospace(11.0))
                .tick_label_color(GRAPH_EDGE);
            let mut plot = Plot::new("simulation plot")
                .width(width)
                .height((height - 37.0).max(130.0))
                .custom_x_axes(vec![x_axis])
                .custom_y_axes(vec![y_axis])
                .x_grid_spacer(|input| chart_ticks(input, 7.0))
                .y_grid_spacer(|input| chart_ticks(input, 5.0))
                .grid_color(Color32::from_rgb(195, 208, 221))
                .grid_spacing(6.0..=66.0)
                .show_crosshair(true)
                .label_formatter(move |hover| match hover {
                    HoverPosition::NearDataPoint {
                        plot_name,
                        position,
                        ..
                    } => Some(format!(
                        "{plot_name}  {}\n{domain_label}  {}",
                        format_value(position.y),
                        format_value(position.x),
                    )),
                    _ => None,
                });
            if reset || new_plot {
                plot = plot.reset();
            }
            egui::Frame::new()
                .fill(GRAPH_BG)
                .corner_radius(3)
                .show(ui, |ui| {
                    plot.show(ui, |plot| {
                        if let Some(time) = settling_time {
                            plot.vline(
                                VLine::new("Settling time", time)
                                    .color(GRAPH_EDGE)
                                    .style(LineStyle::Dashed { length: 5.0 }),
                            );
                        }
                        let mut targets = HashMap::new();
                        let sorted = traces
                            .iter()
                            .filter(|trace| focused.is_none() || trace.target.as_ref() != focused)
                            .chain(traces.iter().filter(|trace| {
                                focused.is_some() && trace.target.as_ref() == focused
                            }));
                        for trace in sorted {
                            let order = trace.column
                                - usize::from(
                                    domain_column.is_some_and(|domain| domain < trace.column),
                                );
                            let selected = focused.is_some() && trace.target.as_ref() == focused;
                            let color = if focused.is_none() || selected {
                                trace.color
                            } else {
                                GRAPH_BG.lerp_to_gamma(trace.color, 0.56)
                            };
                            for (segment, points) in samples[&trace.column].iter().enumerate() {
                                let id = (trace.column, segment);
                                if let Some(target) = &trace.target {
                                    targets.insert(ItemId::new(id), target.clone());
                                }
                                if points.len() == 1 {
                                    plot.points(
                                        Points::new(trace.name, points.as_slice())
                                            .id(id)
                                            .radius(if selected { 3.7 } else { 2.75 })
                                            .color(color),
                                    );
                                } else {
                                    plot.line(
                                        Line::new(trace.name, points.as_slice())
                                            .id(id)
                                            .width(if selected { 3.0 } else { 1.65 })
                                            .style(
                                                trace_dash(order)
                                                    .map_or(LineStyle::Solid, |length| {
                                                        LineStyle::Dashed { length }
                                                    }),
                                            )
                                            .color(color),
                                    );
                                }
                            }
                        }
                        targets
                    })
                })
                .inner
        })
        .inner;
    if let Some(target) = response
        .hovered_plot_item
        .and_then(|id| response.inner.get(&id))
    {
        update_pick(pick, &response.response, target.clone());
    }
}

fn chart_message(ui: &mut Ui, height: f32, message: &str) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 5.0, GRAPH_BG);
    bounded_text(
        &painter,
        area.center(),
        message,
        14.0,
        (area.width() - 20.0).max(1.0),
        MUTED,
    );
}

pub(crate) fn trace<'a>(network: &Network, column: usize, name: &'a str) -> Trace<'a> {
    let name_id = name.trim().trim_start_matches('[').trim_end_matches(']');
    let (target, color) = if let Some(index) = network
        .species
        .iter()
        .position(|species| species.id == name_id)
    {
        (
            Some(Pick::Species(name_id.into())),
            network.species_color(index),
        )
    } else if network
        .reactions
        .iter()
        .any(|reaction| reaction.id == name_id)
    {
        (
            Some(Pick::Reaction(name_id.into())),
            species_color(network.species.len() + column),
        )
    } else {
        (None, species_color(network.species.len() + column))
    };
    Trace {
        column,
        name,
        color,
        target,
    }
}

fn trace_key(ui: &mut Ui, trace: &Trace<'_>, pick: &mut Option<Pick>) {
    let text = RichText::new(trace.name).monospace().color(trace.color);
    let Some(target) = trace.target.clone() else {
        ui.label(text);
        return;
    };
    let selected = pick.as_ref() == Some(&target);
    let mut button = egui::Button::new(text)
        .selected(selected)
        .min_size(vec2(32.0, 27.0));
    if selected {
        button = button.stroke(Stroke::new(1.0, trace.color));
    }
    let response = ui
        .add(button)
        .on_hover_text(format!("Highlight {}", trace.name));
    update_pick(pick, &response, target);
}

fn chart_ticks(input: GridInput, target: f64) -> Vec<GridMark> {
    let (min, max) = input.bounds;
    let raw = ((max - min) / target).max(input.base_step_size * 2.0);
    if !raw.is_finite() || raw <= 0.0 {
        return Vec::new();
    }

    let order = 10_f64.powf(raw.log10().floor());
    let ratio = raw / order;
    let factor = if ratio < 1.5 {
        1.0
    } else if ratio < 2.25 {
        2.0
    } else if ratio < 3.75 {
        2.5
    } else if ratio < 7.5 {
        5.0
    } else {
        10.0
    };
    let step = order * factor;
    if !step.is_finite() || step <= 0.0 {
        return Vec::new();
    }

    let first = (min / step).ceil();
    let last = (max / step).floor();
    let count = (last - first + 1.0).clamp(0.0, 32.0) as usize;
    let mut marks: Vec<_> = (0..count)
        .map(|index| GridMark {
            value: (first + index as f64) * step,
            step_size: step,
        })
        .collect();
    marks.dedup_by(|a, b| a.value == b.value);
    marks
}

fn format_tick(mark: GridMark) -> String {
    if mark.value == 0.0 {
        return "0".into();
    }
    let magnitude = mark.value.abs();
    let step_order = mark.step_size.log10().floor();
    if !(0.001..100_000.0).contains(&magnitude) {
        let places = (magnitude.log10().floor() - step_order + 1.0).clamp(0.0, 14.0) as usize;
        format!("{:.*e}", places, mark.value)
    } else {
        let places = (1.0 - step_order).clamp(0.0, 14.0) as usize;
        let label = format!("{:.*}", places, mark.value);
        if places == 0 {
            label
        } else {
            label.trim_end_matches('0').trim_end_matches('.').into()
        }
    }
}

fn format_value(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude > 0.0 && !(1e-3..1e5).contains(&magnitude) {
        format!("{value:.5e}")
    } else {
        let value = format!("{value:.6}");
        value.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

pub(crate) fn trace_segments(
    matrix: &Matrix,
    domain_column: Option<usize>,
    column: usize,
) -> Vec<Vec<[f64; 2]>> {
    // Keep local extrema in long runs. Never join samples across a nonfinite gap.
    let point = |row| {
        [
            domain_column.map_or(row as f64 + 1.0, |col| matrix.get(row, col)),
            matrix.get(row, column),
        ]
    };
    let stride = matrix.nr.div_ceil(1_850).max(1);
    let mut all = Vec::new();
    let mut segment = Vec::new();
    let mut extrema = Envelope::default();
    for row in 0..matrix.nr {
        let [x, y] = point(row);
        if x.is_finite() && y.is_finite() {
            extrema.add(row, [x, y]);
            if (row + 1) % stride == 0 {
                extrema.drain(&mut segment);
            }
        } else {
            extrema.drain(&mut segment);
            if !segment.is_empty() {
                all.push(std::mem::take(&mut segment));
            }
        }
    }
    extrema.drain(&mut segment);
    if !segment.is_empty() {
        all.push(segment);
    }
    all
}

type Sample = (usize, [f64; 2]);

#[derive(Default)]
struct Envelope {
    first: Option<Sample>,
    last: Option<Sample>,
    min: Option<Sample>,
    max: Option<Sample>,
}

impl Envelope {
    fn add(&mut self, row: usize, point: [f64; 2]) {
        let sample = (row, point);
        self.first.get_or_insert(sample);
        self.last = Some(sample);
        if self.min.is_none_or(|(_, current)| point[1] < current[1]) {
            self.min = Some(sample);
        }
        if self.max.is_none_or(|(_, current)| point[1] > current[1]) {
            self.max = Some(sample);
        }
    }

    fn drain(&mut self, output: &mut Vec<[f64; 2]>) {
        let mut samples = [
            self.first.take(),
            self.min.take(),
            self.max.take(),
            self.last.take(),
        ];
        samples.sort_by_key(|sample| sample.map_or(0, |(row, _)| row));
        let mut last_row = None;
        for (row, point) in samples.into_iter().flatten() {
            if last_row != Some(row) {
                output.push(point);
                last_row = Some(row);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_keeps_reaction_roles_and_escapes_a_cycle() {
        let source = r#"
        <sbml xmlns="urn:example">
          <model timeUnits="second">
            <listOfSpecies>
              <species id="a" boundaryCondition="1"/>
              <species id="b" compartment="vessel"/>
              <species id="c"/>
            </listOfSpecies>
            <listOfReactions>
              <reaction id="r" reversible="true">
                <listOfReactants><speciesReference species="a" stoichiometry="2"/></listOfReactants>
                <listOfProducts><speciesReference species="b" constant="false"/></listOfProducts>
                <listOfModifiers><modifierSpeciesReference species="c"/></listOfModifiers>
              </reaction>
              <reaction id="s" reversible="false">
                <listOfReactants><speciesReference species="b"/></listOfReactants>
                <listOfProducts><speciesReference species="a"/></listOfProducts>
              </reaction>
            </listOfReactions>
          </model>
        </sbml>"#;
        let network = Network::from_sbml(source).unwrap();
        assert_eq!(network.time_units.as_deref(), Some("s"));
        assert!(network.species[0].boundary);
        assert_eq!(network.species[1].compartment, "vessel");
        assert!(network.reactions[0].reversible);
        assert!(!network.reactions[1].reversible);
        assert_eq!(network.reactions[0].reactants[0].stoichiometry, Some(2.0));
        assert_eq!(network.reactions[0].products[0].stoichiometry, None);
        assert_eq!(network.reactions[0].modifiers, ["c"]);
        assert_eq!(network.layout.positions.len(), 5);
        assert_eq!(network.layout.edges.len(), 5);
        for (index, pos) in network.layout.positions.iter().enumerate() {
            assert!(!network.layout.positions[..index].contains(pos));
        }
    }

    #[test]
    fn long_trace_keeps_spikes_and_breaks_at_nonfinite_samples() {
        let nr = 32_000;
        let mut data = vec![0.0; nr];
        data[1_724] = 3.0;
        data[1_727] = f64::NAN;
        data[1_729] = -3.0;
        let matrix = Matrix {
            nc: 1,
            nr,
            data,
            cols: vec!["a".into()],
            rows: vec![],
        };
        let segments = trace_segments(&matrix, None, 0);
        assert_eq!(segments.len(), 2);
        assert!(segments[0].contains(&[1725.0, 3.0]));
        assert!(segments[1].contains(&[1730.0, -3.0]));
    }
}
