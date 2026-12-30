//! Compare graph output with the renderer's own reference projection. Use a
//! smaller, 2D layer to distinguish full composition and input resolutions.
use super::*;
use bae_model::effect::image_graph::{CAMERA_TARGET, SOLID};
use bae_render::{Camera, RenderComp, camera::OrthoView};
use glam::{DMat4, DVec2, DVec3};

fn scene(fx: &mut Fx, source: &[u8]) -> RenderComp {
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [40, 24]);
    fx.run(
        "node_graph.apply",
        json!({"layer":layer,"source":text(source)}),
    );
    fx.eval.evaluate(&fx.stage, &comp, Time::ZERO).unwrap()
}

fn read(renderer: &mut Renderer, comp: &RenderComp) -> [u8; 4] {
    let frame = renderer.render_frame(comp, &RenderRequest::full()).unwrap();
    let data = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    data.pixel(32, 16).try_into().unwrap()
}

fn projection_graph() -> Vec<u8> {
    let mut g: Json = serde_json::from_slice(CAMERA_TARGET).unwrap();
    g["nodes"][1]["operation"]["inputs"][1]["default"] = json!([6., -3., 0.]);
    // Encode the three outputs in RGB so the same pixel can be sampled for
    // perspective, near-clipped and orthographic cameras.
    let polar = &mut g["nodes"][3]["operation"];
    polar["outputs"] =
        json!([{"key":"result","type":"color","expression":"vec4f(center, visible, 1.0)"}]);
    g["nodes"].as_array_mut().unwrap().remove(4);
    let edges = g["connections"].as_array_mut().unwrap();
    edges.truncate(6);
    edges.push(
        json!({"from":{"node":"polar","port":"result"},"to":{"node":"output","port":"color"}}),
    );
    serde_json::to_vec(&g).unwrap()
}

#[test]
fn projection_tracks_camera_at_the_same_time_and_matches_bae() {
    let mut fx = Fx::new();
    let mut comp = scene(&mut fx, &projection_graph());
    let Some(renderer) = fx.renderer.as_mut() else {
        return;
    };
    let point = DVec3::new(38., 13., 0.);
    let size = DVec2::new(64., 32.);
    let translated =
        |x, y, z, zoom| Camera::new(DMat4::from_translation(DVec3::new(x, y, z)), zoom);
    let rotated = DMat4::from_translation(DVec3::new(27., 17., -70.))
        * DMat4::from_rotation_y(0.08)
        * DMat4::from_rotation_z(0.34)
        * DMat4::from_scale(DVec3::new(1.2, 0.7, 1.1));
    for camera in [
        None,
        Some(translated(32., 16., -90., 75.)),
        Some(translated(32., 16., -90., 140.)),
        Some(Camera::new(rotated, 72.)),
        Some(translated(-50., 16., -90., 110.)),
        Some(translated(38., 13., -1., 90.)),
        Some(translated(38., 13., -0.5, 90.)),
        Some(translated(38., 13., 0., 90.)),
        Some(translated(38., 13., 90., 90.)),
        Some(Camera::orthographic(
            OrthoView::Front,
            DVec3::new(32., 16., 20.),
            1.5,
        )),
        None,
    ] {
        comp.camera = camera;
        let projected = comp.view_camera().project(point, size);
        let uv = projected.map_or(DVec2::splat(0.5), |v| v / size);
        let inside =
            projected.is_some() && uv.cmpge(DVec2::ZERO).all() && uv.cmple(DVec2::ONE).all();
        close(
            read(renderer, &comp),
            [uv.x, uv.y, if inside { 1. } else { 0. }, 1.],
            2,
            "camera projection",
        );
    }

    // A retained camera participates in both the frame and effect cache keys.
    comp.default_camera = Some(translated(38., 13., -100., 100.));
    let centered = renderer.content_hash(&comp);
    close(
        read(renderer, &comp),
        [0.5, 0.5, 1., 1.],
        2,
        "retained camera",
    );
    comp.default_camera = Some(translated(22., 13., -100., 100.));
    assert_ne!(centered, renderer.content_hash(&comp));
    close(
        read(renderer, &comp),
        [0.75, 0.5, 1., 1.],
        2,
        "changed retained camera",
    );
}

fn camera_channels(expression: &str) -> Vec<u8> {
    let mut g: Json = serde_json::from_slice(SOLID).unwrap();
    g["format_version"] = json!(6);
    let ports = [
        ("position", "vec3"),
        ("forward", "vec3"),
        ("up", "vec3"),
        ("right", "vec3"),
        ("zoom", "float"),
        ("focal_mm", "float"),
        ("active", "float"),
        ("resolution", "vec2"),
        ("view", "mat4"),
        ("projection", "mat4"),
        ("view_projection", "mat4"),
    ];
    let inputs: Vec<_> = ports
        .iter()
        .map(|&(k, t)| json!({"key":k,"type":t}))
        .collect();
    let mut edges: Vec<_> = ports
        .iter()
        .map(|&(k, _)| {
            json!({
                "from":{"node":"eye","port":k},"to":{"node":"read","port":k}
            })
        })
        .collect();
    edges.push(json!({"from":{"node":"read","port":"rgba"},"to":{"node":"out","port":"color"}}));
    g["nodes"] = json!([
        {"id":"eye","version":1,"position":[0,0],"operation":{"kind":"camera"}},
        {"id":"read","version":1,"position":[240,0],"operation":{"kind":"wgsl","inputs":inputs,
            "outputs":[{"key":"rgba","type":"color","expression":expression}]}},
        {"id":"out","version":1,"position":[480,0],"operation":{"kind":"color_output"}}
    ]);
    g["connections"] = json!(edges);
    serde_json::to_vec(&g).unwrap()
}

#[test]
fn wgsl_reads_lens_axes_and_column_major_matrices() {
    for (expr, expected) in [
        (
            "vec4f(position.x / resolution.x, position.y / resolution.y, -position.z / 160.0, 1.0)",
            [0.375, 0.25, 0.5, 1.],
        ),
        (
            "vec4f(zoom / 128.0, focal_mm / 72.0, active, 1.0)",
            [0.5, 0.5, 1., 1.],
        ),
        ("vec4f(forward.z, right.y, up.x, 1.0)", [1., 1., 1., 1.]),
        (
            "vec4f((projection * view * vec4f(24.0,18.0,0.0,1.0)).x / 80.0, view_projection[1].x / 4.0, -view[3].x / 16.0, 1.0)",
            [0.25, 0.5, 0.5, 1.],
        ),
    ] {
        let mut fx = Fx::new();
        let mut comp = scene(&mut fx, &camera_channels(expr));
        let Some(renderer) = fx.renderer.as_mut() else {
            return;
        };
        let world = DMat4::from_translation(DVec3::new(24., 8., -80.))
            * DMat4::from_rotation_z(std::f64::consts::FRAC_PI_2);
        comp.camera = Some(Camera::new(world, 64.));
        close(read(renderer, &comp), expected, 2, expr);
    }
}

#[test]
fn default_lens_respects_pixel_aspect_and_plain_graphs_ignore_the_camera() {
    let mut fx = Fx::new();
    let mut comp = scene(
        &mut fx,
        &camera_channels("vec4f(zoom / 200.0, focal_mm / 150.0, active, 1.0)"),
    );
    let mut plain = scene(&mut fx, SOLID);
    let Some(renderer) = fx.renderer.as_mut() else {
        return;
    };
    for aspect in [1., 1.5, 0.5] {
        comp.pixel_aspect = aspect;
        let zoom = comp.view_camera().zoom;
        close(
            read(renderer, &comp),
            [zoom / 200., zoom * 36. / 64. / 150., 0., 1.],
            2,
            "default camera",
        );
    }
    let hash = renderer.content_hash(&plain);
    plain.camera = Some(Camera::default_for(64, 32, 1.));
    assert_eq!(hash, renderer.content_hash(&plain));
}
