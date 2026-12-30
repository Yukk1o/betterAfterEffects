use super::*;
use bae_model::effect::{
    STATE_ATTR,
    image_graph::{EXAMPLE, INVERT, MATCH_NAME, compile},
};
use bae_render::{RenderPurpose, Resolution};

mod camera;
mod controls;

fn text(data: &[u8]) -> &str {
    std::str::from_utf8(data).unwrap()
}

#[test]
fn image_graph_uses_named_ports_and_rejects_unknown_work() {
    let mut doc: Json = serde_json::from_slice(EXAMPLE).unwrap();
    doc["nodes"].as_array_mut().unwrap().reverse();
    doc["connections"].as_array_mut().unwrap().reverse();
    assert_eq!(compile(doc.to_string().as_bytes()), compile(EXAMPLE));
    assert!(compile(EXAMPLE).unwrap().gradient.is_some());
    assert!(compile(INVERT).unwrap().invert);
    for (ptr, value) in [
        ("/nodes/1/input_defaults/a/type", json!("float")),
        ("/nodes/1/input_defaults/b/value/2", json!(null)),
        ("/nodes/1/operation/mode", json!("unknown")),
        ("/connections/0/from/port", json!("factor")),
        ("/connections/0/to/node", json!("gradient")),
        ("/format", json!("msgraph")),
        ("/working_space", json!("unknown")),
        ("/public_parameters", json!([{}])),
    ] {
        let mut bad = doc.clone();
        *bad.pointer_mut(ptr).unwrap() = value;
        assert!(compile(bad.to_string().as_bytes()).is_none(), "{ptr}");
    }
    assert!(compile(text(INVERT).replace("\"input\"", "\"source\"").as_bytes()).is_none());
}

#[test]
fn image_graph_applies_updates_undoes_and_reopens() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.0, 1.0, 0.0], [64, 32]);
    let add = fx.run(
        "node_graph.apply",
        json!({"layer":layer, "source":text(EXAMPLE)}),
    );
    let effect = p(add["effects"][0].as_str().unwrap());
    let mut doc: Json = serde_json::from_slice(EXAMPLE).unwrap();
    let d = &mut doc["nodes"][1]["input_defaults"];
    d["start"]["value"] = json!([0.25, 0.5]);
    d["end"]["value"] = json!([0.75, 0.5]);
    d["a"]["value"] = json!([1.0, 0.0, 0.0, 0.5]);
    d["b"]["value"] = json!([0.0, 0.0, 1.0, 0.5]);
    d["falloff"]["value"] = json!(2.0);
    let source = doc.to_string();
    let before = fx.pixel(&comp, 0, 16);
    if let Some(pixel) = before {
        close(pixel, [0.107, 0.301, 0.795, 1.0], 2, "initial");
    }
    fx.run(
        "node_graph.apply",
        json!({"layer":layer, "effect":effect, "source":source}),
    );
    assert_eq!(
        bae_motion::effect::effects_of(&fx.stage, &layer),
        std::slice::from_ref(&effect)
    );
    let after = fx.pixel(&comp, 0, 16);
    if let Some(pixel) = after {
        close(pixel, [1.0, 0.0, 0.0, 0.5], 2, "update");
    }
    fx.undo();
    assert_eq!(fx.pixel(&comp, 0, 16), before);
    let event = fx.stage.redo(&fx.author).unwrap();
    fx.invalidate(&event);
    assert_eq!(fx.pixel(&comp, 0, 16), after);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph.bae");
    Project::from_stage(fx.stage).save_as(&path).unwrap();
    let mut reopened = Fx::new();
    reopened.stage = Project::open(&path).unwrap().stage;
    assert_eq!(
        reopened.stage.prim(&effect).unwrap().value(STATE_ATTR),
        Some(&bae_model::Value::Bytes(source.into_bytes().into()))
    );
    if let Some(renderer) = &mut reopened.renderer {
        let rc = reopened
            .eval
            .evaluate(&reopened.stage, &comp, Time::ZERO)
            .unwrap();
        for (resolution, width) in [(Resolution::Full, 64), (Resolution::Half, 32)] {
            let request = RenderRequest {
                resolution,
                purpose: RenderPurpose::Final,
                ..RenderRequest::full()
            };
            let frame = renderer.render_frame(&rc, &request).unwrap();
            let data = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
            for x in 0..width {
                let t = (((x as f64 + 0.5) / width as f64 - 0.25) * 2.0)
                    .clamp(0., 1.)
                    .powi(2);
                close(
                    data.pixel(x, 4).try_into().unwrap(),
                    [1.0 - t, 0.0, t, 0.5],
                    3,
                    "reopened gradient",
                );
            }
        }
    }
    reopened.run(
        "node_graph.apply",
        json!({"layer":layer, "source":text(INVERT)}),
    );
    if let Some(pixel) = reopened.pixel(&comp, 0, 16) {
        close(
            pixel,
            [0.0, 1.0, 1.0, 0.5],
            2,
            "invert reads preceding gradient",
        );
    }
    reopened.undo();
    assert_eq!(reopened.pixel(&comp, 0, 16), after);
}

#[test]
fn image_graph_canvas_rewire_persists_only_complete_edits() {
    use bae_motion::node_graph::{Graph, Socket};
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.0; 3], [64, 32]);
    let effect = fx.apply(&layer, MATCH_NAME);
    let port = |node| Socket { node, row: 0 };
    let draft = Graph::parse(EXAMPLE)
        .unwrap()
        .add_node("color_math", [460.0, 140.0])
        .unwrap()
        .connect(port(1), port(3))
        .unwrap();
    let apply = |source: &str| json!({"layer":layer, "effect":effect, "source":source});
    assert!(
        fx.reg
            .execute(
                &mut fx.stage,
                &fx.author,
                "node_graph.apply",
                apply(&draft.source)
            )
            .is_err()
    );
    assert_eq!(
        fx.stage.prim(&effect).unwrap().value(STATE_ATTR),
        Some(&bae_model::Value::Bytes(EXAMPLE.to_vec().into()))
    );
    let graph = draft
        .connect(port(3), port(2))
        .unwrap()
        .move_node(2, [840.0, 0.0])
        .unwrap();
    fx.run("node_graph.apply", apply(&graph.source));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rewired.bae");
    Project::from_stage(fx.stage).save_as(&path).unwrap();
    let mut reopened = Fx::new();
    reopened.stage = Project::open(&path).unwrap().stage;
    let Some(bae_model::Value::Bytes(bytes)) =
        reopened.stage.prim(&effect).unwrap().value(STATE_ATTR)
    else {
        panic!("missing graph state");
    };
    let result = Graph::parse(bytes).unwrap();
    assert_eq!(result.nodes[2].position, [840.0, 0.0]);
    assert_eq!(result.wires, graph.wires);
    assert!(result.plan.unwrap().invert);
    if let Some(pixel) = reopened.pixel(&comp, 0, 16) {
        close(pixel, [0.893, 0.699, 0.205, 1.0], 2, "rewired gradient");
    }
}

#[test]
fn image_graph_duplicate_edits_are_independent() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.0; 3], [64, 32]);
    let first = fx.apply(&layer, MATCH_NAME);
    let duplicate = fx.run("effect.duplicate", json!({"effects":[first]}));
    let copy = p(duplicate["effects"][0].as_str().unwrap());
    let flipped = bae_motion::node_graph::Graph::parse(EXAMPLE)
        .unwrap()
        .toggle_invert()
        .unwrap();
    fx.run(
        "node_graph.apply",
        json!({"layer":layer, "effect":copy, "source":flipped.source}),
    );
    assert_eq!(
        fx.stage.prim(&first).unwrap().value(STATE_ATTR),
        Some(&bae_model::Value::Bytes(EXAMPLE.to_vec().into()))
    );
    if let Some(pixel) = fx.pixel(&comp, 0, 16) {
        close(pixel, [0.893, 0.699, 0.205, 1.0], 2, "inverted copy");
    }
    fx.undo();
    if let Some(pixel) = fx.pixel(&comp, 0, 16) {
        close(pixel, [0.107, 0.301, 0.795, 1.0], 2, "restored copy");
    }
}

#[test]
fn image_graph_cannot_replace_another_effect_or_cross_layers() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.0; 3], [64, 32]);
    let other = fx.solid(&comp, [1.0; 3], [64, 32]);
    let graph = fx.apply(&other, MATCH_NAME);
    let fill = fx.apply(&layer, "ADBE Fill");
    for (effect, source) in [
        (Some(graph), text(INVERT)),
        (Some(fill.clone()), text(EXAMPLE)),
        (None, "{}"),
    ] {
        let result = fx.reg.execute(
            &mut fx.stage,
            &fx.author,
            "node_graph.apply",
            json!({"layer":layer, "effect":effect, "source":source}),
        );
        assert!(result.is_err());
    }
    assert_eq!(bae_motion::effect::effects_of(&fx.stage, &layer), [fill]);
}

#[test]
fn image_graph_published_parameters_follow_keys_and_survive_roundtrip() {
    use bae_model::{
        Keyframe, Value,
        effect::{image_graph::Control, param_attr},
    };
    use bae_motion::node_graph::Graph;
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let mut graph = Graph::parse(EXAMPLE).unwrap();
    for c in Control::ALL {
        graph = graph.publish(c, true).unwrap();
    }
    let add = fx.run(
        "node_graph.apply",
        json!({"layer":layer,"source":graph.source}),
    );
    let effect = p(add["effects"][0].as_str().unwrap());
    let get = |fx: &Fx, id| {
        fx.stage
            .prim(&effect)
            .unwrap()
            .value(&param_attr(id))
            .cloned()
    };
    assert_eq!(get(&fx, 3), Some(Value::Vec2([0., 16.])));
    assert_eq!(get(&fx, 4), Some(Value::Vec2([64., 16.])));
    assert_eq!(get(&fx, 5), Some(Value::Float(1.)));
    fx.param(&effect, 2, json!(Value::Color([0., 0., 1., 1.])));
    for (second, start, end, power) in [
        (0., [1., 0., 0., 1.], 64., 1.),
        (1., [0., 1., 0., 1.], 32., 3.),
    ] {
        for (id, value) in [
            (1, Value::Color(start)),
            (4, Value::Vec2([end, 16.])),
            (5, Value::Float(power)),
        ] {
            fx.run("key.set",json!({"path":effect,"attr":param_attr(id),"time":Time::from_seconds(second).flicks(),"keyframe":Keyframe::linear(value)}));
        }
    }
    let mid = Time::from_seconds(0.5);
    let expected = |x: f64| {
        let t = (x / 48.).powi(2);
        [0.5 * (1. - t), 0.5 * (1. - t), t, 1.]
    };
    let before = fx.pixel_at(&comp, 23, 16, mid);
    if let Some(pixel) = before {
        close(pixel, expected(23.5), 3, "animated gradient");
    }
    let keys = |fx: &Fx| fx.stage.prim(&effect).unwrap().attr("param:0001").cloned();
    let original = keys(&fx).unwrap();
    assert_eq!(original.keyframes.len(), 2);
    let update = |fx: &mut Fx, g: &Graph| {
        fx.run(
            "node_graph.apply",
            json!({"layer":layer,"effect":effect,"source":g.source}),
        );
    };
    let hidden = graph.publish(Control::ColorA, false).unwrap();
    update(&mut fx, &hidden);
    assert!(keys(&fx).is_none());
    fx.undo();
    assert_eq!(keys(&fx).unwrap(), original);
    update(&mut fx, &hidden);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("published.bae");
    Project::from_stage(fx.stage).save_as(&path).unwrap();
    let mut fx = Fx::new();
    fx.stage = Project::open(&path).unwrap().stage;
    update(&mut fx, &graph.move_node(1, [275., 30.]).unwrap());
    assert_eq!(keys(&fx).unwrap(), original);
    assert_eq!(fx.pixel_at(&comp, 23, 16, mid), before);
    if let Some(renderer) = &mut fx.renderer {
        let rc = fx.eval.evaluate(&fx.stage, &comp, mid).unwrap();
        let request = RenderRequest {
            resolution: Resolution::Half,
            purpose: RenderPurpose::Final,
            ..RenderRequest::full()
        };
        let frame = renderer.render_frame(&rc, &request).unwrap();
        let data = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
        close(
            data.pixel(11, 8).try_into().unwrap(),
            expected(23.),
            3,
            "half resolution",
        );
    }
    let other = fx.solid(&comp, [0.; 3], [32, 16]);
    let add = fx.run(
        "node_graph.apply",
        json!({"layer":other,"source":graph.source}),
    );
    let second = p(add["effects"][0].as_str().unwrap());
    assert_eq!(
        fx.stage.prim(&second).unwrap().value("param:0004"),
        Some(&Value::Vec2([32., 8.]))
    );
    fx.param(&second, 2, json!(Value::Color([1., 1., 1., 1.])));
    assert_eq!(get(&fx, 2), Some(Value::Color([0., 0., 1., 1.])));
    fx.run("effect.reset", json!({"effects":[second]}));
    assert_eq!(
        fx.stage.prim(&second).unwrap().value("param:0002"),
        bae_model::effect::image_graph::instance_value(
            graph.plan.unwrap(),
            Control::ColorB,
            [32., 16.]
        )
        .as_ref()
    );
    let copy = fx.run("effect.duplicate", json!({"effects":[effect]}));
    let copy = p(copy["effects"][0].as_str().unwrap());
    assert_eq!(
        fx.stage.prim(&copy).unwrap().attr("param:0001"),
        Some(&original)
    );
}

#[test]
fn image_graph_transformed_samples_follow_layer_coordinates_in_tiles() {
    use bae_model::effect::image_graph::{UV_GRADIENT, UV_MAPPING, WAVE};
    use bae_render::IRect;
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    fx.run(
        "node_graph.apply",
        json!({"layer":layer,"source":text(UV_GRADIENT)}),
    );
    let effect = fx.apply(&layer, MATCH_NAME);
    let mut doc: Json = serde_json::from_slice(UV_MAPPING).unwrap();
    let defaults = &mut doc["nodes"][2]["input_defaults"];
    defaults["rotation"]["value"] = json!(90.);
    defaults["scale"]["value"] = json!([0.5, 1.]);
    defaults["translation"] = json!({"type":"vec2","value":[0.0625,0.]});
    let apply = |fx: &mut Fx, source: &str| {
        fx.run(
            "node_graph.apply",
            json!({"layer":layer,"effect":effect,"source":source}),
        );
    };
    apply(&mut fx, &doc.to_string());
    if let Some(renderer) = &mut fx.renderer {
        let comp = fx.eval.evaluate(&fx.stage, &comp, Time::ZERO).unwrap();
        for (resolution, scale) in [(Resolution::Half, 2.), (Resolution::Full, 1.)] {
            let request = RenderRequest {
                roi: Some(IRect::new(4, 6, 12, 14)),
                resolution,
                purpose: RenderPurpose::Final,
                ..RenderRequest::full()
            };
            let frame = renderer.render_frame(&comp, &request).unwrap();
            let data = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
            let x = (4. + 1.5 * scale) / 64.;
            let y = (6. + 1.5 * scale) / 32.;
            close(
                data.pixel(1, 1).try_into().unwrap(),
                [1. - y + 0.0625, 0.5 + (x - 0.5) * 0.5, 0.25, 1.],
                3,
                "mapped tile",
            );
        }
    }
    apply(&mut fx, text(WAVE));
    for seconds in [0., 1.] {
        if let Some(pixel) = fx.pixel_at(&comp, 32, 8, Time::from_seconds(seconds)) {
            let phase = std::f64::consts::PI * (8.5 / 90. - seconds / 2.);
            close(
                pixel,
                [(32.5 + 32. * phase.sin()) / 64., 8.5 / 32., 0.25, 1.],
                3,
                "pixel wave",
            );
        }
    }
}

#[test]
fn image_graph_subpixel_border_preserves_color_and_fades_coverage() {
    use bae_model::effect::image_graph::UV_MAPPING;
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [1., 0.25, 0.5], [64, 32]);
    let mut doc: Json = serde_json::from_slice(UV_MAPPING).unwrap();
    doc["nodes"][2]["input_defaults"] =
        json!({"translation":{"type":"vec2","value":[-0.5/64.,0.]}});
    fx.run(
        "node_graph.apply",
        json!({"layer":layer,"source":doc.to_string()}),
    );
    if let Some(pixel) = fx.pixel(&comp, 0, 8) {
        close(pixel, [1., 0.25, 0.5, 0.5], 2, "no dark fringe");
        close(
            fx.pixel(&comp, 1, 8).unwrap(),
            [1., 0.25, 0.5, 1.],
            2,
            "interior",
        );
    }
}

#[test]
fn image_graph_program_executes_shared_uv_and_local_clock() {
    use bae_model::effect::image_graph::{SOLID, TIME_MIX, UV_GRADIENT};
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let effect = fx.apply(&layer, MATCH_NAME);
    for (data, expected) in [
        (SOLID, [0.2, 0.55, 0.9, 1.]),
        (UV_GRADIENT, [16.5 / 64., 8.5 / 32., 0.25, 1.]),
        (TIME_MIX, [0.08, 0.16, 0.6, 1.]),
    ] {
        fx.run(
            "node_graph.apply",
            json!({"layer":layer,"effect":effect,"source":text(data)}),
        );
        if let Some(pixel) = fx.pixel(&comp, 16, 8) {
            close(pixel, expected, 2, "DAG initial pixel");
        }
    }
    if let Some(pixel) = fx.pixel_at(&comp, 16, 8, Time::from_seconds(1.)) {
        close(pixel, [1., 0.35, 0.12, 1.], 2, "time-driven mix");
    }
}

#[test]
fn image_graph_shared_math_and_vector_channels_reuse_the_shader_with_new_values() {
    use bae_model::effect::image_graph::{SOLID, program};
    let mut doc: Json = serde_json::from_slice(SOLID).unwrap();
    // Feed three scalar domains through a shared vec3. With a zero divisor
    // the component must be zero, including when it is computed at runtime.
    let operations = [
        ("base", json!({"kind":"vec3","value":[-0.5,0.0,0.75]})),
        ("modulus", json!({"kind":"vec3","value":[1.,0.,1.]})),
        (
            "wrap",
            json!({"kind":"math","operation":"modulo","value_type":"vec3"}),
        ),
        (
            "quotient",
            json!({"kind":"math","operation":"divide","value_type":"vec3"}),
        ),
        ("split", json!({"kind":"split_vec3"})),
        ("one", json!({"kind":"float","value":1.})),
        ("rgba", json!({"kind":"combine_color"})),
        (
            "decode",
            json!({"kind":"color_math","operation":"srgb_decode"}),
        ),
        (
            "encode",
            json!({"kind":"color_math","operation":"srgb_encode"}),
        ),
        ("out", json!({"kind":"color_output"})),
    ];
    doc["nodes"]=Json::Array(operations.into_iter().enumerate().map(|(i,(id,operation))|json!({"id":id,"operation":operation,"version":1,"position":[i*200,0]})).collect());
    doc["connections"] = Json::Array(
        [
            ("base", "value", "wrap", "a"),
            ("modulus", "value", "wrap", "b"),
            ("wrap", "value", "quotient", "a"),
            ("modulus", "value", "quotient", "b"),
            ("quotient", "value", "split", "value"),
            ("split", "x", "rgba", "r"),
            ("split", "y", "rgba", "g"),
            ("split", "z", "rgba", "b"),
            ("one", "value", "rgba", "a"),
            ("rgba", "color", "decode", "color"),
            ("decode", "color", "encode", "color"),
            ("encode", "color", "out", "color"),
        ]
        .into_iter()
        .map(|(a, b, c, d)| json!({"from":{"node":a,"port":b},"to":{"node":c,"port":d}}))
        .collect(),
    );
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let effect = fx.apply(&layer, MATCH_NAME);
    for (x, red) in [(-0.5, 0.5), (-0.75, 0.25)] {
        doc["nodes"][0]["operation"]["value"][0] = json!(x);
        let source = doc.to_string();
        let p = program(source.as_bytes()).unwrap();
        assert_eq!(p.steps.len(), 10);
        assert!(!p.plan.timed);
        fx.run(
            "node_graph.apply",
            json!({"layer":layer,"effect":effect,"source":source}),
        );
        if let Some(pixel) = fx.pixel(&comp, 15, 10) {
            close(
                pixel,
                [red, 0., 0.75, 1.],
                2,
                "shared vec3 and channel order",
            );
        }
    }
}
