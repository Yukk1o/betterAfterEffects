//! Image graph command and lifecycle hooks. Keep graph-specific state and
//! archived animation attributes out of ordinary effect operations.
use super::*;
use bae_model::effect::{STATE_ATTR, image_graph};

pub(super) struct ApplyGraph(pub(super) Arc<Registry<EffectDef>>);

#[derive(Deserialize, JsonSchema)]
pub(super) struct ApplyGraphParams {
    layer: PrimPath,
    /// An existing image graph on this layer to replace. Omit to append.
    #[serde(default)]
    effect: Option<PrimPath>,
    /// Complete UTF-8 .baegraph file, including its format marker.
    source: String,
}

impl bae_model::Command for ApplyGraph {
    type Params = ApplyGraphParams;
    type Output = EffectsOutput;
    const ID: &'static str = "node_graph.apply";
    const TITLE: &'static str = "Apply Image Graph";
    const DESCRIPTION: &'static str =
        "Append a supported BAE image graph to one layer or update the specified graph on it.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        ensure_unlocked(tx.stage(), [&p.layer])?;
        if !query::is_layer(tx.stage(), &p.layer)
            || matches!(
                query::layer_kind(tx.stage(), &p.layer).as_deref(),
                Some("camera" | "light" | "audio" | "model" | "mesh")
            )
        {
            return Err(fail("select a layer that supports image effects"));
        }
        let plan = image_graph::compile(p.source.as_bytes())
            .ok_or_else(|| fail("unsupported image graph"))?;
        let path = if let Some(effect) = p.effect {
            if require_effect(tx.stage(), &effect)? != p.layer
                || !tx.stage().prim(&effect).is_some_and(|v| {
                    v.value("match_name").and_then(Value::as_str) == Some(image_graph::MATCH_NAME)
                })
            {
                return Err(fail("expected an image graph on the selected layer"));
            }
            effect
        } else {
            let def = find_def(&self.0, image_graph::MATCH_NAME)
                .ok_or_else(|| fail("image graph renderer unavailable"))?;
            add_instance(tx, &p.layer, &def, None)?
        };
        // Only active controls have param:* attributes. Keep a retired control's
        // entire spec (keys and expression included) out of evaluation and the timeline.
        let size = layer_size(tx.stage(), &p.layer).unwrap_or([1.0; 2]);
        for control in image_graph::Control::ALL {
            let attr = param_attr(control as u32);
            let archive = format!("graph:retired:{}", control.port());
            let spec = |key: &str| tx.stage().prim(&path).and_then(|v| v.attr(key).cloned());
            match (
                image_graph::instance_value(plan, control, size),
                spec(&attr),
                spec(&archive),
            ) {
                (Some(value), None, saved) => {
                    let restored = saved.is_some();
                    write_attr(
                        tx,
                        &path,
                        &attr,
                        saved.unwrap_or_else(|| AttrSpec::with_value(value)),
                    )?;
                    if restored {
                        tx.clear_attr(&path, &archive)?;
                    }
                }
                (None, Some(active), _) => {
                    write_attr(tx, &path, &archive, active)?;
                    tx.clear_attr(&path, &attr)?;
                }
                _ => {}
            }
        }
        set(
            tx,
            &path,
            STATE_ATTR,
            Value::Bytes(p.source.into_bytes().into()),
        )?;
        Ok(EffectsOutput {
            effects: vec![path],
        })
    }
}

pub(super) fn initialize(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    match_name: &str,
) -> Result<(), CommandError> {
    if match_name == image_graph::MATCH_NAME {
        set(
            tx,
            path,
            STATE_ATTR,
            Value::Bytes(image_graph::EXAMPLE.to_vec().into()),
        )?;
    }
    Ok(())
}

/// Read graph state once per reset. A missing or invalid graph has no
/// published defaults and must not acquire ordinary effect defaults.
pub(super) enum Defaults {
    Standard,
    Graph(Option<(image_graph::Plan, [f64; 2])>),
}

impl Defaults {
    pub(super) fn read(
        stage: &Stage,
        effect: &PrimPath,
        layer: &PrimPath,
        match_name: &str,
    ) -> Self {
        if match_name != image_graph::MATCH_NAME {
            return Self::Standard;
        }
        let data = stage.prim(effect).and_then(|view| {
            let Value::Bytes(source) = view.value(STATE_ATTR)? else {
                return None;
            };
            Some((image_graph::compile(source)?, layer_size(stage, layer)?))
        });
        Self::Graph(data)
    }

    pub(super) fn value(
        &self,
        stage: &Stage,
        layer: &PrimPath,
        param: &bae_model::EffectParamDef,
    ) -> Option<Value> {
        match self {
            Self::Standard => instance_default(stage, layer, param),
            Self::Graph(None) => None,
            Self::Graph(Some((plan, size))) => {
                let control = image_graph::Control::ALL
                    .into_iter()
                    .find(|c| *c as u32 == param.id)?;
                image_graph::instance_value(*plan, control, *size)
            }
        }
    }
}
