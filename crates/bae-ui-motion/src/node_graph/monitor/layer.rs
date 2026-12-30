//! A layer checkout belongs to one project, composition, layer and effect.
//! The worker owns the renderer. Both monitors borrow the same leased image.
use super::*;
use crate::footage_status::FootageStatus;
use crate::gpu_preview::{PreviewEffects, PreviewSources, RenderEngine};
use crate::live_preview::{self, LiveScene};
use crate::preview_snapshot::PreviewSnapshot;
use bae_model::{Stage, Time};
use bae_render::effect::{LayerDependency, with_frame_wanted};
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderEffect};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Instant;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Instance {
    pub project: u64,
    pub comp: PrimPath,
    pub layer: PrimPath,
    /// None previews the input of a new effect at the end of the stack.
    pub effect: Option<PrimPath>,
}

impl Instance {
    pub fn valid(&self, cx: &PanelContext<'_>) -> bool {
        let session = crate::common::session(cx.resources);
        let s = session.lock();
        self.project == s.project
            && s.active_comp.as_ref() == Some(&self.comp)
            && (s.selected_layers.is_empty()
                || s.selected_layers.as_slice() == std::slice::from_ref(&self.layer))
            && cx.stage.has_prim(&self.layer)
            && self.effect.as_ref().is_none_or(|path| {
                cx.stage.prim(path).is_some_and(|v| {
                    v.value("match_name").and_then(Value::as_str) == Some(image_graph::MATCH_NAME)
                }) && bae_motion::effect::effects_of(cx.stage, &self.layer).contains(path)
            })
    }
}

struct Request {
    scene: Arc<LiveScene>,
    time: Time,
    overrides: Vec<bae_anim::AttrOverride>,
    divisor: u32,
    sampled: bool,
    camera: bool,
    stopped: u64,
}

impl Request {
    fn covers(&self, next: &Self, playing: bool) -> bool {
        Arc::ptr_eq(&self.scene, &next.scene)
            && self.stopped == next.stopped
            && (self.sampled || !next.sampled)
            && (self.camera || !next.camera)
            && self.divisor == next.divisor
            && self.overrides == next.overrides
            && (playing || self.time == next.time)
    }
}

pub(super) struct Frame {
    pub full: [u32; 2],
    pub camera: Option<image_graph::camera::Values>,
    pub seconds: f32,
    pub fps: f32,
    pub linear: bool,
    pub image: Option<GpuImage>,
    pub effect: Option<RenderEffect>,
    pub revision: u64,
}

impl Frame {
    /// The composited checkout covers a rect in full-resolution pixels. The
    /// preview shader uses the output grid, even on a smaller thumbnail.
    pub fn coords(&self, image: &GpuImage, divisor: u32) -> [f32; 12] {
        let grid = f64::from(divisor);
        let [w, h] = image.texel_size();
        [
            (f64::from(image.rect.x0) / grid) as f32,
            (f64::from(image.rect.y0) / grid) as f32,
            (grid / image.pixel_scale) as f32,
            u32::from(self.linear) as f32,
            image.origin[0] as f32,
            image.origin[1] as f32,
            w as f32,
            h as f32,
            match image.alpha {
                ImageAlpha::Premultiplied => 0.,
                ImageAlpha::Straight => 1.,
                ImageAlpha::Opaque => 2.,
            },
            0.,
            0.,
            0.,
        ]
    }

    /// Public controls follow the evaluated instance. Private defaults and
    /// new controls that have no parameter yet belong to the local draft.
    pub fn parameters(&self, graph: &Preview) -> [[f32; 4]; 6] {
        let mut slots: [[f32; 4]; 6] = graph.values[..6].try_into().unwrap();
        let [w, h] = self.full.map(f64::from);
        slots[5] = [w as f32, h as f32, 0., 0.];
        let Some(effect) = &self.effect else {
            return slots;
        };
        let params = EffectParams::new(effect);
        for control in Control::ALL
            .into_iter()
            .filter(|c| graph.plan.published(*c))
        {
            let id = control as u32;
            match control {
                Control::ColorA | Control::ColorB => {
                    if let Some(c) = params.color(id) {
                        slots[if control == Control::ColorA { 2 } else { 3 }] = c.map(|v| v as f32);
                    }
                }
                Control::Start | Control::End => {
                    if let Some([x, y]) = params.point(id) {
                        let i = if control == Control::Start { 0 } else { 2 };
                        slots[1][i] = (x / w) as f32;
                        slots[1][i + 1] = (y / h) as f32;
                    }
                }
                Control::Falloff => {
                    if let Some(v) = params.float(id) {
                        slots[4][0] = v.clamp(0.001, 1000.) as f32;
                    }
                }
            }
        }
        slots
    }
}

// None means the renderer is still preparing a source. Never publish a
// partially drawn frame or use the source of one time with another's clock.
type ResultFrame = Result<Option<Frame>, String>;

fn render(
    engine: &mut RenderEngine,
    stage: &Stage,
    target: &Instance,
    job: &Request,
    limit: u32,
) -> ResultFrame {
    engine.anim.set_overrides(job.overrides.clone());
    let mut scene = match engine
        .anim
        .evaluate_around(stage, &target.comp, job.time, &target.layer)
    {
        Ok(scene) => scene,
        Err(e) if e.is_warming_up() => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let comp_size = [scene.width, scene.height];
    let camera = job.camera.then(|| {
        bae_effects::graph_camera(&scene.view_camera(), scene.camera.is_some(), comp_size)
    });
    let layer = scene
        .layers
        .iter_mut()
        .find(|l| l.path == target.layer)
        .ok_or("Layer unavailable")?;
    if !(layer.in_point..layer.out_point).contains(&job.time) {
        return Err("Outside layer duration".into());
    }
    let full = if layer.adjustment || bae_render::graph::comp_space_effects(layer) {
        comp_size
    } else {
        layer.content.known_size().unwrap_or(comp_size)
    };
    let [w, h] = full.map(|n| n.div_ceil(job.divisor));
    if w == 0 || h == 0 || w.max(h) > limit {
        return Err("Choose a smaller preview resolution".into());
    }
    let effect = match &target.effect {
        Some(path) => Some(
            layer
                .effects
                .iter()
                .find(|e| e.path == *path && e.effect == image_graph::MATCH_NAME)
                .ok_or("Layer effect unavailable")?
                .clone(),
        ),
        None => None,
    };
    let mut frame = Frame {
        full,
        camera,
        seconds: layer.time.as_seconds() as f32,
        fps: (1. / scene.frame_rate.frame_duration().as_seconds()) as f32,
        linear: scene.working_space.blend_space() == bae_color::BlendSpace::LinearBuffers,
        effect,
        image: None,
        revision: 0,
    };
    if job.sampled {
        // plan_content drops a warming footage/custom source before a graph
        // exists. A layer checkout then returns Ok(None) instead of the
        // incomplete frame that a composition checkout would produce.
        let warming_source = layer.active
            && matches!(
                layer.content,
                bae_render::LayerContent::Footage(_) | bae_render::LayerContent::Custom(_)
            );
        let path = if let Some(effect) = &target.effect {
            effect.clone()
        } else {
            // A marker in this evaluation only. BeforeEffect also resolves the
            // backdrop of an adjustment layer, unlike a source-only checkout.
            let path = layer
                .path
                .child("graph_preview")
                .map_err(|e| e.to_string())?;
            layer.effects.push(RenderEffect {
                path: path.clone(),
                effect: image_graph::MATCH_NAME.into(),
                enabled: false,
                params: Vec::new(),
            });
            path
        };
        let dep = LayerDependency::before_effect(target.layer.clone(), job.time, path);
        let (request, _) = RenderEngine::request(stage, &scene, [job.divisor; 2], None);
        let mut frames = bae_render::eval::EvaluatorFrames {
            stage,
            evaluator: &mut engine.anim,
        };
        // A decoder can still be opening when the renderer builds its graph.
        // This is reported before there is a RenderedFrame to mark incomplete.
        let rendered = match engine.renderer.render_layer(
            &scene,
            &request,
            &mut frames,
            &dep,
            IRect::from_size(w, h),
        ) {
            Err(e) if e.is_warming_up() => return Ok(None),
            Err(e) => return Err(e.to_string()),
            Ok(None) if warming_source => return Ok(None),
            Ok(None) => return Err("Layer has no image".into()),
            Ok(Some(frame)) if frame.incomplete => return Ok(None),
            Ok(Some(frame)) => frame,
        };
        if let Some(failure) = rendered.effect_failures.first() {
            return Err(failure.message.clone());
        }
        if let Some(failure) = rendered.footage_failures.first() {
            return Err(failure.message.clone());
        }
        frame.image = Some(rendered.image);
    }
    Ok(Some(frame))
}

pub(super) struct Feed {
    pub context: Arc<GpuContext>,
    scene: Option<Arc<LiveScene>>,
    jobs: SyncSender<Request>,
    results: Receiver<(Request, ResultFrame)>,
    _alive: Arc<()>,
    busy: bool,
    completed: Option<Request>,
    pub frame: Option<Frame>,
    error: Option<String>,
    retry: Option<(Instant, Instant)>,
}

impl Feed {
    pub fn new(
        context: Arc<GpuContext>,
        instance: Instance,
        ctx: egui::Context,
    ) -> Result<Self, String> {
        let (jobs, requests) = mpsc::sync_channel::<Request>(1);
        let (results, inbox) = mpsc::channel();
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);
        let gpu = context.clone();
        std::thread::Builder::new()
            .name("bae-graph-layer".into())
            .spawn(move || {
                let limit = gpu.device().limits().max_texture_dimension_2d;
                let mut engine = RenderEngine::new(gpu, 0);
                engine.renderer.yield_to_ui(true);
                let mut scene = None;
                let wanted: bae_render::effect::FrameWanted =
                    Arc::new(move || weak.strong_count() != 0);
                while let Ok(job) = requests.recv() {
                    if !wanted() {
                        break;
                    }
                    let result = with_frame_wanted(wanted.clone(), || {
                        live_preview::prepare(&mut engine, &mut scene, &job.scene)
                            .ok_or("Layer unavailable")?;
                        let stage = &scene.as_ref().unwrap().1;
                        let frame = render(&mut engine, stage, &instance, &job, limit)?;
                        if job.sampled {
                            engine.renderer.wait_idle().map_err(|e| e.to_string())?;
                        }
                        Ok(frame)
                    });
                    if results.send((job, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            context,
            scene: None,
            jobs,
            results: inbox,
            _alive: alive,
            busy: false,
            completed: None,
            frame: None,
            error: None,
            retry: None,
        })
    }

    pub fn update(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        comp: &PrimPath,
        divisor: u32,
        sampled: bool,
        camera: bool,
    ) -> Result<bool, String> {
        let Some(files) =
            FootageStatus::shared(ui.ctx()).snapshot(cx.stage, cx.resources, ui.ctx())
        else {
            return Ok(false);
        };
        let sources = cx.resources.get::<PreviewSources>();
        let effects = cx.resources.get::<PreviewEffects>();
        let key = (
            cx.stage.revision(),
            sources.map(|r| r.0.generation()),
            effects.map(|r| r.0.generation()),
        );
        if self
            .scene
            .as_ref()
            .is_none_or(|s| s.key != key || s.files.generation != files.generation)
        {
            self.scene = Some(Arc::new(LiveScene {
                key,
                files,
                snapshot: PreviewSnapshot::take(cx.stage),
                sources: sources.cloned(),
                effects: effects.cloned(),
            }));
        }
        let session = crate::common::session(cx.resources);
        let s = session.lock();
        let next = Request {
            scene: self.scene.as_ref().unwrap().clone(),
            time: s.time(comp),
            overrides: s.live_overrides(cx.stage),
            divisor,
            sampled,
            camera,
            stopped: bae_gpu::stopped_submissions(),
        };
        let playing = s.preview_time(comp).is_some();
        drop(s);
        self.poll(next, playing)
    }

    // At most one checkout in flight. New playhead positions replace the
    // request that would follow it, instead of queuing frames behind a decoder.
    fn poll(&mut self, next: Request, playing: bool) -> Result<bool, String> {
        if self.busy {
            match self.results.try_recv() {
                Ok((job, result)) => {
                    self.busy = false;
                    let exact = job.covers(&next, false);
                    let current = self
                        .completed
                        .as_ref()
                        .is_some_and(|c| c.covers(&next, false));
                    if exact
                        || (!current && job.covers(&next, playing) && matches!(result, Ok(Some(_))))
                    {
                        self.error = None;
                        match result {
                            Ok(Some(mut frame)) => {
                                frame.revision = self.frame.as_ref().map_or(1, |f| f.revision + 1);
                                self.frame = Some(frame);
                                self.retry = None;
                            }
                            Ok(None) => {
                                let now = Instant::now();
                                let started = self.retry.map_or(now, |r| r.0);
                                if now.duration_since(started) > Duration::from_secs(15) {
                                    self.error = Some("Layer preview timed out".into());
                                    self.retry = None;
                                } else {
                                    self.retry = Some((started, now + Duration::from_millis(40)));
                                }
                            }
                            Err(e) => {
                                self.retry = None;
                                self.error = Some(e);
                            }
                        }
                        self.completed = Some(job);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => return Err("Layer preview stopped".into()),
            }
        }
        if self
            .completed
            .as_ref()
            .is_some_and(|c| c.covers(&next, false))
        {
            if let Some(e) = &self.error {
                return Err(e.clone());
            }
            match self.retry {
                None => return Ok(true),
                Some((_, at)) if Instant::now() < at => return Ok(false),
                _ => {}
            }
        } else {
            self.retry = None;
        }
        if !self.busy {
            self.jobs
                .try_send(next)
                .map_err(|_| "Layer preview stopped")?;
            self.busy = true;
        }
        Ok(false)
    }
}
