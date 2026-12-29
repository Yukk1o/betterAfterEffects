//! Local port draft. Only the Apply button replaces the graph (one undo entry).
use super::*;
use image_graph::{
    Operation as Op, PortValue as V, WgslControl as ControlKind, WgslInput as Input,
    WgslOutput as Output,
};

pub(super) struct Draft {
    id: String,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    error: String,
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
        default: Some(value),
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
    fn operation(&self) -> Op {
        Op::Wgsl {
            input: false,
            expression: None,
            inputs: self.inputs.clone(),
            outputs: self.outputs.clone(),
        }
    }
}
fn port_row(ui: &mut Ui, key: &mut String, ty: &mut PortType) -> bool {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(key).desired_width((ui.available_width() - 122.).max(50.)),
        );
        egui::ComboBox::from_id_salt("port-type")
            .width(76.)
            .selected_text(match ty {
                PortType::Float => "float",
                PortType::Vec2 => "vec2",
                PortType::Vec3 => "vec3",
                _ => "color",
            })
            .show_ui(ui, |ui| {
                for (kind, name) in [
                    (PortType::Float, "float"),
                    (PortType::Vec2, "vec2"),
                    (PortType::Vec3, "vec3"),
                    (PortType::Color, "color"),
                ] {
                    ui.selectable_value(ty, kind, name);
                }
            });
        ui.small_button("×").on_hover_text(tr("Delete")).clicked()
    })
    .inner
}
fn scalar(ui: &mut Ui, p: &mut Input) {
    let mut kind = p.control.unwrap_or_default();
    let names = [
        (ControlKind::Slider, "Slider"),
        (ControlKind::Angle, "Angle"),
        (ControlKind::Checkbox, "Checkbox"),
        (ControlKind::Popup, "Popup"),
    ];
    egui::ComboBox::from_id_salt("control")
        .selected_text(tr(names.iter().find(|a| a.0 == kind).unwrap().1))
        .show_ui(ui, |ui| {
            for (k, label) in names {
                ui.selectable_value(&mut kind, k, tr(label));
            }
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
    let Some(V::Float(v)) = &mut p.default else {
        return;
    };
    match kind {
        ControlKind::Checkbox => {
            let mut b = *v > 0.;
            if ui.checkbox(&mut b, tr("Default value")).changed() {
                *v = if b { 1. } else { 0. };
            }
        }
        ControlKind::Popup => {
            let choices = p.choices.get_or_insert_with(Vec::new);
            let mut text = choices.join("\n");
            ui.small(tr("Options (one per line)"));
            if ui
                .add(egui::TextEdit::multiline(&mut text).desired_rows(2))
                .changed()
            {
                *choices = text.split('\n').map(str::to_owned).collect();
            }
            egui::ComboBox::from_id_salt("choice")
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
            ui.add(egui::DragValue::new(v).suffix("°").speed(0.5));
        }
        ControlKind::Slider => {
            let extent = (v.abs() * 2.).max(1.);
            let mut range = p.range.unwrap_or([-extent, extent]);
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for (x, name) in range.iter_mut().zip(["Minimum", "Maximum"]) {
                    if ui
                        .add(
                            egui::DragValue::new(x)
                                .speed(0.05)
                                .prefix(format!("{} ", tr(name))),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                }
            });
            if changed {
                p.range = Some(range);
            }
            if range[0] < range[1] {
                ui.add(
                    egui::Slider::new(v, range[0]..=range[1]).clamping(egui::SliderClamping::Edits),
                );
            }
        }
    }
}
fn input_editor(ui: &mut Ui, p: &mut Input, linked: bool) {
    if linked {
        ui.colored_label(color::ACCENT, tr("Connected"));
    }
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
    let Some(value) = &mut p.default else { return };
    match value {
        V::Float(_) => scalar(ui, p),
        V::Color(v) => {
            gradient::swatch(ui, "Color", v);
        }
        V::Vec2(v) => numbers(ui, v),
        V::Vec3(v) => numbers(ui, v),
    }
    let mut public = p.expose.unwrap_or(true);
    if ui.checkbox(&mut public, tr("Expose in plugin")).changed() {
        p.expose = Some(public);
    }
    if public {
        let mut name = p.name.clone().unwrap_or_default();
        if ui
            .add(egui::TextEdit::singleline(&mut name).hint_text(tr("Display name")))
            .changed()
        {
            p.name = (!name.is_empty()).then_some(name);
        }
    }
}
fn numbers(ui: &mut Ui, v: &mut [f32]) {
    ui.horizontal_wrapped(|ui| {
        for x in v {
            ui.add(egui::DragValue::new(x).speed(0.01));
        }
    });
}

const FUNCTIONS: &str = "vec2f vec3f vec4f sin cos abs fract floor ceil sqrt saturate exp sign round length normalize dot distance min max pow step atan2 mix clamp smoothstep";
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
        .desired_rows(3)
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
        ui.strong(tr("WGSL inputs"));
        let mut remove = None;
        for (j, p) in d.inputs.iter_mut().enumerate() {
            ui.push_id(("in", j), |ui| {
                let old = p.ty;
                if port_row(ui, &mut p.key, &mut p.ty) {
                    remove = Some(j);
                }
                if old != p.ty {
                    p.default = input(p.key.clone(), p.ty).default;
                    p.range = None;
                    p.choices = None;
                    p.control = None;
                }
                let linked = self
                    .graph
                    .wires
                    .iter()
                    .any(|(_, to)| to.node == i && node.inputs.get(to.row) == Some(&p.key));
                input_editor(ui, p, linked);
                ui.separator();
            });
        }
        if let Some(j) = remove {
            d.inputs.remove(j);
        }
        if d.inputs.len() < 32 && ui.button(tr("New input")).clicked() {
            let key = (1..)
                .map(|i| format!("input{i}"))
                .find(|k| !d.inputs.iter().any(|p| p.key == *k))
                .unwrap();
            d.inputs.push(input(key, PortType::Float));
        }
        ui.strong(tr("WGSL outputs"));
        remove = None;
        for (j, p) in d.outputs.iter_mut().enumerate() {
            ui.push_id(("out", j), |ui| {
                if port_row(ui, &mut p.key, &mut p.ty) {
                    remove = Some(j);
                }
                expression(ui, &mut p.expression, &d.inputs);
            });
        }
        if let Some(j) = remove {
            d.outputs.remove(j);
        }
        if d.outputs.len() < 16 && ui.button(tr("New output")).clicked() {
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
        let op = d.operation();
        let check = op.validate_expression();
        if let Err(e) = &check {
            ui.colored_label(Color32::LIGHT_RED, e);
        } else if !d.error.is_empty() {
            ui.colored_label(Color32::LIGHT_RED, &d.error);
        }
        let mut apply = false;
        let mut reset = false;
        ui.horizontal_wrapped(|ui| {
            apply = ui
                .add_enabled(check.is_ok(), egui::Button::new(tr("Apply ports")))
                .clicked();
            reset = ui.button(tr("Revert draft")).clicked();
        });
        if reset {
            self.wgsl = None;
        } else if apply {
            match self.graph.set_wgsl(i, &op) {
                Ok(next) => {
                    self.wgsl = None;
                    self.edit(Ok(next));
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
        draft.outputs.push(Output {
            key: "amount".into(),
            ty: PortType::Float,
            expression: "gain * source.a".into(),
        });
        let operation = draft.operation();
        panel.edit(panel.graph.set_wgsl(i, &operation));
        assert_eq!(panel.graph.nodes[i].outputs, ["color", "amount"]);
        panel.history(false);
        assert_eq!(panel.graph.nodes[i].outputs, ["color"]);
        assert!(panel.wgsl.is_none());
    }
}
