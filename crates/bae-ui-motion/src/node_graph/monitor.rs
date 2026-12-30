//! A local preview. An unapplied WGSL edit belongs to this view only.
use super::*;
use bae_gpu::{GpuContext, viewport::ViewportTextureRegistry};
use bae_ui::icons::{self, Icon};
use gpu::Gpu;
use image_graph::{Operation, Preview};
use std::{sync::Arc, time::Duration};

mod gpu;
mod layer;
mod source;

type Edit = Option<(usize, Operation)>;
type Port = (String, String);

#[derive(Default, PartialEq)]
enum Target {
    #[default]
    Final,
    Selection,
    Pinned(Port),
}

#[derive(Clone, Copy, Default)]
pub(super) struct Preferences {
    initialized: bool,
    folded: bool,
    height: Option<f32>,
    scale: u32,
}

struct Cached {
    source: String,
    edit: Edit,
    target: Option<Port>,
    live: bool,
    result: Result<Preview, String>,
}

#[derive(Default)]
pub(super) struct Monitor {
    pub(super) prefs: Preferences,
    source: source::Source,
    prepared: bool,
    inspect_camera: bool,
    target: Target,
    branch: Stream,
    output: Stream,
    full_output: bool,
    pub(super) output_error: bool,
    seconds: f32,
    playing: bool,
    last_tick: Option<f64>,
}

fn compile(
    graph: &Graph,
    edit: &Edit,
    target: &Option<Port>,
    live: bool,
) -> Result<Preview, String> {
    let draft;
    let bytes = if let Some((i, op)) = edit {
        let mut doc: serde_json::Value =
            serde_json::from_str(&graph.source).map_err(|e| e.to_string())?;
        doc["format_version"] = json!(image_graph::FORMAT_VERSION);
        doc["nodes"][*i]["operation"] = json!(op);
        draft = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        &draft[..]
    } else {
        graph.source.as_bytes()
    };
    let target = target.as_ref().map(|(id, key)| (id.as_str(), key.as_str()));
    if live {
        Preview::for_layer(bytes, target)
    } else {
        image_graph::preview(bytes, target)
    }
}

fn ports<'a>(graph: &'a Graph, edit: &'a Edit, i: usize) -> impl Iterator<Item = &'a str> {
    let draft = match edit {
        Some((index, Operation::Wgsl { outputs, .. })) if *index == i => Some(outputs),
        _ => None,
    };
    graph.nodes[i]
        .outputs
        .iter()
        .filter(move |_| draft.is_none())
        .map(String::as_str)
        .chain(draft.into_iter().flatten().map(|p| p.key.as_str()))
}

#[derive(Default)]
struct Stream {
    cache: Option<Cached>,
    revision: u64,
    gpu: Option<Gpu>,
}

impl Stream {
    fn refresh(&mut self, graph: &Graph, edit: Edit, target: Option<Port>, live: bool) {
        if self.cache.as_ref().is_some_and(|c| {
            c.source == graph.source && c.edit == edit && c.target == target && c.live == live
        }) {
            return;
        }
        let result = compile(graph, &edit, &target, live);
        self.cache = Some(Cached {
            source: graph.source.clone(),
            edit,
            target,
            live,
            result,
        });
        self.revision += 1;
    }

    fn sampled(&self) -> bool {
        self.cache
            .as_ref()
            .is_some_and(|c| c.result.as_ref().is_ok_and(|p| p.sampled))
    }

    fn camera(&self) -> bool {
        self.cache
            .as_ref()
            .is_some_and(|c| c.result.as_ref().is_ok_and(|p| p.plan.camera))
    }

    fn render(
        &mut self,
        cx: &PanelContext<'_>,
        divisor: u32,
        seconds: f32,
        source: &source::Source,
    ) -> Result<bool, String> {
        let context = cx.resources.get::<Arc<GpuContext>>();
        let registry = cx.resources.get::<Arc<ViewportTextureRegistry>>();
        let Some((context, registry)) = context.zip(registry).filter(|(ctx, _)| !ctx.is_lost())
        else {
            self.gpu = None;
            return Err(tr("GPU preview unavailable").into());
        };
        let graph = self
            .cache
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .map_err(Clone::clone)?;
        let texture = source.live() && graph.sampled;
        if self.gpu.as_ref().is_none_or(|g| {
            !Arc::ptr_eq(context, &g.context)
                || !Arc::ptr_eq(registry, &g.registry)
                || g.textured() != texture
        }) {
            self.gpu = Some(Gpu::new(context.clone(), registry.clone(), texture));
        }
        let layer = if source.live() {
            if let Some(e) = &source.error {
                return Err(e.clone());
            }
            let Some(frame) = source.frame().filter(|f| {
                (!texture || f.image.is_some()) && (!graph.plan.camera || f.camera.is_some())
            }) else {
                return Ok(false);
            };
            Some((frame, divisor))
        } else {
            None
        };
        let size = source.size(divisor);
        self.gpu
            .as_mut()
            .unwrap()
            .draw(graph, self.revision, size, seconds, layer)
    }
}

impl Monitor {
    pub(super) fn pin(&mut self, id: &str, port: &str, visible: bool) {
        self.target = if visible && self.pinned(id, port) {
            Target::Final
        } else {
            Target::Pinned((id.to_owned(), port.to_owned()))
        };
        self.prefs.folded = false;
    }

    pub(super) fn pinned(&self, id: &str, port: &str) -> bool {
        !self.prefs.folded
            && matches!(&self.target, Target::Pinned((node, key)) if node == id && key == port)
    }

    // Reuse the monitor texture whenever it already shows the sink. A pinned
    // branch must never put an intermediate result on the Color Output card.
    pub(super) fn thumbnail(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        graph: &Graph,
        draft: Option<&wgsl::Draft>,
    ) {
        let already_drawn = std::mem::take(&mut self.full_output);
        if already_drawn
            || !graph.editable()
            || !self.source.live()
                && graph
                    .plan
                    .is_some_and(|p| p.gradient.is_some() && !p.general)
        {
            return;
        }
        if !self.prepared {
            let edit = draft.and_then(|d| d.preview_edit(graph));
            self.prepare(ui, cx, graph, edit, None, 4);
        }
        let status = self.output.render(cx, 4, self.seconds, &self.source);
        self.output_error = status.is_err();
        if let Ok(ready) = status
            && (!ready || self.output_handle().is_none())
        {
            ui.ctx().request_repaint_after(Duration::from_millis(12));
        }
    }

    pub(super) fn output_handle(&self) -> Option<u64> {
        self.output.gpu.as_ref()?.handle()
    }

    pub(super) fn first_layout(&mut self) -> bool {
        !std::mem::replace(&mut self.prefs.initialized, true)
    }

    pub(super) fn follow_new_node(&mut self) {
        if self.target == Target::Final {
            self.target = Target::Selection;
        }
    }

    fn resolve(&mut self, graph: &Graph, selected: Option<usize>, edit: &Edit) -> Option<Port> {
        match &self.target {
            Target::Final => None,
            Target::Selection => {
                let i = selected?;
                let node = graph.nodes.get(i)?;
                Some((node.id.clone(), ports(graph, edit, i).next()?.to_owned()))
            }
            Target::Pinned((id, key)) => {
                if graph
                    .nodes
                    .iter()
                    .enumerate()
                    .any(|(i, n)| n.id == *id && ports(graph, edit, i).any(|k| k == key))
                {
                    Some((id.clone(), key.clone()))
                } else {
                    self.target = Target::Final;
                    None
                }
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, graph: &Graph, edit: &Edit, selected: Option<usize>) {
        ui.horizontal(|ui| {
            let arrow = if self.prefs.folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            };
            let toggle = icons::button(ui, arrow, 18., false);
            let title = ui.add(
                egui::Label::new(egui::RichText::new(tr("Graph preview")).strong())
                    .sense(Sense::click()),
            );
            if toggle.clicked() || title.clicked() {
                self.prefs.folded = !self.prefs.folded;
            }
            if self.prefs.folded {
                return;
            }
            let output = self.resolve(graph, selected, edit);
            let shown = output
                .as_ref()
                .and_then(|(id, key)| {
                    let node = graph.nodes.iter().find(|n| n.id == *id)?;
                    let key = if node.operation.kind == "wgsl" {
                        key.as_str()
                    } else {
                        label(key)
                    };
                    Some(format!("{} · {}", palette::title(node), key))
                })
                .unwrap_or_else(|| tr("Final output").into());
            let width = (ui.available_width() - 67.).max(48.);
            egui::ComboBox::from_id_salt("preview-port")
                .width(width)
                .truncate()
                .height(285.)
                .selected_text(&shown)
                .show_ui(ui, |ui| {
                    ui.set_min_width(width.max(164.));
                    ui.selectable_value(&mut self.target, Target::Final, tr("Final output"));
                    ui.selectable_value(
                        &mut self.target,
                        Target::Selection,
                        tr("Follow selection"),
                    );
                    ui.separator();
                    for (i, node) in graph.nodes.iter().enumerate() {
                        for key in ports(graph, edit, i) {
                            let port = if node.operation.kind == "wgsl" {
                                key
                            } else {
                                label(key)
                            };
                            let text =
                                format!("{} · {}  ({})", palette::title(node), port, node.id);
                            ui.selectable_value(
                                &mut self.target,
                                Target::Pinned((node.id.clone(), key.into())),
                                text,
                            )
                            .on_hover_text(format!("{}.{}", node.id, key));
                        }
                    }
                })
                .response
                .on_hover_text(shown);
            let choices = [tr("Full"), "1/2", "1/4"];
            egui::ComboBox::from_id_salt("preview-scale")
                .width(60.)
                .selected_text(choices[self.prefs.scale as usize])
                .show_ui(ui, |ui| {
                    for (scale, name) in choices.into_iter().enumerate() {
                        let [w, h] = self.source.size(1 << scale);
                        ui.selectable_value(
                            &mut self.prefs.scale,
                            scale as u32,
                            format!("{name}   {w} × {h}"),
                        );
                    }
                })
                .response
                .on_hover_text(tr("Preview resolution"));
        });
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cx: &PanelContext<'_>,
        graph: &Graph,
        selected: Option<usize>,
        draft: Option<&wgsl::Draft>,
    ) {
        ui.spacing_mut().item_spacing = vec2(4., 3.);
        ui.spacing_mut().interact_size.y = 21.;
        // The inspector also needs a live camera before its first wire is drawn.
        self.inspect_camera = selected
            .and_then(|i| graph.nodes.get(i))
            .is_some_and(|node| node.operation.kind == "camera");
        let edit = draft.and_then(|d| d.preview_edit(graph));
        self.header(ui, graph, &edit, selected);
        if self.prefs.folded || ui.available_height() < 146. {
            self.last_tick = None;
            ui.separator();
            return;
        }
        self.source_menu(ui, cx);
        let target = self.resolve(graph, selected, &edit);
        if self.playing
            && let Some(previous) = self.last_tick
        {
            let elapsed = ui.input(|i| i.time) - previous;
            self.seconds = (self.seconds + elapsed.clamp(0., 0.25) as f32) % 10.;
        }
        self.full_output = target.is_none();
        let divisor = 1 << self.prefs.scale;
        self.prepare(ui, cx, graph, edit, target, divisor);
        let size = self.source.size(divisor);
        let w = ui.available_width();
        let max =
            (w * size[1] as f32 / size[0] as f32).min((ui.available_height() - 148.).max(56.));
        // Leave room for parameter rows on short docks. An explicit drag
        // can still use the entire width of the inspector.
        let h = self
            .prefs
            .height
            .unwrap_or(ui.available_height() * 0.38)
            .clamp(56_f32.min(max), max);
        let (area, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let rect = self.fit(area);
        let stream = if self.full_output {
            &mut self.output
        } else {
            &mut self.branch
        };
        let status = stream.render(cx, divisor, self.seconds, &self.source);
        if self.full_output {
            self.output_error = status.is_err();
        }
        let graph = stream.cache.as_ref().unwrap().result.as_ref().ok();
        let p = ui.painter();
        p.rect_filled(area, 0., color::FIELD);
        let handle = stream.gpu.as_ref().and_then(Gpu::handle);
        if let Some(id) = handle {
            crate::viewer::checkerboard(p, rect, cx.resources);
            p.image(
                egui::TextureId::User(id),
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let waiting = status == Ok(false) || (status.is_ok() && handle.is_none());
        if waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(12));
        }
        let message = if status.is_err() && handle.is_some() {
            Some(tr("Last valid frame"))
        } else if let Some(e) = &self.source.error {
            Some(if e.chars().count() > 42 {
                tr("Layer preview unavailable")
            } else {
                e
            })
        } else if status.is_err() && graph.is_none() {
            Some(tr("Check the selected output and its inputs"))
        } else if status.is_err() {
            Some(tr("GPU preview unavailable"))
        } else if self.source.waiting
            && (handle.is_none() || !crate::common::session(cx.resources).lock().is_playing())
        {
            Some(tr("Reading layer…"))
        } else if waiting {
            Some(tr("Compiling preview…"))
        } else if !self.source.live()
            && graph.is_some_and(|g| g.sampled)
            && self.source.candidate.is_none()
        {
            Some(tr("Sample input"))
        } else {
            None
        };
        if let Some(text) = message {
            let mut badge = area.shrink(5.);
            badge.min.y = badge.bottom() - 20.;
            let galley = p.layout_no_wrap(
                text.to_owned(),
                theme::small(),
                if status.is_err() {
                    paint::WARNING
                } else {
                    color::TEXT_STRONG
                },
            );
            badge.max.x = (badge.left() + galley.size().x + 12.).min(badge.right());
            p.rect_filled(badge, 3., Color32::from_black_alpha(206));
            p.with_clip_rect(badge)
                .galley(badge.min + vec2(6., 3.), galley, color::TEXT);
        }
        let running = status == Ok(true) && graph.is_some_and(|g| g.timed);
        resp.on_hover_text(status.err().unwrap_or_else(|| {
            if let Some(frame) = self.source.frame() {
                format!(
                    "{} × {}   ·   {} {:.3}s",
                    size[0],
                    size[1],
                    tr("Layer time"),
                    frame.seconds
                )
            } else {
                format!("{} × {}   ·   {} fps", size[0], size[1], Preview::FPS)
            }
        }));
        self.timeline(ui, cx, running);
        let (grip, drag) = ui.allocate_exact_size(vec2(w, 7.), Sense::click_and_drag());
        let drag = drag
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text(tr("Drag to resize the preview"));
        let fg = if drag.hovered() || drag.dragged() {
            color::ACCENT_HOVER
        } else {
            color::UNDERLINE
        };
        ui.painter().hline(
            grip.x_range(),
            grip.center().y,
            Stroke::new(1., color::DIVIDER),
        );
        ui.painter().hline(
            grip.center().x - 15. ..=grip.center().x + 15.,
            grip.center().y,
            Stroke::new(2., fg),
        );
        if drag.dragged() {
            self.prefs.height = Some((h + drag.drag_delta().y).clamp(56_f32.min(max), max));
        }
        if bae_ui::clicks::double_clicked(&drag) {
            self.prefs.height = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_wgsl_changes_are_live_without_editing_or_pushing_undo() {
        let graph = Graph::parse(image_graph::SOLID)
            .unwrap()
            .add_node("wgsl", [0., 0.])
            .unwrap();
        let original = graph.source.clone();
        let mut panel = GraphPanel::new(graph);
        let i = panel.graph.nodes.len() - 1;
        panel.inline_value(i, 0, image_graph::PortValue::Float(2.75));
        let edit = panel.wgsl.as_ref().unwrap().preview_edit(&panel.graph);
        let monitor = &mut panel.monitor;
        monitor.follow_new_node();
        let target = monitor.resolve(&panel.graph, Some(i), &edit);
        assert_eq!(target.as_ref().unwrap().1, "color");
        monitor
            .branch
            .refresh(&panel.graph, edit.clone(), target.clone(), false);
        monitor
            .branch
            .refresh(&panel.graph, edit, target.clone(), false);
        assert_eq!(monitor.branch.revision, 1);
        let live = monitor
            .branch
            .cache
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap();
        assert_eq!(live.values[6][0], 2.75);
        assert_eq!(panel.graph.source, original);
        assert!(panel.undo.is_empty());
        monitor.target = Target::Pinned(target.clone().unwrap());
        assert_eq!(monitor.resolve(&panel.graph, None, &None), target);
        let deleted = panel.graph.remove_node(i).unwrap();
        assert!(monitor.resolve(&deleted, None, &None).is_none());
        assert!(monitor.target == Target::Final);
    }
}
