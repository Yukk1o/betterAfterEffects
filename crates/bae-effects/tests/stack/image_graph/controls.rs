use super::*;
use bae_model::{
    Keyframe, ParamKind, Value,
    effect::{
        image_graph::{Layout, PRISM_DIAL, PULSE_PORTS},
        param_attr,
    },
};

fn add(fx: &mut Fx, layer: &PrimPath, source: &[u8]) -> PrimPath {
    let out = fx.run(
        "node_graph.apply",
        json!({"layer":layer, "source":text(source)}),
    );
    let effect = p(out["effects"][0].as_str().unwrap());
    let active = layout(fx, &effect);
    let parameters = out["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), active.fields.len());
    for (param, field) in parameters.iter().zip(&active.fields) {
        assert_eq!(param["node"], "pulse");
        assert_eq!(param["port"], field.port);
        assert_eq!(param["attr"], param_attr(field.param.id));
        assert_eq!(param["id"], field.param.id);
        assert_eq!(param["name_zh"], field.zh);
    }
    effect
}

fn layout(fx: &Fx, effect: &PrimPath) -> Arc<Layout> {
    Layout::of(&fx.stage.prim(effect).unwrap()).unwrap()
}

fn value(fx: &Fx, effect: &PrimPath, id: u32) -> Option<Value> {
    fx.stage
        .prim(effect)
        .unwrap()
        .value(&param_attr(id))
        .cloned()
}

#[test]
fn controls_are_local_to_the_graph_and_reset_to_the_graphs_defaults() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.solid(&comp, [0.; 3], [64, 32]);
    let b = fx.solid(&comp, [0.; 3], [64, 32]);
    let first = add(&mut fx, &a, PULSE_PORTS);
    let second = add(&mut fx, &b, PRISM_DIAL);
    let pulse = layout(&fx, &first);
    let prism = layout(&fx, &second);
    assert_eq!((pulse.fields.len(), prism.fields.len()), (4, 4));
    let rate = pulse.id("Speed").unwrap();
    assert_eq!(prism.id("Speed"), Some(rate));
    assert!(rate > 0xffff);
    assert_eq!(pulse.id("Rotation"), None);
    let center = pulse.id("Center").unwrap();
    assert_eq!(prism.id("Center"), None);
    assert_eq!(value(&fx, &first, center), Some(Value::Vec2([0.5, 0.5])));
    assert_eq!(value(&fx, &second, center), None);
    assert!(matches!(
        pulse.field(pulse.id("Phase").unwrap()).unwrap().param.kind,
        ParamKind::Point3d
    ));
    assert!(matches!(
        pulse.field(pulse.id("Tint").unwrap()).unwrap().param.kind,
        ParamKind::Color
    ));
    let angle = prism.id("Rotation").unwrap();
    let flip = prism.id("Reverse").unwrap();
    let menu = prism.id("Density").unwrap();
    assert_eq!(value(&fx, &second, angle), Some(Value::Float(30.)));
    assert_eq!(value(&fx, &second, flip), Some(Value::Bool(false)));
    assert_eq!(value(&fx, &second, menu), Some(Value::Int(2)));
    let before = fx.pixel(&comp, 4, 4);
    fx.param(&first, rate, json!(Value::Float(5.)));
    assert_eq!(fx.pixel(&comp, 4, 4), before);
    fx.param(&second, flip, json!(Value::Bool(true)));
    if let Some(before) = before {
        assert_ne!(fx.pixel(&comp, 4, 4), Some(before));
    }
    fx.param(&second, angle, json!(Value::Float(124.)));
    fx.param(&second, menu, json!(Value::Int(3)));
    fx.run("effect.reset", json!({"effects":[second]}));
    assert_eq!(fx.pixel(&comp, 4, 4), before);
    assert_eq!(value(&fx, &first, rate), Some(Value::Float(5.)));
    assert_eq!(value(&fx, &second, rate), Some(Value::Float(1.5)));
    assert_eq!(value(&fx, &second, flip), Some(Value::Bool(false)));
    assert_eq!(value(&fx, &second, menu), Some(Value::Int(2)));
    let duplicate = fx.run("effect.duplicate", json!({"effects":[first]}));
    let copy = p(duplicate["effects"][0].as_str().unwrap());
    fx.param(&copy, rate, json!(Value::Float(2.)));
    assert_eq!(value(&fx, &first, rate), Some(Value::Float(5.)));
    assert_eq!(value(&fx, &copy, rate), Some(Value::Float(2.)));
}

#[test]
fn keys_expressions_and_reordered_inputs_drive_pixels() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let mut graph: Json = serde_json::from_slice(PRISM_DIAL).unwrap();
    let outputs = &mut graph["nodes"][0]["operation"]["outputs"];
    outputs[0]["expression"] = json!("vec4f(rate / 6.0, angle / 90.0, flip * bands / 3.0, 1.0)");
    outputs[1]["expression"] = json!("1.0");
    let effect = add(&mut fx, &layer, graph.to_string().as_bytes());
    fx.run(
        "attr.set",
        json!({"path":effect,"attr":"name","value":Value::String("Pulse".into())}),
    );
    let controls = layout(&fx, &effect);
    let rate = controls.id("Speed").unwrap();
    let angle = controls.id("Rotation").unwrap();
    let expr = |fx: &mut Fx, source: &str| {
        fx.run(
            "attr.set_expression",
            json!({"path":effect,"attr":param_attr(angle),"source":source}),
        );
    };
    fx.param(
        &effect,
        controls.id("Reverse").unwrap(),
        json!(Value::Bool(true)),
    );
    fx.param(
        &effect,
        controls.id("Density").unwrap(),
        json!(Value::Int(1)),
    );
    for (t, v) in [(0., 0.), (1., 6.)] {
        fx.run(
            "key.set",
            json!({"path":effect,"attr":param_attr(rate),"time":Time::from_seconds(t),
            "keyframe":Keyframe::linear(Value::Float(v))}),
        );
    }
    let check = |fx: &mut Fx, t: f64| {
        if let Some(pixel) = fx.pixel_at(&comp, 10, 8, Time::from_seconds(t)) {
            close(pixel, [t, t, 1. / 3., 1.], 2, "WGSL parameter animation");
        }
    };
    expr(&mut fx, r#"effect("Pulse")("Speed") * 15"#);
    for t in [0., 0.5, 1.] {
        check(&mut fx, t);
    }
    expr(&mut fx, r#"effect("Pulse")(4) * 15"#);
    check(&mut fx, 0.25);
    let zh = &controls.field(rate).unwrap().zh;
    expr(&mut fx, &format!(r#"effect("Pulse")("{zh}") * 15"#));
    check(&mut fx, 0.75);
    let key = controls
        .field(rate)
        .unwrap()
        .param
        .match_name
        .as_ref()
        .unwrap();
    expr(&mut fx, &format!(r#"effect("Pulse")("{key}") * 15"#));
    graph["nodes"][0]["operation"]["inputs"][3]["english_name"] = json!("Rate");
    graph["nodes"][0]["operation"]["inputs"]
        .as_array_mut()
        .unwrap()
        .reverse();
    fx.run(
        "node_graph.apply",
        json!({"layer":layer,"effect":effect,"source":graph.to_string()}),
    );
    check(&mut fx, 0.25);
    fx.run(
        "effect.reset",
        json!({"effects":[effect],"time":Time::from_seconds(0.5)}),
    );
    let spec = fx
        .stage
        .prim(&effect)
        .unwrap()
        .attr(&param_attr(rate))
        .cloned()
        .unwrap();
    assert_eq!(spec.keyframes.len(), 3);
    fx.undo();
    check(&mut fx, 0.25);
}

#[test]
fn partially_published_gradients_keep_the_original_numeric_expression_slots() {
    use bae_model::effect::image_graph::Control;
    use bae_motion::node_graph::Graph;
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let graph = Graph::parse(EXAMPLE)
        .unwrap()
        .publish(Control::End, true)
        .unwrap()
        .publish(Control::Falloff, true)
        .unwrap();
    let result = fx.run(
        "node_graph.apply",
        json!({"layer":layer, "source":graph.source}),
    );
    let effect = p(result["effects"][0].as_str().unwrap());
    fx.run(
        "attr.set",
        json!({"path":effect, "attr":"name", "value":Value::String("Ramp".into())}),
    );
    let controls = layout(&fx, &effect);
    assert_eq!(controls.fields.len(), 2);
    assert!(controls.field(1).is_none());
    assert_eq!(controls.position(Control::End as u32), Some(4));
    for (source, expected) in [
        (r#"effect("Ramp")(4)[0]"#, 64.),
        (r#"effect("Ramp")(5) * 10"#, 10.),
        (
            r#"var p = effect("Ramp")(4); p.value[0] + p.propertyIndex;"#,
            68.,
        ),
    ] {
        fx.run(
            "attr.set_expression",
            json!({"path":layer,"attr":"transform:rotation","source":source}),
        );
        let actual = bae_anim::Evaluator::new()
            .evaluate_attribute(&fx.stage, &layer, "transform:rotation", Time::ZERO)
            .unwrap();
        assert_eq!(actual, Value::Float(expected), "{source}");
    }
}

#[test]
fn source_only_projects_allow_a_first_key_and_expression_without_a_migration() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let effect = add(&mut fx, &layer, PULSE_PORTS);
    let controls = layout(&fx, &effect);
    let rate = param_attr(controls.id("Speed").unwrap());
    let center = param_attr(controls.id("Center").unwrap());
    let original = fx.pixel_at(&comp, 10, 8, Time::from_seconds(0.5));
    for field in &controls.fields {
        fx.run(
            "attr.clear",
            json!({"path":effect,"attr":param_attr(field.param.id)}),
        );
    }
    let revision = fx.stage.revision();
    assert_eq!(fx.pixel_at(&comp, 10, 8, Time::from_seconds(0.5)), original);
    let mut eval = bae_anim::Evaluator::new();
    assert_eq!(
        eval.evaluate_attribute(&fx.stage, &effect, &rate, Time::ZERO)
            .unwrap(),
        Value::Float(1.5)
    );
    assert_eq!(fx.stage.revision(), revision);
    assert!(fx.stage.prim(&effect).unwrap().attr(&rate).is_none());
    fx.run(
        "attr.set_expression",
        json!({"path":effect, "attr":rate, "source":"value + 0.5"}),
    );
    assert_eq!(
        eval.evaluate_attribute(&fx.stage, &effect, &rate, Time::ZERO)
            .unwrap(),
        Value::Float(2.)
    );
    fx.run(
        "attr.set_animated",
        json!({"path":effect,"attr":center,"time":0,"animated":true}),
    );
    let v = fx.stage.prim(&effect).unwrap();
    assert_eq!(
        v.attr(&center).unwrap().keyframes[&Time::ZERO].value,
        Value::Vec2([0.5, 0.5])
    );
}

#[test]
fn rewire_unpublish_retype_and_reopen_preserve_the_original_animation() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.solid(&comp, [0.; 3], [64, 32]);
    let effect = add(&mut fx, &layer, PULSE_PORTS);
    let rate = layout(&fx, &effect).id("Speed").unwrap();
    let attr = param_attr(rate);
    for (t, v) in [(0., 1.), (1., 3.)] {
        fx.run(
            "key.set",
            json!({"path":effect,"attr":attr,"time":Time::from_seconds(t),
            "keyframe":Keyframe::linear(Value::Float(v))}),
        );
    }
    fx.run(
        "attr.set_expression",
        json!({"path":effect,"attr":attr,"source":"value + 0.25"}),
    );
    let spec = |fx: &Fx| fx.stage.prim(&effect).unwrap().attr(&attr).cloned();
    let original = spec(&fx).unwrap();
    assert!(original.expression.is_some());
    assert_eq!(original.keyframes.len(), 2);
    let mut g: Json = serde_json::from_slice(PULSE_PORTS).unwrap();
    let apply = |g: &Json| json!({"layer":layer,"effect":effect,"source":g.to_string()});
    g["nodes"][0]["operation"]["inputs"][0]["english_name"] = json!("Rate");
    g["nodes"][0]["operation"]["inputs"]
        .as_array_mut()
        .unwrap()
        .reverse();
    fx.run("node_graph.apply", apply(&g));
    assert_eq!(layout(&fx, &effect).id("Rate"), Some(rate));
    assert_eq!(spec(&fx).as_ref(), Some(&original));
    let mut bad = g.clone();
    bad["nodes"][0]["operation"]["inputs"][0]["id"] = json!(rate);
    assert!(
        fx.reg
            .execute(&mut fx.stage, &fx.author, "node_graph.apply", apply(&bad))
            .is_err()
    );
    assert_eq!(spec(&fx).as_ref(), Some(&original));
    let mut hidden = g.clone();
    hidden["nodes"][0]["operation"]["inputs"][3]["expose"] = json!(false);
    fx.run("node_graph.apply", apply(&hidden));
    assert!(spec(&fx).is_none());
    assert_eq!(layout(&fx, &effect).fields.len(), 3);
    fx.undo();
    assert_eq!(spec(&fx).as_ref(), Some(&original));
    let event = fx.stage.redo(&fx.author).unwrap();
    fx.invalidate(&event);
    assert!(spec(&fx).is_none());
    fx.run("node_graph.apply", apply(&g));
    let mut checkbox = g.clone();
    checkbox["nodes"][0]["operation"]["inputs"][3] =
        json!({"key":"rate","control":"checkbox","type":"float","default":0});
    fx.run("node_graph.apply", apply(&checkbox));
    assert_eq!(value(&fx, &effect, rate), Some(Value::Bool(false)));
    assert!(spec(&fx).unwrap().keyframes.is_empty());
    fx.param(&effect, rate, json!(Value::Bool(true)));
    fx.run("node_graph.apply", apply(&g));
    assert_eq!(spec(&fx).as_ref(), Some(&original));
    let mut wired = g.clone();
    wired["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"clock","version":1,"operation":{"kind":"time"},"position":[0,0]}));
    wired["connections"]
        .as_array_mut()
        .unwrap()
        .push(json!({"from":{"node":"clock","port":"value"},"to":{"node":"pulse","port":"rate"}}));
    fx.run("node_graph.apply", apply(&wired));
    assert!(spec(&fx).is_none());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wired.bae");
    Project::from_stage(fx.stage).save_as(&path).unwrap();
    let mut fx = Fx::new();
    fx.stage = Project::open(&path).unwrap().stage;
    assert!(spec(&fx).is_none());
    fx.run("node_graph.apply", apply(&g));
    assert_eq!(spec(&fx).as_ref(), Some(&original));
    fx.run("node_graph.apply", apply(&checkbox));
    assert_eq!(value(&fx, &effect, rate), Some(Value::Bool(true)));
}
