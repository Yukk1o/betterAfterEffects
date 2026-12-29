//! In-node gradient controls and a cached preview of the procedural branch.
use super::*;
use egui::{CursorIcon, Painter, UiBuilder};

/// Disconnected copies can coexist with a complete output branch. Keep
/// read-only thumbnails separate from the plan used to apply the whole graph.
#[derive(Default)]
pub(super) struct Draft {
    pub(super) cards: std::collections::HashMap<usize, Gradient>,
    pub(super) output: Option<image_graph::Plan>,
}

impl Draft {
    pub(super) fn from_graph(graph: &Graph) -> Self {
        let mut draft = Self::default();
        if graph.plan.is_some() || !has_gradient(graph) {
            return draft;
        }
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(&graph.source) else {
            return draft;
        };
        let read = |node: &serde_json::Value| -> Option<Gradient> {
            let d = &node["input_defaults"];
            Some(Gradient {
                mode: serde_json::from_value(node["operation"]["mode"].clone()).ok()?,
                start: serde_json::from_value(d["start"]["value"].clone()).ok()?,
                end: serde_json::from_value(d["end"]["value"].clone()).ok()?,
                a: serde_json::from_value(d["a"]["value"].clone()).ok()?,
                b: serde_json::from_value(d["b"]["value"].clone()).ok()?,
                falloff: serde_json::from_value(d["falloff"]["value"].clone()).ok()?,
            })
        };
        let mut stack = Vec::new();
        for (i, n) in graph.nodes.iter().enumerate() {
            if n.operation.kind == "color_output" {
                stack.push(i);
            } else if n.operation.kind == "gradient"
                && let Some(g) = read(&doc["nodes"][i])
            {
                draft.cards.insert(i, g);
            }
        }
        let mut active = HashSet::new();
        while let Some(i) = stack.pop() {
            if active.insert(i) {
                stack.extend(
                    graph
                        .wires
                        .iter()
                        .filter(|(_, b)| b.node == i)
                        .map(|(a, _)| a.node),
                );
            }
        }
        let detached: Vec<_> = (0..graph.nodes.len())
            .filter(|i| !active.contains(i))
            .collect();
        if !detached.is_empty() {
            draft.output = graph.remove_nodes(&detached).ok().and_then(|g| g.plan);
        }
        draft
    }
}

pub(super) const MODES: [(Mode, &str); 3] = [
    (Mode::Linear, "Linear"),
    (Mode::Radial, "Radial"),
    (Mode::Conic, "Conic"),
];

pub(super) const MIN_ZOOM: f32 = 0.78;

fn row(rect: Rect, z: f32, top: f32, height: f32) -> Rect {
    Rect::from_min_size(
        rect.min + vec2(13.0, DETAIL_TOP + top) * z,
        vec2(WIDTH - 26.0, height) * z,
    )
}

pub(super) fn controls_at(rect: Rect, z: f32, pos: Pos2) -> bool {
    z >= MIN_ZOOM && row(rect, z, 1.0, 81.0).contains(pos)
}

pub(super) struct Publication {
    pub plan: image_graph::Plan,
    pub change: Option<(Control, bool)>,
}

impl Publication {
    pub fn menu(&mut self, response: &egui::Response, control: Control) {
        let on = self.plan.published(control);
        // The left-click color picker already owns egui's default popup id.
        egui::Popup::context_menu(response)
            .id(response.id.with("publish_parameter"))
            .show(|ui| {
                bae_ui::native_menu::scroll_within_window(ui, |ui| {
                    let title = if on {
                        "Unpublish Parameter"
                    } else {
                        "Publish as Effect Parameter"
                    };
                    if ui.selectable_label(false, tr(title)).clicked() {
                        self.change = Some((control, !on));
                        ui.close();
                    }
                });
            });
    }
}

pub(super) fn swatch(ui: &mut Ui, tip: &str, rgba: &mut [f32; 4]) -> egui::Response {
    let mut color = rgba.map(|c| (c * 255.0).round() as u8);
    let response = ui
        .color_edit_button_srgba_unmultiplied(&mut color)
        .on_hover_text(tr(tip));
    if response.changed() {
        *rgba = color.map(|c| f32::from(c) / 255.0);
    }
    response
}

pub(super) fn modes(ui: &Ui, rect: Rect, z: f32, mode: &mut Mode) {
    let p = ui.painter();
    p.rect_filled(rect, 3.0, color::FIELD);
    let w = rect.width() / 3.0;
    for (i, (value, title)) in MODES.into_iter().enumerate() {
        let cell = Rect::from_min_size(rect.min + vec2(i as f32 * w, 0.0), vec2(w, rect.height()));
        let response = ui
            .interact(cell, ui.id().with(i), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            *mode = value;
        }
        let active = *mode == value;
        if active || response.hovered() {
            p.rect_filled(
                cell.shrink(1.5),
                3.0,
                if active {
                    color::ROW_SELECTED
                } else {
                    color::BUTTON_ON
                },
            );
        }
        p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            tr(title),
            paint::body(z),
            if active {
                color::TEXT_STRONG
            } else {
                color::TEXT
            },
        );
    }
}

fn colors(ui: &mut Ui, rect: Rect, z: f32, g: &mut Gradient, publication: &mut Publication) {
    let size = vec2((rect.width() - 30.0 * z) * 0.5, rect.height());
    for (tip, pos, rgba, control) in [
        ("Start color", rect.min, &mut g.a, Control::ColorA),
        (
            "End color",
            rect.right_top() - vec2(size.x, 0.0),
            &mut g.b,
            Control::ColorB,
        ),
    ] {
        let mut button = ui.new_child(
            UiBuilder::new()
                .id_salt(tip)
                .max_rect(Rect::from_min_size(pos, size)),
        );
        button.spacing_mut().interact_size = size;
        let response = swatch(&mut button, tip, rgba);
        publication.menu(&response, control);
        if publication.plan.published(control) {
            ui.painter().hline(
                response.rect.x_range(),
                response.rect.bottom() + 1.0,
                Stroke::new(1.0, color::ACCENT),
            );
        }
    }
    let center = rect.center();
    let swap = Rect::from_center_size(center, vec2(24.0 * z, rect.height()));
    let response = ui
        .interact(swap, ui.id().with("swap"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr("Swap colors"));
    if response.clicked() {
        std::mem::swap(&mut g.a, &mut g.b);
    }
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(swap, 3.0, color::BUTTON_ON);
    }
    for direction in [-1.0, 1.0] {
        let at = |x, y| center + vec2(x, y) * (z * direction);
        p.add(egui::Shape::line(
            vec![at(-6.0, -2.2), at(6.0, -2.2), at(3.0, -5.2)],
            Stroke::new(1.3, color::TEXT),
        ));
    }
}

fn falloff(ui: &Ui, rect: Rect, z: f32, value: &mut f32, publication: &mut Publication) {
    let drag = ui
        .interact(rect, ui.id().with("falloff"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text(tr("Drag to adjust falloff"));
    publication.menu(&drag, Control::Falloff);
    // Relative logarithmic scrubbing keeps the default (1.0) easy to reach.
    if drag.dragged_by(egui::PointerButton::Primary) {
        *value = (*value * (drag.drag_delta().x / (50.0 * z)).exp2()).clamp(0.001, 1000.0);
    }
    let p = ui.painter();
    let active = drag.hovered() || drag.dragged();
    let font = paint::body(z);
    p.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        tr("Falloff"),
        font.clone(),
        color::TEXT,
    );
    let n = if *value < 0.1 {
        format!("{value:.3}")
    } else {
        format!("{value:.2}")
    };
    p.text(
        rect.right_center() - vec2(2.0 * z, 0.0),
        Align2::RIGHT_CENTER,
        n,
        font,
        if active {
            color::ACCENT_HOVER
        } else {
            color::ACCENT
        },
    );
    p.hline(
        rect.right() - 48.0 * z..=rect.right(),
        rect.bottom() - 1.0,
        Stroke::new(
            1.0,
            if active || publication.plan.published(Control::Falloff) {
                color::ACCENT
            } else {
                color::UNDERLINE
            },
        ),
    );
}

pub(super) fn controls(
    ui: &mut Ui,
    rect: Rect,
    z: f32,
    mut g: Gradient,
    publication: &mut Publication,
) -> Gradient {
    if z < MIN_ZOOM {
        paint::gradient_detail(ui.painter(), rect, z, g, true);
    } else {
        modes(ui, row(rect, z, 1.0, 25.0), z, &mut g.mode);
        colors(ui, row(rect, z, 32.0, 21.0), z, &mut g, publication);
        falloff(ui, row(rect, z, 59.0, 22.0), z, &mut g.falloff, publication);
        paint::ramp(ui.painter(), row(rect, z, 87.0, 11.0), g);
    }
    g
}

// Corresponds to graph_factor in image_graph.wgsl, evaluated at texel centers.
fn factor(g: Gradient, uv: Vec2) -> f32 {
    let axis = Vec2::from(g.end) - Vec2::from(g.start);
    let delta = uv - Vec2::from(g.start);
    let span = axis.length_sq();
    if span <= 1.0e-12 {
        return 0.0;
    }
    match g.mode {
        Mode::Linear => delta.dot(axis) / span,
        Mode::Radial => (delta.length_sq() / span).sqrt(),
        Mode::Conic if delta.length_sq() <= 1.0e-12 => 0.0,
        Mode::Conic => ((axis.x * delta.y - axis.y * delta.x).atan2(axis.dot(delta))
            / std::f32::consts::TAU)
            .rem_euclid(1.0),
    }
    .clamp(0.0, 1.0)
}

pub(super) fn preview_rect(rect: Rect, z: f32) -> Rect {
    row(rect, z, 2.0, 96.0)
}

fn endpoints(rect: Rect, g: Gradient) -> [Pos2; 2] {
    [g.start, g.end].map(|uv| rect.min + Vec2::from(uv) * rect.size())
}

pub(super) fn handle_at(rect: Rect, z: f32, g: Gradient, pos: Pos2) -> Option<usize> {
    if z < MIN_ZOOM {
        return None;
    }
    let r = preview_rect(rect, z);
    endpoints(r, g)
        .into_iter()
        .enumerate()
        .filter(|(_, point)| r.contains(*point) && point.distance(pos) < (8.0 * z).clamp(7.0, 12.0))
        .min_by(|(_, a), (_, b)| a.distance_sq(pos).total_cmp(&b.distance_sq(pos)))
        .map(|(index, _)| index)
}

pub(super) fn handles(p: &Painter, rect: Rect, z: f32, g: Gradient) {
    let r = preview_rect(rect, z);
    let line = endpoints(r, g);
    let clipped = p.with_clip_rect(r);
    clipped.line_segment(line, Stroke::new(2.5, Color32::from_black_alpha(128)));
    clipped.line_segment(line, Stroke::new(1.0, Color32::from_white_alpha(215)));
    for (i, point) in line.into_iter().enumerate() {
        if r.contains(point) {
            let size = (4.4 * z).clamp(4.0, 7.0);
            let fill = if i == 0 {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            p.circle_filled(point, size + 1.6, Color32::from_black_alpha(165));
            p.circle(point, size, fill, Stroke::new(1.5, Color32::WHITE));
        }
    }
}

#[derive(Default)]
pub(super) struct Preview(Option<(Gradient, bool, egui::TextureHandle)>);

impl Preview {
    pub(super) fn paint(&mut self, p: &Painter, rect: Rect, z: f32, g: Gradient, invert: bool) {
        let rect = preview_rect(rect, z);
        if !p.clip_rect().intersects(rect) {
            return;
        }
        if !self
            .0
            .as_ref()
            .is_some_and(|(old, inv, _)| (*old, *inv) == (g, invert))
        {
            let mut image = egui::ColorImage::filled([158, 96], Color32::TRANSPARENT);
            for (y, line) in image.pixels.as_chunks_mut::<158>().0.iter_mut().enumerate() {
                for (x, pixel) in line.iter_mut().enumerate() {
                    let uv = vec2((x as f32 + 0.5) / 158.0, (y as f32 + 0.5) / 96.0);
                    let color = paint::sample(g, factor(g, uv), invert);
                    let gray = if (x / 7 + y / 7) % 2 == 0 { 68 } else { 96 };
                    *pixel = Color32::from_gray(gray).blend(color);
                }
            }
            if let Some((old, inv, texture)) = &mut self.0 {
                texture.set(image, egui::TextureOptions::LINEAR);
                (*old, *inv) = (g, invert);
            } else {
                let texture =
                    p.ctx()
                        .load_texture("gradient-preview", image, egui::TextureOptions::LINEAR);
                self.0 = Some((g, invert, texture));
            }
        }
        if let Some((_, _, texture)) = &self.0 {
            p.image(
                texture.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_maps_uv_and_inverts_only_rgb() {
        let mut g = image_graph::compile(EXAMPLE).unwrap().gradient.unwrap();
        let uv = vec2(0.0, 1.0);
        assert_eq!(factor(g, uv), 0.0);
        g.mode = Mode::Radial;
        assert_eq!(factor(g, uv), 0.5);
        g.mode = Mode::Conic;
        assert_eq!(factor(g, uv), 0.25);
        assert_eq!(factor(g, Vec2::ZERO), 0.75);
        g.end = g.start;
        assert_eq!(factor(g, uv), 0.0);
        g.a = [0.0, 0.0, 0.0, 0.5];
        g.b = [1.0, 1.0, 1.0, 0.5];
        g.falloff = 2.0;
        assert_eq!(
            paint::sample(g, 0.5, true),
            Color32::from_rgba_unmultiplied(191, 191, 191, 128)
        );
    }
}
