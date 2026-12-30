//! Flowchart-style node headers and inline image controls.
use super::*;
use bae_ui::icons::{self, Icon};
use egui::Painter;

pub(super) const WARNING: Color32 = Color32::from_rgb(249, 185, 106);

pub(super) fn port_tint(ty: PortType) -> Color32 {
    match ty {
        PortType::Float => Color32::from_rgb(127, 185, 255),
        PortType::Vec2 => Color32::from_rgb(192, 160, 249),
        PortType::Vec3 => Color32::from_rgb(223, 163, 251),
        PortType::Mat4 => Color32::from_rgb(237, 181, 127),
        PortType::Color => Color32::from_rgb(108, 214, 176),
        PortType::Image => Color32::from_rgb(121, 206, 228),
    }
}

pub(super) fn type_mark(p: &Painter, ty: PortType, center: Pos2, z: f32, tint: Color32) {
    let stroke = Stroke::new(z.max(1.), tint);
    let at = |x, y| center + vec2(x, y) * z;
    match ty {
        PortType::Float => {
            for offset in [-2., 2.] {
                p.line_segment([at(offset + 1., -4.), at(offset - 1., 4.)], stroke);
                p.line_segment([at(-4.5, offset), at(4.5, offset)], stroke);
            }
        }
        PortType::Color => {
            let points = [
                at(0., -5.),
                at(3., -0.5),
                at(3.4, 1.),
                at(3., 3.),
                at(1.5, 4.3),
                at(-1.5, 4.3),
                at(-3., 3.),
                at(-3.4, 1.),
                at(-3., -0.5),
            ];
            p.add(egui::Shape::closed_line(points.to_vec(), stroke));
        }
        PortType::Vec2 | PortType::Vec3 => {
            p.line_segment([at(-4., 4.), at(4., -4.)], stroke);
            p.line_segment([at(-1., -4.), at(4., -4.)], stroke);
            p.line_segment([at(4., 1.), at(4., -4.)], stroke);
        }
        PortType::Mat4 => {
            for side in [-1., 1.] {
                let x = side * 4.;
                p.line_segment([at(x, -4.), at(x, 4.)], stroke);
                for y in [-4., 4.] {
                    p.line_segment([at(x, y), at(x * 0.55, y)], stroke);
                    p.circle_filled(at(x * 0.4, y * 0.4), z.max(0.8), tint);
                }
            }
        }
        PortType::Image => symbol(p, "image", center, 11. * z, tint),
    }
}

pub(super) fn body(z: f32) -> egui::FontId {
    theme::font((theme::metrics::FONT_SIZE * z).clamp(9.5, 17.0))
}

// Keep the grid anchored to graph coordinates. At each change of level the
// even rows and columns become the next grid, without a jump in density.
fn grid_spacing(z: f32) -> f32 {
    let mut step = 24.0 * z.clamp(0.001, 3.0);
    while step < 16.0 {
        step *= 2.0;
    }
    while step >= 32.0 {
        step *= 0.5;
    }
    step
}

pub(super) fn grid(p: &Painter, area: Rect, origin: Pos2, z: f32) {
    let step = grid_spacing(z);
    let minor = color::ROW.gamma_multiply(((step - 16.0) / 8.0).clamp(0.0, 1.0));
    let pixels = p.ctx().pixels_per_point();
    let side = (1.75 * pixels).round().max(1.0);
    let start = |offset: f32| (offset - side * 0.5 / pixels).rem_euclid(2.0 * step);
    let first = area.min + vec2(start(origin.x - area.left()), start(origin.y - area.top()));
    let size = Vec2::splat(side / pixels);
    let mut dots = egui::Mesh::default();
    for row in -2..=(area.height() / step).ceil() as i32 {
        let y = ((first.y + row as f32 * step) * pixels).round() / pixels;
        for col in -2..=(area.width() / step).ceil() as i32 {
            let x = ((first.x + col as f32 * step) * pixels).round() / pixels;
            let ink = if row % 2 == 0 && col % 2 == 0 {
                color::ROW
            } else {
                minor
            };
            dots.add_colored_rect(Rect::from_min_size(pos2(x, y), size), ink);
        }
    }
    p.add(dots);
}

pub(super) fn sample(g: Gradient, t: f32, invert: bool) -> Color32 {
    let w = t.powf(g.falloff.clamp(0.001, 1000.0));
    let channel = |k: usize| {
        let c = g.a[k] + (g.b[k] - g.a[k]) * w;
        let c = if invert && k < 3 { 1.0 - c } else { c };
        (c * 255.0).round() as u8
    };
    Color32::from_rgba_unmultiplied(channel(0), channel(1), channel(2), channel(3))
}

pub(super) fn ramp(p: &Painter, rect: Rect, g: Gradient) {
    // This is the editable color ramp, independent of its mapping in UV space.
    let mut mesh = theme::true_color_mesh(p.ctx());
    let steps = 32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let c = sample(g, t, false);
        for y in [rect.top(), rect.bottom()] {
            mesh.vertices.push(theme::true_color_vertex(
                pos2(rect.left() + rect.width() * t, y),
                c,
            ));
        }
        let j = i * 2;
        if i > 0 {
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j - 1, j, j + 1);
        }
    }
    p.rect_filled(rect, 0.0, color::FIELD);
    p.add(mesh);
}

pub(super) fn symbol(p: &Painter, kind: &str, center: Pos2, size: f32, hue: Color32) {
    let frame = Rect::from_center_size(center, Vec2::splat(size));
    let stroke = Stroke::new((size * 0.09).max(1.0), hue);
    match kind {
        "uv" | "uv_mapping" => {
            p.rect_stroke(frame, 2.0, stroke, StrokeKind::Inside);
            p.hline(frame.x_range(), center.y, stroke);
            p.vline(center.x, frame.y_range(), stroke);
        }
        "wgsl" => {
            for sign in [-1., 1.] {
                let x = size * sign;
                let tip = center + vec2(x * 0.51, 0.);
                for dy in [-0.26, 0.26] {
                    p.line_segment([tip, center + vec2(x * 0.25, size * dy)], stroke);
                }
            }
            let d = vec2(0.13, -0.44) * size;
            p.line_segment([center - d, center + d], stroke);
        }
        "color_math" => {
            p.circle_stroke(center, size * 0.48, stroke);
            let points = (0..=12)
                .map(|i| {
                    center
                        + Vec2::angled(std::f32::consts::PI * (i as f32 / 12.0 - 0.5)) * size * 0.47
                })
                .collect();
            p.add(egui::Shape::convex_polygon(points, hue, Stroke::NONE));
        }
        "gradient" => {
            for i in 0..5 {
                let x = frame.left() + size * (i as f32 + 0.5) / 5.0;
                p.vline(
                    x,
                    frame.y_range(),
                    Stroke::new(size * 0.155, hue.gamma_multiply(0.24 + i as f32 * 0.19)),
                );
            }
        }
        _ => icons::paint(
            p,
            frame,
            match kind {
                "sample_image" | "sample_image:pixels" => Icon::Eyedropper,
                "color_output" => Icon::LineMonitor,
                "image" => Icon::Picture,
                "camera" => Icon::LineCamera,
                "project_point" => Icon::EffectPoint,
                _ => Icon::Flowchart,
            },
            hue,
        ),
    }
}

pub(super) fn card(
    p: &Painter,
    node: &Node,
    card: Card,
    z: f32,
    title: &str,
    selected: bool,
    hovered: bool,
) {
    let rect = card.rect;
    let kind = node.operation.kind.as_str();
    let radius = 6;
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER * z));
    if !card.folded {
        p.rect_filled(rect, radius, color::PANEL);
    }
    let corners = egui::CornerRadius {
        nw: radius,
        ne: radius,
        sw: if card.folded { radius } else { 0 },
        se: if card.folded { radius } else { 0 },
    };
    p.rect_filled(
        if card.folded { rect } else { header },
        corners,
        if selected {
            color::TITLE_BAR
        } else if hovered {
            color::BUTTON_ON
        } else {
            color::ROW
        },
    );
    let edge = if selected {
        color::ACCENT
    } else if theme::accessible_contrast() {
        theme::field_border()
    } else if hovered {
        color::UNDERLINE
    } else {
        color::TAB_SEPARATOR
    };
    p.rect_stroke(rect, radius, Stroke::new(1.0, edge), StrokeKind::Inside);
    if z < 0.29 {
        return;
    }
    let symbol_size = (14.0 * z).clamp(8.0, 22.0);
    let center = pos2(rect.left() + 9.0 * z + symbol_size * 0.5, header.center().y);
    let text_x = if z >= 0.44 {
        symbol(
            p,
            kind,
            center,
            symbol_size,
            if selected {
                color::ACCENT_HOVER
            } else {
                color::TEXT_STRONG
            },
        );
        center.x + symbol_size * 0.5 + 8.0 * z
    } else {
        header.left() + 4.0
    };
    let toggle = card.toggle(z);
    if z >= 0.44 {
        icons::paint(
            p,
            Rect::from_center_size(toggle.center(), Vec2::splat((12.0 * z).clamp(8.0, 19.0))),
            if card.folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            },
            if hovered {
                color::TEXT_STRONG
            } else {
                color::ICON
            },
        );
    }
    let mut clip = header.shrink(1.0);
    clip.max.x = toggle.left();
    let font = theme::font((13. * z).clamp(9.5, 18.));
    let mut text = p.layout_no_wrap(title.to_owned(), font.clone(), color::TEXT_STRONG);
    if kind == "camera" && node.display_name.is_empty() && text.size().x > clip.right() - text_x {
        text = p.layout_no_wrap(tr("Camera").to_owned(), font, color::TEXT_STRONG);
    }
    let corner = pos2(text_x, center.y - text.size().y * 0.5);
    p.with_clip_rect(clip)
        .galley(corner, text, color::TEXT_STRONG);
}

pub(super) fn gradient_detail(p: &Painter, rect: Rect, z: f32, gradient: Gradient, editable: bool) {
    let pad = 13.0 * z;
    let strip = Rect::from_min_max(
        pos2(
            rect.left() + pad,
            rect.top() + (DETAIL_TOP + if z >= 0.61 { 30.0 } else { 5.0 }) * z,
        ),
        pos2(rect.right() - pad, rect.bottom() - 11.0 * z),
    );
    ramp(p, strip, gradient);
    if z >= 0.61 {
        let center = pos2(strip.left(), strip.top() - 12.0 * z);
        p.text(
            center,
            Align2::LEFT_CENTER,
            tr(match gradient.mode {
                Mode::Linear => "Linear gradient",
                Mode::Radial => "Radial gradient",
                Mode::Conic => "Conic gradient",
            }),
            body(z),
            color::TEXT,
        );
        icons::paint(
            p,
            Rect::from_center_size(
                pos2(strip.right() - 6.0 * z, center.y),
                Vec2::splat(12.0 * z),
            ),
            if editable {
                Icon::Settings
            } else {
                Icon::Flowchart
            },
            color::ICON,
        );
    }
}

pub(super) fn disconnected(p: &Painter, rect: Rect, z: f32) {
    let body = Rect::from_min_max(
        rect.min + vec2(13.0, DETAIL_TOP + 2.0) * z,
        rect.max - Vec2::splat(12.0 * z),
    );
    p.rect_filled(body, 3.0, color::FIELD_HOVER);
    icons::paint(
        p,
        Rect::from_center_size(body.center(), Vec2::splat(22.0 * z)),
        Icon::Flowchart,
        color::ICON,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_keeps_every_other_dot_at_zoom_transitions() {
        assert_eq!(grid_spacing(1.0), 24.0);
        for scale in [0.001, 0.125, 0.55, 0.75, 1.0, 1.12, 1.5, 3.0] {
            let step = grid_spacing(scale);
            assert!((16.0..32.0).contains(&step));
            if scale <= 1.5 {
                assert_eq!(step, grid_spacing(scale * 2.0));
            }
        }
    }
}
