//! One uniform layout for the native effect and both node monitors.
use bae_model::effect::image_graph::camera::{Values, default_values};
use bae_render::{Camera, camera::Projection};

/// Encode an evaluated composition camera. Compute the inverse before narrowing
/// to f32, so a scaled or parented camera projects the same way as the renderer.
pub fn graph_camera(camera: &Camera, active: bool, size: [u32; 2]) -> Values {
    let lens = match camera.projection {
        Projection::Perspective => camera.zoom.max(1e-9),
        Projection::Orthographic { scale } => -scale.max(1e-9),
    };
    let world = camera.world;
    let determinant = world.determinant();
    if !determinant.is_finite() || determinant == 0. {
        return default_values(size);
    }
    let position = world.w_axis;
    let view = camera.view();
    let mut values = [[0.; 4]; 7];
    for i in 0..3 {
        let axis = world.col(i).truncate().normalize_or_zero();
        values[i] = axis.extend(position[i]).as_vec4().to_array();
        values[i + 3] = view.row(i).as_vec4().to_array();
    }
    values[6] = [
        size[0].max(1) as f32,
        size[1].max(1) as f32,
        lens as f32,
        if active { 1. } else { 0. },
    ];
    if values.as_flattened().iter().all(|x| x.is_finite()) {
        values
    } else {
        default_values(size)
    }
}
