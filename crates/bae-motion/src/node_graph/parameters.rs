//! A published input is a normal parameter node and wire in the saved graph.
//! The editor presents that pair inline on the owning gradient.
use super::*;
use bae_model::effect::image_graph::Control;

impl Graph {
    pub fn publish(&self, control: Control, on: bool) -> Result<Self, GraphError> {
        let plan = self.plan.ok_or(GraphError::Format)?;
        let gradient = plan.gradient.ok_or(GraphError::Node)?;
        let target = self
            .nodes
            .iter()
            .find(|n| n.operation.kind == "gradient")
            .ok_or(GraphError::Node)?;
        let port = control.port();
        let graph = self.edit(|doc| {
            if plan.published(control) == on {
                return;
            }
            if !on {
                remove_bindings(doc, Some(port));
                return;
            }
            let (en, zh) = control.names();
            let (min, max) = match control {
                Control::Start | Control::End => (-1.0e6, 1.0e6),
                Control::ColorA | Control::ColorB => (0., 1.),
                Control::Falloff => (0.001, 1000.),
            };
            doc["public_parameters"]
                .as_array_mut()
                .unwrap()
                .push(json!({
                    "id":port, "name":zh, "english_name":en, "animatable":true,
                    "value_type":control.value_type(), "default":control.components(gradient),
                    "min":min,"max":max,"step":0.001,"units":""
                }));
            let nodes = doc["nodes"].as_array_mut().unwrap();
            let id = (0..=nodes.len())
                .map(|i| format!("public_{port}_{i}"))
                .find(|id| nodes.iter().all(|n| n["id"] != *id))
                .unwrap();
            let [x, y] = target.position;
            nodes.push(json!({
                "id":id, "version":1, "position":[x-260.0,y+100.0*control as u32 as f32],
                "operation":{"kind":"parameter","parameter":port}
            }));
            doc["connections"].as_array_mut().unwrap().push(json!({
                "from":{"node":id,"port":"value"}, "to":{"node":target.id,"port":port}
            }));
        })?;
        graph.plan.ok_or(GraphError::Format)?;
        Ok(graph)
    }
}

pub(super) fn remove_bindings(doc: &mut Value, port: Option<&str>) {
    let remove = |id: &Value| port.is_none_or(|p| id == p);
    let mut ids = HashSet::new();
    doc["nodes"].as_array_mut().unwrap().retain(|node| {
        if node["operation"]["kind"] == "parameter" && remove(&node["operation"]["parameter"]) {
            ids.insert(node["id"].as_str().unwrap().to_owned());
            false
        } else {
            true
        }
    });
    doc["connections"]
        .as_array_mut()
        .unwrap()
        .retain(|wire| !ids.contains(wire["from"]["node"].as_str().unwrap()));
    doc["public_parameters"]
        .as_array_mut()
        .unwrap()
        .retain(|p| !remove(&p["id"]));
}

/// Keep visible indices aligned with the source arrays used by draft edits.
pub(super) fn inline(doc: &mut Document, source: &mut String) -> Result<(), GraphError> {
    let mut hidden = HashSet::new();
    doc.nodes.retain(|node| {
        if node.operation.kind != "parameter" {
            return true;
        }
        hidden.insert(node.id.clone());
        false
    });
    if hidden.is_empty() {
        return Ok(());
    }
    doc.connections
        .retain(|wire| !hidden.contains(&wire.from.node));
    let mut raw: Value = serde_json::from_str(source).map_err(|_| GraphError::Format)?;
    raw["nodes"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|n| n["operation"]["kind"] == "parameter");
    raw["connections"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|w| hidden.contains(w["from"]["node"].as_str().unwrap()));
    *source = raw.to_string();
    if source.len() > 256 * 1024 {
        return Err(GraphError::Limit);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_inputs_are_inline_and_follow_named_wires() {
        let mut graph = Graph::parse(EXAMPLE).unwrap();
        for c in Control::ALL {
            graph = graph.publish(c, true).unwrap();
        }
        let mut doc: Value = serde_json::from_str(&graph.source).unwrap();
        assert_eq!(doc["public_parameters"].as_array().unwrap().len(), 5);
        assert_eq!(doc["nodes"].as_array().unwrap().len(), 8);
        for name in ["public_parameters", "nodes", "connections"] {
            doc[name].as_array_mut().unwrap().reverse();
        }
        let parsed = Graph::parse(doc.to_string().as_bytes()).unwrap();
        assert_eq!(parsed.plan, graph.plan);
        assert_eq!((parsed.nodes.len(), parsed.wires.len()), (3, 2));
        let edited = parsed.toggle_invert().unwrap().toggle_invert().unwrap();
        assert_eq!(edited.plan, graph.plan);
        let extra = graph.add_node("color_math", [0., 230.]).unwrap();
        assert_eq!(extra.remove_node(3).unwrap().plan, graph.plan);
        let detached = graph.remove_node(1).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&detached.source).unwrap()["public_parameters"],
            json!([])
        );
        for c in Control::ALL {
            graph = graph.publish(c, false).unwrap();
        }
        assert_eq!(graph.plan, compile(EXAMPLE));
        for (key, bad) in [
            ("id", json!("unknown")),
            ("value_type", json!("color")),
            ("default", json!([1, 1, 1, 1])),
            ("animatable", json!(false)),
        ] {
            let mut broken = doc.clone();
            broken["public_parameters"][0][key] = bad;
            assert!(compile(broken.to_string().as_bytes()).is_none(), "{key}");
        }
        doc["connections"][0]["from"]["port"] = json!("color");
        assert!(compile(doc.to_string().as_bytes()).is_none());
    }
}
