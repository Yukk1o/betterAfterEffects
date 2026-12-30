//! Outer-scope view of a Kilonova .baegraph. Only a separately checked
//! subset can be applied. Keep the complete document, never serialize the view.
//! Adapted from motion-graph/document.rs and groups.rs (assets/licenses/Kilonova.txt).

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::Path;

mod parameters;
mod selection;
pub use selection::Fragment;

pub use bae_model::effect::image_graph::EXAMPLE;
#[cfg(test)]
use bae_model::effect::image_graph::INVERT;
pub use bae_model::effect::image_graph::Type as PortType;
use bae_model::effect::image_graph::{
    ColorOp, FORMAT_VERSION, Input, Operation as Op, Plan, compile,
};
// Match the companion's metadata + base64 image budget and default compiler limits.
const MAX_BYTES: usize = 24 * 1024 * 1024;
const MAX_NODES: usize = 512;
const MAX_EDGES: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum GraphError {
    Read,
    Format,
    Limit,
    Node,
    Connection,
    Cycle,
}

#[derive(Deserialize)]
struct Document {
    format: String,
    format_version: u32,
    name: String,
    english_name: String,
    nodes: Vec<Node>,
    connections: Vec<Connection>,
}

#[derive(Deserialize, Debug)]
pub struct Node {
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    version: u32,
    pub operation: Operation,
    #[serde(default)]
    input_defaults: HashMap<String, Value>,
    #[serde(default)]
    pub position: [f32; 2],
    #[serde(skip)]
    pub inputs: Vec<String>,
    #[serde(skip)]
    pub outputs: Vec<String>,
    #[serde(skip)]
    types: [Vec<PortType>; 2],
}

#[derive(Deserialize, Debug)]
#[serde(try_from = "Value")]
pub struct Operation {
    pub kind: String,
    pub typed: Option<Op>,
}
impl TryFrom<Value> for Operation {
    type Error = &'static str;
    fn try_from(v: Value) -> Result<Self, Self::Error> {
        let kind = v["kind"]
            .as_str()
            .ok_or("missing operation kind")?
            .to_owned();
        Ok(Self {
            kind,
            typed: serde_json::from_value(v).ok(),
        })
    }
}

#[derive(Deserialize)]
struct Port {
    node: String,
    port: String,
}

#[derive(Deserialize)]
struct Connection {
    from: Port,
    to: Port,
}

/// A node index and a row in its input or output column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Socket {
    pub node: usize,
    pub row: usize,
}

impl Node {
    pub fn mapping_value(&self, port: &str) -> Option<Input> {
        if !matches!(self.operation.typed, Some(Op::UvMapping {})) {
            return None;
        }
        match self.input_defaults.get(port) {
            Some(value) => serde_json::from_value(value.clone()).ok(),
            None => Input::mapping_default(port),
        }
    }
    fn declare_ports(&mut self) {
        if let Some((ins, outs)) = self.operation.typed.as_ref().and_then(Op::ports) {
            for (i, (ports, names)) in [(ins, &mut self.inputs), (outs, &mut self.outputs)]
                .into_iter()
                .enumerate()
            {
                for (name, ty) in ports {
                    names.push(name.to_owned());
                    self.types[i].push(ty);
                }
            }
        }
    }
    pub fn is_invert(&self) -> bool {
        matches!(
            self.operation.typed,
            Some(Op::ColorMath {
                operation: ColorOp::Invert
            })
        )
    }
}

fn require_version(doc: &mut Value, minimum: u32) {
    if doc["format_version"].as_u64().unwrap_or_default() < u64::from(minimum) {
        doc["format_version"] = json!(minimum);
    }
}

/// Palette keys never become executable operations until they match a typed signature.
pub fn template(kind: &str) -> Option<Op> {
    let op = match kind {
        "wgsl" => serde_json::from_value(json!({"kind":"wgsl",
            "inputs":[{"key":"rate","type":"float","default":1.,"range":[0.,6.]}],
            "outputs":[{"key":"color","type":"color","expression":"vec4f(uv,0.5+0.5*sin(rate*time),1)"}]
        })).ok()?,
        "wgsl:filter" => serde_json::from_value(json!({"kind":"wgsl",
            "inputs":[{"key":"source","type":"color"},{"key":"gain","type":"float","default":1.,"range":[0.,4.]}],
            "outputs":[{"key":"color","type":"color","expression":"vec4f(source.rgb*gain,source.a)"}]
        })).ok()?,
        "image" => Op::Image {
            source: "input".into(),
        },
        "sample_image" => Op::SampleImage {
            coordinates: "uv".into(),
        },
        "sample_image:pixels" => Op::SampleImage {
            coordinates: "pixels".into(),
        },
        "gradient" => Op::Gradient {
            mode: bae_model::effect::image_graph::Mode::Linear,
        },
        "color_math" => Op::ColorMath {
            operation: ColorOp::Invert,
        },
        "color" => Op::Color {
            value: [0.2, 0.55, 0.9, 1.],
        },
        "float" => Op::Float { value: 1. },
        "vec2" => Op::Vec2 { value: [1., 0.] },
        "vec3" => Op::Vec3 {
            value: [1., 0., 0.],
        },
        _ => {
            let mut parts = kind.split(':');
            let json = match (parts.next(), parts.next(), parts.next(), parts.next()) {
                (Some("math"), Some(op), Some(ty), None) => {
                    json!({"kind":"math","operation":op,"value_type":ty})
                }
                (Some("color_math"), Some(op), None, None) => {
                    json!({"kind":"color_math","operation":op})
                }
                (Some("splat"), Some(ty), None, None) => json!({"kind":"splat","value_type":ty}),
                (Some(k), None, None, None) if k != "color_output" => json!({"kind":k}),
                _ => return None,
            };
            serde_json::from_value(json).ok()?
        }
    };
    op.ports()?;
    Some(op)
}

#[derive(Debug)]
pub struct Graph {
    pub source: String,
    pub name: String,
    pub english_name: String,
    pub nodes: Vec<Node>,
    pub wires: Vec<(Socket, Socket)>,
    pub plan: Option<Plan>,
    editable: bool,
}

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Graph {
    pub fn editable(&self) -> bool {
        self.editable
    }

    fn port(&self, socket: Socket, output: bool) -> Option<&str> {
        let node = self.nodes.get(socket.node)?;
        let ports = if output { &node.outputs } else { &node.inputs };
        ports.get(socket.row).map(String::as_str)
    }

    pub fn port_type(&self, socket: Socket, output: bool) -> Option<PortType> {
        if !self.editable {
            return None;
        }
        self.nodes.get(socket.node)?.types[usize::from(output)]
            .get(socket.row)
            .copied()
    }

    fn edit(&self, edit: impl FnOnce(&mut Value)) -> Result<Self, GraphError> {
        if !self.editable {
            return Err(GraphError::Format);
        }
        let mut doc: Value = serde_json::from_str(&self.source).map_err(|_| GraphError::Format)?;
        edit(&mut doc);
        let bytes = serde_json::to_vec(&doc).map_err(|_| GraphError::Format)?;
        if bytes.len() > 256 * 1024 {
            return Err(GraphError::Limit);
        }
        Self::parse_inner(&bytes, true)
    }

    pub fn move_node(&self, index: usize, position: [f32; 2]) -> Result<Self, GraphError> {
        self.position_nodes(&[(index, position)])
    }

    pub fn add_node(&self, kind: &str, position: [f32; 2]) -> Result<Self, GraphError> {
        let operation = template(kind).ok_or(GraphError::Node)?;
        let id = self.new_id(kind.split(':').next().unwrap())?;
        let mut node = json!({"id":id,"operation":operation,"version":1,"position":position});
        if kind == "uv_mapping" {
            for port in ["translation", "rotation", "scale", "pivot"] {
                node["input_defaults"][port] = json!(Input::mapping_default(port));
            }
        } else if kind == "gradient" {
            let example: Value = serde_json::from_slice(EXAMPLE).map_err(|_| GraphError::Node)?;
            node["input_defaults"] = example["nodes"][1]["input_defaults"].clone();
        }
        self.edit(|doc| {
            require_version(doc, operation.minimum_version());
            if node.get("input_defaults").is_some() && doc["format_version"] == 1 {
                doc["format_version"] = json!(2);
            }
            doc["nodes"].as_array_mut().unwrap().push(node.take());
        })
    }

    /// Preserve wire endpoints by name, including when socket rows change order.
    pub fn set_wgsl(&self, index: usize, op: &Op) -> Result<Self, GraphError> {
        let node = self.nodes.get(index).ok_or(GraphError::Node)?;
        if node.operation.kind != "wgsl"
            || !matches!(op, Op::Wgsl { .. })
            || op.validate_expression().is_err()
        {
            return Err(GraphError::Node);
        }
        let (ins, outs) = op.ports().ok_or(GraphError::Node)?;
        for &(from, to) in &self.wires {
            for (socket, output, ports) in [(from, true, &outs), (to, false, &ins)] {
                if socket.node == index
                    && !ports.iter().any(|&(key, ty)| {
                        self.port(socket, output) == Some(key)
                            && self.port_type(socket, output) == Some(ty)
                    })
                {
                    return Err(GraphError::Connection);
                }
            }
        }
        self.edit(|doc| {
            require_version(doc, op.minimum_version());
            doc["nodes"][index]["operation"] = json!(op);
        })
    }

    pub fn set_mapping(&self, socket: Socket, value: Input) -> Result<Self, GraphError> {
        let port = self.port(socket, false).ok_or(GraphError::Node)?;
        if self.nodes[socket.node].mapping_value(port).is_none()
            || value.mapping_constant(port).is_none()
            || self.wires.iter().any(|&(_, to)| to == socket)
        {
            return Err(GraphError::Node);
        }
        self.edit(|doc| {
            if doc["format_version"] == 1 {
                doc["format_version"] = json!(2);
            }
            doc["nodes"][socket.node]["input_defaults"][port] = json!(value);
        })
    }

    pub fn set_constant(&self, index: usize, values: [f32; 4]) -> Result<Self, GraphError> {
        let ty = self
            .nodes
            .get(index)
            .and_then(|n| n.operation.typed.as_ref())
            .and_then(Op::constant)
            .ok_or(GraphError::Node)?
            .1;
        if values.iter().any(|v| !v.is_finite() || v.abs() > 1.0e7) {
            return Err(GraphError::Node);
        }
        let value = match ty {
            PortType::Float => json!(values[0]),
            PortType::Vec2 => json!(values[..2]),
            PortType::Vec3 => json!(values[..3]),
            PortType::Color => json!(values),
            _ => return Err(GraphError::Node),
        };
        self.edit(|doc| doc["nodes"][index]["operation"]["value"] = value)
    }
    fn new_id(&self, prefix: &str) -> Result<String, GraphError> {
        (1..=self.nodes.len() + 1)
            .map(|i| format!("{prefix}_{i}"))
            .find(|id| self.nodes.iter().all(|n| n.id != *id))
            .ok_or(GraphError::Node)
    }

    pub fn remove_node(&self, index: usize) -> Result<Self, GraphError> {
        self.remove_nodes(&[index])
    }

    pub fn compatible(&self, from: Socket, to: Socket) -> bool {
        let Some(ty) = self.port_type(from, true) else {
            return false;
        };
        self.port_type(to, false) == Some(ty)
    }
    pub fn connect(&self, from: Socket, to: Socket) -> Result<Self, GraphError> {
        if !self.compatible(from, to) {
            return Err(GraphError::Connection);
        }
        let wire = json!({
            "from":{"node":self.nodes[from.node].id, "port":self.port(from, true)},
            "to":{"node":self.nodes[to.node].id, "port":self.port(to, false)}
        });
        self.edit(|doc| {
            let wires = doc["connections"].as_array_mut().unwrap();
            if let Some(i) = self.wires.iter().position(|&(_, target)| target == to) {
                wires[i] = wire;
            } else {
                wires.push(wire);
            }
        })
    }

    pub fn disconnect(&self, to: Socket) -> Result<Self, GraphError> {
        let i = self
            .wires
            .iter()
            .position(|&(_, target)| target == to)
            .ok_or(GraphError::Connection)?;
        self.edit(|doc| {
            doc["connections"].as_array_mut().unwrap().remove(i);
        })
    }

    /// Insert or remove an inversion in front of Color Output. Only operate
    /// on the executable subset, where the color chain has no other consumers.
    pub fn toggle_invert(&self) -> Result<Self, GraphError> {
        self.plan.ok_or(GraphError::Format)?;
        let mut doc: Value = serde_json::from_str(&self.source).map_err(|_| GraphError::Format)?;
        let (from, to) = self
            .wires
            .iter()
            .find(|(_, to)| self.nodes[to.node].operation.kind == "color_output")
            .ok_or(GraphError::Connection)?;
        let output = &self.nodes[to.node];
        let previous = &self.nodes[from.node];
        let wires = doc["connections"]
            .as_array_mut()
            .ok_or(GraphError::Connection)?;
        let last = wires
            .iter()
            .position(|w| w["to"]["node"] == output.id)
            .ok_or(GraphError::Connection)?;
        if previous.is_invert() {
            let to_invert = wires
                .iter()
                .position(|w| w["to"]["node"] == previous.id)
                .ok_or(GraphError::Connection)?;
            wires[last]["from"] = wires[to_invert]["from"].clone();
            wires.remove(to_invert);
            doc["nodes"][to.node]["position"] = json!(previous.position);
            doc["nodes"]
                .as_array_mut()
                .ok_or(GraphError::Node)?
                .remove(from.node);
        } else {
            let id = self.new_id("invert")?;
            let old = wires[last]["from"].clone();
            wires[last]["from"] = json!({"node":id, "port":"color"});
            wires.push(json!({"from":old, "to":{"node":id, "port":"color"}}));
            let [x, y] = output.position;
            doc["nodes"][to.node]["position"] = json!([x + 280.0, y]);
            doc["nodes"]
                .as_array_mut()
                .ok_or(GraphError::Node)?
                .push(json!({
                    "id":id, "version":1, "position":[x,y],
                    "operation":{"kind":"color_math","operation":"invert"}
                }));
        }
        let bytes = serde_json::to_vec(&doc).map_err(|_| GraphError::Format)?;
        compile(&bytes).ok_or(GraphError::Limit)?;
        Self::parse(&bytes)
    }

    pub fn open(path: &Path) -> Result<Self, GraphError> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("baegraph"))
        {
            return Err(GraphError::Format);
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| GraphError::Read)?;
        Self::parse(&bytes)
    }

    /// Check topology only. A successful preview does not imply that every
    /// operation, parameter or port type is supported by a renderer.
    pub fn parse(bytes: &[u8]) -> Result<Self, GraphError> {
        Self::parse_inner(bytes, false)
    }

    // Only edits to an already executable graph can produce incomplete drafts.
    // An arbitrary file never opts into editing via a field in its JSON.
    fn parse_inner(bytes: &[u8], draft: bool) -> Result<Self, GraphError> {
        if bytes.len() > MAX_BYTES {
            return Err(GraphError::Limit);
        }
        let mut doc: Document = serde_json::from_slice(bytes).map_err(|_| GraphError::Format)?;
        if doc.format != "baegraph" || !(1..=FORMAT_VERSION).contains(&doc.format_version) {
            return Err(GraphError::Format);
        }
        let plan = compile(bytes);
        let editable = draft || plan.is_some();
        let mut source = String::from_utf8(bytes.to_vec()).map_err(|_| GraphError::Format)?;
        if editable {
            parameters::inline(&mut doc, &mut source)?;
        }
        let mut nodes = doc.nodes;
        let n = nodes.len();
        if n > MAX_NODES || doc.connections.len() > MAX_EDGES {
            return Err(GraphError::Limit);
        }
        let mut ids = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            if !valid_id(&node.id)
                || !valid_id(&node.operation.kind)
                || node.version != 1
                || !node
                    .position
                    .iter()
                    .all(|x| x.is_finite() && x.abs() <= 1.0e7)
                || ids.insert(node.id.clone(), i).is_some()
            {
                return Err(GraphError::Node);
            }
        }
        if editable {
            for node in &mut nodes {
                node.declare_ports();
            }
        }
        let mut incoming = vec![0_usize; n];
        let mut outgoing = vec![Vec::new(); n];
        let mut occupied = HashSet::new();
        let mut wires = Vec::with_capacity(doc.connections.len());
        for Connection { from, to } in doc.connections {
            let (Some(&a), Some(&b)) = (ids.get(&from.node), ids.get(&to.node)) else {
                return Err(GraphError::Connection);
            };
            if !valid_id(&from.port)
                || !valid_id(&to.port)
                || !occupied.insert((b, to.port.clone()))
            {
                return Err(GraphError::Connection);
            }
            let outputs = &mut nodes[a].outputs;
            let out = outputs
                .iter()
                .position(|p| *p == from.port)
                .unwrap_or_else(|| {
                    outputs.push(from.port);
                    outputs.len() - 1
                });
            let inputs = &mut nodes[b].inputs;
            let input = inputs
                .iter()
                .position(|p| *p == to.port)
                .unwrap_or_else(|| {
                    inputs.push(to.port);
                    inputs.len() - 1
                });
            wires.push((
                Socket { node: a, row: out },
                Socket {
                    node: b,
                    row: input,
                },
            ));
            incoming[b] += 1;
            outgoing[a].push(b);
        }
        let mut ready: VecDeque<_> = (0..n).filter(|&i| incoming[i] == 0).collect();
        let mut visited = 0;
        while let Some(i) = ready.pop_front() {
            visited += 1;
            for &next in &outgoing[i] {
                incoming[next] -= 1;
                if incoming[next] == 0 {
                    ready.push_back(next);
                }
            }
        }
        if visited != n {
            return Err(GraphError::Cycle);
        }
        Ok(Self {
            source,
            name: doc.name,
            english_name: doc.english_name,
            nodes,
            wires,
            plan,
            editable,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn modified(edit: impl FnOnce(&mut Value)) -> Result<Graph, GraphError> {
        let mut doc: Value = serde_json::from_slice(EXAMPLE).unwrap();
        edit(&mut doc);
        Graph::parse(&serde_json::to_vec(&doc).unwrap())
    }

    #[test]
    fn insert_and_remove_invert_preserve_the_source_chain() {
        for original in [EXAMPLE, INVERT] {
            let graph = Graph::parse(original).unwrap();
            let flipped = graph.toggle_invert().unwrap();
            let mut plan = compile(original).unwrap();
            plan.invert = !plan.invert;
            assert_eq!(compile(flipped.source.as_bytes()), Some(plan));
            let restored = flipped.toggle_invert().unwrap();
            assert_eq!(compile(restored.source.as_bytes()), compile(original));
            assert_eq!(restored.nodes.len(), graph.nodes.len());
        }
    }

    #[test]
    fn companion_gradient_uses_the_declared_sockets() {
        let graph = Graph::parse(EXAMPLE).unwrap();
        assert_eq!(graph.nodes.len(), 3);
        assert_eq!(graph.wires.len(), 2);
        assert_eq!(graph.nodes[1].inputs, ["coordinate"]);
        assert_eq!(graph.nodes[1].outputs, ["color"]);
        assert_eq!(graph.nodes[2].operation.kind, "color_output");
    }

    fn port(node: usize) -> Socket {
        Socket { node, row: 0 }
    }

    #[test]
    fn rewire_keeps_typed_sockets_and_rejects_cycles_atomically() {
        let graph = Graph::parse(INVERT).unwrap();
        let uv = Socket { node: 2, row: 1 };
        let draft = graph.disconnect(port(2)).unwrap();
        assert!(draft.editable() && draft.plan.is_none());
        assert_eq!(draft.nodes[2].inputs, ["image", "coordinate"]);
        assert!(draft.wires.contains(&(port(1), uv)));
        assert_eq!(
            draft.connect(port(1), port(2)).unwrap_err(),
            GraphError::Connection
        );
        let restored = draft.connect(port(0), port(2)).unwrap();
        assert_eq!(restored.plan, graph.plan);
        let draft = restored
            .add_node("color_math", [640.0, 124.0])
            .unwrap()
            .connect(port(3), port(5))
            .unwrap();
        assert_eq!(
            draft.connect(port(5), port(3)).unwrap_err(),
            GraphError::Cycle
        );
        assert!(draft.wires.contains(&(port(2), port(3))));
        let result = draft.connect(port(5), port(4)).unwrap();
        assert_eq!(result.wires.len(), 5);
        assert!(!result.plan.unwrap().invert);
    }

    #[test]
    fn replace_input_branch_with_gradient_and_reopen() {
        let mut graph = Graph::parse(INVERT).unwrap();
        for i in [3, 2, 0] {
            graph = graph.remove_node(i).unwrap();
        }
        assert!(graph.remove_node(1).is_err());
        let graph = graph
            .add_node("gradient", [280.0, 0.0])
            .unwrap()
            .connect(port(0), port(2))
            .unwrap()
            .connect(port(2), port(1))
            .unwrap()
            .move_node(0, [15.0, -22.5])
            .unwrap();
        let result = Graph::parse(graph.source.as_bytes()).unwrap();
        assert_eq!(result.plan, compile(EXAMPLE));
        assert_eq!(result.nodes[0].position, [15.0, -22.5]);
        assert_eq!(result.name, graph.name);
        assert_eq!(result.nodes[1].id, "output");
    }

    #[test]
    fn branching_graph_reopens_edits_and_rejects_mistyped_or_unused_nodes() {
        use bae_model::effect::image_graph::{TIME_MIX, UV_GRADIENT, program};
        let graph = Graph::parse(UV_GRADIENT).unwrap();
        assert!(graph.editable() && !graph.plan.unwrap().timed);
        assert_eq!(graph.port_type(port(3), true), Some(PortType::Float));
        assert_eq!(graph.port_type(port(3), false), Some(PortType::Vec2));
        assert_eq!(graph.nodes[7].inputs, ["r", "g", "b", "a"]);
        let draft = graph.disconnect(port(3)).unwrap();
        assert!(draft.plan.is_none());
        assert!(draft.connect(port(5), port(3)).is_err());
        let restored = draft
            .connect(port(0), port(3))
            .unwrap()
            .set_constant(5, [0.9, 0., 0., 0.])
            .unwrap();
        assert!(Graph::parse(restored.source.as_bytes()).unwrap().editable());
        let mut raw: Value = serde_json::from_str(&restored.source).unwrap();
        assert!((raw["nodes"][5]["operation"]["value"].as_f64().unwrap() - 0.9).abs() < 1e-6);
        raw["nodes"].as_array_mut().unwrap().reverse();
        raw["connections"].as_array_mut().unwrap().reverse();
        assert_eq!(program(raw.to_string().as_bytes()).unwrap().steps.len(), 9);
        raw["connections"][0]["from"]["node"] = json!("blue");
        assert!(compile(raw.to_string().as_bytes()).is_none());
        let mut timed = Graph::parse(TIME_MIX).unwrap();
        assert!(timed.plan.unwrap().timed);
        timed = timed.toggle_invert().unwrap();
        assert_eq!(timed.nodes.len(), 10);
        assert_eq!(timed.toggle_invert().unwrap().nodes.len(), 9);
        assert!(
            graph
                .add_node("math:sin:float", [40., 30.])
                .unwrap()
                .plan
                .is_none()
        );
        assert!(graph.add_node("math:normalize:float", [0., 0.]).is_err());
    }

    #[test]
    fn mapping_controls_survive_rewiring_and_validate_defaults() {
        use bae_model::effect::image_graph::{UV_MAPPING, WAVE, program};
        let graph = Graph::parse(UV_MAPPING).unwrap();
        assert!(graph.plan.unwrap().resamples);
        assert!(!compile(INVERT).unwrap().resamples);
        let wave = compile(WAVE).unwrap();
        assert!(wave.resamples && wave.timed);
        let rotation = Socket { node: 2, row: 2 };
        assert!(graph.set_mapping(rotation, Input::Vec2([0., 0.])).is_err());
        assert!(graph.set_mapping(rotation, Input::Float(f32::NAN)).is_err());
        let value = Input::Float(-45.);
        let saved = graph.set_mapping(rotation, value).unwrap();
        let wired = saved
            .add_node("time", [0., 260.])
            .unwrap()
            .connect(port(5), rotation)
            .unwrap();
        assert!(wired.plan.unwrap().timed);
        assert!(wired.set_mapping(rotation, Input::Float(90.)).is_err());
        let restored = wired.remove_node(5).unwrap();
        let graph = Graph::parse(restored.source.as_bytes()).unwrap();
        assert_eq!(graph.nodes[2].mapping_value("rotation"), Some(value));
        let program = program(graph.source.as_bytes()).unwrap();
        let mapping = program
            .steps
            .iter()
            .find(|s| matches!(s.operation, Op::UvMapping {}))
            .unwrap();
        assert_eq!(
            program.steps[mapping.args[2].0].operation,
            Op::Float { value: -45. }
        );
        let mut raw: Value = serde_json::from_str(&graph.source).unwrap();
        raw["nodes"][2]["input_defaults"]["coordinate"] = json!(Input::Vec2([0., 0.]));
        assert!(compile(raw.to_string().as_bytes()).is_none());
        let mut raw: Value = serde_json::from_str(&graph.source).unwrap();
        raw["nodes"][3]["operation"]["coordinates"] = json!("automatic");
        assert!(compile(raw.to_string().as_bytes()).is_none());
    }

    #[test]
    fn unsupported_imports_remain_read_only() {
        let preview = modified(|d| d["working_space"] = json!("linear")).unwrap();
        assert!(!preview.editable());
        assert_eq!(
            preview.move_node(0, [5.0, 8.0]).unwrap_err(),
            GraphError::Format
        );
        assert_eq!(preview.disconnect(port(1)).unwrap_err(), GraphError::Format);
    }

    #[test]
    fn camera_drafts_keep_their_matrix_types_and_format_across_edit_and_paste() {
        use bae_model::effect::image_graph::{CAMERA_TARGET, SOLID};
        let camera = Graph::parse(CAMERA_TARGET).unwrap();
        assert!(camera.plan.unwrap().camera);
        let matrix = Socket { node: 2, row: 1 };
        assert_eq!(camera.port_type(matrix, false), Some(PortType::Mat4));
        let draft = camera.disconnect(matrix).unwrap();
        assert!(draft.plan.is_none());
        assert_eq!(
            draft
                .connect(Socket { node: 0, row: 1 }, matrix)
                .unwrap_err(),
            GraphError::Connection
        );
        let wired = draft.connect(Socket { node: 0, row: 10 }, matrix).unwrap();
        let op = wired.nodes[1].operation.typed.as_ref().unwrap();
        let edited = wired.set_wgsl(1, op).unwrap();
        assert!(edited.plan.unwrap().camera);
        let fragment = edited.copy_nodes(&[0, 1, 2]).unwrap();
        let base = Graph::parse(SOLID).unwrap();
        for graph in [
            base.paste_nodes(&fragment, [20., 10.]).unwrap(),
            base.add_node("camera", [0., 0.]).unwrap(),
            base.add_node("project_point", [0., 0.]).unwrap(),
            camera.add_node("wgsl", [0., 0.]).unwrap(),
        ] {
            let doc: Value = serde_json::from_str(&graph.source).unwrap();
            assert_eq!(doc["format_version"], 6);
        }
    }

    #[test]
    fn wgsl_editing_preserves_named_wires_and_rejects_dangling_ports() {
        let g = Graph::parse(bae_model::effect::image_graph::SOLID)
            .unwrap()
            .add_node("wgsl:filter", [0., 0.])
            .unwrap();
        let (from, to) = g.wires[0];
        let socket = Socket {
            node: g.nodes.len() - 1,
            row: 0,
        };
        let g = g
            .connect(from, socket)
            .unwrap()
            .connect(socket, to)
            .unwrap();
        assert!(g.plan.is_some());
        let mut op = template("wgsl:filter").unwrap();
        if let Op::Wgsl { inputs, .. } = &mut op {
            inputs.reverse()
        }
        let g = g.set_wgsl(socket.node, &op).unwrap();
        assert!(
            g.wires
                .iter()
                .any(|(_, b)| b.node == socket.node && b.row == 1)
        );
        assert!(Graph::parse(g.source.as_bytes()).unwrap().plan.is_some());
        if let Op::Wgsl { outputs, .. } = &mut op {
            outputs[0].key = "renamed".into()
        }
        assert_eq!(
            g.set_wgsl(socket.node, &op).unwrap_err(),
            GraphError::Connection
        );
    }
    #[test]
    fn rejects_unmarked_files_and_future_versions() {
        assert_eq!(
            modified(|d| {
                d.as_object_mut().unwrap().remove("format");
            })
            .unwrap_err(),
            GraphError::Format
        );
        assert_eq!(
            modified(|d| d["format_version"] = json!(FORMAT_VERSION + 1)).unwrap_err(),
            GraphError::Format
        );
    }

    #[test]
    fn validates_scope_before_drawing() {
        assert_eq!(
            modified(|d| d["nodes"][1]["id"] = json!("uv")).unwrap_err(),
            GraphError::Node
        );
        assert_eq!(
            modified(|d| d["connections"][0]["to"]["node"] = json!("missing")).unwrap_err(),
            GraphError::Connection
        );
        assert_eq!(
            modified(|d| d["connections"][1]["to"] = d["connections"][0]["to"].clone())
                .unwrap_err(),
            GraphError::Connection
        );
        assert_eq!(
            modified(|d| d["connections"][0]["from"]["node"] = json!("output")).unwrap_err(),
            GraphError::Cycle
        );
    }
}
