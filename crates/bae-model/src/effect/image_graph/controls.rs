//! Instance-specific parameter definitions for the editor, commands and evaluator.
//! The registered effect is shared. Never register an individual graph globally.
use super::{Control, MATCH_NAME, Type, WgslControl, WgslParam, checked_program, instance_value};
use crate::{Bytes, EffectDef, EffectParamDef, ParamFlags, ParamKind, PrimView, Value};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug)]
pub struct Field {
    /// The owning WGSL node. Gradient parameters are graph-wide.
    pub node: Option<String>,
    pub port: String,
    pub param: EffectParamDef,
    pub zh: String,
    /// Kept separate for controls with incompatible animation semantics,
    /// including when an explicit WGSL id reuses a retired gradient id.
    pub archive: String,
}

#[derive(Debug, Default)]
pub struct Layout {
    pub fields: Vec<Field>,
    /// The original gradient pick whip wrote numeric references to the five
    /// registered slots, even when only some of them were published. Keep those
    /// slots reserved. WGSL controls follow in their authored order.
    pub expression_ids: Vec<u32>,
    definitions: [OnceLock<Arc<EffectDef>>; 2],
}

type Cached = Result<Arc<Layout>, String>;
static CACHE: Mutex<Vec<(Bytes, Cached)>> = Mutex::new(Vec::new());

impl Layout {
    /// Sources are immutable and shared by stage snapshots. Keep the cache
    /// bounded, including invalid data. Never lock it while compiling a graph.
    pub fn load(source: &Bytes) -> Cached {
        if source.len() > 256 * 1024 {
            return Err("image graph exceeds 256 KiB".into());
        }
        if let Some((_, layout)) = CACHE.lock().unwrap().iter().find(|(s, _)| s == source) {
            return layout.clone();
        }
        let layout = Self::build(source).map(Arc::new);
        let mut cache = CACHE.lock().unwrap();
        if cache.len() == 16 {
            let _ = cache.remove(0);
        }
        cache.push((source.clone(), layout.clone()));
        layout
    }

    pub fn of(view: &PrimView<'_>) -> Option<Arc<Self>> {
        if view.value("match_name")?.as_str()? != MATCH_NAME {
            return None;
        }
        let Value::Bytes(source) = view.value(crate::effect::STATE_ATTR)? else {
            return None;
        };
        Self::load(source).ok()
    }

    /// Source-only WGSL projects have no parameter attributes until the first
    /// edit. Sampling, starting a stopwatch and evaluating `value` must agree.
    pub fn port_default(view: &PrimView<'_>, attr: &str) -> Option<Value> {
        let id = crate::effect::param_id(attr)?;
        let layout = Self::of(view)?;
        let field = layout.field(id)?;
        field.node.as_ref()?;
        field.param.default.clone()
    }

    fn build(source: &[u8]) -> Result<Self, String> {
        let program = checked_program(source)?;
        let mut fields = Vec::new();
        let mut expression_ids = Vec::new();
        if program.plan.gradient.is_some() {
            expression_ids.extend(Control::ALL.map(|c| c as u32));
        }
        for control in Control::ALL {
            let Some(default) = instance_value(program.plan, control, [1.; 2]) else {
                continue;
            };
            let (en, zh) = control.names();
            fields.push(Field {
                node: None,
                port: control.port().into(),
                param: EffectParamDef {
                    id: control as u32,
                    name: en.into(),
                    match_name: Some(format!("{MATCH_NAME}-{:04}", control as u32)),
                    kind: gradient_kind(control),
                    default: Some(default),
                    flags: ParamFlags {
                        relative_default: matches!(control, Control::Start | Control::End),
                        ..Default::default()
                    },
                },
                zh: zh.into(),
                archive: format!("graph:retired:{}", control.port()),
            });
        }
        for input in &program.controls {
            fields.push(Field::wgsl(input)?);
            expression_ids.push(input.id);
        }
        Ok(Self {
            fields,
            expression_ids,
            ..Default::default()
        })
    }

    pub fn field(&self, id: u32) -> Option<&Field> {
        self.fields.iter().find(|f| f.param.id == id)
    }

    pub fn position(&self, id: u32) -> Option<usize> {
        self.expression_ids
            .iter()
            .position(|&i| i == id)
            .map(|i| i + 1)
    }

    /// Match names are suitable for references that survive a reorder or rename.
    pub fn id(&self, name: &str) -> Option<u32> {
        let f = self
            .fields
            .iter()
            .find(|f| f.param.match_name.as_deref() == Some(name))
            .or_else(|| {
                self.fields
                    .iter()
                    .find(|f| f.param.name == name || f.zh == name)
            })?;
        Some(f.param.id)
    }

    /// Produced lazily in the requested UI language. Names authored in a graph
    /// are already localized. IDs and defaults stay identical in both copies.
    pub fn definition(&self, base: &EffectDef, chinese: bool) -> Arc<EffectDef> {
        self.definitions[usize::from(chinese)]
            .get_or_init(|| {
                let mut def = base.clone();
                def.params = self
                    .fields
                    .iter()
                    .map(|field| {
                        let mut param = field.param.clone();
                        if chinese {
                            param.name.clone_from(&field.zh);
                        }
                        param
                    })
                    .collect();
                Arc::new(def)
            })
            .clone()
    }
}

fn slider(min: f64, max: f64, visible_max: f64) -> ParamKind {
    ParamKind::Slider {
        valid_min: min,
        valid_max: max,
        slider_min: min,
        slider_max: visible_max,
        precision: 3,
        integer: false,
        display: "none".into(),
    }
}

pub fn gradient_kind(control: Control) -> ParamKind {
    match control {
        Control::ColorA | Control::ColorB => ParamKind::Color,
        Control::Start | Control::End => ParamKind::Point,
        Control::Falloff => slider(0.001, 1000., 5.),
    }
}

impl Field {
    fn wgsl(input: &WgslParam) -> Result<Self, String> {
        let port = &input.input;
        let value = input.default.map(f64::from);
        let [x, y, z, _] = value;
        let (tag, kind, default) = match port.ty {
            Type::Float => match port.control.unwrap_or_default() {
                WgslControl::Slider => {
                    let [lo, hi] = port.limits(input.default[0]).map(f64::from);
                    ("slider", slider(lo, hi, hi), Value::Float(x))
                }
                WgslControl::Angle => ("angle", ParamKind::Angle, Value::Float(x)),
                WgslControl::Checkbox => ("checkbox", ParamKind::Checkbox, Value::Bool(x != 0.)),
                WgslControl::Popup => (
                    "popup",
                    ParamKind::Popup {
                        options: port.choices.clone().ok_or("missing popup options")?,
                    },
                    Value::Int(x as i64),
                ),
            },
            Type::Color => ("color", ParamKind::Color, Value::Color(value)),
            Type::Vec2 => ("point", ParamKind::Point, Value::Vec2([x, y])),
            Type::Vec3 => ("point3d", ParamKind::Point3d, Value::Vec3([x, y, z])),
            Type::Mat4 | Type::Image => {
                return Err("connection-only ports cannot be effect parameters".into());
            }
        };
        let (en, zh) = input.names();
        let id = input.id;
        Ok(Self {
            node: Some(input.node.clone()),
            port: port.key.clone(),
            param: EffectParamDef {
                id,
                name: en.into(),
                match_name: Some(format!("{MATCH_NAME}-{id:04}")),
                flags: ParamFlags {
                    collapsed: matches!(kind, ParamKind::Slider { .. }),
                    ..Default::default()
                },
                kind,
                default: Some(default),
            },
            zh: zh.into(),
            archive: format!("graph:retired:wgsl:{id}:{tag}"),
        })
    }
}

/// The desktop shader and the node monitor both consume layer-space values.
/// Use the same menu indexing, checkbox conversion and slider bounds as a
/// declarative plug-in. Never mutate cached constants or graph defaults.
pub fn uniform_value(control: &WgslParam, value: Option<&Value>) -> [f32; 4] {
    let Some(value) = value else {
        return control.default;
    };
    let input = &control.input;
    let result = match (input.ty, value) {
        (Type::Float, _) => {
            let kind = input.control.unwrap_or_default();
            let n = match (kind, value) {
                (WgslControl::Checkbox, Value::Bool(on)) => f32::from(*on),
                _ => match value.as_f64() {
                    Some(n) if n.is_finite() => n as f32,
                    _ => return control.default,
                },
            };
            let x = match kind {
                WgslControl::Slider => {
                    let [lo, hi] = input.limits(control.default[0]);
                    n.clamp(lo, hi)
                }
                WgslControl::Angle => n,
                WgslControl::Checkbox => f32::from(n != 0.),
                WgslControl::Popup => n
                    .round()
                    .clamp(1., input.choices.as_ref().map_or(1, Vec::len) as f32),
            };
            [x, 0., 0., 0.]
        }
        (Type::Color, Value::Color(c)) => c.map(|n| n as f32),
        (Type::Vec2, Value::Vec2([x, y])) => [*x as f32, *y as f32, 0., 0.],
        (Type::Vec3, Value::Vec3([x, y, z])) => [*x as f32, *y as f32, *z as f32, 0.],
        _ => return control.default,
    };
    if result.iter().all(|v| v.is_finite()) {
        result
    } else {
        control.default
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PRISM_DIAL, PULSE_PORTS};
    use super::*;

    #[test]
    fn active_ports_resolve_by_localized_name_and_stable_id() {
        let layout = Layout::load(&Bytes::from(PRISM_DIAL.to_vec())).unwrap();
        for (i, field) in layout.fields.iter().enumerate() {
            let id = field.param.id;
            assert_eq!(layout.position(id), Some(i + 1));
            assert_eq!(layout.id(&field.zh), Some(id));
            assert_eq!(layout.id(&field.param.name), Some(id));
            assert_eq!(
                layout.id(field.param.match_name.as_deref().unwrap()),
                Some(id)
            );
        }
        assert_eq!(layout.id("Center"), None);
        assert_eq!(layout.position(1), None);
        assert!(Layout::load(&Bytes::from(vec![0; 256 * 1024 + 1])).is_err());
    }

    #[test]
    fn uniform_values_keep_point_units_and_enforce_control_domains() {
        let program = checked_program(PRISM_DIAL).unwrap();
        let scalar = |port: &str, value| {
            let p = program
                .controls
                .iter()
                .find(|p| p.input.key == port)
                .unwrap();
            uniform_value(p, Some(&value))[0]
        };
        assert_eq!(scalar("rate", Value::Float(9.)), 6.);
        assert_eq!(scalar("angle", Value::Float(-450.)), -450.);
        assert_eq!(scalar("flip", Value::Bool(true)), 1.);
        assert_eq!(scalar("bands", Value::Int(0)), 1.);
        assert_eq!(scalar("bands", Value::Int(30)), 3.);
        let program = checked_program(PULSE_PORTS).unwrap();
        for p in &program.controls {
            assert_eq!(uniform_value(p, None), p.default);
            assert_eq!(uniform_value(p, Some(&Value::Float(f64::NAN))), p.default);
            let (value, expected) = match p.input.key.as_str() {
                "center" => (Value::Vec2([960., 540.]), [960., 540., 0., 0.]),
                "phase" => (Value::Vec3([-1., 2., 0.25]), [-1., 2., 0.25, 0.]),
                "tint" => (Value::Color([0.25, 1., 2., 0.5]), [0.25, 1., 2., 0.5]),
                "rate" => continue,
                _ => unreachable!(),
            };
            assert_eq!(uniform_value(p, Some(&value)), expected);
        }
    }
}
