//! Exercise the actual panel, project commands, renderer and preview pipeline.
//! Texture readback belongs to these assertions only.
use super::super::*;
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use crate::session::SharedSession;
use bae_app::{AppBuilder, Resources};
use bae_model::{AuthorId, CommandRegistry, Keyframe, Stage, Time};
use bae_ui::{PanelId, PanelRequests};
use std::time::Instant;

struct Project {
    ctx: egui::Context,
    resources: Resources,
    author: AuthorId,
    reg: CommandRegistry,
    stage: Stage,
    session: SharedSession,
    panel: GraphPanel,
}

fn path(v: &serde_json::Value) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

impl Project {
    fn new() -> Option<Self> {
        let context = bae_gpu::testing::shared_context()?;
        let mut modules = AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        let mut app = modules.build();
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        bae_motion::effect::register_effect_commands(&mut reg, app.registry());
        let mut resources = Resources::new();
        let session = SharedSession::default();
        resources.insert(session.clone());
        resources.insert(crate::SharedDialogs::default());
        resources.insert(PreviewEffects(app.registry()));
        resources.insert(PreviewSources(app.registry()));
        resources.insert(context);
        resources.insert(Arc::new(ViewportTextureRegistry::new()));
        Some(Self {
            ctx: bae_ui::testing::ctx_with_fonts(),
            resources,
            author: AuthorId::new("user:preview").unwrap(),
            reg,
            stage: Stage::new(),
            session,
            panel: GraphPanel::new(Graph::parse(EXAMPLE).unwrap()),
        })
    }

    fn cmd(&mut self, name: &str, args: serde_json::Value) -> serde_json::Value {
        self.reg
            .execute(&mut self.stage, &self.author, name, args)
            .unwrap()
            .output
    }

    fn comp(&mut self, w: u32, h: u32) -> PrimPath {
        path(
            &self.cmd(
                "comp.create",
                json!({"name":"Preview","width":w,"height":h,"fps":24}),
            )["path"],
        )
    }

    fn red(&mut self, comp: &PrimPath) -> PrimPath {
        path(
            &self.cmd(
                "layer.create",
                json!({"comp":comp,"kind":"solid","color":[1.,0.,0.,1.],"size":[320,160]}),
            )["path"],
        )
    }

    fn graph(&mut self, layer: &PrimPath, bytes: &[u8]) -> PrimPath {
        path(
            &self.cmd(
                "node_graph.apply",
                json!({"layer":layer,"source":std::str::from_utf8(bytes).unwrap()}),
            )["effects"][0],
        )
    }

    fn open(&self, comp: &PrimPath, layer: &PrimPath, effect: &PrimPath) {
        let mut s = self.session.lock();
        s.open_comp(comp);
        s.selected_layers = vec![layer.clone()];
        s.selected_effects = vec![effect.clone()];
        s.edit_image_graph = Some(effect.clone());
    }

    fn tick(&mut self) {
        let id = PanelId::new("node_graph");
        let mut requests = PanelRequests::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 720.))),
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = PanelContext::new(
                &id,
                "Node Graph",
                &self.stage,
                &self.author,
                &self.resources,
                &mut requests,
            );
            self.panel.ui(ui, &mut cx);
        });
        output.textures_delta.clear();
        let registry = self
            .resources
            .get::<Arc<ViewportTextureRegistry>>()
            .unwrap();
        for (i, entry) in registry.snapshot().iter().enumerate() {
            if entry.texture.is_some() {
                registry.set_display_handle(entry.id, Some(i as u64 + 1));
            }
        }
        assert!(requests.invocations.is_empty());
    }

    fn ready(&mut self) {
        let revision = self.stage.revision();
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            self.tick();
            let m = &self.panel.monitor;
            assert!(m.live());
            assert_eq!(m.source.error, None);
            let drawn = |stream: &Stream| {
                let Some(g) = stream.gpu.as_ref() else {
                    return false;
                };
                assert!(!matches!(g.current, Some((_, Err(_)))), "{:?}", g.current);
                let Some(last) = &g.last else { return false };
                last.revision == stream.revision
                    && last.layer == m.source.frame().map(|f| f.revision)
                    && g.job.is_none()
            };
            if !m.source.waiting
                && drawn(&m.output)
                && (m.target == Target::Final || drawn(&m.branch))
            {
                break;
            }
            assert!(Instant::now() < until, "layer checkout timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(revision, self.stage.revision());
    }

    fn pixels(&self, branch: bool) -> ([u32; 2], Vec<u8>) {
        let m = &self.panel.monitor;
        let gpu = if branch { &m.branch } else { &m.output }
            .gpu
            .as_ref()
            .unwrap();
        let texture = gpu.view.as_ref().unwrap().texture();
        (
            [texture.width(), texture.height()],
            bae_gpu::transfer::read_texture(&gpu.context, texture)
                .unwrap()
                .data,
        )
    }
}

#[test]
fn checkout_before_the_exact_instance_keeps_masks_and_reuses_the_texture() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(640, 480);
    let layer = p.red(&comp);
    let shape = bae_render::fixture::rect_path(0., 0., 160., 160.);
    p.cmd(
        "mask.create",
        json!({"layer":layer,"kind":"path","path":shape}),
    );
    let first = p.graph(&layer, image_graph::INVERT);
    let effect = p.graph(&layer, image_graph::INVERT);
    let _after = p.graph(&layer, EXAMPLE);
    p.open(&comp, &layer, &effect);
    p.ready();
    let frame = p.panel.monitor.source.frame().unwrap();
    assert_eq!(frame.full, [320, 160]);
    assert_eq!(frame.fps, 24.);
    let generation = frame.revision;
    p.panel.monitor.pin("image", "image", true);
    p.ready();
    assert_eq!(p.panel.monitor.source.frame().unwrap().revision, generation);
    let check = |p: &Project, branch, size, color: [u8; 4]| {
        let ([w, h], pixels) = p.pixels(branch);
        assert_eq!([w, h], size);
        let at = |x| ((h / 2 * w + x) * 4u32) as usize;
        let left = at(w / 4);
        let right = at(w * 3 / 4);
        assert_eq!(pixels[left..left + 4], color);
        assert_eq!(pixels[right..right + 4], [0; 4]);
    };
    for shift in 0..=2 {
        p.panel.monitor.prefs.scale = shift;
        p.ready();
        check(&p, true, [320 >> shift, 160 >> shift], [0, 255, 255, 255]);
        check(&p, false, [80, 40], [255, 0, 0, 255]);
    }
    p.cmd("effect.reorder", json!({"effects":[first],"index":1}));
    p.ready();
    check(&p, true, [80, 40], [255, 0, 0, 255]);
    check(&p, false, [80, 40], [0, 255, 255, 255]);
    p.cmd("effect.remove", json!({"effects":[effect]}));
    p.tick();
    assert!(!p.panel.monitor.live());
    assert!(p.panel.monitor.source.frame().is_none());
    assert!(
        p.panel
            .monitor
            .branch
            .gpu
            .as_ref()
            .is_none_or(|gpu| !gpu.textured())
    );
}

#[test]
fn instance_keyframes_use_stretched_layer_time_without_editing_defaults() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(640, 360);
    let layer = p.red(&comp);
    let mut graph = Graph::parse(EXAMPLE).unwrap();
    for c in Control::ALL {
        graph = graph.publish(c, true).unwrap();
    }
    let effect = p.graph(&layer, graph.source.as_bytes());
    p.cmd(
        "attr.set",
        json!({"path":layer,"attr":"start_time","value":Value::Time(Time::from_seconds(0.5))}),
    );
    p.cmd(
        "attr.set",
        json!({"path":layer,"attr":"stretch","value":Value::Float(200.)}),
    );
    for (time, color) in [(0., [1., 0., 0., 1.]), (1., [0., 0., 1., 1.])] {
        for attr in ["param:0001", "param:0002"] {
            p.cmd("key.set", json!({"path":effect,"attr":attr,"time":Time::from_seconds(time),"keyframe":Keyframe::linear(Value::Color(color))}));
        }
    }
    for (attr, value) in [
        ("param:0003", Value::Vec2([80., 40.])),
        ("param:0004", Value::Vec2([320., 80.])),
        ("param:0005", Value::Float(3.)),
    ] {
        p.cmd("attr.set", json!({"path":effect,"attr":attr,"value":value}));
    }
    p.open(&comp, &layer, &effect);
    let info = bae_motion::query::comp_info(&p.stage, &comp).unwrap();
    for (comp_time, value) in [
        (0.5, [255, 0, 0, 255]),
        (1.5, [128, 0, 128, 255]),
        (2.5, [0, 0, 255, 255]),
    ] {
        p.session
            .lock()
            .set_time(&info, Time::from_seconds(comp_time));
        p.ready();
        let m = &p.panel.monitor;
        let f = m.source.frame().unwrap();
        assert!(f.image.is_none(), "generators do not need a checkout");
        assert_eq!(f.seconds, (comp_time as f32 - 0.5) / 2.);
        let params = f.parameters(m.output.cache.as_ref().unwrap().result.as_ref().unwrap());
        assert_eq!(params[1], [0.25, 0.25, 1., 0.5]);
        assert_eq!(params[4][0], 3.);
        assert_eq!(params[5][..2], [320., 160.]);
        let (_, pixels) = p.pixels(false);
        if comp_time == 1.5 {
            // An interpolated 0.5 lands between two 8-bit codes.
            assert!(matches!(&pixels[..4], [127 | 128, 0, 127 | 128, 255]));
            for color in [params[2], params[3]] {
                assert!((color[0] - 0.5).abs() < 1e-6 && (color[2] - 0.5).abs() < 1e-6);
            }
        } else {
            assert_eq!(pixels[..4], value);
        }
        assert_eq!(p.panel.graph.source, graph.source);
        assert!(p.panel.undo.is_empty());
    }
}

#[test]
fn animated_wgsl_ports_drive_the_pinned_branch_and_output_with_cached_pipelines() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(320, 160);
    let layer = p.red(&comp);
    let mut graph: serde_json::Value = serde_json::from_slice(image_graph::PRISM_DIAL).unwrap();
    let outputs = &mut graph["nodes"][0]["operation"]["outputs"];
    outputs[0]["expression"] = json!("vec4f(rate / 6.0, angle / 90.0, flip * bands / 3.0, 1.0)");
    outputs[1]["expression"] = json!("1.0");
    let effect = p.graph(&layer, graph.to_string().as_bytes());
    let layout = image_graph::Layout::of(&p.stage.prim(&effect).unwrap()).unwrap();
    let attr = |name| bae_model::effect::param_attr(layout.id(name).unwrap());
    for (name, value) in [
        ("Rotation", Value::Float(45.)),
        ("Reverse", Value::Bool(true)),
        ("Density", Value::Int(3)),
    ] {
        p.cmd(
            "attr.set",
            json!({"path":effect,"attr":attr(name),"value":value}),
        );
    }
    for (time, speed) in [(0., 0.), (1., 6.)] {
        p.cmd("key.set", json!({"path":effect,"attr":attr("Speed"),"time":Time::from_seconds(time),"keyframe":Keyframe::linear(Value::Float(speed))}));
    }
    p.open(&comp, &layer, &effect);
    p.ready();
    p.panel.monitor.pin("pulse", "light", true);
    p.ready();
    let shader = |s: &Stream| s.gpu.as_ref().unwrap().current.as_ref().unwrap().0.clone();
    let m = &p.panel.monitor;
    let (branch, output) = (shader(&m.branch), shader(&m.output));
    let info = bae_motion::query::comp_info(&p.stage, &comp).unwrap();
    for (time, expected) in [(0.0, 0u8), (0.5, 128), (1.0, 255), (0.25, 64)] {
        p.session.lock().set_time(&info, Time::from_seconds(time));
        p.ready();
        let m = &p.panel.monitor;
        assert!(Arc::ptr_eq(&branch, &shader(&m.branch)));
        assert!(Arc::ptr_eq(&output, &shader(&m.output)));
        for pinned in [true, false] {
            let (_, pixels) = p.pixels(pinned);
            assert!(
                pixels[0].abs_diff(expected) <= 1,
                "at {time}, pinned={pinned}: {:?}",
                &pixels[..4]
            );
            assert!(matches!(&pixels[1..4], [127 | 128, 255, 255]));
        }
    }
    assert!(p.panel.undo.is_empty());
}

#[test]
fn selecting_an_unwired_camera_reads_the_view_without_changing_the_output() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(320, 160);
    let layer = p.red(&comp);
    let effect = p.graph(&layer, image_graph::SOLID);
    p.cmd(
        "layer.create",
        json!({
            "comp":comp,"kind":"camera","position_3d":[90.,80.,-360.],
            "camera":{"camera_type":"one_node","zoom":420.}
        }),
    );
    p.open(&comp, &layer, &effect);
    p.ready();
    assert!(p.panel.monitor.camera_values().is_none());
    let original = p.pixels(false);
    p.panel.edit(p.panel.graph.add_node("camera", [0., 300.]));
    p.panel.selected = vec![p.panel.graph.nodes.len() - 1];
    p.ready();
    let values = p.panel.monitor.camera_values().unwrap();
    assert_eq!(values[6], [320., 160., 420., 1.]);
    assert_eq!(values[0][3], 90.);
    assert!(!p.panel.monitor.output.camera());
    assert_eq!(p.pixels(false), original);
}

#[test]
fn camera_keys_drive_both_monitors_without_rebuilding_the_pipelines() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(320, 160);
    let layer = p.red(&comp);
    let effect = p.graph(&layer, image_graph::CAMERA_TARGET);
    let eye = path(
        &p.cmd(
            "layer.create",
            json!({
                "comp":comp,"kind":"camera","position_3d":[80.,80.,-320.],
                "camera":{"camera_type":"one_node","zoom":300.}
            }),
        )["path"],
    );
    for (t, x, zoom) in [(0., 80., 300.), (1., 240., 600.)] {
        for (attr, value) in [
            ("transform:position", Value::Vec3([x, 80., -320.])),
            ("camera:zoom", Value::Float(zoom)),
        ] {
            p.cmd(
                "key.set",
                json!({"path":eye,"attr":attr,"time":Time::from_seconds(t),
                "keyframe": Keyframe::linear(value)}),
            );
        }
    }
    p.open(&comp, &layer, &effect);
    p.ready();
    p.panel.monitor.pin("project", "uv", true);
    p.ready();
    let shader = |s: &Stream| s.gpu.as_ref().unwrap().current.as_ref().unwrap().0.clone();
    let m = &p.panel.monitor;
    let (branch, output) = (shader(&m.branch), shader(&m.output));
    let info = bae_motion::query::comp_info(&p.stage, &comp).unwrap();
    // The template adds z = 280 to the comp centre. The camera looks along +Z.
    for (time, x, zoom) in [
        (0., 80., 300.),
        (0.5, 160., 450.),
        (1., 240., 600.),
        (0.25, 120., 375.),
    ] {
        p.session.lock().set_time(&info, Time::from_seconds(time));
        p.ready();
        let m = &p.panel.monitor;
        let camera = m.camera_values().unwrap();
        assert_eq!(camera[6], [320., 160., zoom, 1.]);
        assert_eq!(camera[0][3], x);
        assert!(Arc::ptr_eq(&branch, &shader(&m.branch)));
        assert!(Arc::ptr_eq(&output, &shader(&m.output)));
        let u = 0.5 + (160. - x) * zoom / (600. * 320.);
        let (_, uv) = p.pixels(true);
        assert!(
            uv[0].abs_diff((255. * u).round() as u8) <= 1,
            "time={time} uv={:?}",
            &uv[..4]
        );
        assert!(matches!(&uv[1..4], [127 | 128, 0, 255]));
        let ([w, h], rgb) = p.pixels(false);
        let center = ((h / 2 * w + (w as f32 * u).floor() as u32) * 4) as usize;
        assert!(
            rgb[center] > 210,
            "time={time} marker={:?}",
            &rgb[center..center + 4]
        );
    }
    p.panel.monitor.pin("camera", "view_projection", true);
    p.ready();
    let (_, cells) = p.pixels(true);
    let (pixels, remainder) = cells.as_chunks::<4>();
    assert!(remainder.is_empty());
    assert!(pixels.iter().any(|px| px[0] > px[2]));
    assert!(pixels.iter().any(|px| px[2] > px[0]));
    assert!(p.panel.undo.is_empty());
}

#[test]
fn adjustment_reads_the_backdrop_of_a_precomp_and_detaches_on_project_change() {
    let Some(mut p) = Project::new() else { return };
    let nested = p.comp(320, 160);
    let _below = p.red(&nested);
    let comp = p.comp(320, 160);
    p.cmd(
        "layer.create",
        json!({"comp":comp,"kind":"pre_comp","source":nested}),
    );
    let layer = path(&p.cmd("layer.create", json!({"comp":comp,"kind":"adjustment"}))["path"]);
    let effect = p.graph(&layer, image_graph::INVERT);
    p.open(&comp, &layer, &effect);
    p.ready();
    let (_, pixels) = p.pixels(false);
    let center = (80 * 320 + 160) * 4;
    assert_eq!(pixels[center..center + 4], [0, 255, 255, 255]);
    p.session.lock().project += 1;
    p.tick();
    assert!(!p.panel.monitor.live());
    assert!(p.panel.monitor.source.frame().is_none());
}

#[test]
fn adding_a_filter_rebinds_before_it_and_draft_sliders_reuse_both_pipelines() {
    let Some(mut p) = Project::new() else { return };
    let comp = p.comp(320, 160);
    let layer = p.red(&comp);
    p.session.lock().open_comp(&comp);
    p.session.lock().selected_layers = vec![layer.clone()];
    p.panel = GraphPanel::new(Graph::parse(image_graph::INVERT).unwrap());
    p.tick();
    let candidate = p.panel.monitor.source.candidate.clone().unwrap();
    assert!(candidate.effect.is_none());
    p.panel.monitor.switch(Some(candidate));
    p.ready();
    assert_eq!(p.pixels(false).1[..4], [0, 255, 255, 255]);

    let id = PanelId::new("node_graph");
    let mut requests = PanelRequests::default();
    let mut cx = PanelContext::new(
        &id,
        "Node Graph",
        &p.stage,
        &p.author,
        &p.resources,
        &mut requests,
    );
    p.panel.apply(&mut cx, &layer, None);
    let inv = requests.invocations.pop().unwrap();
    let added = path(&p.cmd(&inv.id, inv.params)["effects"][0]);
    p.ready();
    assert_eq!(
        p.panel
            .monitor
            .source
            .frame()
            .unwrap()
            .effect
            .as_ref()
            .unwrap()
            .path,
        added
    );
    assert_eq!(p.pixels(false).1[..4], [0, 255, 255, 255]);

    p.panel.edit(p.panel.graph.add_node("wgsl", [0., 320.]));
    let i = p.panel.graph.nodes.len() - 1;
    let node = &p.panel.graph.nodes[i];
    p.panel.monitor.pin(&node.id, "color", true);
    p.ready();
    let shader = |s: &Stream| s.gpu.as_ref().unwrap().current.as_ref().unwrap().0.clone();
    let m = &p.panel.monitor;
    let revision = m.source.frame().unwrap().revision;
    let (branch, output) = (shader(&m.branch), shader(&m.output));
    let original = p.panel.graph.source.clone();
    for step in 0..24 {
        p.panel
            .inline_value(i, 0, image_graph::PortValue::Float(step as f32 / 8.));
        p.ready();
        let m = &p.panel.monitor;
        assert_eq!(m.source.frame().unwrap().revision, revision);
        assert!(Arc::ptr_eq(&branch, &shader(&m.branch)));
        assert!(Arc::ptr_eq(&output, &shader(&m.output)));
        assert_eq!(p.panel.graph.source, original);
    }
    let info = bae_motion::query::comp_info(&p.stage, &comp).unwrap();
    for n in [11, 20, 1, 27, 6] {
        p.session
            .lock()
            .set_time(&info, info.frame_rate.frame_to_time(n));
        p.tick();
    }
    p.ready();
    assert_eq!(p.panel.monitor.source.frame().unwrap().seconds, 0.25);
    let other = p.red(&comp);
    p.session.lock().selected_layers = vec![other];
    p.tick();
    assert!(!p.panel.monitor.live());
    assert!(p.panel.monitor.source.frame().is_none());
}

#[test]
fn texture_sampling_respects_the_valid_subregion_alpha_and_working_space() {
    use bae_gpu::wgpu;
    use bae_render::{GpuImage, IRect, ImageAlpha};
    let Some(context) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut data = [[255_u8, 0, 255, 255]; 8];
    data[5] = [255, 0, 0, 128];
    data[6] = [0, 64, 0, 0];
    let texture = bae_gpu::transfer::create_texture_with_data(
        &context,
        &wgpu::TextureDescriptor {
            label: Some("padded layer"),
            size: wgpu::Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        data.as_flattened(),
    )
    .unwrap();
    let mut image = GpuImage::from_texture(texture, ImageAlpha::Straight);
    image.rect = IRect::new(2, 0, 6, 2);
    image.pixel_scale = 2.;
    image.origin = [1, 1];
    let mut frame = layer::Frame {
        full: [8, 2],
        camera: None,
        seconds: 0.,
        fps: 24.,
        linear: false,
        image: Some(image),
        effect: None,
        revision: 1,
    };
    let graph = Preview::for_layer(image_graph::INVERT, Some(("image", "image"))).unwrap();
    let mut gpu = Gpu::new(context, Arc::new(ViewportTextureRegistry::new()), true);
    let mut render = |frame: &layer::Frame, divisor| {
        let until = Instant::now() + Duration::from_secs(15);
        let size = frame.full.map(|n| n / divisor);
        while !gpu
            .draw(&graph, 1, size, 0., Some((frame, divisor)))
            .unwrap()
        {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1));
        }
        bae_gpu::transfer::read_texture(&gpu.context, gpu.view.as_ref().unwrap().texture())
            .unwrap()
            .data
    };
    assert_eq!(
        render(&frame, 2),
        [0, 0, 0, 0, 128, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // Coverage from the red pixel is 0.75 * 0.75 here. The transparent
    // green neighbour and the atlas's magenta padding contribute no RGB.
    assert_eq!(render(&frame, 1)[12..16], [72, 0, 0, 72]);
    frame.linear = true;
    frame.image.as_mut().unwrap().alpha = ImageAlpha::Opaque;
    frame.revision += 1;
    assert_eq!(render(&frame, 2)[8..12], [0, 137, 0, 255]);
}
