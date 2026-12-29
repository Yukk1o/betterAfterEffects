//! Generate a self-contained project for `bae render --comp Radial` etc.
//! cargo run -p bae-effects --example image_graph -- demo.bae
//! Append --animated for one looping composition with all five gradient controls.
//! Append --programs for procedural animation and fan-out examples.
use bae_app::AppBuilder;
use bae_model::effect::image_graph::{
    Control, EXAMPLE, INVERT, RIPPLES, SOLID, TIME_MIX, UV_GRADIENT,
};
use bae_model::{AuthorId, CommandRegistry, EffectDef, Keyframe, Project, Stage, Time};
use serde_json::{Value, json};

fn main() {
    let path = std::path::PathBuf::from(std::env::args_os().nth(1).expect("output .bae"));
    assert!(!path.exists(), "choose an unused output path");
    let mut app = AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let defs = app.build().get_registry::<EffectDef>().unwrap();
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    bae_motion::effect::register_effect_commands(&mut reg, defs);
    let mut stage = Stage::new();
    let author = AuthorId::new("example:image-graph").unwrap();
    let mut run =
        |id: &str, params: Value| reg.execute(&mut stage, &author, id, params).unwrap().output;
    let animated = std::env::args_os()
        .nth(2)
        .is_some_and(|v| v == "--animated");
    let programs = std::env::args_os()
        .nth(2)
        .is_some_and(|v| v == "--programs");
    let names: &[&str] = if programs {
        &["Wave", "UVMapping", "Ripples", "TimeMix", "UV", "Solid"]
    } else if animated {
        &["Animated"]
    } else {
        &["Linear", "Radial", "Conic", "Invert"]
    };
    for &name in names {
        let mut settings = json!({"name":name, "width":960, "height":540, "fps":30});
        if animated || programs {
            settings["duration"] = json!(Time::from_seconds(4.));
        }
        let comp = run("comp.create", settings);
        let layer = run(
            "layer.create",
            json!({"comp":comp["path"], "kind":"solid",
            "color":[0.0,0.0,0.0,1.0], "size":[960,540]}),
        );
        if programs {
            if matches!(name, "Wave" | "UVMapping") {
                let base = std::str::from_utf8(RIPPLES).unwrap();
                run(
                    "node_graph.apply",
                    json!({"layer":layer["path"], "source":base}),
                );
            }
            let source: &[u8] = match name {
                "Wave" => bae_model::effect::image_graph::WAVE,
                "UVMapping" => bae_model::effect::image_graph::UV_MAPPING,
                "Ripples" => RIPPLES,
                "TimeMix" => TIME_MIX,
                "UV" => UV_GRADIENT,
                _ => SOLID,
            };
            run(
                "node_graph.apply",
                json!({"layer":layer["path"],"source":std::str::from_utf8(source).unwrap()}),
            );
            continue;
        }
        let mut graph: Value = serde_json::from_slice(EXAMPLE).unwrap();
        if animated || name == "Radial" || name == "Conic" {
            let node = &mut graph["nodes"][1];
            node["operation"]["mode"] = json!(if name == "Conic" { "conic" } else { "radial" });
            let defaults = &mut node["input_defaults"];
            defaults["start"]["value"] = json!([0.5, 0.5]);
            defaults["end"]["value"] = json!([1.1, 0.5]);
            defaults["a"]["value"] = json!([1.0, 0.65, 0.25, 1.0]);
            defaults["b"]["value"] = json!([0.08, 0.04, 0.32, 1.0]);
            defaults["falloff"]["value"] = json!(0.8);
            if animated {
                defaults["start"]["value"] = json!([0.1875, 0.5]);
                defaults["end"]["value"] = json!([0.8125, 0.5]);
            }
        }
        if animated {
            use bae_model::Value::{Color, Float, Vec2};
            let mut graph =
                bae_motion::node_graph::Graph::parse(graph.to_string().as_bytes()).unwrap();
            for control in Control::ALL {
                graph = graph.publish(control, true).unwrap();
            }
            let added = run(
                "node_graph.apply",
                json!({"layer":layer["path"], "source":graph.source}),
            );
            let first = [
                Color([1., 0.65, 0.25, 1.]),
                Color([0.08, 0.04, 0.32, 1.]),
                Vec2([180., 270.]),
                Vec2([780., 270.]),
                Float(0.8),
            ];
            let middle = [
                Color([0.12, 0.98, 0.92, 1.]),
                Color([0.26, 0.025, 0.28, 1.]),
                Vec2([780., 170.]),
                Vec2([1220., 370.]),
                Float(1.45),
            ];
            for (seconds, values) in [(0., &first), (2., &middle), (4., &first)] {
                for (control, value) in Control::ALL.into_iter().zip(values) {
                    run(
                        "key.set",
                        json!({
                            "path": added["effects"][0],
                            "attr": bae_model::effect::param_attr(control as u32),
                            "time": Time::from_seconds(seconds).flicks(),
                            "keyframe": Keyframe::linear(value.clone())
                        }),
                    );
                }
            }
            continue;
        }
        run(
            "node_graph.apply",
            json!({"layer":layer["path"], "source":graph.to_string()}),
        );
        if name == "Invert" {
            run(
                "node_graph.apply",
                json!({"layer":layer["path"], "source":std::str::from_utf8(INVERT).unwrap()}),
            );
        }
    }
    Project::from_stage(stage).save_as(&path).unwrap();
}
