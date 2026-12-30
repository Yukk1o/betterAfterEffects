//! Bulk changes to a draft. Keep the original JSON, including extension fields.
use super::*;

/// Only editable graphs can produce fragments. Never deserialize an external
/// clipboard as a trusted draft.
pub struct Fragment {
    nodes: Vec<(Value, [f32; 2])>,
    edges: Vec<Value>,
    minimum_version: u32,
}

impl Graph {
    pub fn position_nodes(&self, positions: &[(usize, [f32; 2])]) -> Result<Self, GraphError> {
        if positions
            .iter()
            .any(|(i, pos)| *i >= self.nodes.len() || !pos.iter().all(|v| v.is_finite()))
        {
            return Err(GraphError::Node);
        }
        self.edit(|doc| {
            for &(i, pos) in positions {
                doc["nodes"][i]["position"] = json!(pos);
            }
        })
    }

    fn selection_ids(&self, indices: &[usize]) -> Result<HashSet<&str>, GraphError> {
        if !self.editable || indices.is_empty() {
            return Err(GraphError::Node);
        }
        indices
            .iter()
            .map(|&i| {
                self.nodes
                    .get(i)
                    .filter(|n| n.operation.kind != "color_output")
                    .map(|n| n.id.as_str())
                    .ok_or(GraphError::Node)
            })
            .collect()
    }

    pub fn remove_nodes(&self, indices: &[usize]) -> Result<Self, GraphError> {
        let ids = self.selection_ids(indices)?;
        self.edit(|doc| {
            if doc["connections"]
                .as_array()
                .unwrap()
                .iter()
                .skip(self.wires.len())
                .any(|w| ids.contains(w["to"]["node"].as_str().unwrap()))
            {
                parameters::remove_bindings(doc, None);
            }
            doc["connections"].as_array_mut().unwrap().retain(|w| {
                !["from", "to"]
                    .iter()
                    .any(|side| ids.contains(w[*side]["node"].as_str().unwrap()))
            });
            doc["nodes"]
                .as_array_mut()
                .unwrap()
                .retain(|n| !ids.contains(n["id"].as_str().unwrap()));
        })
    }

    pub fn copy_nodes(&self, indices: &[usize]) -> Result<Fragment, GraphError> {
        let ids = self.selection_ids(indices)?;
        let mut doc: Value = serde_json::from_str(&self.source).map_err(|_| GraphError::Format)?;
        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| ids.contains(n.id.as_str()))
            .map(|(i, n)| (doc["nodes"][i].take(), n.position))
            .collect();
        let edges = self
            .wires
            .iter()
            .enumerate()
            .filter(|(_, (a, b))| {
                [a, b]
                    .iter()
                    .all(|s| ids.contains(self.nodes[s.node].id.as_str()))
            })
            .map(|(i, _)| doc["connections"][i].take())
            .collect();
        let minimum_version = self
            .nodes
            .iter()
            .filter(|n| ids.contains(n.id.as_str()))
            .filter_map(|n| n.operation.typed.as_ref())
            .map(Op::minimum_version)
            .max()
            .unwrap_or(1);
        Ok(Fragment {
            nodes,
            edges,
            minimum_version,
        })
    }

    pub fn paste_nodes(&self, fragment: &Fragment, offset: [f32; 2]) -> Result<Self, GraphError> {
        if self.nodes.len() + fragment.nodes.len() > MAX_NODES
            || self.wires.len() + fragment.edges.len() > MAX_EDGES
        {
            return Err(GraphError::Limit);
        }
        if !offset.iter().all(|v| v.is_finite()) {
            return Err(GraphError::Node);
        }
        let mut used: HashSet<_> = self.nodes.iter().map(|n| n.id.clone()).collect();
        let mut ids = HashMap::new();
        let mut serial = 0;
        self.edit(|doc| {
            require_version(doc, fragment.minimum_version);
            for (node, [x, y]) in &fragment.nodes {
                let mut copy = node.clone();
                let kind = node["operation"]["kind"].as_str().unwrap();
                let id = loop {
                    serial += 1;
                    let id = format!("{kind}_{serial}");
                    if used.insert(id.clone()) {
                        break id;
                    }
                };
                if node.get("input_defaults").is_some() && doc["format_version"] == 1 {
                    doc["format_version"] = json!(2);
                }
                if kind == "wgsl"
                    && let Some(inputs) = copy["operation"]["inputs"].as_array_mut()
                {
                    for input in inputs {
                        if let Some(fields) = input.as_object_mut() {
                            fields.remove("id");
                        }
                    }
                }
                copy["id"] = json!(id);
                ids.insert(node["id"].as_str().unwrap(), id);
                copy["position"] = json!([x + offset[0], y + offset[1]]);
                doc["nodes"].as_array_mut().unwrap().push(copy);
            }
            for edge in &fragment.edges {
                let mut copy = edge.clone();
                for side in ["from", "to"] {
                    copy[side]["node"] = json!(ids[edge[side]["node"].as_str().unwrap()]);
                }
                doc["connections"].as_array_mut().unwrap().push(copy);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_remaps_only_internal_wires_preserving_defaults_and_metadata() {
        let mut doc: Value = serde_json::from_slice(EXAMPLE).unwrap();
        doc["nodes"][1]["display_name"] = json!("Sunrise");
        doc["nodes"][1]["collapsed"] = json!(true);
        let graph = Graph::parse(doc.to_string().as_bytes()).unwrap();
        let part = graph.copy_nodes(&[1, 0]).unwrap();
        let once = graph.paste_nodes(&part, [15.0, 200.0]).unwrap();
        let twice = once.paste_nodes(&part, [30.0, 400.0]).unwrap();
        assert_eq!(twice.nodes.len(), 7);
        assert_eq!(twice.wires.len(), 4);
        assert_eq!(
            twice.wires[3],
            (Socket { node: 5, row: 0 }, Socket { node: 6, row: 0 })
        );
        assert_eq!(twice.nodes[6].position, [310.0, 400.0]);
        let pasted: Value = serde_json::from_str(&twice.source).unwrap();
        assert_eq!(pasted["nodes"][6]["display_name"], "Sunrise");
        assert_eq!(
            pasted["nodes"][6]["input_defaults"],
            doc["nodes"][1]["input_defaults"]
        );
        assert_eq!(pasted["nodes"][6]["collapsed"], true);
        assert!(twice.remove_nodes(&[3, 4, 5, 6]).unwrap().plan.is_some());
        assert!(graph.copy_nodes(&[2]).is_err());
        assert!(graph.remove_nodes(&[0, 2]).is_err());
        assert!(
            graph
                .position_nodes(&[(0, [0.0, 100.0]), (1, [f32::NAN, 0.0])])
                .is_err()
        );
    }
}
