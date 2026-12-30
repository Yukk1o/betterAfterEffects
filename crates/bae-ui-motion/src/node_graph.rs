//! Window > Node Graph. Draft edits stay local until a command embeds the
//! complete source into a layer. Unimplemented operations remain inspectable.

use bae_model::effect::{
    STATE_ATTR,
    image_graph::{self, Control, Gradient, Mode},
};
use bae_model::{PrimPath, Value};
use bae_motion::node_graph::{EXAMPLE, Graph, GraphError, Node, PortType, Socket};
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::theme::{self, color};
use bae_ui::{Lang, Panel, PanelContext, PanelKind, tr};
use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::json;
use std::collections::{HashSet, VecDeque};

mod canvas;
mod chrome;
mod gradient;
mod monitor;
mod paint;
mod palette;
mod selection;
mod wgsl;

const ZH: &[(&str, &str)] = &[
    ("Preview and node settings", "预览与节点设置"),
    ("Graph preview", "预览"),
    ("Prism Dial", "棱镜旋钮"),
    ("Camera Target", "摄影机追踪标记"),
    ("Perspective Grid", "摄影机透视网格"),
    ("Composition Camera", "合成摄影机"),
    ("Project Point", "投影点"),
    ("Forward", "前向"),
    ("Camera Right", "右向"),
    ("Camera Up", "上向"),
    ("Zoom (px)", "缩放（像素）"),
    ("Focal length (mm)", "等效焦距（毫米）"),
    ("Active camera", "活动摄影机"),
    ("Default view", "默认视角"),
    ("Sample camera", "示例摄影机"),
    ("Camera unavailable", "摄影机不可用"),
    ("View matrix", "视图矩阵"),
    ("Projection matrix", "投影矩阵"),
    ("View-projection", "视图投影矩阵"),
    ("Matrix", "矩阵"),
    ("World point", "世界坐标"),
    ("In frame", "画面内"),
    (
        "Connect a mat4 output. Matrix inputs have no editable default.",
        "请连接 mat4 输出。矩阵输入没有可编辑的默认值。",
    ),
    (
        "Connect View-projection and a world point. UV starts at the top left. In frame excludes points behind the near plane and outside the image.",
        "连接视图投影矩阵和世界坐标。UV 从左上角起算。点位于近裁面后方或超出画面时，「画面内」输出 0。",
    ),
    (
        "Choose a layer input to follow the composition camera.",
        "选择图层输入即可跟随合成摄影机。",
    ),
    (
        "Right-click a matrix to inspect its values. Blue is positive, orange is negative.",
        "右键预览矩阵，蓝色表示正值，橙色表示负值。",
    ),
    ("Pulse Rings", "脉冲光环"),
    ("Final output", "最终输出"),
    ("Follow selection", "跟随选择"),
    ("Right-click to preview this output", "右键预览此输出"),
    ("Right-click to return to final output", "右键返回最终输出"),
    ("Preview resolution", "预览分辨率"),
    ("Full", "完整"),
    ("Sample input", "示例输入"),
    ("Layer input", "图层输入"),
    ("Before effect", "效果之前"),
    ("After masks and effects", "蒙版与所有效果之后"),
    ("Layer time", "图层时间"),
    ("Independent preview clock", "独立预览时间"),
    ("Reading layer…", "正在读取图层…"),
    ("Layer preview unavailable", "图层预览不可用"),
    ("Layer unavailable", "图层不可用"),
    ("Outside layer duration", "当前时间超出图层范围"),
    ("Layer effect unavailable", "图层效果不可用"),
    ("Layer has no image", "图层没有可用画面"),
    ("Layer preview timed out", "读取图层超时"),
    ("Layer preview stopped", "图层预览已停止"),
    ("Choose a smaller preview resolution", "请降低预览分辨率"),
    ("Unlinked", "已解除绑定"),
    ("Play composition", "播放合成"),
    ("Pause composition", "暂停合成"),
    ("Scrub composition time", "拖动调整合成时间"),
    ("Play preview", "播放预览"),
    ("Pause preview", "暂停预览"),
    ("Scrub time", "拖动查看时间"),
    ("Drag to resize the preview", "拖动调整预览大小"),
    ("Compiling preview…", "正在编译预览…"),
    ("GPU preview unavailable", "GPU 预览不可用"),
    ("Last valid frame", "显示上一帧有效画面"),
    (
        "Check the selected output and its inputs",
        "请检查所选输出及其输入连线",
    ),
    ("WGSL Filter", "WGSL 滤镜"),
    ("Parameters", "参数"),
    ("Control settings", "控件设置"),
    ("Output expressions", "输出表达式"),
    ("Input ports", "输入端口"),
    ("Port key", "端口键名"),
    ("Control type", "控件类型"),
    ("Value range", "取值范围"),
    ("Connected", "已连接"),
    ("Wire required", "等待接线"),
    (
        "Wire takes priority over the default value",
        "连线会覆盖默认值",
    ),
    (
        "Show in Effect Controls when disconnected",
        "未接线时在效果控件中显示",
    ),
    ("Output ports", "输出端口"),
    ("New input", "添加输入"),
    ("New output", "添加输出"),
    ("Apply changes", "应用更改"),
    ("Default value", "默认值"),
    ("Expose control", "公开控件"),
    ("Slider", "滑块"),
    ("Popup", "下拉框"),
    ("Checkbox", "复选框"),
    ("Angle", "角度"),
    ("Required wire", "必须接线"),
    ("Display name", "显示名称"),
    ("Options (one per line)", "选项（每行一项）"),
    ("Revert", "还原"),
    ("Disconnect affected wires first", "请先断开受影响的连线"),
    ("Node Graph", "节点图"),
    ("Graphs and templates", "打开节点图与模板"),
    ("Gradient settings", "渐变参数"),
    ("Edit Node Graph", "编辑节点图"),
    ("Publish as Effect Parameter", "公开为效果参数"),
    ("Unpublish Parameter", "取消公开参数"),
    ("Effect parameters", "公开到效果控件"),
    ("Start Point", "起点位置"),
    ("End Point", "终点位置"),
    (
        "Defaults only. Animate in Effect Controls.",
        "此处编辑默认值，动画请在效果控件中设置。",
    ),
    ("Double-click to edit gradient", "双击编辑渐变参数"),
    ("Zoom in", "放大画布"),
    ("Zoom out", "缩小画布"),
    ("Reset zoom", "恢复 100%"),
    ("Nodes", "节点"),
    ("Connections", "连线"),
    ("Start color", "起始颜色"),
    ("End color", "结束颜色"),
    ("Swap colors", "交换颜色"),
    ("Falloff", "衰减"),
    ("Drag to adjust falloff", "左右拖动调整渐变衰减"),
    ("Gradient preview in UV space", "渐变预览（UV 空间）"),
    ("Radial", "径向"),
    ("Conic", "角向"),
    ("Unconnected nodes", "有未接入输出的节点"),
    ("Open Graph...", "打开节点图..."),
    ("BAE Node Graph", "BAE 节点图"),
    ("Fit Graph", "适配画布"),
    ("Add Node", "添加节点"),
    ("Search nodes", "搜索节点"),
    ("No matching nodes", "没有匹配的节点"),
    ("Sources", "输入源"),
    ("Color processing", "颜色处理"),
    ("Quick actions", "快捷操作"),
    ("Connect to input", "连接到输入"),
    ("Connect from output", "从输出连接"),
    ("Collapse node", "折叠节点"),
    ("Expand node", "展开节点"),
    (
        "Drop on empty space to add a connected node.",
        "拖到空白处可添加节点并自动连线。",
    ),
    ("Delete Node", "删除节点"),
    ("Box select", "框选节点"),
    ("Copy nodes", "复制节点"),
    ("Paste nodes", "粘贴节点"),
    ("Arrange nodes", "自动排列"),
    ("Insert into wire", "松开插入连线"),
    ("Selected nodes", "已选节点"),
    ("Undo draft", "撤销编辑"),
    ("Redo draft", "重做编辑"),
    (
        "Drag between matching ports. Right-click an input to disconnect.",
        "拖动同色端口连线，右键输入端口断开。",
    ),
    (
        "Connect all nodes to a single output before applying.",
        "请连接所有必需的输入，并将各分支接入颜色输出。",
    ),
    ("Gradient template", "渐变模板"),
    ("Invert input", "输入反相"),
    ("Insert Invert", "插入反相"),
    ("Remove Invert", "移除反相"),
    ("Invert Color", "颜色反相"),
    ("Add to Layer", "添加到图层"),
    ("Load from Layer", "从图层载入"),
    ("Update Effect", "更新效果"),
    ("Select one image layer.", "请选择一个图像图层。"),
    (
        "Select an image graph in Effect Controls.",
        "请在效果控件中选中一个图像节点效果。",
    ),
    (
        "Preview only. Unsupported graph.",
        "此图暂不支持渲染，仅供预览。",
    ),
    ("Start UV", "起点 UV"),
    ("End UV", "终点 UV"),
    ("Gradient falloff", "渐变衰减"),
    ("Conic gradient", "角向渐变"),
    ("Linear gradient", "线性渐变"),
    ("Radial gradient", "径向渐变"),
    ("Drag to pan, scroll to zoom", "拖动画布平移，滚轮缩放"),
    ("Cannot read the graph file.", "无法读取节点图文件。"),
    (
        "Unsupported graph format or version.",
        "不支持该节点图格式或版本。",
    ),
    ("Graph exceeds the preview limits.", "节点图超出预览限制。"),
    ("Invalid or duplicate node.", "节点无效或标识重复。"),
    (
        "Connect an output to a matching input.",
        "请连接类型匹配的输出和输入端口。",
    ),
    ("Graph contains a cycle.", "节点图中存在循环连接。"),
    ("No nodes", "没有节点"),
    ("Color Output", "颜色输出"),
    ("Coordinate", "坐标"),
    ("Apply Mask", "应用蒙版"),
    ("Blend", "混合"),
    ("Color Math", "颜色运算"),
    ("Combine Color", "合并颜色通道"),
    ("Combine Vector", "合并向量"),
    ("Scalar", "标量"),
    ("Image", "图像"),
    ("Math", "数学运算"),
    ("Noise", "噪声"),
    ("Parameter", "参数"),
    ("Sample Image", "采样图像"),
    ("Sample Pixels", "像素采样"),
    ("UV Mapping", "UV 变换"),
    ("Wave Distortion", "波浪扭曲"),
    ("UV Offset", "UV 偏移"),
    ("UV Pivot", "UV 中心"),
    ("Rotation (°)", "旋转 (°)"),
    ("Double-click to edit UV mapping", "双击编辑 UV 变换"),
    ("Pixel XY", "像素坐标"),
    ("SDF Circle", "圆形距离场"),
    ("SDF Difference", "距离场差集"),
    ("SDF Fill", "距离场填充"),
    ("SDF Rounded Rectangle", "圆角矩形距离场"),
    ("SDF Smooth Union", "距离场平滑并集"),
    ("SDF Stroke", "距离场描边"),
    ("2D Vector", "二维向量"),
    ("3D Vector", "三维向量"),
    ("Frame Index", "帧索引"),
    ("Vector and Color Channels", "分量与通道"),
    ("Solid Color", "纯色"),
    ("Scalar Math", "标量运算"),
    ("2D Math", "二维运算"),
    ("3D Math", "三维运算"),
    ("Time Mix", "时间混色"),
    ("UV Component Gradient", "UV 双色分量渐变"),
    ("Node settings", "节点参数"),
    ("Mix Colors", "颜色混合"),
    ("Multiply Colors", "颜色正片叠底"),
    ("Screen Colors", "颜色滤色"),
    ("Encode sRGB", "sRGB 编码"),
    ("Decode sRGB", "sRGB 解码"),
    ("Split Color", "拆分颜色通道"),
    ("Split 2D", "拆分二维向量"),
    ("Split 3D", "拆分三维向量"),
    ("Combine 2D", "合并二维向量"),
    ("Combine 3D", "合并三维向量"),
    ("Scalar to 2D", "标量转二维"),
    ("Scalar to 3D", "标量转三维"),
    ("Minimum", "最小值"),
    ("Maximum", "最大值"),
    ("Modulo", "取模"),
    ("Absolute", "绝对值"),
    ("Sine", "正弦"),
    ("Cosine", "余弦"),
    ("Square Root", "平方根"),
    ("Floor", "向下取整"),
    ("Fraction", "小数部分"),
    ("Clamp", "限制范围"),
    ("Interpolate", "线性插值"),
    ("Smoothstep", "平滑过渡"),
    ("Dot Product", "点积"),
    ("Normalize", "归一化"),
    ("Addition", "相加"),
    ("Subtraction", "相减"),
    ("Multiplication", "相乘"),
    ("Division", "相除"),
    ("Factor", "系数"),
    ("Double-click to edit value", "双击编辑数值"),
    ("See composition", "在合成窗口查看"),
];

pub(crate) fn register(app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    crate::register_panel(
        app,
        "node_graph",
        PanelKind::new("Node Graph", |_| {
            Box::new(GraphPanel::new(
                Graph::parse(EXAMPLE).expect("bundled gradient graph"),
            ))
        }),
    );
}

struct GraphPanel {
    graph: Graph,
    view: Option<View>,
    selected: Vec<usize>,
    box_select: bool,
    clipboard: Option<selection::Clipboard>,
    drag: Option<canvas::Drag>,
    undo: VecDeque<Graph>,
    redo: Vec<Graph>,
    editing_gradient: bool,
    error: Option<GraphError>,
    inspector: bool,
    monitor: monitor::Monitor,
    preview: gradient::Preview,
    draft: gradient::Draft,
    folded: HashSet<String>,
    palette: palette::Palette,
    wgsl: Option<wgsl::Draft>,
}

#[derive(Clone, Copy)]
struct View {
    scale: f32,
    offset: Vec2,
}

const WIDTH: f32 = 184.0;
const HEADER: f32 = crate::flowchart::NODE_HEIGHT;
const ROW: f32 = 22.0;
const DETAIL_TOP: f32 = HEADER + ROW;

fn has_gradient(graph: &Graph) -> bool {
    graph.editable() && graph.nodes.iter().any(|n| n.operation.kind == "gradient")
}

fn node_size(kind: &str, rows: usize, expanded: bool) -> Vec2 {
    let extra = if kind == "color_output" || (expanded && kind == "gradient") {
        102.0
    } else {
        0.0
    };
    vec2(WIDTH, HEADER + ROW * rows.max(1) as f32 + 7.0 + extra)
}

const FOLDED_ROW: f32 = 17.0;

#[derive(Clone, Copy)]
struct Card {
    rect: Rect,
    folded: bool,
    input_offset: usize,
}

impl Card {
    fn socket(self, row: usize, output: bool, z: f32) -> Pos2 {
        let offset = if self.folded {
            HEADER * 0.5 + FOLDED_ROW * row as f32
        } else {
            let row = if output { row } else { row + self.input_offset };
            HEADER + ROW * (row as f32 + 0.5)
        };
        pos2(
            if output {
                self.rect.right()
            } else {
                self.rect.left()
            },
            self.rect.top() + offset * z,
        )
    }

    fn toggle(self, z: f32) -> Rect {
        Rect::from_center_size(
            self.rect.right_top() + vec2(-21.0, HEADER * 0.5) * z,
            Vec2::splat(22.0 * z),
        )
    }
}

// WGSL reserves a separate row for each input so a default editor can sit opposite it.
fn input_offset(kind: &str, outputs: usize) -> usize {
    if matches!(kind, "wgsl" | "wgsl:filter") {
        outputs
    } else {
        0
    }
}
fn bounds(node: &Node, expanded: bool, folded: bool) -> Rect {
    let rows = node.inputs.len().max(node.outputs.len());
    Rect::from_min_size(
        node.position.into(),
        if folded {
            vec2(WIDTH, HEADER + rows.saturating_sub(1) as f32 * FOLDED_ROW)
        } else {
            let offset = input_offset(&node.operation.kind, node.outputs.len());
            node_size(
                &node.operation.kind,
                rows.max(offset + node.inputs.len()),
                expanded,
            )
        },
    )
}

impl View {
    fn fit(graph: &Graph, area: Rect, folded: &HashSet<String>) -> Self {
        let expanded = has_gradient(graph);
        let rect = graph
            .nodes
            .iter()
            .map(|node| bounds(node, expanded, folded.contains(&node.id)))
            .fold(Rect::NOTHING, Rect::union);
        let size = area.size()
            - vec2(
                (area.width() * 0.12).min(96.0),
                (area.height() * 0.18).min(56.0),
            );
        let scale = (size.x / rect.width())
            .min(size.y / rect.height())
            .clamp(0.001, 1.12);
        Self {
            scale,
            offset: -rect.center().to_vec2() * scale,
        }
    }

    fn zoom(&mut self, anchor: Vec2, factor: f32) {
        let scale = (self.scale * factor).clamp(0.001, 3.0);
        self.offset = anchor + (self.offset - anchor) * (scale / self.scale);
        self.scale = scale;
    }
}

fn message(error: GraphError) -> &'static str {
    tr(match error {
        GraphError::Read => "Cannot read the graph file.",
        GraphError::Format => "Unsupported graph format or version.",
        GraphError::Limit => "Graph exceeds the preview limits.",
        GraphError::Node => "Invalid or duplicate node.",
        GraphError::Connection => "Connect an output to a matching input.",
        GraphError::Cycle => "Graph contains a cycle.",
    })
}

fn label(key: &str) -> &str {
    match key {
        "uv" => "UV",
        "gradient" => tr("Gradient"),
        "color_output" => tr("Color Output"),
        "color" => tr("Color"),
        "value" => tr("Value"),
        "coordinate" => tr("Coordinate"),
        "uv_mapping" => tr("UV Mapping"),
        "translation" => tr("UV Offset"),
        "rotation" => tr("Rotation (°)"),
        "scale" => tr("Scale"),
        "pivot" => tr("UV Pivot"),
        "apply_mask" => tr("Apply Mask"),
        "blend" => tr("Blend"),
        "color_math" => tr("Color Math"),
        "combine_color" => tr("Combine Color"),
        "combine_vec2" => tr("Combine Vector"),
        "float" => tr("Scalar"),
        "group" => tr("Group"),
        "image" => tr("Image"),
        "math" => tr("Math"),
        "noise" => tr("Noise"),
        "parameter" => tr("Parameter"),
        "position" => tr("Position"),
        "camera" => tr("Composition Camera"),
        "project_point" => tr("Project Point"),
        "forward" => tr("Forward"),
        "right" => tr("Camera Right"),
        "up" => tr("Camera Up"),
        "zoom" => tr("Zoom (px)"),
        "focal_mm" => tr("Focal length (mm)"),
        "active" => tr("Active camera"),
        "view" => tr("View matrix"),
        "projection" => tr("Projection matrix"),
        "view_projection" => tr("View-projection"),
        "matrix" => tr("Matrix"),
        "point" => tr("World point"),
        "visible" => tr("In frame"),
        "resolution" => tr("Resolution"),
        "sample_image" => tr("Sample Image"),
        "sdf_circle" => tr("SDF Circle"),
        "sdf_difference" => tr("SDF Difference"),
        "sdf_fill" => tr("SDF Fill"),
        "sdf_rounded_rectangle" => tr("SDF Rounded Rectangle"),
        "sdf_smooth_union" => tr("SDF Smooth Union"),
        "sdf_stroke" => tr("SDF Stroke"),
        "select" => tr("Select"),
        "time" => tr("Time"),
        "vec2" => tr("2D Vector"),
        "vec3" => tr("3D Vector"),
        "factor" => tr("Factor"),
        "min" => tr("Minimum"),
        "max" => tr("Maximum"),
        "x" => "X",
        "y" => "Y",
        "z" => "Z",
        "r" => "R",
        "g" => "G",
        "b" => "B",
        "a" => "A",
        "radius" => tr("Radius"),
        "depth" => tr("Depth"),
        "wgsl" => "WGSL",
        "width" => tr("Width"),
        "source" => tr("Source"),
        "smoothness" => tr("Smoothness"),
        _ => key,
    }
}

impl GraphPanel {
    fn new(graph: Graph) -> Self {
        Self {
            draft: gradient::Draft::from_graph(&graph),
            graph,
            view: None,
            selected: Vec::new(),
            box_select: false,
            clipboard: None,
            drag: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            editing_gradient: false,
            error: None,
            inspector: false,
            monitor: monitor::Monitor::default(),
            preview: gradient::Preview::default(),
            folded: HashSet::new(),
            palette: palette::Palette::default(),
            wgsl: None,
        }
    }

    fn edit(&mut self, result: Result<Graph, GraphError>) {
        self.drag = None;
        self.palette.place = None;
        match result {
            Ok(next) => {
                self.error = None;
                if next.source == self.graph.source {
                    return;
                }
                let old = std::mem::replace(&mut self.graph, next);
                self.draft = gradient::Draft::from_graph(&self.graph);
                if !self.editing_gradient {
                    if self.undo.len() >= 32 {
                        self.undo.pop_front();
                    }
                    self.undo.push_back(old);
                }
                self.redo.clear();
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn history(&mut self, redo: bool) {
        self.wgsl = None;
        if redo {
            if let Some(next) = self.redo.pop() {
                self.undo
                    .push_back(std::mem::replace(&mut self.graph, next));
            }
        } else if let Some(previous) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.graph, previous));
        }
        self.draft = gradient::Draft::from_graph(&self.graph);
        self.drag = None;
        self.palette.place = None;
        self.selected.clear();
        self.error = None;
        self.editing_gradient = false;
    }

    fn load(&mut self, graph: Result<Graph, GraphError>, cx: &mut PanelContext<'_>) {
        match graph {
            Ok(graph) => {
                let clipboard = self.clipboard.take();
                let inspector = self.inspector;
                let prefs = self.monitor.prefs;
                *self = Self::new(graph);
                self.clipboard = clipboard;
                self.inspector = inspector && self.graph.editable();
                self.monitor.prefs = prefs;
                if self.graph.editable()
                    && let Some(i) = self
                        .graph
                        .nodes
                        .iter()
                        .position(|n| n.operation.kind == "wgsl")
                {
                    self.selected.push(i);
                    self.inspector = true;
                }
            }
            Err(error) => cx.notice(message(error)),
        }
    }

    fn open(&mut self, cx: &mut PanelContext<'_>) {
        let request = OpenRequest {
            title: tr("Open Graph...").to_owned(),
            filters: vec![(tr("BAE Node Graph").to_owned(), vec!["baegraph".to_owned()])],
            multiple: false,
            folders: false,
        };
        let Some(path) = SharedFilePicker::open(cx.resources, &request)
            .into_iter()
            .next()
        else {
            return;
        };
        self.load(Graph::open(&path), cx);
    }

    fn actions(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        self.monitor.begin(cx);
        let layers = crate::effects::selected_layers(cx);
        let [layer] = layers.as_slice() else {
            self.idle_status(ui);
            return;
        };
        if matches!(
            bae_motion::query::layer_kind(cx.stage, layer).as_deref(),
            Some("camera" | "light" | "audio" | "model" | "mesh")
        ) {
            self.idle_status(ui);
            return;
        }
        let graphs: Vec<_> = bae_motion::effect::effects_of(cx.stage, layer)
            .into_iter()
            .filter(|path| {
                cx.stage.prim(path).is_some_and(|v| {
                    v.value("match_name").and_then(Value::as_str) == Some(image_graph::MATCH_NAME)
                })
            })
            .collect();
        let selected = crate::common::session(cx.resources)
            .lock()
            .selected_effects
            .clone();
        let target = match selected.as_slice() {
            [path] if graphs.contains(path) => Some(path),
            [] if graphs.len() == 1 => graphs.first(),
            _ => None,
        };
        self.monitor.offer(cx, layer, target);
        let layer_name = bae_motion::query::display_name_of(cx.stage, layer);
        let effect_name = target.map(|path| bae_motion::query::display_name_of(cx.stage, path));
        let hint = if target.is_none() && !graphs.is_empty() {
            Some(tr("Select an image graph in Effect Controls."))
        } else {
            None
        };
        match self.layer_bar(ui, &layer_name, effect_name.as_deref(), hint) {
            Some(chrome::Action::Add) => self.apply(cx, layer, None),
            Some(chrome::Action::Update) if target.is_some() => self.apply(cx, layer, target),
            Some(chrome::Action::Load) => {
                if let Some(path) = target {
                    self.load_effect(path, cx);
                }
            }
            _ => {}
        }
    }

    fn load_effect(&mut self, path: &PrimPath, cx: &mut PanelContext<'_>) {
        let Some(prim) = cx.stage.prim(path) else {
            return;
        };
        if prim.value("match_name").and_then(Value::as_str) != Some(image_graph::MATCH_NAME) {
            return;
        }
        let source = match prim.value(STATE_ATTR) {
            Some(Value::Bytes(bytes)) => Graph::parse(bytes),
            None => Graph::parse(EXAMPLE),
            _ => Err(GraphError::Format),
        };
        let loaded = source.is_ok();
        self.load(source, cx);
        if loaded {
            self.monitor.attach(cx, path);
            self.inspector = self.graph.editable();
        }
    }

    fn apply(&mut self, cx: &mut PanelContext<'_>, layer: &PrimPath, effect: Option<&PrimPath>) {
        if let Some(path) = effect {
            self.monitor.attach(cx, path);
        } else {
            let before = bae_motion::effect::effects_of(cx.stage, layer);
            self.monitor
                .after_add(cx, layer, &before, &self.graph.source);
            crate::common::session(cx.resources).lock().expect(
                crate::session::Pending::NewEffects {
                    layers: vec![layer.clone()],
                    before,
                },
            );
        }
        cx.invoke_with(
            "node_graph.apply",
            json!({"layer":layer, "effect":effect, "source":self.graph.source}),
        );
    }
}

fn with_gradient(source: &str, g: Gradient) -> Option<String> {
    let mut doc: serde_json::Value = serde_json::from_str(source).ok()?;
    let node = doc["nodes"]
        .as_array_mut()?
        .iter_mut()
        .find(|node| node["operation"]["kind"] == "gradient")?;
    node["operation"]["mode"] = json!(g.mode);
    let d = &mut node["input_defaults"];
    d["start"]["value"] = json!(g.start);
    d["end"]["value"] = json!(g.end);
    d["falloff"]["value"] = json!(g.falloff);
    d["a"]["value"] = json!(g.a);
    d["b"]["value"] = json!(g.b);
    for p in doc["public_parameters"].as_array_mut()? {
        let control = Control::ALL.into_iter().find(|c| p["id"] == c.port())?;
        p["default"] = json!(control.components(g));
    }
    Some(doc.to_string())
}

impl Panel for GraphPanel {
    fn on_action(&mut self, action: &bae_ui::Invocation, _cx: &mut PanelContext<'_>) -> bool {
        self.graph_action(&action.id)
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let requested = crate::common::session(cx.resources)
            .lock()
            .edit_image_graph
            .take();
        if let Some(path) = requested {
            self.load_effect(&path, cx);
            self.inspector = self.graph.editable();
        }
        self.layout(ui, cx);
        if let Some(error) = self.error.take() {
            cx.notice(message(error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_defaults_preserves_graph_structure_and_metadata() {
        let mut doc: serde_json::Value = serde_json::from_slice(EXAMPLE).unwrap();
        doc["nodes"][1]["display_name"] = json!("日出");
        doc["nodes"].as_array_mut().unwrap().reverse();
        let source = doc.to_string();
        let mut g = image_graph::compile(source.as_bytes())
            .unwrap()
            .gradient
            .unwrap();
        g.mode = Mode::Radial;
        g.a = [0.1, 0.2, 0.3, 0.5];
        g.start = [0.25, 0.5];
        let edit = with_gradient(&source, g).unwrap();
        let result: serde_json::Value = serde_json::from_str(&edit).unwrap();
        assert_eq!(result["connections"], doc["connections"]);
        assert_eq!(result["nodes"][1]["display_name"], "日出");
        assert_eq!(result["public_parameters"], json!([]));
        assert_eq!(
            image_graph::compile(edit.as_bytes()).unwrap().gradient,
            Some(g)
        );
    }
}
