//! Bridge between the portable graph compiler and BAE effect instances.
pub use bae_graph_core::*;
mod controls;
pub use controls::{Field, Layout, gradient_kind, uniform_value};

/// Stable identity shared by commands, animation evaluation and rendering.
pub const MATCH_NAME: &str = "BAE Image Graph";

/// Convert normalized graph defaults to the layer's pixel coordinates.
pub fn instance_value(plan: Plan, control: Control, size: [f64; 2]) -> Option<crate::Value> {
    if !plan.published(control) {
        return None;
    }
    let values = control.components(plan.gradient?).map(f64::from);
    Some(match control {
        Control::ColorA | Control::ColorB => crate::Value::Color(values),
        Control::Start | Control::End => {
            crate::Value::Vec2([values[0] * size[0], values[1] * size[1]])
        }
        Control::Falloff => crate::Value::Float(values[0].clamp(0.001, 1000.0)),
    })
}
