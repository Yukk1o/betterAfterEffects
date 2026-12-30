//! A graph instance carries its own source, including when rendered headlessly.
use crate::effects::sampled::{STORE, Shader};
use crate::{
    EffectTarget, Registry, TargetEffect, catalog::DefBuilder, gpu, params::Params, rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::effect::{
    STATE_PARAM,
    image_graph::{self, Compiled, Control, MATCH_NAME},
};
use bae_model::{Bytes, EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use parking_lot::Mutex;
use std::sync::Arc;

static PROGRAM: Shader = Shader {
    label: "bae.effects.image_graph.program",
    source: &[
        crate::wgsl!("../../effects/sampled.wgsl"),
        crate::wgsl!("image_graph.wgsl"),
    ],
};
static SHADER: Shader = Shader {
    label: "bae.effects.image_graph",
    source: &[
        crate::wgsl!("../../effects/sampled.wgsl"),
        crate::wgsl!("image_graph.wgsl"),
        crate::wgsl!("graph_simple.wgsl"),
    ],
};

struct ImageGraph {
    def: EffectDef,
    // Bounded by the source size limit and slot count. Bytes clones share storage.
    plans: Mutex<Vec<(Bytes, Arc<Compiled>)>>,
}

pub(super) fn register(r: &mut Registry) {
    // The command materializes only published defaults from the graph itself.
    let mut builder = DefBuilder::new(MATCH_NAME, "Image Graph", "Generate");
    for control in Control::ALL {
        let (name, zh) = control.names();
        let kind = image_graph::gradient_kind(control);
        builder.push(control as u32, name, zh, kind, None);
    }
    let (def, labels) = builder.build();
    let fx = ImageGraph {
        def,
        plans: Mutex::default(),
    };
    r.native(
        prewarm,
        [rust_builtin(
            (Arc::new(fx), labels),
            "image-graph",
            "图像节点",
            &["节点图", "Node Graph"],
        )],
    );
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    SHADER.kernel(rt, format)?;
    Ok(())
}

impl Effect for ImageGraph {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, p: &EffectParams<'_>) -> bool {
        self.plan(p.value(STATE_PARAM))
            .is_some_and(|c| c.plan.timed)
    }
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.plan(p.value(STATE_PARAM))
            .is_some_and(|c| c.plan.camera)
    }
    fn required_input(&self, p: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        // Arbitrary coordinate math can address any part of the preceding effect.
        if !output.is_empty()
            && self
                .plan(p.value(STATE_PARAM))
                .is_some_and(|c| c.plan.resamples)
        {
            available
        } else {
            output.intersect(&available)
        }
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl ImageGraph {
    fn plan(&self, state: Option<&Value>) -> Option<Arc<Compiled>> {
        let data = match state {
            Some(Value::Bytes(data)) => data,
            None => return Compiled::new(image_graph::EXAMPLE).map(Arc::new),
            _ => return None,
        };
        if let Some((_, plan)) = self.plans.lock().iter().find(|(key, _)| key == data) {
            return Some(plan.clone());
        }
        let plan = Arc::new(Compiled::new(data)?);
        let mut plans = self.plans.lock();
        if plans.len() == 16 {
            plans.remove(0);
        }
        plans.push((data.clone(), plan.clone()));
        Some(plan)
    }
}

impl TargetEffect for ImageGraph {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let compiled = self
            .plan(p.value(STATE_PARAM))
            .ok_or_else(|| RenderError::Other("Invalid or unsupported BAE image graph".into()))?;
        let mut plan = compiled.plan;
        // Evaluate on a copy. The cache is shared between frames and instances.
        if let Some(mut g) = plan.gradient {
            for control in Control::ALL.into_iter().filter(|c| plan.published(*c)) {
                let id = control as u32;
                match control {
                    Control::ColorA | Control::ColorB => {
                        if let Some(color) = p.color(id) {
                            let out = if control == Control::ColorA {
                                &mut g.a
                            } else {
                                &mut g.b
                            };
                            *out = color.map(|v| v as f32);
                        }
                    }
                    Control::Start | Control::End => {
                        if let Some([x, y]) = p.point(id) {
                            let [w, h] = p.layer_bounds.size().map(|n| f64::from(n.max(1)));
                            let out = if control == Control::Start {
                                &mut g.start
                            } else {
                                &mut g.end
                            };
                            *out = [(x / w) as f32, (y / h) as f32];
                        }
                    }
                    Control::Falloff => {
                        if let Some(v) = p.float(id) {
                            g.falloff = v.clamp(0.001, 1000.0) as f32;
                        }
                    }
                }
            }
            plan.gradient = Some(g);
        }
        if roi.is_empty() || (!plan.general && plan.gradient.is_none() && !plan.invert) {
            return Ok(input.clone());
        }
        let mode = plan.gradient.map_or(0, |g| 1 + g.mode as u32);
        let shader = if plan.general { &PROGRAM } else { &SHADER };
        shader.dispatch_code(
            "main",
            target,
            Params::new(&self.def, p),
            roi,
            input,
            [],
            [mode, u32::from(plan.invert)],
            compiled.body.clone(),
            |u, at| {
                for (i, c) in compiled.constants.iter().enumerate() {
                    u.f32s(at + (i + 6) * 16, c);
                }
                for control in &compiled.controls {
                    let value = image_graph::uniform_value(control, p.value(control.id));
                    u.f32s(at + (control.slot + 6) * 16, &value);
                }
                if plan.camera {
                    let size = p.scene.map_or_else(|| p.layer_bounds.size(), |s| s.size);
                    let rows = p
                        .scene
                        .and_then(|s| {
                            let view = s.camera.as_ref().or(s.default_camera.as_ref())?;
                            Some(crate::graph_camera(view, s.camera.is_some(), size))
                        })
                        .unwrap_or_else(|| image_graph::camera::default_values(size));
                    u.f32s(at + image_graph::camera::SLOT * 16, rows.as_flattened());
                }
                u.f32s(at + 80, &p.layer_bounds.size().map(|n| n as f32));
                u.u32(STORE, p.store() as u32)
                    .f32(at, u32::from(p.linear) as f32);
                if let Some(g) = plan.gradient {
                    u.f32s(at + 16, &g.start)
                        .f32s(at + 24, &g.end)
                        .f32s(at + 32, &g.a)
                        .f32s(at + 48, &g.b)
                        .f32(at + 64, g.falloff);
                }
            },
        )
    }
}
