//! Fixed-height bars keep the graph stationary when the draft becomes incomplete.
use super::*;
use crate::actions::ids;
use bae_ui::icons::{self, Icon};
use egui::{Align, Layout, Response, RichText, UiBuilder};

pub(super) enum Action {
    Add,
    Load,
    Update,
}

#[derive(Clone, Copy)]
enum Glyph {
    Native(Icon),
    Undo,
    Redo,
    Fit,
    Minus,
    Sliders,
    Select,
    Copy,
    Paste,
    Arrange,
}

fn glyph(p: &egui::Painter, center: Pos2, kind: Glyph, fg: Color32) {
    let s = Stroke::new(1.3, fg);
    let at = |x, y| center + vec2(x, y);
    let line = |a, b| {
        p.line_segment([a, b], s);
    };
    match kind {
        Glyph::Native(icon) => icons::paint(
            p,
            Rect::from_center_size(center, Vec2::splat(15.0)),
            icon,
            fg,
        ),
        Glyph::Undo | Glyph::Redo => {
            let d = if matches!(kind, Glyph::Undo) {
                1.0
            } else {
                -1.0
            };
            let start = at(-6.0 * d, -2.0);
            line(start, at(-2.0 * d, -6.0));
            line(start, at(-2.0 * d, 2.0));
            line(start, at(1.0 * d, -2.0));
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [
                    at(1.0 * d, -2.0),
                    at(5.0 * d, -2.0),
                    at(6.0 * d, 0.0),
                    at(6.0 * d, 5.0),
                ],
                false,
                Color32::TRANSPARENT,
                s,
            ));
        }
        Glyph::Fit => {
            for dx in [-1.0, 1.0] {
                for dy in [-1.0, 1.0] {
                    let corner = at(6.0 * dx, 6.0 * dy);
                    line(corner, at(2.0 * dx, 6.0 * dy));
                    line(corner, at(6.0 * dx, 2.0 * dy));
                }
            }
        }
        Glyph::Minus => line(at(-5.0, 0.0), at(5.0, 0.0)),
        Glyph::Select => {
            for x in [-6.5, 6.5] {
                for y in [-5.5, 5.5] {
                    line(at(x, y), at(x * 0.6, y));
                    line(at(x, y), at(x, y * 0.6));
                }
                line(at(x, -0.45), at(x, 0.45));
            }
            for y in [-5.5, 5.5] {
                line(at(-1.0, y), at(1.0, y));
            }
        }
        Glyph::Copy => {
            p.rect_stroke(
                Rect::from_min_max(at(-2.5, -2.5), at(6.0, 6.5)),
                1.4,
                s,
                StrokeKind::Middle,
            );
            p.add(egui::Shape::line(
                vec![at(-5.8, 3.0), at(-5.8, -6.0), at(2.0, -6.0), at(2.0, -5.0)],
                s,
            ));
        }
        Glyph::Paste => {
            p.rect_stroke(
                Rect::from_min_max(at(-5.5, -5.0), at(5.5, 6.5)),
                1.6,
                s,
                StrokeKind::Middle,
            );
            p.rect_filled(Rect::from_min_max(at(-2.6, -7.0), at(2.6, -3.5)), 1.0, fg);
            for y in [0.0, 3.0] {
                line(at(-2.0, y), at(2.0, y));
            }
        }
        Glyph::Arrange => {
            for (x, y) in [(-5.3, -4.5), (-5.3, 4.5), (5.3, 0.0)] {
                p.rect_filled(Rect::from_center_size(at(x, y), vec2(5.0, 4.5)), 1.0, fg);
            }
            line(at(0.0, -4.5), at(0.0, 4.5));
            line(at(0.0, 0.0), at(3.0, 0.0));
            for y in [-4.5, 4.5] {
                line(at(-3.0, y), at(0.0, y));
            }
        }
        Glyph::Sliders => {
            for (x, y) in [(-2.5, -3.5), (2.5, 3.5)] {
                line(at(-6.5, y), at(x - 2.0, y));
                line(at(x + 2.0, y), at(6.5, y));
                p.circle_stroke(at(x, y), 1.9, s);
            }
        }
    }
}

fn tool(ui: &mut Ui, kind: Glyph, title: &str, enabled: bool, selected: bool) -> Response {
    if let Glyph::Native(icon) = kind
        && enabled
    {
        return icons::button(ui, icon, 24.0, selected).on_hover_text(tr(title));
    }
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(24.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if selected || (enabled && response.hovered()) {
        ui.painter().rect_filled(
            rect,
            3.0,
            if selected {
                color::ROW_SELECTED
            } else if response.is_pointer_button_down_on() {
                color::BUTTON_ON
            } else {
                color::HOVER
            },
        );
    }
    let fg = if !enabled {
        color::TEXT_DISABLED
    } else if selected || response.hovered() {
        color::TEXT_STRONG
    } else {
        color::ICON
    };
    glyph(ui.painter(), rect.center(), kind, fg);
    response.on_hover_text(tr(title))
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1.0, color::DIVIDER));
}

fn menu(ui: &mut Ui, icon: Icon, name: &str, max_width: f32) -> Response {
    let font = theme::body();
    let w = if name.is_empty() {
        0.0
    } else {
        ui.painter()
            .layout_no_wrap(name.to_owned(), font.clone(), color::TEXT)
            .size()
            .x
            + 7.0
    };
    let (r, resp) = ui.allocate_exact_size(vec2((w + 44.0).min(max_width), 24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 3.0, color::HOVER);
    }
    let center = r.left_center();
    icons::paint(
        ui.painter(),
        Rect::from_center_size(center + vec2(14.0, 0.0), Vec2::splat(15.0)),
        icon,
        color::ICON,
    );
    if !name.is_empty() {
        let clip = Rect::from_min_max(r.min, r.right_bottom() - vec2(20.0, 0.0));
        ui.painter().with_clip_rect(clip).text(
            center + vec2(28.0, 0.0),
            Align2::LEFT_CENTER,
            name,
            font,
            color::TEXT,
        );
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(r.right_center() - vec2(11.0, 0.0), Vec2::splat(11.0)),
        Icon::ChevronDown,
        color::ICON,
    );
    resp
}

fn bar(ui: &mut Ui, rect: Rect, id: &str) -> Ui {
    let mut row = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect.shrink2(vec2(theme::metrics::PANEL_PADDING, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.set_clip_rect(rect.intersect(ui.clip_rect()));
    row.spacing_mut().item_spacing.x = 3.0;
    row
}

impl GraphPanel {
    pub(super) fn layout(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        if !ui.input(|i| i.pointer.primary_down()) {
            self.editing_gradient = false;
        }
        let all = ui.available_rect_before_wrap();
        if !all.is_positive() {
            return;
        }
        if self.monitor.first_layout() {
            self.inspector |= self.graph.editable() && all.width() >= 840. && all.height() >= 330.;
        }
        ui.allocate_rect(all, Sense::hover());
        let top = Rect::from_min_size(all.min, vec2(all.width(), 32.0));
        let bottom =
            Rect::from_min_size(all.left_bottom() - vec2(0.0, 30.0), vec2(all.width(), 30.0));
        let mut area = Rect::from_min_max(top.left_bottom(), bottom.right_top());
        ui.painter().rect_filled(all, 0.0, color::PANEL);
        let mut toolbar = bar(ui, top, "graph-toolbar");
        self.toolbar(&mut toolbar, cx, area);
        if !area.is_positive() {
            return;
        }
        let mut footer = bar(ui, bottom, "graph-layer");
        self.actions(&mut footer, cx);
        if self.inspector {
            let mut props = area;
            if area.width() >= 580.0 {
                props.min.x = area.right() - self.inspector_width(area.width());
            }
            area.max.x = props.left();
            ui.painter().vline(
                props.left(),
                props.y_range(),
                Stroke::new(1.0, color::SEPARATOR),
            );
            let mut side = ui.new_child(
                UiBuilder::new()
                    .id_salt("graph-inspector")
                    .max_rect(props.shrink(theme::metrics::PANEL_PADDING))
                    .layout(Layout::top_down(Align::Min)),
            );
            side.set_clip_rect(ui.clip_rect().intersect(props));
            let selected = self.selected.last().copied();
            side.scope(|ui| {
                self.monitor
                    .show(ui, cx, &self.graph, selected, self.wgsl.as_ref());
            });
            if let Some(i) = self.selected_wgsl() {
                self.wgsl_properties(&mut side, i);
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(&mut side, |ui| self.properties(ui));
            }
        }
        self.monitor
            .thumbnail(ui, cx, &self.graph, self.wgsl.as_ref());
        if area.is_positive() {
            let mut canvas = ui.new_child(
                UiBuilder::new()
                    .id_salt("graph-canvas")
                    .max_rect(area)
                    .layout(Layout::top_down(Align::Min)),
            );
            canvas.set_clip_rect(ui.clip_rect().intersect(area));
            self.canvas(&mut canvas);
        }
        for y in [top.bottom(), bottom.top()] {
            ui.painter()
                .hline(all.x_range(), y, Stroke::new(1.0, color::SEPARATOR));
        }
    }

    fn inspector_width(&self, available: f32) -> f32 {
        (available * 0.48).min(if self.selected_wgsl().is_some() {
            386.
        } else {
            284.
        })
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, area: Rect) {
        let w = ui.available_width();
        let name = if bae_ui::i18n::lang() == Lang::En && !self.graph.english_name.is_empty() {
            &self.graph.english_name
        } else {
            &self.graph.name
        };
        let file = menu(
            ui,
            Icon::Flowchart,
            if w >= 530.0 { name } else { "" },
            (w - 404.0).clamp(45.0, 204.0),
        )
        .on_hover_text(format!("{} · {}", tr("Graphs and templates"), name));
        crate::common::popup_menu(&file, &mut |ui| {
            ui.set_min_width(174.0);
            ui.spacing_mut().interact_size.y = 26.0;
            if ui.selectable_label(false, tr("Open Graph...")).clicked() {
                ui.close();
                self.open(cx);
            }
            ui.separator();
            for (title, source) in [
                ("Prism Dial", image_graph::PRISM_DIAL),
                ("Camera Target", image_graph::CAMERA_TARGET),
                ("Perspective Grid", image_graph::CAMERA_GRID),
                ("Pulse Rings", image_graph::PULSE_PORTS),
                ("Gradient template", EXAMPLE),
                ("Invert input", image_graph::INVERT),
                ("UV Mapping", image_graph::UV_MAPPING),
                ("Wave Distortion", image_graph::WAVE),
                ("Solid Color", image_graph::SOLID),
                ("UV Component Gradient", image_graph::UV_GRADIENT),
                ("Time Mix", image_graph::TIME_MIX),
            ] {
                if ui.selectable_label(false, tr(title)).clicked() {
                    self.load(Graph::parse(source), cx);
                    ui.close();
                }
            }
            if w < 680.0 && self.graph.editable() {
                ui.separator();
                if w < 495.0 {
                    if ui
                        .selectable_label(self.box_select, tr("Box select"))
                        .clicked()
                    {
                        self.box_select = !self.box_select;
                        ui.close();
                    }
                    if ui.selectable_label(false, tr("Arrange nodes")).clicked() {
                        self.arrange();
                        ui.close();
                    }
                }
                for (title, id, enabled) in [
                    ("Copy nodes", ids::COPY, !self.removable().is_empty()),
                    ("Paste nodes", ids::PASTE, self.clipboard.is_some()),
                ] {
                    if ui
                        .add_enabled(enabled, egui::Button::new(tr(title)))
                        .clicked()
                    {
                        self.graph_action(id);
                        ui.close();
                    }
                }
            }
            if w < 248.0 && self.graph.editable() {
                ui.separator();
                for (redo, title, enabled) in [
                    (false, "Undo draft", !self.undo.is_empty()),
                    (true, "Redo draft", !self.redo.is_empty()),
                ] {
                    if ui
                        .add_enabled(enabled, egui::Button::new(tr(title)))
                        .clicked()
                    {
                        self.history(redo);
                        ui.close();
                    }
                }
            }
        });
        if self.graph.editable() {
            if w > 380.0 {
                divider(ui);
            }
            let add = menu(
                ui,
                Icon::Add,
                if w >= 418.0 { tr("Add Node") } else { "" },
                128.0,
            )
            .on_hover_text(tr("Add Node"));
            self.add_menu(&add);
            if w > 380.0 {
                divider(ui);
            }
            if w >= 248.0 {
                if tool(ui, Glyph::Undo, "Undo draft", !self.undo.is_empty(), false).clicked() {
                    self.history(false);
                }
                if tool(ui, Glyph::Redo, "Redo draft", !self.redo.is_empty(), false).clicked() {
                    self.history(true);
                }
            }
            let removable = !self.removable().is_empty();
            if w >= 495.0 {
                divider(ui);
                if tool(ui, Glyph::Select, "Box select", true, self.box_select).clicked() {
                    self.box_select = !self.box_select;
                }
                if tool(ui, Glyph::Arrange, "Arrange nodes", true, false).clicked() {
                    self.arrange();
                }
            }
            if w >= 680.0 {
                divider(ui);
                if tool(ui, Glyph::Copy, "Copy nodes", removable, false).clicked() {
                    self.graph_action(ids::COPY);
                }
                if tool(
                    ui,
                    Glyph::Paste,
                    "Paste nodes",
                    self.clipboard.is_some(),
                    false,
                )
                .clicked()
                {
                    self.graph_action(ids::PASTE);
                }
            }
            if tool(
                ui,
                Glyph::Native(Icon::Trash),
                "Delete Node",
                removable,
                false,
            )
            .clicked()
            {
                self.graph_action(ids::DELETE);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.inspector || self.graph.editable() {
                if tool(
                    ui,
                    Glyph::Sliders,
                    "Preview and node settings",
                    true,
                    self.inspector,
                )
                .clicked()
                {
                    self.inspector = !self.inspector;
                }
                if ui.available_width() > 100.0 {
                    divider(ui);
                }
            }
            if tool(ui, Glyph::Fit, "Fit Graph", true, false).clicked() {
                self.view = None;
            }
            if ui.available_width() > 120.0 && area.is_positive() && !self.graph.nodes.is_empty() {
                let mut viewport = area;
                if self.inspector && area.width() >= 580.0 {
                    viewport.max.x -= self.inspector_width(area.width());
                }
                let mut view = self
                    .view
                    .unwrap_or_else(|| View::fit(&self.graph, viewport, &self.folded));
                let plus = tool(ui, Glyph::Native(Icon::Add), "Zoom in", true, false).clicked();
                let reset = ui
                    .add_sized(
                        [46.0, 24.0],
                        egui::Button::new(format!("{:.0}%", view.scale * 100.0))
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(tr("Reset zoom"))
                    .clicked();
                let minus = tool(ui, Glyph::Minus, "Zoom out", true, false).clicked();
                if plus || reset || minus {
                    let factor = if reset {
                        1.0 / view.scale
                    } else if plus {
                        1.2
                    } else {
                        1.0 / 1.2
                    };
                    view.zoom(Vec2::ZERO, factor);
                    self.view = Some(view);
                }
            }
        });
    }

    fn status(&self) -> Option<&'static str> {
        if !self.graph.editable() {
            Some(tr("Preview only. Unsupported graph."))
        } else if self.graph.plan.is_none() {
            Some(tr("Unconnected nodes"))
        } else {
            None
        }
    }

    pub(super) fn idle_status(&self, ui: &mut Ui) {
        let status = self.status();
        let title = status.unwrap_or_else(|| tr("Select one image layer."));
        let fg = if status.is_some() {
            paint::WARNING
        } else {
            color::TEXT
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        icons::paint(
            ui.painter(),
            rect.shrink(3.0),
            if status.is_some() {
                Icon::Alert
            } else {
                Icon::Composition
            },
            fg,
        );
        ui.add(egui::Label::new(RichText::new(title).color(fg)).truncate())
            .on_hover_text(if !self.graph.editable() {
                tr("Drag to pan, scroll to zoom")
            } else if status.is_some() {
                tr("Connect all nodes to a single output before applying.")
            } else {
                tr("Drag between matching ports. Right-click an input to disconnect.")
            });
        if ui.available_width() > 170.0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {}    ·    {} {}",
                        self.graph.nodes.len(),
                        tr("Nodes"),
                        self.graph.wires.len(),
                        tr("Connections")
                    ))
                    .color(color::TITLE_TEXT),
                );
            });
        }
    }

    pub(super) fn layer_bar(
        &self,
        ui: &mut Ui,
        layer: &str,
        effect: Option<&str>,
        hint: Option<&str>,
    ) -> Option<Action> {
        let mut action = None;
        let status = self.status();
        let w = ui.available_width();
        let narrow = w < 475.0;
        let caption = if let Some(text) = status.or(hint) {
            text.to_owned()
        } else if let Some(name) = effect {
            format!("{layer}   /   {name}")
        } else {
            layer.to_owned()
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let primary = if effect.is_some() {
                "Update Effect"
            } else {
                "Add to Layer"
            };
            if self.graph.plan.is_some() && bae_ui::form::button(ui, tr(primary), 0.0).clicked() {
                action = Some(if effect.is_some() {
                    Action::Update
                } else {
                    Action::Add
                });
            }
            if effect.is_some() {
                let load = if narrow {
                    tool(
                        ui,
                        Glyph::Native(Icon::Folder),
                        "Load from Layer",
                        true,
                        false,
                    )
                } else {
                    ui.add(egui::Button::new(tr("Load from Layer")).frame_when_inactive(false))
                };
                if load.clicked() {
                    action = Some(Action::Load);
                }
                if self.graph.plan.is_some() {
                    let add = if narrow {
                        tool(ui, Glyph::Native(Icon::Add), "Add to Layer", true, false)
                    } else {
                        ui.add(egui::Button::new(tr("Add to Layer")).frame_when_inactive(false))
                    };
                    if add.clicked() {
                        action = Some(Action::Add);
                    }
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                let fg = if status.is_some() || hint.is_some() {
                    paint::WARNING
                } else {
                    color::TEXT_STRONG
                };
                icons::paint(
                    ui.painter(),
                    r.shrink(3.0),
                    if status.is_some() {
                        Icon::Alert
                    } else {
                        Icon::Composition
                    },
                    fg,
                );
                ui.add(egui::Label::new(RichText::new(&caption).color(fg)).truncate())
                    .on_hover_text(if self.graph.editable() && status.is_some() {
                        tr("Connect all nodes to a single output before applying.")
                    } else {
                        &caption
                    });
            });
        });
        action
    }

    fn selected_constant(&self) -> Option<(usize, [f32; 4], PortType)> {
        if !self.graph.editable() {
            return None;
        }
        let &i = self.selected.last()?;
        let (v, ty) = self
            .graph
            .nodes
            .get(i)?
            .operation
            .typed
            .as_ref()?
            .constant()?;
        Some((i, v, ty))
    }
    fn selected_mapping(&self) -> Option<usize> {
        let &i = self.selected.last()?;
        (self.graph.editable() && self.graph.nodes.get(i)?.operation.kind == "uv_mapping")
            .then_some(i)
    }

    fn mapping_properties(&mut self, ui: &mut Ui, i: usize) {
        use image_graph::Input;
        let node = &self.graph.nodes[i];
        let mut change = None;
        for (row, port) in node.inputs.iter().enumerate().skip(1) {
            let Some(mut value) = node.mapping_value(port) else {
                continue;
            };
            let before = value;
            let socket = Socket { node: i, row };
            let linked = self.graph.wires.iter().any(|&(_, target)| target == socket);
            ui.push_id((i, row), |ui| {
                ui.horizontal(|ui| {
                    ui.label(label(port));
                    if linked {
                        ui.label(RichText::new(tr("Connected")).color(color::ACCENT));
                    }
                });
                if linked {
                    return;
                }
                let (fields, step): (&mut [f32], _) = match &mut value {
                    Input::Float(angle) => (std::slice::from_mut(angle), 0.5),
                    Input::Vec2(xy) => (xy, 0.005),
                    Input::Color(_) => return,
                };
                ui.horizontal(|ui| {
                    let pair = fields.len() == 2;
                    for (j, field) in fields.iter_mut().enumerate() {
                        if pair {
                            ui.label(["X", "Y"][j]);
                        }
                        let mut n = f64::from(*field);
                        if ui
                            .add(
                                bae_ui::widgets::HotNumber::new(&mut n)
                                    .field_width(if pair { 72. } else { 100. })
                                    .speed(step)
                                    .decimals(4)
                                    .range(-1.0e7..=1.0e7),
                            )
                            .changed()
                        {
                            *field = n as f32;
                        }
                    }
                });
            });
            if value != before {
                change = Some((socket, value));
            }
        }
        if let Some((socket, value)) = change {
            self.edit(self.graph.set_mapping(socket, value));
            self.editing_gradient = ui.input(|i| i.pointer.primary_down());
            ui.ctx().request_repaint();
        }
    }

    fn camera_properties(&self, ui: &mut Ui) {
        let Some(rows) = self.monitor.camera_values() else {
            ui.weak(tr("Camera unavailable"));
            return;
        };
        let [w, h, lens, active] = rows[6];
        let state = if !self.monitor.live() {
            "Sample camera"
        } else if active > 0. {
            "Active camera"
        } else {
            "Default view"
        };
        ui.label(format!("{} · {w:.0} × {h:.0}", tr(state)));
        ui.separator();
        egui::Grid::new("camera-values")
            .num_columns(2)
            .spacing([8., 5.])
            .show(ui, |ui| {
                let mut row = |key: &str, text: String| {
                    ui.weak(label(key));
                    ui.monospace(text);
                    ui.end_row();
                };
                row(
                    "position",
                    format!("{:.1}  {:.1}  {:.1}", rows[0][3], rows[1][3], rows[2][3]),
                );
                row(
                    "forward",
                    format!("{:.2}  {:.2}  {:.2}", rows[2][0], rows[2][1], rows[2][2]),
                );
                if lens > 0. {
                    row("zoom", format!("{lens:.1}"));
                    row("focal_mm", format!("{:.2}", 36. * lens / w));
                } else {
                    row("scale", format!("{:.2}×", -lens));
                }
            });
        ui.separator();
        ui.weak(tr(if self.monitor.live() {
            "Right-click a matrix to inspect its values. Blue is positive, orange is negative."
        } else {
            "Choose a layer input to follow the composition camera."
        }));
    }

    fn properties(&mut self, ui: &mut Ui) {
        let constant = self.selected_constant();
        let mapping = self.selected_mapping();
        let gradient = self.graph.plan.and_then(|p| p.gradient);
        ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr(if mapping.is_some() {
                    "UV Mapping"
                } else if constant.is_some() || gradient.is_none() {
                    "Node settings"
                } else {
                    "Gradient settings"
                }))
                .font(theme::body())
                .color(color::TEXT_STRONG),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, Icon::Close, 20.0, false).clicked() {
                    self.inspector = false;
                }
            });
        });
        if let Some(node) = self.selected.last().and_then(|&i| self.graph.nodes.get(i)) {
            match node.operation.kind.as_str() {
                "camera" => return self.camera_properties(ui),
                "project_point" => {
                    ui.label(tr("Project Point"));
                    ui.weak(tr("Connect View-projection and a world point. UV starts at the top left. In frame excludes points behind the near plane and outside the image."));
                    return;
                }
                _ => {}
            }
        }
        if let Some(i) = mapping {
            self.mapping_properties(ui, i);
            return;
        }
        if let Some((i, mut values, ty)) = constant {
            let before = values;
            ui.label(palette::title(&self.graph.nodes[i]));
            let channels: &[&str] = match ty {
                PortType::Float => &["Value"],
                PortType::Vec2 => &["X", "Y"],
                PortType::Vec3 => &["X", "Y", "Z"],
                PortType::Color => {
                    gradient::swatch(ui, "Color", &mut values);
                    &["R", "G", "B", "A"]
                }
                PortType::Mat4 | PortType::Image => return,
            };
            for (title, v) in channels.iter().zip(&mut values) {
                ui.horizontal(|ui| {
                    ui.add_sized([58., 20.], egui::Label::new(tr(title)));
                    let mut n = f64::from(*v);
                    if ui
                        .add(
                            bae_ui::widgets::HotNumber::new(&mut n)
                                .field_width(102.)
                                .speed(0.01)
                                .decimals(4)
                                .range(-1.0e7..=1.0e7),
                        )
                        .changed()
                    {
                        *v = n as f32;
                    }
                });
            }
            if before != values {
                self.edit(self.graph.set_constant(i, values));
                self.editing_gradient = ui.input(|i| i.pointer.primary_down());
                ui.ctx().request_repaint();
            }
            return;
        }
        let Some((plan, mut g)) = self.graph.plan.and_then(|p| Some((p, p.gradient?))) else {
            if self.graph.plan.is_none() {
                ui.label(tr("Connect all nodes to a single output before applying."));
            } else if let Some(node) = self.selected.last().and_then(|&i| self.graph.nodes.get(i)) {
                ui.label(palette::title(node));
            }
            return;
        };
        let before = g;
        let mut publication = gradient::Publication { plan, change: None };
        let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        paint::ramp(ui.painter(), strip, g);
        let (modes, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        gradient::modes(ui, modes, 1.0, &mut g.mode);
        ui.separator();
        for (title, tip, point, rgba, color_id, point_id) in [
            (
                "Start UV",
                "Start color",
                &mut g.start,
                &mut g.a,
                Control::ColorA,
                Control::Start,
            ),
            (
                "End UV",
                "End color",
                &mut g.end,
                &mut g.b,
                Control::ColorB,
                Control::End,
            ),
        ] {
            ui.horizontal(|ui| {
                publication.menu(&gradient::swatch(ui, tip, rgba), color_id);
                let label = ui.add_sized(
                    [55.0, 20.0],
                    egui::Label::new(tr(title)).sense(Sense::click()),
                );
                publication.menu(&label, point_id);
                for v in point {
                    let mut value = f64::from(*v);
                    if ui
                        .add(
                            bae_ui::widgets::HotNumber::new(&mut value)
                                .field_width(46.0)
                                .speed(0.005)
                                .decimals(3)
                                .range(-1.0e7..=1.0e7),
                        )
                        .changed()
                    {
                        *v = value as f32;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let label = ui.add(egui::Label::new(tr("Gradient falloff")).sense(Sense::click()));
            publication.menu(&label, Control::Falloff);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut value = f64::from(g.falloff);
                if ui
                    .add(
                        bae_ui::widgets::HotNumber::new(&mut value)
                            .field_width(62.0)
                            .speed(0.01)
                            .decimals(3)
                            .range(0.001..=1000.0),
                    )
                    .changed()
                {
                    g.falloff = value as f32;
                }
            });
        });
        ui.spacing_mut().slider_width = ui.available_width();
        ui.add(
            egui::Slider::new(&mut g.falloff, 0.001..=1000.0)
                .logarithmic(true)
                .show_value(false)
                .clamping(egui::SliderClamping::Edits),
        );
        self.set_gradient(ui, before, g);
        ui.separator();
        ui.label(RichText::new(tr("Effect parameters")).color(color::TEXT_STRONG));
        egui::Grid::new("graph-public")
            .num_columns(2)
            .spacing(vec2(8.0, 3.0))
            .show(ui, |ui| {
                for (index, control) in Control::ALL.into_iter().enumerate() {
                    let mut on = plan.published(control);
                    let (en, zh) = control.names();
                    let name = if bae_ui::i18n::lang() == Lang::En {
                        en
                    } else {
                        zh
                    };
                    let response = bae_ui::widgets::checkbox(ui, &mut on, name);
                    if response.changed() {
                        publication.change = Some((control, on));
                    }
                    publication.menu(&response, control);
                    if index % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if Control::ALL.iter().any(|c| plan.published(*c)) {
            ui.label(
                RichText::new(tr("Defaults only. Animate in Effect Controls."))
                    .small()
                    .color(color::TEXT),
            );
        }
        if let Some((control, on)) = publication.change {
            self.edit(self.graph.publish(control, on));
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn set_gradient(&mut self, ui: &Ui, before: Gradient, g: Gradient) {
        if g != before
            && let Some(source) = with_gradient(&self.graph.source, g)
        {
            self.edit(
                Graph::parse(source.as_bytes())
                    .and_then(|graph| graph.plan.map(|_| graph).ok_or(GraphError::Limit)),
            );
            self.editing_gradient = ui.input(|i| i.pointer.primary_down());
            ui.ctx().request_repaint();
        }
    }
}
