//! The toolbar, canvas and loose wire share one searchable node list.
use super::*;
use bae_ui::icons::{self, Icon};
use egui::{Key, Modifiers, Popup, PopupCloseBehavior, Response};

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    cursor: usize,
    focus: bool,
    pub(super) place: Option<Place>,
}

#[derive(Clone, Copy)]
pub(super) struct Place {
    pointer: Pos2,
    position: Pos2,
    view: View,
    visible: Rect,
    wire: Option<(Socket, bool)>,
}

#[derive(Clone, Copy)]
struct Entry {
    kind: &'static str,
    title: &'static str,
    group: &'static str,
}

use bae_motion::node_graph::template;
use image_graph::Operation as Op;

// Keep menu entries, socket filtering and card titles in agreement. Parsing
// the palette templates is a one-time operation, not per pointer frame.
type Row = (Entry, Op, Vec<PortType>, Vec<PortType>);
fn catalog() -> &'static [Row] {
    static CATALOG: std::sync::OnceLock<Vec<Row>> = std::sync::OnceLock::new();
    CATALOG.get_or_init(build_catalog)
}
fn build_catalog() -> Vec<Row> {
    let mut rows = Vec::new();
    let mut add = |kind: &'static str, title, group| {
        let op = template(kind).expect("valid palette entry");
        let (ins, outs) = op.ports().unwrap();
        let ins = ins.into_iter().map(|(_, ty)| ty).collect();
        let outs = outs.into_iter().map(|(_, ty)| ty).collect();
        rows.push((Entry { kind, title, group }, op, ins, outs));
    };
    add("wgsl", "WGSL", "Sources");
    add("wgsl:filter", "WGSL Filter", "Color processing");
    for (kind, title) in [
        ("uv", "UV"),
        ("image", "Image"),
        ("time", "Time"),
        ("frame_index", "Frame Index"),
        ("position", "Position"),
        ("resolution", "Resolution"),
        ("camera", "Composition Camera"),
        ("float", "Scalar"),
        ("vec2", "2D Vector"),
        ("vec3", "3D Vector"),
        ("color", "Solid Color"),
    ] {
        add(kind, title, "Sources");
    }
    for (kind, title) in [
        ("split_color", "Split Color"),
        ("combine_color", "Combine Color"),
        ("split_vec2", "Split 2D"),
        ("combine_vec2", "Combine 2D"),
        ("split_vec3", "Split 3D"),
        ("combine_vec3", "Combine 3D"),
        ("splat:vec2", "Scalar to 2D"),
        ("splat:vec3", "Scalar to 3D"),
        ("project_point", "Project Point"),
    ] {
        add(kind, title, "Vector and Color Channels");
    }
    for (kind, title) in [
        ("sample_image", "Sample Image"),
        ("sample_image:pixels", "Sample Pixels"),
        ("uv_mapping", "UV Mapping"),
        ("gradient", "Gradient"),
        ("color_math:mix", "Mix Colors"),
        ("color_math:multiply", "Multiply Colors"),
        ("color_math:screen", "Screen Colors"),
        ("color_math:srgb_encode", "Encode sRGB"),
        ("color_math:srgb_decode", "Decode sRGB"),
        ("color_math", "Invert Color"),
    ] {
        add(kind, title, "Color processing");
    }
    macro_rules! numeric {
        ($ty:literal, $group:literal) => {{
            numeric!(@add $ty, $group,
                "add" => "Addition", "subtract" => "Subtraction",
                "multiply" => "Multiplication", "divide" => "Division",
                "modulo" => "Modulo", "min" => "Minimum", "max" => "Maximum",
                "abs" => "Absolute", "sin" => "Sine", "cos" => "Cosine",
                "sqrt" => "Square Root", "floor" => "Floor", "fract" => "Fraction",
                "clamp" => "Clamp", "lerp" => "Interpolate", "smoothstep" => "Smoothstep");
        }};
        (@add $ty:literal, $group:literal, $($op:literal => $title:literal),*) => {
            $(add(concat!("math:", $op, ":", $ty), $title, $group);)*
        };
    }
    numeric!("float", "Scalar Math");
    numeric!("vec2", "2D Math");
    numeric!(@add "vec2", "2D Math", "dot" => "Dot Product", "length" => "Length", "normalize" => "Normalize");
    numeric!("vec3", "3D Math");
    numeric!(@add "vec3", "3D Math", "dot" => "Dot Product", "length" => "Length", "normalize" => "Normalize");
    rows
}
impl Entry {
    fn caption(self) -> String {
        let name = tr(self.title);
        match self.group {
            "2D Math" => format!("{name} · 2D"),
            "3D Math" => format!("{name} · 3D"),
            "Scalar Math" => format!("{name} · {}", tr("Scalar")),
            _ => name.into(),
        }
    }
}
pub(super) fn title(node: &Node) -> String {
    if !node.display_name.is_empty() {
        return node.display_name.clone();
    }
    if let Some(
        op @ (Op::Math { .. }
        | Op::ColorMath { .. }
        | Op::SampleImage { .. }
        | Op::Splat { .. }
        | Op::CombineVec2 {}
        | Op::CombineVec3 {}
        | Op::SplitColor {}
        | Op::SplitVec2 {}
        | Op::SplitVec3 {}
        | Op::FrameIndex {}),
    ) = &node.operation.typed
        && let Some((row, ..)) = catalog().iter().find(|(_, item, ..)| item == op)
    {
        return row.caption();
    }
    label(&node.operation.kind).into()
}
fn choices(graph: &Graph, wire: Option<(Socket, bool)>, query: &str) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut add = |row: Entry| {
        if [
            row.kind,
            row.caption().as_str(),
            row.title,
            bae_ui::i18n::translation(row.title).unwrap_or_default(),
        ]
        .iter()
        .any(|s| s.to_lowercase().contains(&query))
        {
            rows.push(row);
        }
    };
    for (entry, _, ins, outs) in catalog() {
        if let Some((s, output)) = wire {
            let ports = if output { ins } else { outs };
            if !ports
                .iter()
                .any(|ty| Some(*ty) == graph.port_type(s, output))
            {
                continue;
            }
        }
        add(*entry);
    }
    if wire.is_none() && graph.plan.is_some() {
        let invert = graph.wires.iter().any(|(from, to)| {
            graph.nodes[to.node].operation.kind == "color_output"
                && graph.nodes[from.node].is_invert()
        });
        add(Entry {
            kind: "toggle",
            title: if invert {
                "Remove Invert"
            } else {
                "Insert Invert"
            },
            group: "Quick actions",
        });
    }
    if let Some((s, output)) = wire {
        let node = &graph.nodes[s.node];
        let priority = match (output, node.operation.kind.as_str(), s.row) {
            (true, "uv" | "uv_mapping", _) => &["sample_image", "gradient", "uv_mapping"][..],
            (true, "position", _) => &["sample_image:pixels"][..],
            (false, "sample_image", 1) if pixel_sample(node) => &["position"][..],
            (false, "sample_image", 1) | (false, "uv_mapping", 0) => &["uv", "uv_mapping"][..],
            _ => &[],
        };
        if !priority.is_empty() {
            rows.sort_by_key(|row| {
                priority
                    .iter()
                    .position(|&k| k == row.kind)
                    .unwrap_or(priority.len())
            });
        }
    }
    rows
}

pub(super) fn pixel_sample(node: &Node) -> bool {
    matches!(&node.operation.typed, Some(Op::SampleImage { coordinates }) if coordinates == "pixels")
}

fn entry_row(ui: &mut Ui, entry: Entry, selected: bool) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let p = ui.painter();
    if response.hovered() || selected {
        p.rect_filled(
            r,
            2.0,
            if response.hovered() {
                color::BUTTON_ON
            } else {
                color::ROW_SELECTED
            },
        );
    }
    let center = r.left_center() + vec2(15.0, 0.0);
    let hue = color::ICON;
    if entry.kind == "toggle" {
        icons::paint(
            p,
            Rect::from_center_size(center, Vec2::splat(15.0)),
            Icon::Flowchart,
            hue,
        );
    } else {
        paint::symbol(p, entry.kind, center, 14.0, hue);
    }
    p.text(
        center + vec2(16.0, 0.0),
        Align2::LEFT_CENTER,
        entry.caption(),
        theme::body(),
        color::TEXT_STRONG,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn popup(button: &Response) -> Popup<'static> {
    let frame = egui::Frame::popup(&button.ctx.global_style())
        .fill(color::PANEL)
        .inner_margin(7)
        .corner_radius(3)
        .stroke(Stroke::new(1.0, color::TAB_SEPARATOR));
    Popup::menu(button)
        .frame(frame)
        .gap(3.0)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
}

impl GraphPanel {
    pub(super) fn add_menu(&mut self, button: &Response) {
        if button.clicked() {
            self.palette = Palette {
                focus: true,
                ..Default::default()
            };
        }
        popup(button).show(|ui| self.node_menu(ui));
    }

    pub(super) fn start_menu(
        &mut self,
        canvas: &Response,
        pointer: Pos2,
        view: View,
        wire: Option<(Socket, bool)>,
    ) {
        let origin = canvas.rect.center() + view.offset;
        let to_graph = |p: Pos2| ((p - origin) / view.scale).to_pos2();
        self.palette = Palette {
            focus: true,
            place: Some(Place {
                pointer,
                position: to_graph(pointer),
                visible: Rect::from_min_max(to_graph(canvas.rect.min), to_graph(canvas.rect.max)),
                view,
                wire,
            }),
            ..Default::default()
        };
        Popup::open_id(&canvas.ctx, Popup::default_response_id(canvas));
    }

    pub(super) fn canvas_menu(&mut self, canvas: &Response) {
        if let Some(place) = self.palette.place {
            popup(canvas)
                .open_memory(None)
                .at_position(place.pointer)
                .show(|ui| self.node_menu(ui));
            if !Popup::is_id_open(&canvas.ctx, Popup::default_response_id(canvas)) {
                self.palette.place = None;
                canvas.ctx.request_repaint();
            }
        }
    }

    pub(super) fn pending_wire(&self) -> Option<(Socket, bool, Pos2)> {
        let place = self.palette.place?;
        let (socket, output) = place.wire?;
        Some((socket, output, place.pointer))
    }

    fn node_menu(&mut self, ui: &mut Ui) {
        let width = (ui.ctx().content_rect().width() - 30.0).clamp(150.0, 226.0);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 2.0;
        let wire = self.palette.place.and_then(|p| p.wire);
        let (up, down, enter) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        let search = bae_ui::widgets::search_field(ui, &mut self.palette.query, width)
            .on_hover_text(tr("Search nodes"));
        if std::mem::take(&mut self.palette.focus) {
            search.request_focus();
        }
        if search.changed() {
            self.palette.cursor = 0;
        }
        let rows = choices(&self.graph, wire, &self.palette.query);
        if rows.is_empty() {
            ui.label(tr("No matching nodes"));
            return;
        }
        let n = rows.len();
        self.palette.cursor = (self.palette.cursor + n + usize::from(down) - usize::from(up)) % n;
        let mut action = enter.then_some(rows[self.palette.cursor]);
        let room = (ui.ctx().content_rect().height() - 62.0).max(40.0);
        let moved = ui.input(|i| i.pointer.delta() != Vec2::ZERO);
        egui::ScrollArea::vertical()
            .max_height(room)
            .show(ui, |ui| {
                let mut last = "";
                for (i, &entry) in rows.iter().enumerate() {
                    let group = match wire {
                        Some((_, true)) => "Connect from output",
                        Some((_, false)) => "Connect to input",
                        None => entry.group,
                    };
                    if group != last {
                        let (r, _) = ui.allocate_exact_size(vec2(width, 21.0), Sense::hover());
                        let heading = ui.painter().text(
                            r.left_center() + vec2(7.0, 1.0),
                            Align2::LEFT_CENTER,
                            tr(group),
                            theme::small(),
                            color::TITLE_TEXT,
                        );
                        ui.painter().hline(
                            heading.right() + 9.0..=r.right() - 7.0,
                            heading.center().y,
                            Stroke::new(1.0, color::DIVIDER),
                        );
                        last = group;
                    }
                    let selected = i == self.palette.cursor;
                    let response = entry_row(ui, entry, selected);
                    if moved && response.hovered() && !selected && !up && !down {
                        self.palette.cursor = i;
                        ui.ctx().request_repaint();
                    }
                    if selected && (up || down || search.changed()) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        action = Some(entry);
                    }
                }
            });
        if let Some(entry) = action {
            self.insert_node(entry.kind);
            ui.close();
            ui.ctx().request_repaint();
        }
    }

    fn insert_node(&mut self, kind: &str) {
        if kind == "toggle" {
            self.edit(self.graph.toggle_invert());
            self.view = None;
            self.selected.clear();
            return;
        }
        let expanded = kind == "gradient" || has_gradient(&self.graph);
        let Some(op) = template(kind) else { return };
        let Some((ins, outs)) = op.ports() else {
            return;
        };
        let offset = input_offset(kind, outs.len());
        let size = node_size(kind, (offset + ins.len()).max(outs.len()), expanded);
        let place = self.palette.place;
        let wire = place.and_then(|p| p.wire);
        let mut position = match place {
            Some(p) => {
                let mut pos = p.position;
                if let Some((s, output)) = wire {
                    let ports = if output { &ins } else { &outs };
                    let row = ports
                        .iter()
                        .position(|(_, ty)| Some(*ty) == self.graph.port_type(s, output))
                        .unwrap_or(0);
                    let row = if output { row + offset } else { row };
                    pos -= vec2(
                        if output { 0.0 } else { WIDTH },
                        HEADER + ROW * (row as f32 + 0.5),
                    );
                }
                pos
            }
            None => {
                bounds(
                    &self.graph.nodes[self.selected.last().copied().unwrap_or(0)],
                    expanded,
                    false,
                )
                .left_bottom()
                    + vec2(0.0, 34.0)
            }
        };
        // Reserve the full card even if its neighbour is currently folded.
        while let Some(r) = self
            .graph
            .nodes
            .iter()
            .map(|n| bounds(n, expanded, false))
            .find(|r| {
                r.expand(8.0)
                    .intersects(Rect::from_min_size(position, size))
            })
        {
            position.y = r.bottom() + 34.0;
        }
        let result = self
            .graph
            .add_node(kind, position.into())
            .and_then(|graph| {
                let Some((s, output)) = wire else {
                    return Ok(graph);
                };
                let node = graph.nodes.len() - 1;
                let target = &graph.nodes[node];
                let ports = if output {
                    &target.inputs
                } else {
                    &target.outputs
                };
                let other = (0..ports.len())
                    .map(|row| Socket { node, row })
                    .find(|&other| graph.port_type(other, !output) == graph.port_type(s, output))
                    .ok_or(GraphError::Connection)?;
                if output {
                    graph.connect(s, other)
                } else {
                    graph.connect(other, s)
                }
            });
        // Add + connect is one draft operation, including replacement of an occupied input.
        self.edit(result);
        if self.error.is_none() {
            let i = self.graph.nodes.len() - 1;
            self.folded.remove(&self.graph.nodes[i].id);
            self.selected = vec![i];
            if self.graph.nodes[i].operation.kind == "wgsl" {
                self.inspector = true;
                if self.graph.plan.is_none() {
                    self.monitor.follow_new_node();
                }
            }
            self.view = place
                .filter(|p| p.visible.contains_rect(Rect::from_min_size(position, size)))
                .map(|p| p.view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coordinate_palette_ranks_matching_units_and_accepts_computed_vectors() {
        let graph = Graph::parse(image_graph::WAVE).unwrap();
        let position = Some((Socket { node: 0, row: 0 }, true));
        let computed = Some((Socket { node: 12, row: 0 }, true));
        let input = Some((Socket { node: 14, row: 1 }, false));
        assert_eq!(choices(&graph, position, "")[0].kind, "sample_image:pixels");
        assert_eq!(choices(&graph, input, "")[0].kind, "position");
        assert_eq!(choices(&graph, computed, "sample_image").len(), 2);
        assert_eq!(choices(&graph, input, "math:add")[0].kind, "math:add:vec2");
    }
    #[test]
    fn palette_respects_numeric_domains_and_split_outputs() {
        let graph = Graph::parse(image_graph::UV_GRADIENT).unwrap();
        let uv = Some((Socket { node: 0, row: 0 }, true));
        let scalar = Some((Socket { node: 3, row: 0 }, true));
        assert_eq!(choices(&graph, uv, "dot")[0].kind, "math:dot:vec2");
        assert!(choices(&graph, scalar, "dot").is_empty());
        assert_eq!(
            choices(&graph, scalar, "math:sin")[0].kind,
            "math:sin:float"
        );
        let mut panel = GraphPanel::new(graph);
        panel.insert_node("split_vec2");
        assert_eq!(panel.graph.nodes.last().unwrap().outputs, ["x", "y"]);
        panel.history(false);
        assert!(panel.graph.plan.is_some());
    }
}
