//! All pointer gestures share one canvas so a socket can capture a drag
//! across node boundaries without also panning the graph.
use super::*;
use egui::PointerButton::Primary;

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Background,
    Node(usize),
    Control(usize),
    Fold(usize),
    Handle(usize, usize),
    Port(Socket, bool),
}

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Pan,
    Marquee(Pos2, bool),
    Move(usize, Pos2),
    Handle(usize, usize, Pos2),
    Wire(Socket, bool),
}

fn tint(graph: &Graph, s: Socket, output: bool) -> Color32 {
    graph
        .port_type(s, output)
        .map_or(color::ACCENT_HOVER, paint::port_tint)
}

fn wire(
    painter: &egui::Painter,
    start: Pos2,
    end: Pos2,
    z: f32,
    hue: Color32,
    active: bool,
    gap: Option<f32>,
) {
    let stroke = Stroke::new(
        if active { 1.65 } else { 1.1 },
        if active {
            hue
        } else {
            hue.gamma_multiply(0.85)
        },
    );
    wire_path(start, end, z, gap, |points| {
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            stroke,
        ));
    });
}

fn wire_path(start: Pos2, end: Pos2, z: f32, gap: Option<f32>, mut curve: impl FnMut([Pos2; 4])) {
    // When an edge doubles back between rows, run the middle section
    // through their gap, keeping both ends clear of the cards.
    if let Some(y) = gap
        && start.x > end.x + 60.0 * z
    {
        let r = vec2(36.0 * z, 0.0);
        let a = pos2(start.x - 15.0 * z, y);
        let b = pos2(end.x + 15.0 * z, y);
        curve([start, start + r, a + r * 1.5, a]);
        curve([a, a.lerp(b, 0.33), a.lerp(b, 0.67), b]);
        curve([b, b - r * 1.5, end - r, end]);
    } else {
        let dx = vec2(((end.x - start.x).abs() * 0.5).max(24.0 * z), 0.0);
        curve([start, start + dx, end - dx, end]);
    }
}

fn wire_gap(cards: &[Card], a: Socket, b: Socket, z: f32) -> Option<f32> {
    let (first, second) = (cards[a.node].rect, cards[b.node].rect);
    let (above, below) = if first.top() < second.top() {
        (first, second)
    } else {
        (second, first)
    };
    (below.top() - above.bottom() > 12.0 * z).then(|| (below.top() + above.bottom()) * 0.5)
}

fn insertion_target(
    graph: &Graph,
    cards: &[Card],
    i: usize,
    z: f32,
    pos: Pos2,
) -> Option<(Socket, Socket)> {
    let node = &graph.nodes[i];
    if (node.inputs.len() != 1 && node.operation.kind != "uv_mapping")
        || node.outputs.len() != 1
        || graph.wires.iter().any(|(a, b)| a.node == i || b.node == i)
    {
        return None;
    }
    let mid = Socket { node: i, row: 0 };
    let mut best = None;
    let mut distance = (13.0 * z).clamp(8.0, 20.0);
    for &(a, b) in &graph.wires {
        if !graph.compatible(a, mid) || !graph.compatible(mid, b) {
            continue;
        }
        let from = cards[a.node].socket(a.row, true, z);
        let to = cards[b.node].socket(b.row, false, z);
        wire_path(from, to, z, wire_gap(cards, a, b, z), |points| {
            let curve = egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                Color32::TRANSPARENT,
                Stroke::NONE,
            );
            let mut start = points[0];
            for step in 1..=32 {
                let end = curve.sample(step as f32 / 32.0);
                let axis = end - start;
                for pointer in [pos, cards[i].rect.center()] {
                    let t = ((pointer - start).dot(axis) / axis.length_sq().max(0.0001))
                        .clamp(0.0, 1.0);
                    let d = pointer.distance(start + axis * t);
                    if d < distance {
                        distance = d;
                        best = Some((a, b));
                    }
                }
                start = end;
            }
        });
    }
    best
}

fn hit(graph: &Graph, monitor: &monitor::Monitor, cards: &[Card], z: f32, pos: Pos2) -> Hit {
    let radius = (ROW * z * 0.5).clamp(5.0, 10.0);
    for (i, &card) in cards.iter().enumerate().rev() {
        let rect = card.rect;
        if !rect.expand(radius).contains(pos) {
            continue;
        }
        if graph.editable() {
            let node = &graph.nodes[i];
            for (output, ports) in [(false, &node.inputs), (true, &node.outputs)] {
                for row in 0..ports.len() {
                    if card.socket(row, output, z).distance(pos) <= radius {
                        return Hit::Port(Socket { node: i, row }, output);
                    }
                }
            }
        }
        if rect.contains(pos) {
            if z >= 0.44 && card.toggle(z).contains(pos) {
                return Hit::Fold(i);
            }
            if card.folded {
                return Hit::Node(i);
            }
            if graph.nodes[i].operation.kind == "color_output"
                && let Some(g) = graph
                    .plan
                    .filter(|p| !p.general && monitor.editable_handles(*p))
                    .and_then(|p| p.gradient)
                && let Some(index) = gradient::handle_at(monitor.gradient_area(rect, z), z, g, pos)
            {
                return Hit::Handle(i, index);
            }
            if card.input_offset > 0
                && z >= 0.9
                && (0..graph.nodes[i].inputs.len())
                    .any(|row| wgsl::inline_rect(card, row, z).contains(pos))
            {
                return Hit::Control(i);
            }
            if graph.nodes[i].operation.kind == "gradient"
                && graph.plan.is_some_and(|p| p.gradient.is_some())
                && gradient::controls_at(rect, z, pos)
            {
                return Hit::Control(i);
            }
            return Hit::Node(i);
        }
    }
    Hit::Background
}

// Exclude the upstream chain when starting at an output, and the downstream
// chain when starting at an input. A new edge to either would form a cycle.
fn wire_targets(graph: &Graph, start: Socket, output: bool) -> Vec<Socket> {
    let mut blocked = vec![false; graph.nodes.len()];
    let mut stack = vec![start.node];
    while let Some(node) = stack.pop() {
        if std::mem::replace(&mut blocked[node], true) {
            continue;
        }
        for &(a, b) in &graph.wires {
            let (from, to) = if output { (b, a) } else { (a, b) };
            if from.node == node {
                stack.push(to.node);
            }
        }
    }

    let mut targets = Vec::new();
    for (node, n) in graph.nodes.iter().enumerate() {
        if blocked[node] {
            continue;
        }
        let ports = if output { &n.inputs } else { &n.outputs };
        for row in 0..ports.len() {
            let s = Socket { node, row };
            let (from, to) = if output { (start, s) } else { (s, start) };
            if graph.compatible(from, to) {
                targets.push(s);
            }
        }
    }
    targets
}

impl GraphPanel {
    pub(super) fn canvas(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        if !area.is_positive() || self.graph.nodes.is_empty() {
            if self.graph.nodes.is_empty() {
                ui.label(tr("No nodes"));
            }
            return;
        }
        let canvas = ui.allocate_rect(area, Sense::click_and_drag());
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, color::FIELD_HOVER);
        // Keep fitting while a dock is resized until the user takes control.
        let mut view = self
            .view
            .unwrap_or_else(|| View::fit(&self.graph, area, &self.folded));
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if canvas.contains_pointer()
            && self.drag.is_none()
            && let Some(pos) = pointer
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0.0 {
                view.zoom(pos - area.center(), (delta * 0.003).exp());
                self.view = Some(view);
            }
        }
        let z = view.scale;
        let origin = area.center() + view.offset;
        let expanded = has_gradient(&self.graph);
        let mut cards: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|node| {
                let folded = self.folded.contains(&node.id);
                let r = bounds(node, expanded, folded);
                Card {
                    rect: Rect::from_min_size(origin + r.min.to_vec2() * z, r.size() * z),
                    folded,
                    input_offset: input_offset(&node.operation.kind, node.outputs.len()),
                }
            })
            .collect();
        let mut hovered = pointer
            .filter(|&pos| area.contains(pos) && canvas.contains_pointer())
            .map_or(Hit::Background, |p| {
                hit(&self.graph, &self.monitor, &cards, z, p)
            });
        let extend = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);
        if canvas.clicked() {
            match hovered {
                Hit::Node(i)
                | Hit::Control(i)
                | Hit::Handle(i, _)
                | Hit::Port(Socket { node: i, .. }, _) => self.choose(i, extend),
                Hit::Fold(i) => {
                    let id = &self.graph.nodes[i].id;
                    if !self.folded.remove(id) {
                        self.folded.insert(id.clone());
                    }
                    self.view = Some(view);
                    ui.ctx().request_repaint();
                }
                Hit::Background if !extend => self.selected.clear(),
                Hit::Background => {}
            }
        }
        if let Hit::Node(i) = hovered
            && self.graph.editable()
            && (matches!(
                self.graph.nodes[i].operation.kind.as_str(),
                "wgsl" | "uv_mapping"
            ) || self.graph.nodes[i]
                .operation
                .typed
                .as_ref()
                .and_then(image_graph::Operation::constant)
                .is_some())
            && bae_ui::clicks::double_clicked(&canvas)
        {
            self.choose(i, false);
            self.inspector = true;
        }
        if let Hit::Fold(i) = hovered {
            canvas
                .clone()
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr(if cards[i].folded {
                    "Expand node"
                } else {
                    "Collapse node"
                }));
        }
        if canvas.secondary_clicked()
            && self.graph.editable()
            && hovered == Hit::Background
            && let Some(pos) = pointer.filter(|p| area.contains(*p))
        {
            self.start_menu(&canvas, pos, view, None);
        }
        if let Hit::Handle(_, index) = hovered {
            canvas
                .clone()
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(tr(if index == 0 { "Start UV" } else { "End UV" }));
        }
        if let Hit::Node(i) = hovered
            && !extend
            && self.graph.nodes[i].operation.kind == "gradient"
            && self.graph.plan.is_some()
        {
            let detail = pointer.is_some_and(|p| {
                let top = DETAIL_TOP + if z < gradient::MIN_ZOOM { 1.0 } else { 83.0 };
                p.y > cards[i].rect.top() + top * z
            });
            if detail {
                canvas
                    .clone()
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if bae_ui::clicks::double_clicked(&canvas) || (detail && canvas.clicked()) {
                self.inspector = true;
            }
        }
        if canvas.secondary_clicked()
            && let Hit::Port(s, false) = hovered
            && self.graph.wires.iter().any(|&(_, b)| b == s)
        {
            self.edit(self.graph.disconnect(s));
            ui.ctx().request_repaint();
        }
        if canvas.secondary_clicked()
            && let Hit::Port(s, true) = hovered
        {
            let node = &self.graph.nodes[s.node];
            self.monitor
                .pin(&node.id, &node.outputs[s.row], self.inspector);
            self.inspector = true;
            ui.ctx().request_repaint();
        }
        if canvas.drag_started_by(Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
            && let target = hit(&self.graph, &self.monitor, &cards, z, start)
            && !matches!(target, Hit::Control(_) | Hit::Fold(_))
        {
            self.drag = Some(match target {
                Hit::Handle(i, index) => {
                    self.choose(i, false);
                    Drag::Handle(i, index, start)
                }
                Hit::Node(i) if self.graph.editable() => {
                    self.view = Some(view);
                    if !self.selected.contains(&i) {
                        self.choose(i, extend);
                    }
                    Drag::Move(i, start)
                }
                Hit::Port(s, output) => Drag::Wire(s, output),
                Hit::Background if self.graph.editable() && (extend || self.box_select) => {
                    Drag::Marquee(start, extend)
                }
                _ => Drag::Pan,
            });
        }
        let released = canvas.drag_stopped_by(Primary);
        if ui.input(|i| i.key_pressed(egui::Key::Escape) || !i.focused)
            || (!released && !canvas.dragged_by(Primary))
        {
            self.drag = None;
        }
        let mut preview_override = None;
        let mut marquee = None;
        let mut preview_selection = None;
        let mut splice = None;
        let mut commit_splice = None;
        let mut targets = Vec::new();
        if let (Some(drag), Some(pos)) = (self.drag, pointer) {
            match drag {
                Drag::Handle(i, index, start) => {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if let Some(before) = self.graph.plan.and_then(|p| p.gradient) {
                        let mut next = before;
                        let point = if index == 0 {
                            &mut next.start
                        } else {
                            &mut next.end
                        };
                        let delta =
                            (pos - start) / self.monitor.gradient_area(cards[i].rect, z).size();
                        *point = (Vec2::from(*point) + delta)
                            .clamp(Vec2::ZERO, Vec2::splat(1.0))
                            .into();
                        if released {
                            self.set_gradient(ui, before, next);
                        } else {
                            preview_override = Some(next);
                        }
                    }
                }
                Drag::Marquee(start, add) => {
                    let selection = Rect::from_two_pos(start, pos).intersect(area);
                    let mut next = if add {
                        self.selected.clone()
                    } else {
                        Vec::new()
                    };
                    for (i, card) in cards.iter().enumerate() {
                        if selection.intersects(card.rect) && !next.contains(&i) {
                            next.push(i);
                        }
                    }
                    if released {
                        self.selected = next;
                    } else {
                        marquee = Some(selection);
                        preview_selection = Some(next);
                    }
                }
                Drag::Pan => {
                    let delta = canvas.drag_delta();
                    view.offset += delta;
                    self.view = Some(view);
                    for card in &mut cards {
                        card.rect = card.rect.translate(delta);
                    }
                }
                Drag::Move(i, start) => {
                    let delta = pos - start;
                    for &j in &self.selected {
                        cards[j].rect = cards[j].rect.translate(delta);
                    }
                    if self.selected.len() == 1 && area.contains(pos) {
                        splice = insertion_target(&self.graph, &cards, i, z, pos);
                    }
                    if released && delta != Vec2::ZERO {
                        if let Some(edge) = splice {
                            commit_splice = Some((i, edge));
                        } else {
                            self.move_selection(delta / z);
                        }
                    }
                }
                Drag::Wire(s, output) => {
                    targets = wire_targets(&self.graph, s, output);
                    if area.contains(pos)
                        && canvas.contains_pointer()
                        && matches!(hovered, Hit::Background | Hit::Node(_))
                    {
                        let mut distance = (19.0 * z).clamp(11.0, 25.0);
                        let hit_node = if let Hit::Node(i) = hovered {
                            Some(i)
                        } else {
                            None
                        };
                        for &target in &targets {
                            if hit_node.is_some_and(|i| i != target.node) {
                                continue;
                            }
                            let d = cards[target.node]
                                .socket(target.row, !output, z)
                                .distance(pos);
                            if d < distance {
                                distance = d;
                                hovered = Hit::Port(target, !output);
                            }
                        }
                    }
                    if released
                        && let Hit::Port(target, side) = hovered
                        && (s, output) != (target, side)
                    {
                        let (a, b) = if output { (s, target) } else { (target, s) };
                        if output == side {
                            self.error = Some(GraphError::Connection);
                        } else if !self.graph.wires.contains(&(a, b)) {
                            self.edit(self.graph.connect(a, b));
                        }
                    } else if released
                        && hovered == Hit::Background
                        && area.contains(pos)
                        && canvas.contains_pointer()
                    {
                        self.start_menu(&canvas, pos, view, Some((s, output)));
                    }
                }
            }
        }
        if released {
            self.drag = None;
            ui.ctx().request_repaint();
        }
        paint::grid(&painter, area, area.center() + view.offset, z);
        let selected = preview_selection.as_ref().unwrap_or(&self.selected);
        let point = |s: Socket, output| cards[s.node].socket(s.row, output, z);
        for &(a, b) in &self.graph.wires {
            let (start, end) = (point(a, true), point(b, false));
            let active =
                selected.contains(&a.node) || selected.contains(&b.node) || splice == Some((a, b));
            let replacing = matches!(self.drag, Some(Drag::Wire(s, true)) if hovered == Hit::Port(b,false) && targets.contains(&b) && s != a)
                || matches!(self.drag, Some(Drag::Wire(s,false)) if s == b);
            let hue = tint(&self.graph, a, true);
            let gap = wire_gap(&cards, a, b, z);
            wire(
                &painter,
                start,
                end,
                z,
                if replacing {
                    hue.gamma_multiply(0.28)
                } else {
                    hue
                },
                active,
                gap,
            );
        }
        let mut changed = None;
        let mut inline_edit = None;
        let mut publication = self
            .graph
            .plan
            .map(|plan| gradient::Publication { plan, change: None });
        for (i, (node, &card)) in self.graph.nodes.iter().zip(&cards).enumerate() {
            let rect = card.rect;
            if !area.intersects(rect) {
                continue;
            }
            let title = palette::title(node);
            let constant = node
                .operation
                .typed
                .as_ref()
                .and_then(image_graph::Operation::constant)
                .filter(|_| self.graph.editable());
            let hot = hovered == Hit::Node(i);
            let plan = self.graph.plan.or(self.draft.output);
            let gradient = if node.operation.kind == "color_output" {
                plan.filter(|p| !p.general).and_then(|p| p.gradient)
            } else {
                self.graph.plan.and_then(|p| p.gradient)
            };
            if hot && self.drag.is_none() {
                if constant.is_some() {
                    canvas
                        .clone()
                        .on_hover_text(tr("Double-click to edit value"));
                } else if node.operation.kind == "uv_mapping" && self.graph.editable() {
                    canvas
                        .clone()
                        .on_hover_text(tr("Double-click to edit UV mapping"));
                } else if gradient.is_some() && node.operation.kind == "gradient" {
                    canvas
                        .clone()
                        .on_hover_text(tr("Double-click to edit gradient"));
                } else if gradient.is_some() && node.operation.kind == "color_output" {
                    canvas
                        .clone()
                        .on_hover_text(tr("Gradient preview in UV space"));
                } else {
                    canvas
                        .clone()
                        .on_hover_text(format!("{title} · {}", node.id));
                }
            }
            paint::card(
                &painter,
                node,
                card,
                z,
                &title,
                selected.contains(&i),
                hot || hovered == Hit::Control(i) || hovered == Hit::Fold(i),
            );
            if let Some((v, ty)) = constant
                && !card.folded
                && z >= 0.55
            {
                let loc = card.socket(0, false, z) + vec2(13. * z, 0.);
                if ty == PortType::Color {
                    let [r, g, b, a] = v.map(|c| (c * 255.).round() as u8);
                    painter.rect_filled(
                        Rect::from_center_size(loc + vec2(28. * z, 0.), vec2(56., 13.) * z),
                        1.,
                        Color32::from_rgba_unmultiplied(r, g, b, a),
                    );
                } else {
                    let count = match ty {
                        PortType::Float => 1,
                        PortType::Vec2 => 2,
                        _ => 3,
                    };
                    let caption = v[..count]
                        .iter()
                        .map(|x| {
                            format!("{x:.3}")
                                .trim_end_matches('0')
                                .trim_end_matches('.')
                                .to_owned()
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    painter
                        .with_clip_rect(
                            area.intersect(Rect::from_min_max(
                                rect.min,
                                rect.max - vec2(56. * z, 0.),
                            )),
                        )
                        .text(
                            loc,
                            Align2::LEFT_CENTER,
                            caption,
                            paint::body(z),
                            color::ACCENT,
                        );
                }
            }
            match (node.operation.kind.as_str(), gradient) {
                _ if card.folded => {}
                ("gradient", Some(g)) => {
                    let covered = pointer.is_some_and(|pos| {
                        rect.contains(pos) && cards[i + 1..].iter().any(|c| c.rect.contains(pos))
                    });
                    let mut controls = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("gradient", &node.id))
                            .max_rect(rect),
                    );
                    controls.set_clip_rect(painter.clip_rect().intersect(rect));
                    if covered
                        || matches!(
                            self.drag,
                            Some(Drag::Pan | Drag::Marquee(..) | Drag::Move(..) | Drag::Wire(..))
                        )
                    {
                        controls.disable();
                    }
                    let Some(publish) = publication.as_mut() else {
                        continue;
                    };
                    let next = gradient::controls(&mut controls, rect, z, g, publish);
                    if next != g {
                        changed = Some((i, g, next));
                    }
                }
                ("color_output", Some(g)) if !self.monitor.live() || preview_override.is_some() => {
                    let g = preview_override.unwrap_or(g);
                    let area = self.monitor.gradient_area(rect, z);
                    self.preview
                        .paint(&painter, area, g, plan.is_some_and(|p| p.invert));
                    if self.graph.plan.is_some()
                        && z >= gradient::MIN_ZOOM
                        && (hot
                            || self.inspector
                            || matches!(hovered, Hit::Handle(..))
                            || preview_override.is_some())
                    {
                        gradient::handles(&painter, area, z, g);
                    }
                }
                ("gradient", None) if self.draft.cards.contains_key(&i) => {
                    paint::gradient_detail(&painter, rect, z, self.draft.cards[&i], false);
                }
                ("color_output", _) => {
                    let area = gradient::preview_rect(rect, z);
                    if let Some(handle) = self.monitor.output_handle() {
                        let image = self.monitor.fit(area);
                        painter.image(
                            egui::TextureId::User(handle),
                            image,
                            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                            Color32::WHITE,
                        );
                        if let Some(g) = gradient
                            && self
                                .graph
                                .plan
                                .is_some_and(|p| self.monitor.editable_handles(p))
                            && z >= gradient::MIN_ZOOM
                            && (hot || self.inspector || matches!(hovered, Hit::Handle(..)))
                        {
                            gradient::handles(&painter, image, z, g);
                        }
                        if self.monitor.output_error {
                            let badge = Rect::from_min_size(
                                area.left_bottom() - vec2(0., 20. * z),
                                vec2(area.width(), 20. * z),
                            );
                            painter.rect_filled(badge, 0., Color32::from_black_alpha(200));
                            painter.text(
                                badge.center(),
                                Align2::CENTER_CENTER,
                                tr("Last valid frame"),
                                paint::body(z),
                                paint::WARNING,
                            );
                        }
                    } else if self.monitor.output_error || !self.graph.editable() {
                        paint::disconnected(&painter, rect, z);
                    } else if plan.is_some() {
                        painter.text(
                            area.center(),
                            Align2::CENTER_CENTER,
                            tr("Compiling preview…"),
                            paint::body(z),
                            color::TITLE_TEXT,
                        );
                    } else {
                        paint::disconnected(&painter, rect, z);
                    }
                }
                ("gradient", None) if expanded => {
                    paint::disconnected(&painter, rect, z);
                }
                _ => {}
            }
            for (output, ports) in [(false, &node.inputs), (true, &node.outputs)] {
                for (row, port) in ports.iter().enumerate() {
                    let pos = card.socket(row, output, z);
                    let s = Socket { node: i, row };
                    let hot = hovered == Hit::Port(s, output);
                    let radius = (3.7 * z).clamp(2.6, 6.0) + if hot { 1.6 } else { 0.0 };
                    let pinned = output && self.inspector && self.monitor.pinned(&node.id, port);
                    if pinned {
                        painter.circle_stroke(
                            pos,
                            radius + 3.,
                            Stroke::new(1.4, color::ACCENT_HOVER),
                        );
                    }
                    let connected = !self.graph.editable()
                        || self
                            .graph
                            .wires
                            .iter()
                            .any(|&(a, b)| if output { a == s } else { b == s });
                    if !output
                        && card.input_offset > 0
                        && !card.folded
                        && !connected
                        && z >= 0.9
                        && self.graph.editable()
                    {
                        let field = wgsl::inline_rect(card, row, z);
                        let covered = pointer.is_some_and(|pos| {
                            field.contains(pos)
                                && cards[i + 1..].iter().any(|c| c.rect.contains(pos))
                        });
                        if let Some(value) = wgsl::inline(
                            ui,
                            field,
                            node,
                            row,
                            self.wgsl.as_ref(),
                            covered || self.drag.is_some(),
                        ) {
                            inline_edit = Some((i, row, value));
                        }
                    }
                    let mut tint = tint(&self.graph, s, output);
                    if let Some(Drag::Wire(start, side)) = self.drag {
                        if side != output && targets.contains(&s) {
                            painter.circle_stroke(pos, radius + 3.3, Stroke::new(1.4, tint));
                        } else if (start, side) != (s, output) {
                            tint = if hot {
                                Color32::from_rgb(248, 107, 101)
                            } else {
                                tint.gamma_multiply(0.30)
                            };
                        }
                    }
                    if hot {
                        painter.circle_filled(pos, radius + 4.0, tint.gamma_multiply(0.3));
                    }
                    painter.circle_filled(pos, radius + 1.0, color::FIELD);
                    let ty = self.graph.port_type(s, output);
                    let fill = if connected || hot { tint } else { color::FIELD };
                    let edge = Stroke::new(if connected { 0. } else { 1.4 }, tint);
                    if ty == Some(PortType::Image) {
                        painter.rect(
                            Rect::from_center_size(pos, Vec2::splat(radius * 2.)),
                            1.,
                            fill,
                            edge,
                            StrokeKind::Middle,
                        );
                    } else {
                        painter.circle(pos, radius, fill, edge);
                    }
                    let port_label = if node.operation.kind == "wgsl" {
                        port.as_str()
                    } else if port == "coordinate" && palette::pixel_sample(node) {
                        tr("Pixel XY")
                    } else {
                        label(port)
                    };
                    if hot && self.drag.is_none() {
                        canvas.clone().on_hover_text(format!(
                            "{} · {}\n{}",
                            port_label,
                            tr(if pinned {
                                "Right-click to return to final output"
                            } else if output {
                                "Right-click to preview this output"
                            } else {
                                "Drag between matching ports. Right-click an input to disconnect."
                            }),
                            tr("Drop on empty space to add a connected node.")
                        ));
                    }
                    if card.folded || z < 0.40 {
                        continue;
                    }
                    let (align, sign) = if output {
                        (Align2::RIGHT_CENTER, -1.0)
                    } else {
                        (Align2::LEFT_CENTER, 1.0)
                    };
                    let font = paint::body(z);
                    // A lone output can use the whole row. Only reserve half of
                    // it if an input or inline editor occupies the other side.
                    let input_rows = card.input_offset..card.input_offset + node.inputs.len();
                    let label_rect = if output && !input_rows.contains(&row) {
                        rect
                    } else {
                        Rect::from_two_pos(
                            pos2(pos.x, rect.top()),
                            pos2(rect.center().x, rect.bottom()),
                        )
                    };
                    let mut inset = (13. * z).max(6.5);
                    if z >= 0.8
                        && let Some(ty) = ty
                    {
                        paint::type_mark(&painter, ty, pos + vec2(sign * 15. * z, 0.), z, tint);
                        inset = 25. * z;
                    }
                    painter.with_clip_rect(label_rect.intersect(area)).text(
                        pos + vec2(sign * inset, 0.0),
                        align,
                        if z < 0.7 && port == "coordinate" {
                            if palette::pixel_sample(node) {
                                "XY"
                            } else {
                                "UV"
                            }
                        } else {
                            port_label
                        },
                        font,
                        color::TEXT,
                    );
                }
            }
        }
        let loose = match (self.drag, pointer) {
            (Some(Drag::Wire(s, output)), Some(pos)) => Some((s, output, pos)),
            _ => self.pending_wire(),
        };
        if let Some((s, output, pointer)) = loose {
            let fixed = point(s, output);
            let mut target = pointer;
            let mut hue = tint(&self.graph, s, output);
            if self.drag.is_some()
                && let Hit::Port(other, side) = hovered
            {
                target = point(other, side);
                if output == side || !targets.contains(&other) {
                    hue = Color32::from_rgb(248, 107, 101);
                }
            }
            let (a, b) = if output {
                (fixed, target)
            } else {
                (target, fixed)
            };
            wire(&painter, a, b, z, hue, true, None);
            if self.drag.is_some() && hovered == Hit::Background && area.contains(pointer) {
                painter.circle(pointer, 8.0, color::PANEL, Stroke::new(1.4, hue));
                for v in [vec2(3.8, 0.0), vec2(0.0, 3.8)] {
                    painter.line_segment([pointer - v, pointer + v], Stroke::new(1.4, hue));
                }
            }
        }
        if let Some(r) = marquee {
            painter.rect(
                r,
                2.0,
                color::ACCENT_HOVER.gamma_multiply(0.12),
                Stroke::new(1.0, color::ACCENT),
                StrokeKind::Inside,
            );
        }
        if let Some((a, _)) = splice
            && let Some(Drag::Move(i, _)) = self.drag
        {
            let hue = tint(&self.graph, a, true);
            let r = cards[i].rect;
            painter.rect_stroke(
                r.expand(2.0),
                3.0,
                Stroke::new(1.0, hue),
                StrokeKind::Outside,
            );
            for output in [false, true] {
                painter.circle_filled(
                    cards[i].socket(0, output, z),
                    (3.7 * z).clamp(2.6, 6.0),
                    hue,
                );
            }
            let text = painter.layout_no_wrap(
                tr("Insert into wire").to_owned(),
                theme::body(),
                color::TEXT_STRONG,
            );
            let pos = if r.top() - area.top() > 36.0 {
                r.center_top() - vec2(0.0, 22.0)
            } else {
                r.center_bottom() + vec2(0.0, 22.0)
            };
            let badge = Rect::from_center_size(pos, text.size() + vec2(20.0, 10.0));
            painter.rect_filled(badge, 3.0, color::FIELD);
            painter.galley(badge.min + vec2(10.0, 5.0), text, color::TEXT_STRONG);
        } else if selected.len() > 1 {
            let caption = format!("{}  {}", tr("Selected nodes"), selected.len());
            let text = painter.layout_no_wrap(caption, theme::body(), color::TEXT_STRONG);
            let badge = Rect::from_min_size(
                area.left_top() + vec2(10.0, 10.0),
                text.size() + vec2(18.0, 8.0),
            );
            painter.rect_filled(badge, 3.0, color::FIELD);
            painter.galley(badge.min + vec2(9.0, 4.0), text, color::TEXT_STRONG);
        }
        // Finish painting the old layout before changing both topology and bounds.
        if let Some((i, edge)) = commit_splice {
            self.splice(i, edge);
        }
        if let Some((i, row, value)) = inline_edit {
            self.inline_value(i, row, value);
            ui.ctx().request_repaint();
        }
        self.canvas_menu(&canvas);
        if let Some((control, on)) = publication.and_then(|p| p.change) {
            self.edit(self.graph.publish(control, on));
            self.inspector = true;
            ui.ctx().request_repaint();
        }
        if let Some((i, before, next)) = changed {
            self.choose(i, false);
            self.set_gradient(ui, before, next);
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.editing_gradient = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput};

    struct Canvas {
        panel: GraphPanel,
        ctx: egui::Context,
    }

    impl Canvas {
        fn fixed(source: &[u8]) -> Self {
            let mut canvas = Self {
                panel: GraphPanel::new(Graph::parse(source).unwrap()),
                ctx: bae_ui::testing::ctx_with_fonts(),
            };
            canvas.panel.view = Some(View {
                scale: 1.0,
                offset: vec2(-400.0, -150.0),
            });
            canvas.frame(vec![]);
            canvas
        }

        fn key(&mut self, key: egui::Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                }]);
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0))),
                events,
                ..Default::default()
            };
            let mut frame = self.ctx.run_ui(input, |ui| self.panel.canvas(ui));
            frame.textures_delta.clear();
        }

        fn gesture(&mut self, button: PointerButton, from: Pos2, to: Pos2) {
            let event = |pos, pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![event(from, true)]);
            self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![event(to, false)]);
        }
    }

    #[test]
    fn right_clicking_an_output_toggles_the_preview_without_editing_wires() {
        let mut c = Canvas::fixed(EXAMPLE);
        let socket = pos2(100. + WIDTH, 100. + HEADER + ROW * 0.5);
        let source = c.panel.graph.source.clone();
        c.gesture(PointerButton::Secondary, socket, socket);
        assert!(c.panel.inspector);
        assert!(c.panel.monitor.pinned("uv", "value"));
        c.gesture(PointerButton::Secondary, socket, socket);
        assert!(!c.panel.monitor.pinned("uv", "value"));
        assert_eq!(source, c.panel.graph.source);
        assert!(c.panel.undo.is_empty());
    }

    #[test]
    fn publish_color_from_context_menu_and_undo() {
        let mut c = Canvas::fixed(EXAMPLE);
        let swatch = pos2(419.0, 100.0 + DETAIL_TOP + 42.0);
        c.gesture(PointerButton::Secondary, swatch, swatch);
        c.frame(vec![]);
        let publish = swatch + vec2(40.0, 13.0);
        c.gesture(Primary, publish, publish);
        assert!(c.panel.graph.plan.unwrap().published(Control::ColorA));
        assert!(c.panel.inspector);
        assert_eq!(c.panel.undo.len(), 1);
        c.panel.history(false);
        assert!(!c.panel.graph.plan.unwrap().published(Control::ColorA));
        c.panel.history(true);
        let mut g = c.panel.graph.plan.unwrap().gradient.unwrap();
        g.a = [0.12, 0.32, 0.48, 1.0];
        let source = with_gradient(&c.panel.graph.source, g).unwrap();
        let plan = image_graph::compile(source.as_bytes()).unwrap();
        assert!(plan.published(Control::ColorA));
        assert_eq!(plan.gradient, Some(g));
    }

    #[test]
    fn marquee_moves_multiple_cards_in_a_single_undo_step() {
        let mut c = Canvas::fixed(EXAMPLE);
        c.panel.box_select = true;
        c.gesture(Primary, pos2(60.0, 75.0), pos2(600.0, 297.0));
        assert_eq!(c.panel.selected, vec![0, 1]);
        assert!(c.panel.undo.is_empty());
        c.gesture(Primary, pos2(133.0, 116.0), pos2(173.0, 151.0));
        assert_eq!(c.panel.graph.nodes[0].position, [40.0, 35.0]);
        assert_eq!(c.panel.graph.nodes[1].position, [320.0, 35.0]);
        assert_eq!(c.panel.graph.nodes[2].position, [560.0, 0.0]);
        assert_eq!(c.panel.undo.len(), 1);
        c.panel.history(false);
        assert_eq!(c.panel.graph.nodes[0].position, [0.0, 0.0]);
        assert_eq!(c.panel.graph.nodes[1].position, [280.0, 0.0]);
    }

    #[test]
    fn paste_cut_and_delete_keep_the_unique_output() {
        let mut c = Canvas::fixed(EXAMPLE);
        let p = &mut c.panel;
        let original = p.graph.plan;
        for id in ["motion.select_all", "edit.copy", "edit.paste"] {
            assert!(p.graph_action(id));
        }
        assert!(p.graph.plan.is_none());
        assert_eq!(p.draft.output, original);
        assert_eq!(p.draft.cards.len(), 2);
        assert_eq!(p.draft.cards[&1], p.draft.cards[&4]);
        assert_eq!(p.graph.nodes.len(), 5);
        assert_eq!(p.selected, vec![3, 4]);
        assert_eq!(p.undo.len(), 1);
        assert_eq!(p.graph.wires.len(), 3);
        p.graph_action("edit.cut");
        assert!(p.graph.plan.is_some());
        assert!(p.draft.output.is_none());
        assert_eq!(p.undo.len(), 2);
        p.graph_action("edit.undo");
        assert_eq!(p.draft.output, original);
        assert_eq!(p.graph.nodes.len(), 5);
        p.graph_action("edit.redo");
        assert_eq!(p.graph.nodes.len(), 3);
        p.graph_action("motion.select_all");
        p.graph_action("motion.delete");
        assert_eq!(p.graph.nodes.len(), 1);
        assert_eq!(p.graph.nodes[0].operation.kind, "color_output");
        p.graph_action("edit.paste");
        assert_eq!(p.graph.nodes.len(), 3);
        assert_eq!(p.graph.wires.len(), 1);
    }

    #[test]
    fn arrange_is_stable_and_allows_expanding_every_card() {
        let mut c = Canvas::fixed(image_graph::INVERT);
        let p = &mut c.panel;
        p.folded.insert("sample".into());
        p.graph_action("motion.select_all");
        p.graph_action("motion.duplicate");
        p.edit(p.graph.add_node("gradient", [0.0, 0.0]));
        let before = p.graph.source.clone();
        p.arrange();
        let count = p.undo.len();
        let rects: Vec<_> = p
            .graph
            .nodes
            .iter()
            .map(|n| bounds(n, true, false))
            .collect();
        for (i, rect) in rects.iter().enumerate() {
            assert!(rects[i + 1..].iter().all(|other| !rect.intersects(*other)));
        }
        for (a, b) in &p.graph.wires {
            assert!(rects[a.node].right() < rects[b.node].left());
        }
        p.arrange();
        assert_eq!(count, p.undo.len());
        p.history(false);
        assert_eq!(p.graph.source, before);
    }

    #[test]
    fn drop_uv_mapping_on_a_wire_uses_defaults_and_undo_restores_the_draft() {
        let mut c = Canvas::fixed(EXAMPLE);
        c.panel.graph = c.panel.graph.add_node("uv_mapping", [280., 230.]).unwrap();
        let before = c.panel.graph.source.clone();
        c.frame(vec![]);
        c.gesture(
            Primary,
            pos2(445., 347.),
            pos2(332., 100. + HEADER + ROW * 0.5),
        );
        assert_eq!(c.panel.undo.len(), 1);
        assert_eq!(c.panel.graph.wires.len(), 3);
        let plan = c.panel.graph.plan.unwrap();
        assert!(plan.general && !plan.resamples);
        assert_eq!(
            c.panel.graph.nodes[3].mapping_value("scale"),
            Some(image_graph::Input::Vec2([1., 1.]))
        );
        c.panel.history(false);
        assert_eq!(before, c.panel.graph.source);
    }

    #[test]
    fn drop_invert_on_a_wire_splits_only_color_edges_and_undo_restores_positions() {
        let mut c = Canvas::fixed(EXAMPLE);
        c.panel.graph = c
            .panel
            .graph
            .add_node("color_math", [280.0, 230.0])
            .unwrap();
        c.frame(vec![]);
        let from = pos2(445.0, 347.0);
        let uv = pos2(332.0, 100.0 + HEADER + ROW * 0.5);
        c.gesture(Primary, from, uv);
        assert_eq!(c.panel.graph.wires.len(), 2);
        assert!(c.panel.graph.plan.is_none());
        c.panel.history(false);
        let before = c.panel.graph.source.clone();
        c.frame(vec![]);
        c.gesture(Primary, from, pos2(612.0, 100.0 + HEADER + ROW * 0.5));
        assert_eq!(c.panel.undo.len(), 1);
        assert!(c.panel.graph.plan.unwrap().invert);
        assert_eq!(c.panel.graph.wires.len(), 3);
        let positions = &c.panel.graph.nodes;
        assert!(positions[3].position[0] >= positions[1].position[0] + WIDTH);
        assert!(positions[2].position[0] >= positions[3].position[0] + WIDTH);
        c.panel.history(false);
        assert_eq!(before, c.panel.graph.source);
        c.panel.history(true);
        assert!(c.panel.graph.plan.unwrap().invert);
    }

    #[test]
    fn folded_multi_input_node_keeps_both_targets_and_does_not_edit_the_graph() {
        let mut c = Canvas::fixed(image_graph::INVERT);
        let toggle = pos2(523.0, 100.0 + HEADER * 0.5);
        let source = c.panel.graph.source.clone();
        c.gesture(Primary, toggle, toggle);
        assert!(c.panel.folded.contains("sample"));
        assert_eq!(source, c.panel.graph.source);
        assert!(c.panel.undo.is_empty());
        for (row, from_y) in [
            (0, 100.0 + HEADER + ROW * 0.5),
            (1, 275.0 + HEADER + ROW * 0.5),
        ] {
            let input = pos2(360.0, 100.0 + HEADER * 0.5 + row as f32 * FOLDED_ROW);
            c.gesture(PointerButton::Secondary, input, input);
            assert!(c.panel.graph.plan.is_none());
            assert!(
                !c.panel
                    .graph
                    .wires
                    .iter()
                    .any(|(_, to)| to.node == 2 && to.row == row)
            );
            // Release just beyond the normal hit radius to exercise snapping.
            c.gesture(Primary, pos2(284.0, from_y), input - vec2(15.0, 0.0));
            assert!(c.panel.graph.plan.is_some());
        }
        c.gesture(Primary, toggle, toggle);
        assert!(c.panel.folded.is_empty());
        assert_eq!(c.panel.undo.len(), 4);
    }

    #[test]
    fn loose_wire_offers_compatible_nodes_and_commits_one_undo() {
        let mut c = Canvas::fixed(EXAMPLE);
        let start = pos2(284.0, 100.0 + HEADER + ROW * 0.5);
        let end = pos2(390.0, 385.0);
        c.gesture(Primary, start, end);
        assert!(c.panel.pending_wire().is_some());
        c.frame(vec![]);
        c.key(egui::Key::Escape);
        assert!(c.panel.pending_wire().is_none());
        assert!(c.panel.undo.is_empty());
        c.gesture(Primary, start, end);
        c.frame(vec![]);
        c.key(egui::Key::Enter);
        assert_eq!(c.panel.graph.nodes.len(), 4);
        assert_eq!(c.panel.graph.nodes[3].operation.kind, "sample_image");
        assert!(
            c.panel
                .graph
                .wires
                .contains(&(Socket { node: 0, row: 0 }, Socket { node: 3, row: 1 }))
        );
        assert_eq!(c.panel.undo.len(), 1);
        c.panel.history(false);
        assert_eq!(c.panel.graph.nodes.len(), 3);
        assert!(c.panel.graph.plan.is_some());
    }

    #[test]
    fn reverse_wire_replaces_only_after_confirmation() {
        let mut c = Canvas::fixed(EXAMPLE);
        let source = c.panel.graph.source.clone();
        c.gesture(
            Primary,
            pos2(660.0, 100.0 + HEADER + ROW * 0.5),
            pos2(760.0, 390.0),
        );
        c.frame(vec![]);
        assert_eq!(c.panel.graph.source, source);
        c.key(egui::Key::ArrowUp);
        c.key(egui::Key::Enter);
        assert_eq!(c.panel.graph.nodes[3].operation.kind, "color_math");
        assert_eq!(c.panel.graph.wires.len(), 2);
        assert!(
            c.panel
                .graph
                .wires
                .contains(&(Socket { node: 3, row: 0 }, Socket { node: 2, row: 0 }))
        );
        c.panel.history(false);
        assert_eq!(c.panel.graph.source, source);
    }

    #[test]
    fn canvas_search_filters_and_adds_at_pointer() {
        let mut c = Canvas::fixed(EXAMPLE);
        let point = pos2(150.0, 305.0);
        c.gesture(PointerButton::Secondary, point, point);
        c.frame(vec![]);
        c.frame(vec![Event::Text("INVERT".into())]);
        c.key(egui::Key::Enter);
        assert_eq!(c.panel.graph.nodes.len(), 4);
        assert_eq!(c.panel.graph.nodes[3].operation.kind, "color_math");
        assert_eq!(c.panel.graph.nodes[3].position, [50.0, 205.0]);
        assert_eq!(c.panel.graph.wires.len(), 2);
    }

    #[test]
    fn wire_preview_excludes_cycles_in_both_directions() {
        let graph = Graph::parse(EXAMPLE).unwrap().toggle_invert().unwrap();
        let graph = graph.add_node("color_math", [800.0, 0.0]).unwrap();
        let port = |node| Socket { node, row: 0 };
        let graph = graph.connect(port(3), port(4)).unwrap();
        assert!(!wire_targets(&graph, port(4), true).contains(&port(3)));
        assert!(!wire_targets(&graph, port(3), false).contains(&port(4)));
        assert!(wire_targets(&graph, port(4), true).contains(&port(2)));
    }

    #[test]
    fn gradient_strip_opens_properties_without_moving_the_node() {
        let mut c = Canvas {
            panel: GraphPanel::new(Graph::parse(EXAMPLE).unwrap()),
            ctx: bae_ui::testing::ctx_with_fonts(),
        };
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0));
        let view = View::fit(&c.panel.graph, screen, &c.panel.folded);
        let rect = bounds(&c.panel.graph.nodes[1], true, false);
        let point = screen.center()
            + view.offset
            + (rect.center_bottom().to_vec2() - vec2(0.0, 16.0)) * view.scale;
        c.frame(vec![]);
        c.gesture(Primary, point, point);
        assert!(c.panel.inspector);
        assert!(c.panel.undo.is_empty());
        assert_eq!(c.panel.selected, vec![1]);
        let draft = c
            .panel
            .graph
            .disconnect(Socket { node: 1, row: 0 })
            .unwrap();
        let after = View::fit(&draft, screen, &c.panel.folded);
        assert_eq!(after.offset, view.offset);
        assert_eq!(after.scale, view.scale);
    }

    #[test]
    fn inline_gradient_edits_do_not_drag_the_card_and_scrub_as_one_step() {
        let mut c = Canvas {
            panel: GraphPanel::new(Graph::parse(EXAMPLE).unwrap()),
            ctx: bae_ui::testing::ctx_with_fonts(),
        };
        c.panel.view = Some(View {
            scale: 1.0,
            offset: vec2(-400.0, -150.0),
        });
        let gradient = |c: &Canvas| c.panel.graph.plan.unwrap().gradient.unwrap();
        let initial = gradient(&c);
        c.frame(vec![]);
        let radial = pos2(472.0, 100.0 + DETAIL_TOP + 14.0);
        c.gesture(Primary, radial, radial);
        assert_eq!(gradient(&c).mode, Mode::Radial);
        let swap = pos2(472.0, 100.0 + DETAIL_TOP + 42.0);
        c.gesture(Primary, swap, swap);
        assert_eq!(gradient(&c).a, initial.b);
        assert_eq!(gradient(&c).b, initial.a);
        let before = gradient(&c);
        c.gesture(
            Primary,
            pos2(450.0, 100.0 + DETAIL_TOP + 70.0),
            pos2(500.0, 100.0 + DETAIL_TOP + 70.0),
        );
        let after = gradient(&c);
        assert!((after.falloff - 2.0).abs() < 1.0e-5);
        assert_eq!(c.panel.undo.len(), 3);
        assert_eq!(c.panel.graph.nodes[1].position, [280.0, 0.0]);
        assert_eq!(c.panel.view.unwrap().offset, vec2(-400.0, -150.0));
        assert!(!c.panel.inspector);
        c.panel.history(false);
        assert_eq!(gradient(&c), before);
        c.panel.history(true);
        assert_eq!(gradient(&c), after);
    }

    #[test]
    fn dragging_preview_endpoints_changes_uv_and_respects_undo() {
        let mut c = Canvas {
            panel: GraphPanel::new(Graph::parse(EXAMPLE).unwrap()),
            ctx: bae_ui::testing::ctx_with_fonts(),
        };
        c.panel.view = Some(View {
            scale: 1.0,
            offset: vec2(-400.0, -150.0),
        });
        let gradient = |c: &Canvas| c.panel.graph.plan.unwrap().gradient.unwrap();
        let initial = gradient(&c);
        c.frame(vec![]);
        c.gesture(
            Primary,
            pos2(673.0, 100.0 + DETAIL_TOP + 50.0),
            pos2(752.0, 100.0 + DETAIL_TOP + 50.0),
        );
        assert_eq!(gradient(&c).start, [0.5, 0.5]);
        c.gesture(
            Primary,
            pos2(831.0, 100.0 + DETAIL_TOP + 50.0),
            pos2(900.0, 110.0),
        );
        assert_eq!(gradient(&c).end, [1.0, 0.0]);
        assert_eq!(c.panel.graph.nodes[2].position, [560.0, 0.0]);
        assert_eq!(c.panel.undo.len(), 2);
        c.panel.history(false);
        assert_eq!(gradient(&c).end, initial.end);
        c.panel.history(false);
        assert_eq!(gradient(&c), initial);
    }

    #[test]
    fn pointer_drag_disconnect_reconnect_and_undo() {
        let mut c = Canvas {
            panel: GraphPanel::new(Graph::parse(EXAMPLE).unwrap()),
            ctx: bae_ui::testing::ctx_with_fonts(),
        };
        c.panel.view = Some(View {
            scale: 1.0,
            offset: vec2(-400.0, -150.0),
        });
        c.frame(vec![]);
        let uv = pos2(100.0 + WIDTH, 100.0 + HEADER + ROW * 0.5);
        let coordinate = pos2(380.0, uv.y);
        let output = pos2(660.0, uv.y);
        let plan = c.panel.graph.plan;
        c.gesture(PointerButton::Secondary, coordinate, coordinate);
        assert!(c.panel.graph.plan.is_none());
        assert_eq!(c.panel.graph.wires.len(), 1);
        c.gesture(Primary, uv, output);
        assert_eq!(c.panel.error, Some(GraphError::Connection));
        assert_eq!(c.panel.undo.len(), 1);
        c.gesture(Primary, coordinate, uv);
        assert_eq!(c.panel.graph.plan, plan);
        c.gesture(Primary, pos2(150.0, 115.0), pos2(230.0, 235.0));
        assert_eq!(c.panel.graph.nodes[0].position, [80.0, 120.0]);
        assert_eq!(c.panel.undo.len(), 3);
        c.panel.history(false);
        assert_eq!(c.panel.graph.nodes[0].position, [0.0, 0.0]);
        c.panel.history(false);
        assert!(c.panel.graph.plan.is_none());
        c.panel.history(true);
        assert_eq!(c.panel.graph.plan, plan);
        c.gesture(PointerButton::Secondary, coordinate, coordinate);
        c.gesture(Primary, uv, coordinate);
        assert_eq!(c.panel.graph.plan, plan);
        assert!(c.panel.redo.is_empty());
    }
}
