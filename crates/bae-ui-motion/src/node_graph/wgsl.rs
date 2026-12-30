//! Local port draft. Only the Apply button replaces the graph (one undo entry).
use super::*;
use bae_ui::icons::{self, Icon};
use egui::{Align, Layout, RichText};
use image_graph::{
    Operation as Op, PortValue as V, WgslControl as ControlKind, WgslInput as Input,
    WgslOutput as Output,
};

pub(super) struct Draft {
    id: String,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    error: String,
    settings: bool,
}
fn input(key: String, ty: PortType) -> Input {
    let value = match ty {
        PortType::Float => V::Float(1.),
        PortType::Vec2 => V::Vec2([0.; 2]),
        PortType::Vec3 => V::Vec3([0.; 3]),
        _ => V::Color([1.; 4]),
    };
    Input {
        key,
        ty,
        default: (ty != PortType::Mat4).then_some(value),
        name: None,
        english_name: None,
        control: None,
        choices: None,
        expose: None,
        id: None,
        range: None,
    }
}
impl Draft {
    pub(super) fn preview_edit(&self, graph: &Graph) -> Option<(usize, Op)> {
        let i = graph
            .nodes
            .iter()
            .position(|n| n.id == self.id && n.operation.kind == "wgsl")?;
        self.changed(&graph.nodes[i]).then(|| (i, self.operation()))
    }

    fn new(node: &Node) -> Self {
        let Some(Op::Wgsl {
            input: filter,
            expression,
            inputs,
            outputs,
        }) = &node.operation.typed
        else {
            unreachable!()
        };
        let mut d = Self {
            id: node.id.clone(),
            inputs: inputs.clone(),
            outputs: outputs.clone(),
            error: String::new(),
            settings: false,
        };
        if let Some(code) = expression {
            if *filter {
                let mut p = input("color".into(), PortType::Color);
                p.default = None;
                d.inputs.push(p);
            }
            d.outputs.push(Output {
                key: "color".into(),
                ty: PortType::Color,
                expression: code.clone(),
            });
        }
        d
    }
    fn changed(&self, node: &Node) -> bool {
        match &node.operation.typed {
            Some(Op::Wgsl {
                expression: None,
                inputs,
                outputs,
                ..
            }) => self.inputs != *inputs || self.outputs != *outputs,
            _ => {
                let initial = Self::new(node);
                self.inputs != initial.inputs || self.outputs != initial.outputs
            }
        }
    }
    fn operation(&self) -> Op {
        Op::Wgsl {
            input: false,
            expression: None,
            inputs: self.inputs.clone(),
            outputs: self.outputs.clone(),
        }
    }
}
fn section(ui: &mut Ui, name: &str, count: usize, limit: usize, add: &str) -> bool {
    ui.horizontal(|ui| {
        ui.strong(tr(name));
        ui.colored_label(color::TITLE_TEXT, count.to_string());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled(
                count < limit,
                egui::Button::new(
                    RichText::new(format!("+ {}", tr(add))).color(color::ACCENT_HOVER),
                )
                .frame_when_inactive(false),
            )
            .clicked()
        })
        .inner
    })
    .inner
}

struct PortState {
    remove: bool,
    open: bool,
}
fn port_block(
    ui: &mut Ui,
    id: (&str, usize),
    key: &mut String,
    ty: &mut PortType,
    linked: bool,
    removable: bool,
    new: bool,
) -> PortState {
    let fold = ui.make_persistent_id((id, key.as_str()));
    let mut collapsed = !new && ui.data(|d| d.get_temp(fold).unwrap_or(false));
    let bar = ui.push_id(id, |ui| {
        egui::Frame::NONE
            .inner_margin(5)
            .fill(color::ROW)
            .corner_radius(3)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                port_row(ui, key, ty, linked, removable, &mut collapsed)
            })
            .inner
    });
    if new {
        bar.response.scroll_to_me(Some(Align::Min));
    }
    ui.data_mut(|d| d.insert_temp(fold, collapsed));
    PortState {
        remove: bar.inner,
        open: !collapsed,
    }
}
fn port_row(
    ui: &mut Ui,
    key: &mut String,
    ty: &mut PortType,
    linked: bool,
    removable: bool,
    collapsed: &mut bool,
) -> bool {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let icon = if *collapsed {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        };
        if icons::button(ui, icon, 18., false).clicked() {
            *collapsed = !*collapsed;
        }
        let (dot, _) = ui.allocate_exact_size(vec2(12., 16.), Sense::hover());
        let tint = paint::port_tint(*ty);
        ui.painter().circle(
            dot.center(),
            4.,
            if linked { tint } else { color::FIELD },
            Stroke::new(1.5, tint),
        );
        let width = ui.available_width();
        let menu = (width * 0.29).clamp(63., 87.);
        ui.add_enabled_ui(!linked, |ui| {
            ui.add(
                egui::TextEdit::singleline(key)
                    .desired_width((width - menu - 42.).max(32.))
                    .hint_text(tr("Port key")),
            )
            .on_hover_text(tr("Port key"));
            egui::ComboBox::from_id_salt("port-type")
                .width(menu)
                .selected_text(match ty {
                    PortType::Float => "float",
                    PortType::Vec2 => "vec2",
                    PortType::Vec3 => "vec3",
                    PortType::Mat4 => "mat4",
                    _ => "color",
                })
                .show_ui(ui, |ui| {
                    for (kind, name) in [
                        (PortType::Float, "float"),
                        (PortType::Vec2, "vec2"),
                        (PortType::Vec3, "vec3"),
                        (PortType::Color, "color"),
                        (PortType::Mat4, "mat4"),
                    ] {
                        ui.selectable_value(ty, kind, name);
                    }
                });
        })
        .response
        .on_disabled_hover_text(tr("Disconnect affected wires first"));
        if linked {
            ui.label(RichText::new("●").color(color::ACCENT_HOVER))
                .on_hover_text(tr("Connected"));
            return false;
        }
        removable
            && icons::button(ui, Icon::Trash, 20., false)
                .on_hover_text(tr("Delete"))
                .clicked()
    })
    .inner
}

fn field(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() * 0.31).clamp(66., 94.);
        ui.add_sized(
            [w, 22.],
            egui::Label::new(tr(name)).truncate().halign(Align::Min),
        );
        content(ui);
    });
}

fn scalar_settings(ui: &mut Ui, p: &mut Input) {
    let mut kind = p.control.unwrap_or_default();
    let names = [
        (ControlKind::Slider, "Slider"),
        (ControlKind::Angle, "Angle"),
        (ControlKind::Checkbox, "Checkbox"),
        (ControlKind::Popup, "Popup"),
    ];
    field(ui, "Control type", |ui| {
        egui::ComboBox::from_id_salt("control")
            .width(ui.available_width())
            .selected_text(tr(names.iter().find(|a| a.0 == kind).unwrap().1))
            .show_ui(ui, |ui| {
                for (k, label) in names {
                    ui.selectable_value(&mut kind, k, tr(label));
                }
            });
    });
    if kind != p.control.unwrap_or_default() {
        p.range = None;
        p.choices = None;
        p.control = Some(kind);
        if kind == ControlKind::Popup {
            p.choices = Some(vec!["A".into(), "B".into()]);
            p.default = Some(V::Float(1.));
        }
        if kind == ControlKind::Checkbox {
            p.default = Some(V::Float(0.));
        }
    }
    if kind == ControlKind::Popup
        && let Some(choices) = &mut p.choices
    {
        let mut text = choices.join("\n");
        ui.small(tr("Options (one per line)"));
        if ui
            .add(
                egui::TextEdit::multiline(&mut text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2),
            )
            .changed()
        {
            *choices = text.split('\n').map(str::to_owned).collect();
        }
    }
    if kind == ControlKind::Slider
        && let Some(V::Float(v)) = p.default
    {
        let mut range = limits(p.range, v);
        field(ui, "Value range", |ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.;
            let mut changed = false;
            for (x, name) in range.iter_mut().zip(["Minimum", "Maximum"]) {
                let prefix = if width > 94. {
                    format!("{}  ", tr(name))
                } else {
                    String::new()
                };
                changed |= ui
                    .add_sized(
                        [width, 22.],
                        egui::DragValue::new(x).speed(0.05).prefix(prefix),
                    )
                    .on_hover_text(tr(name))
                    .changed();
            }
            if changed {
                p.range = Some(range);
            }
        });
    }
}
fn limits(range: Option<[f32; 2]>, v: f32) -> [f32; 2] {
    let extent = (v.abs() * 2.).max(1.);
    range.unwrap_or([-extent, extent])
}
fn value(ui: &mut Ui, p: &mut Input, compact: bool) {
    let Some(value) = &mut p.default else { return };
    match value {
        V::Float(v) => match p.control.unwrap_or_default() {
            ControlKind::Checkbox => {
                let mut b = *v > 0.;
                if ui
                    .checkbox(&mut b, if compact { "" } else { tr("Default value") })
                    .changed()
                {
                    *v = if b { 1. } else { 0. };
                }
            }
            ControlKind::Popup => {
                let choices = p.choices.as_deref().unwrap_or_default();
                egui::ComboBox::from_id_salt("choice")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(
                        choices
                            .get((*v as usize).saturating_sub(1))
                            .map_or("—", String::as_str),
                    )
                    .show_ui(ui, |ui| {
                        for (j, label) in choices.iter().enumerate() {
                            ui.selectable_value(v, (j + 1) as f32, label);
                        }
                    });
            }
            ControlKind::Angle => {
                ui.add_sized(
                    [ui.available_width(), 22.],
                    egui::DragValue::new(v).suffix("°").speed(0.5),
                );
            }
            ControlKind::Slider if compact => {
                let mut control = egui::DragValue::new(v).speed(0.01);
                if let Some([a, b]) = p.range
                    && a < b
                {
                    control = control.range(a..=b).clamp_existing_to_range(false);
                }
                ui.add_sized(ui.available_size(), control);
            }
            ControlKind::Slider => {
                let id = ui.make_persistent_id("drag-range");
                let [min, max] = ui
                    .data(|data| data.get_temp(id))
                    .unwrap_or_else(|| limits(p.range, *v));
                if min < max {
                    ui.spacing_mut().slider_width = (ui.available_width() - 73.).max(30.);
                    ui.visuals_mut().slider_trailing_fill = true;
                    let response = ui.add(
                        egui::Slider::new(v, min..=max)
                            .show_value(false)
                            .clamping(egui::SliderClamping::Edits),
                    );
                    if response.dragged() {
                        ui.data_mut(|d| d.insert_temp(id, [min, max]));
                    } else {
                        ui.data_mut(|d| d.remove::<[f32; 2]>(id));
                    }
                }
                ui.add_sized([65., 22.], egui::DragValue::new(v).speed(0.01));
            }
        },
        V::Color(v) => {
            ui.spacing_mut().interact_size.x = ui.available_width();
            gradient::swatch(ui, "Color", v);
        }
        V::Vec2(v) => numbers(ui, v),
        V::Vec3(v) => numbers(ui, v),
    }
}
pub(super) fn inline_rect(card: Card, row: usize, z: f32) -> Rect {
    let center = card.socket(row, false, z) + vec2(WIDTH * 0.72 * z, 0.);
    Rect::from_center_size(center, vec2(WIDTH * 0.46 * z, 20. * z))
}

pub(super) fn inline(
    ui: &mut Ui,
    rect: Rect,
    node: &Node,
    row: usize,
    draft: Option<&Draft>,
    disabled: bool,
) -> Option<V> {
    let Some(Op::Wgsl { inputs, .. }) = &node.operation.typed else {
        return None;
    };
    let mut p = match draft.filter(|d| d.id == node.id) {
        Some(d) => d.inputs.iter().find(|p| p.key == node.inputs[row])?,
        None => inputs.get(row)?,
    }
    .clone();
    if !matches!(p.default, Some(V::Color(_) | V::Float(_))) {
        return None;
    }
    let mut control = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("inline", &node.id, row))
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    control.set_clip_rect(ui.clip_rect().intersect(rect));
    control.spacing_mut().interact_size.y = rect.height().min(22.);
    if disabled {
        control.disable();
    }
    let before = p.default.clone();
    value(&mut control, &mut p, true);
    if before == p.default { None } else { p.default }
}
// Match WgslParam::names so the inspector and Effect Controls use the same fallback.
fn input_name(p: &Input, lang: Lang) -> &str {
    let en = p.english_name.as_deref().unwrap_or(&p.key);
    match lang {
        Lang::En => en,
        Lang::Zh => p.name.as_deref().unwrap_or(en),
    }
}

fn parameter(ui: &mut Ui, p: &mut Input, linked: bool) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16., 22.), Sense::hover());
        paint::type_mark(ui.painter(), p.ty, r.center(), 1.2, paint::port_tint(p.ty));
        let name = input_name(p, bae_ui::i18n::lang());
        let w = (ui.available_width() - 105.).max(38.);
        ui.allocate_ui_with_layout(vec2(w, 22.), Layout::left_to_right(Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(name).color(color::TEXT_STRONG)).truncate())
                .on_hover_text(&p.key);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if linked {
                ui.colored_label(color::ACCENT_HOVER, tr("Connected"));
            } else if p.default.is_none() {
                ui.colored_label(paint::WARNING, tr("Wire required"));
            } else {
                let mut public = p.expose.unwrap_or(true);
                if ui
                    .checkbox(&mut public, tr("Expose control"))
                    .on_hover_text(tr("Show in Effect Controls when disconnected"))
                    .changed()
                {
                    p.expose = Some(public);
                }
            }
        });
    });
    if !linked && p.default.is_some() {
        ui.horizontal(|ui| value(ui, p, false));
    }
    ui.separator();
}
fn input_editor(ui: &mut Ui, p: &mut Input, linked: bool) {
    if p.ty == PortType::Mat4 {
        ui.weak(tr(
            "Connect a mat4 output. Matrix inputs have no editable default.",
        ));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        let mut required = p.default.is_none();
        if ui.checkbox(&mut required, tr("Required wire")).changed() {
            p.default = if required {
                None
            } else {
                input(p.key.clone(), p.ty).default
            };
            p.expose = None;
            p.control = None;
            p.choices = None;
            p.range = None;
        }
        if p.default.is_some() {
            let mut public = p.expose.unwrap_or(true);
            if ui
                .checkbox(&mut public, tr("Expose control"))
                .on_hover_text(tr("Show in Effect Controls when disconnected"))
                .changed()
            {
                p.expose = Some(public);
            }
        }
        if linked {
            ui.colored_label(color::ACCENT_HOVER, tr("Connected"))
                .on_hover_text(tr("Wire takes priority over the default value"));
        } else if required {
            ui.colored_label(paint::WARNING, tr("Wire required"));
        }
    });
    if p.default.is_none() {
        return;
    }
    if p.expose.unwrap_or(true) {
        field(ui, "Display name", |ui| {
            let (slot, hint) = match bae_ui::i18n::lang() {
                Lang::En => (&mut p.english_name, p.key.as_str()),
                Lang::Zh => (&mut p.name, p.english_name.as_deref().unwrap_or(&p.key)),
            };
            let mut name = slot.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut name)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                )
                .changed()
            {
                *slot = (!name.is_empty()).then_some(name);
            }
        });
    }
    if p.ty == PortType::Float {
        scalar_settings(ui, p);
    }
    field(ui, "Default value", |ui| value(ui, p, false));
}
fn numbers(ui: &mut Ui, v: &mut [f32]) {
    let gap = ui.spacing().item_spacing.x;
    let w = (ui.available_width() + gap) / v.len() as f32 - gap;
    for (x, label) in v.iter_mut().zip(["X", "Y", "Z"]) {
        ui.add_sized([w, 22.], egui::DragValue::new(x).speed(0.01))
            .on_hover_text(label);
    }
}

const FUNCTIONS: &str = "vec2f vec3f vec4f mat4x4f transpose sin cos abs fract floor ceil sqrt saturate exp sign round length normalize dot distance min max pow step atan2 mix clamp smoothstep";
fn expression(ui: &mut Ui, code: &mut String, inputs: &[Input]) {
    let mut layout = |ui: &Ui, buf: &dyn egui::TextBuffer, width: f32| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        let mut rest = buf.as_str();
        while let Some(c) = rest.chars().next() {
            let n = if c.is_ascii_alphanumeric() || c == '_' {
                rest.bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count()
            } else {
                c.len_utf8()
            };
            let token = &rest[..n];
            rest = &rest[n..];
            let tint = if matches!(token, "uv" | "time") || inputs.iter().any(|v| v.key == token) {
                color::ACCENT
            } else if FUNCTIONS.split_whitespace().any(|s| s == token) {
                Color32::from_rgb(112, 212, 181)
            } else if c.is_ascii_digit() {
                Color32::from_rgb(242, 187, 124)
            } else {
                color::TEXT_STRONG
            };
            job.append(
                token,
                0.,
                egui::TextFormat::simple(egui::FontId::monospace(13.), tint),
            );
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = egui::TextEdit::multiline(code)
        .layouter(&mut layout)
        .desired_width(f32::INFINITY)
        .margin(8)
        .desired_rows(4)
        .show(ui);
    if let Some(cursor) = edit.cursor_range.filter(|c| c.is_empty()) {
        let end = code
            .char_indices()
            .nth(cursor.primary.index.into())
            .map_or(code.len(), |v| v.0);
        let prefix = code[..end]
            .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default()
            .to_owned();
        if !prefix.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for suggestion in inputs
                    .iter()
                    .map(|p| p.key.as_str())
                    .chain(["uv", "time"])
                    .chain(FUNCTIONS.split_whitespace())
                    .filter(|s| s.starts_with(&prefix) && *s != prefix)
                    .take(4)
                {
                    if ui.small_button(suggestion).clicked() {
                        code.replace_range(end - prefix.len()..end, suggestion);
                        edit.response.request_focus();
                    }
                }
            });
        }
    }
}
impl GraphPanel {
    pub(super) fn inline_value(&mut self, i: usize, row: usize, value: V) {
        let node = &self.graph.nodes[i];
        if self.wgsl.as_ref().is_none_or(|d| d.id != node.id) {
            self.wgsl = Some(Draft::new(node));
        }
        if let Some(p) = self
            .wgsl
            .as_mut()
            .and_then(|d| d.inputs.iter_mut().find(|p| p.key == node.inputs[row]))
        {
            p.default = Some(value);
            self.choose(i, false);
            self.inspector = true;
        }
    }
    pub(super) fn selected_wgsl(&self) -> Option<usize> {
        let &i = self.selected.last()?;
        (self.graph.editable()
            && matches!(
                self.graph.nodes.get(i)?.operation.typed,
                Some(Op::Wgsl { .. })
            ))
        .then_some(i)
    }
    pub(super) fn wgsl_properties(&mut self, ui: &mut Ui, i: usize) {
        let node = &self.graph.nodes[i];
        if self.wgsl.as_ref().is_none_or(|d| d.id != node.id) {
            self.wgsl = Some(Draft::new(node));
        }
        let d = self.wgsl.as_mut().unwrap();
        ui.spacing_mut().item_spacing = vec2(6., 6.);
        ui.spacing_mut().interact_size.y = 22.;
        let mut reset = false;
        let mut apply = false;
        let dirty = d.changed(node);
        let check = d.operation().validate_expression();
        ui.horizontal(|ui| {
            let (icon, _) = ui.allocate_exact_size(vec2(18., 22.), Sense::hover());
            paint::symbol(
                ui.painter(),
                "wgsl",
                icon.center(),
                16.,
                color::ACCENT_HOVER,
            );
            ui.strong("WGSL");
            if dirty {
                ui.colored_label(paint::WARNING, "•");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, Icon::Close, 22., false).clicked() {
                    self.inspector = false;
                }
                let enabled = dirty && check.is_ok();
                let mut button =
                    egui::Button::new(RichText::new(tr("Apply changes")).color(color::ON_ACCENT))
                        .min_size(vec2(76., 24.));
                if enabled {
                    button = button.fill(color::ACCENT_DARK);
                }
                apply = ui.add_enabled(enabled, button).clicked();
                reset = ui
                    .add_enabled(
                        dirty,
                        egui::Button::new(tr("Revert")).frame_when_inactive(false),
                    )
                    .clicked();
            });
        });
        ui.horizontal(|ui| {
            let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            for (settings, name) in [(false, "Parameters"), (true, "Control settings")] {
                let active = settings == d.settings;
                let button = egui::Button::new(RichText::new(tr(name)).color(if active {
                    color::ON_ACCENT
                } else {
                    color::TEXT
                }))
                .fill(if active {
                    color::BUTTON_ON
                } else {
                    color::PANEL
                });
                if ui.add_sized([w, 26.], button).clicked() {
                    d.settings = settings;
                }
            }
        });
        ui.separator();
        if let Err(e) = &check {
            ui.colored_label(Color32::LIGHT_RED, e);
        } else if !d.error.is_empty() {
            ui.colored_label(Color32::LIGHT_RED, &d.error);
        }
        egui::ScrollArea::vertical()
            .id_salt(("wgsl", &node.id, d.settings))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width((ui.available_width() - 5.).max(1.));
                if !d.settings
                    && self.monitor.live()
                    && d.inputs.iter().any(|p| {
                        p.default.is_some()
                            && p.expose.unwrap_or(true)
                            && !self.graph.wires.iter().any(|(_, to)| {
                                to.node == i && node.inputs.get(to.row) == Some(&p.key)
                            })
                    })
                {
                    ui.label(
                        RichText::new(tr("Defaults only. Animate in Effect Controls."))
                            .small()
                            .color(color::TEXT),
                    );
                }
                let mut remove = None;
                let new_input =
                    d.settings && section(ui, "Input ports", d.inputs.len(), 32, "New input");
                if new_input {
                    let key = (1..)
                        .map(|i| format!("input{i}"))
                        .find(|k| !d.inputs.iter().any(|p| p.key == *k))
                        .unwrap();
                    d.inputs.push(input(key, PortType::Float));
                }
                let last = d.inputs.len().saturating_sub(1);
                for (j, p) in d.inputs.iter_mut().enumerate() {
                    let linked = self
                        .graph
                        .wires
                        .iter()
                        .any(|(_, to)| to.node == i && node.inputs.get(to.row) == Some(&p.key));
                    if !d.settings {
                        ui.push_id(("parameter", j), |ui| parameter(ui, p, linked));
                        continue;
                    }
                    let old = p.ty;
                    let state = port_block(
                        ui,
                        ("in", j),
                        &mut p.key,
                        &mut p.ty,
                        linked,
                        true,
                        new_input && j == last,
                    );
                    if state.remove {
                        remove = Some(j);
                    }
                    if old != p.ty {
                        if p.ty == PortType::Mat4 {
                            p.expose = None;
                            p.id = None;
                        }
                        if p.default.is_some() {
                            p.default = input(p.key.clone(), p.ty).default;
                        }
                        p.range = None;
                        p.choices = None;
                        p.control = None;
                    }
                    if state.open {
                        ui.push_id(("settings", j), |ui| {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(9, 3))
                                .show(ui, |ui| input_editor(ui, p, linked));
                        });
                    }
                }
                if let Some(j) = remove {
                    d.inputs.remove(j);
                }
                if d.settings {
                    ui.add_space(4.);
                    ui.separator();
                } else {
                    ui.strong(tr("Output expressions"));
                }
                let new_output =
                    d.settings && section(ui, "Output ports", d.outputs.len(), 16, "New output");
                if new_output {
                    let key = (1..)
                        .map(|i| format!("out{i}"))
                        .find(|k| !d.outputs.iter().any(|p| p.key == *k))
                        .unwrap();
                    d.outputs.push(Output {
                        key,
                        ty: PortType::Float,
                        expression: "0.0".into(),
                    });
                }
                remove = None;
                let last = d.outputs.len() - 1;
                for (j, p) in d.outputs.iter_mut().enumerate() {
                    let linked = self.graph.wires.iter().any(|(from, _)| {
                        from.node == i && node.outputs.get(from.row) == Some(&p.key)
                    });
                    let state = if d.settings {
                        port_block(
                            ui,
                            ("out", j),
                            &mut p.key,
                            &mut p.ty,
                            linked,
                            last > 0,
                            new_output && j == last,
                        )
                    } else {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16., 22.), Sense::hover());
                            paint::type_mark(
                                ui.painter(),
                                p.ty,
                                r.center(),
                                1.2,
                                paint::port_tint(p.ty),
                            );
                            ui.add(egui::Label::new(&p.key).truncate());
                        });
                        PortState {
                            remove: false,
                            open: true,
                        }
                    };
                    if state.remove {
                        remove = Some(j);
                    }
                    if state.open {
                        ui.push_id(("code", j), |ui| {
                            expression(ui, &mut p.expression, &d.inputs)
                        });
                    }
                }
                if let Some(j) = remove {
                    d.outputs.remove(j);
                }
            });
        let settings = d.settings;
        if reset {
            *d = Draft::new(node);
            d.settings = settings;
        } else if apply {
            let op = d.operation();
            match self.graph.set_wgsl(i, &op) {
                Ok(next) => {
                    self.edit(Ok(next));
                    if let Some(d) = self.wgsl.as_mut() {
                        d.error.clear();
                    }
                }
                Err(GraphError::Connection) => {
                    d.error = tr("Disconnect affected wires first").into()
                }
                Err(e) => d.error = message(e).into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parameter_labels_follow_effect_controls_in_both_languages() {
        let mut port = input("offset".into(), PortType::Vec3);
        port.name = Some("目标偏移".into());
        assert_eq!(input_name(&port, Lang::En), "offset");
        assert_eq!(input_name(&port, Lang::Zh), "目标偏移");
        port.english_name = Some("Target Offset".into());
        assert_eq!(input_name(&port, Lang::En), "Target Offset");
        assert_eq!(input_name(&port, Lang::Zh), "目标偏移");
        port.name = None;
        assert_eq!(input_name(&port, Lang::Zh), "Target Offset");
    }

    #[test]
    fn inline_edits_share_the_inspector_draft_until_apply() {
        let graph = Graph::parse(image_graph::SOLID)
            .unwrap()
            .add_node("wgsl", [0., 0.])
            .unwrap();
        let mut panel = GraphPanel::new(graph);
        let i = panel.graph.nodes.len() - 1;
        let before = panel.graph.source.clone();
        panel.inline_value(i, 0, V::Float(2.5));
        assert!(panel.inspector);
        assert_eq!(panel.selected_wgsl(), Some(i));
        assert_eq!(panel.graph.source, before);
        let draft = panel.wgsl.as_mut().unwrap();
        assert_eq!(draft.inputs[0].default, Some(V::Float(2.5)));
        draft.settings = true;
        egui::__run_test_ui(|ui| panel.wgsl_properties(ui, i));
        let op = panel.wgsl.as_ref().unwrap().operation();
        panel.edit(panel.graph.set_wgsl(i, &op));
        assert!(!panel.wgsl.as_ref().unwrap().changed(&panel.graph.nodes[i]));
        panel.history(false);
        assert_eq!(panel.graph.source, before);
    }
    #[test]
    fn inspector_edits_and_undo_preserve_graph() {
        let graph = Graph::parse(image_graph::SOLID)
            .unwrap()
            .add_node("wgsl:filter", [0., 0.])
            .unwrap();
        let mut panel = GraphPanel::new(graph);
        let i = panel.graph.nodes.len() - 1;
        panel.selected = vec![i];
        assert_eq!(panel.selected_wgsl(), Some(i));
        egui::__run_test_ui(|ui| panel.wgsl_properties(ui, i));
        let draft = panel.wgsl.as_mut().unwrap();
        assert!(!draft.changed(&panel.graph.nodes[i]));
        draft.outputs.push(Output {
            key: "amount".into(),
            ty: PortType::Float,
            expression: "gain * source.a".into(),
        });
        assert!(draft.changed(&panel.graph.nodes[i]));
        let operation = draft.operation();
        panel.edit(panel.graph.set_wgsl(i, &operation));
        assert_eq!(panel.graph.nodes[i].outputs, ["color", "amount"]);
        panel.history(false);
        assert_eq!(panel.graph.nodes[i].outputs, ["color"]);
        assert!(panel.wgsl.is_none());
    }
}
