//! Image graph command and lifecycle hooks. Keep graph-specific state and
//! archived animation attributes out of ordinary effect operations.
use super::*;
use bae_model::effect::{STATE_ATTR, image_graph};

pub(super) struct ApplyGraph(pub(super) Arc<Registry<EffectDef>>);

#[derive(Serialize, JsonSchema)]
pub(super) struct AppliedGraph {
    effects: Vec<PrimPath>,
    /// Active controls in display order. Target their attr on effects[0].
    parameters: Vec<AppliedParameter>,
}

#[derive(Serialize, JsonSchema)]
struct AppliedParameter {
    node: Option<String>,
    port: String,
    attr: String,
    name_zh: String,
    #[serde(flatten)]
    def: bae_model::EffectParamDef,
}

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
    type Output = AppliedGraph;
    const ID: &'static str = "node_graph.apply";
    const TITLE: &'static str = "Apply Image Graph";
    const DESCRIPTION: &'static str = "Append or update a BAE image graph. Use effects[0] and parameters[].attr for values, keyframes and expressions.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<AppliedGraph, CommandError> {
        ensure_unlocked(tx.stage(), [&p.layer])?;
        if !query::is_layer(tx.stage(), &p.layer)
            || matches!(
                query::layer_kind(tx.stage(), &p.layer).as_deref(),
                Some("camera" | "light" | "audio" | "model" | "mesh")
            )
        {
            return Err(fail("select a layer that supports image effects"));
        }
        let source = bae_model::Bytes::from(p.source.into_bytes());
        let layout = image_graph::Layout::load(&source).map_err(fail)?;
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
        // The source, retirements and activations are a single undoable command.
        // Traverse the old layout first: an ID can change widget type, and its
        // old keys must be archived before the replacement gets a default.
        let previous = tx
            .stage()
            .prim(&path)
            .and_then(|p| image_graph::Layout::of(&p));
        if let Some(old) = previous {
            for field in &old.fields {
                let id = field.param.id;
                if layout
                    .field(id)
                    .is_some_and(|next| next.archive == field.archive)
                {
                    continue;
                }
                let attr = param_attr(id);
                if let Some(active) = tx.stage().prim(&path).and_then(|v| v.attr(&attr).cloned()) {
                    write_attr(tx, &path, &field.archive, active)?;
                    tx.clear_attr(&path, &attr)?;
                }
            }
        }
        for field in &layout.fields {
            let attr = param_attr(field.param.id);
            let view = tx
                .stage()
                .prim(&path)
                .ok_or_else(|| fail("missing graph instance"))?;
            if view.attr(&attr).is_some() {
                continue;
            }
            if let Some(saved) = view.attr(&field.archive).cloned() {
                write_attr(tx, &path, &attr, saved)?;
                tx.clear_attr(&path, &field.archive)?;
            } else if let Some(value) = instance_default(tx.stage(), &p.layer, &field.param) {
                write_attr(tx, &path, &attr, AttrSpec::with_value(value))?;
            }
        }
        set(tx, &path, STATE_ATTR, Value::Bytes(source))?;
        Ok(AppliedGraph {
            effects: vec![path],
            parameters: layout
                .fields
                .iter()
                .map(|field| AppliedParameter {
                    node: field.node.clone(),
                    port: field.port.clone(),
                    attr: param_attr(field.param.id),
                    name_zh: field.zh.clone(),
                    def: field.param.clone(),
                })
                .collect(),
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

/// Use only the active controls of this instance when resetting an effect.
/// The registered graph definition deliberately carries no default values.
pub(super) fn for_reset(stage: &Stage, effect: &PrimPath, def: Arc<EffectDef>) -> Arc<EffectDef> {
    if def.match_name == image_graph::MATCH_NAME
        && let Some(layout) = stage.prim(effect).and_then(|v| image_graph::Layout::of(&v))
    {
        return layout.definition(&def, false);
    }
    def
}
