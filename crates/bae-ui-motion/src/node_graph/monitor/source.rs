//! Bind by the effect's path, never by its position in a mutable stack.
use super::*;
use bae_model::Time;
use bae_motion::query;
use layer::{Feed, Frame, Instance};

struct Added {
    layer: PrimPath,
    project: u64,
    revision: u64,
    before: Vec<PrimPath>,
    source: String,
}

#[derive(Default)]
pub(super) struct Source {
    pub candidate: Option<Instance>,
    bound: Option<Instance>,
    added: Option<Added>,
    feed: Option<Feed>,
    detached: bool,
    pub waiting: bool,
    pub error: Option<String>,
}

impl Source {
    pub fn live(&self) -> bool {
        self.bound.is_some()
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.feed.as_ref()?.frame.as_ref()
    }

    pub fn size(&self, divisor: u32) -> [u32; 2] {
        self.frame()
            .map_or(Preview::SIZE, |f| f.full)
            .map(|n| n.div_ceil(divisor))
    }

    pub fn comp(&self, cx: &PanelContext<'_>) -> Option<query::CompInfo> {
        query::comp_info(cx.stage, &self.bound.as_ref()?.comp)
    }

    fn update(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        divisor: u32,
        sampled: bool,
        camera: bool,
    ) -> Result<bool, String> {
        let Some(bound) = self.bound.as_ref() else {
            return Ok(true);
        };
        let context = cx
            .resources
            .get::<Arc<GpuContext>>()
            .filter(|c| !c.is_lost())
            .ok_or(tr("GPU preview unavailable"))?;
        if self
            .feed
            .as_ref()
            .is_none_or(|f| !Arc::ptr_eq(&f.context, context))
        {
            self.feed = Some(Feed::new(context.clone(), bound.clone(), ui.ctx().clone())?);
        }
        self.feed
            .as_mut()
            .unwrap()
            .update(ui, cx, &bound.comp, divisor, sampled, camera)
    }
}

impl Monitor {
    pub(in super::super) fn camera_values(&self) -> Option<image_graph::camera::Values> {
        if !self.live() {
            return Some(image_graph::camera::default_values(Preview::SIZE));
        }
        self.source.frame()?.camera
    }

    pub(in super::super) fn live(&self) -> bool {
        self.source.live()
    }

    pub(in super::super) fn fit(&self, area: Rect) -> Rect {
        let [w, h] = self.source.size(1).map(|n| n as f32);
        let scale = (area.width() / w).min(area.height() / h);
        Rect::from_center_size(area.center(), vec2(w, h) * scale)
    }

    pub(in super::super) fn gradient_area(&self, rect: Rect, z: f32) -> Rect {
        let area = gradient::preview_rect(rect, z);
        if self.live() { self.fit(area) } else { area }
    }

    pub(in super::super) fn editable_handles(&self, plan: image_graph::Plan) -> bool {
        !self.live() || !(plan.published(Control::Start) || plan.published(Control::End))
    }

    pub(super) fn switch(&mut self, next: Option<Instance>) {
        self.source.added = None;
        self.source.detached = false;
        if self.source.bound != next {
            self.source.bound = next;
            self.source.feed = None;
            self.source.error = None;
            self.source.waiting = false;
            self.last_tick = None;
            self.playing = false;
            // Dropping the viewport slots makes the previous layer impossible
            // to display, even while the new layer or shader is warming up.
            self.output.gpu = None;
            self.branch.gpu = None;
            self.output_error = false;
        }
    }

    pub(in super::super) fn begin(&mut self, cx: &PanelContext<'_>) {
        self.prepared = false;
        self.source.candidate = None;
        let project = crate::common::session(cx.resources).lock().project;
        // Commands run after panel layout. Resolve the newly appended effect
        // on the next project revision, never by its (mutable) stack index.
        if self.source.added.as_ref().is_some_and(|a| a.revision != cx.stage.revision())
            && let Some(added) = self.source.added.take()
            && added.project == project
            && let Some(path) = bae_motion::effect::effects_of(cx.stage, &added.layer).into_iter().find(|p| {
                !added.before.contains(p) && cx.stage.prim(p).is_some_and(|v| {
                    v.value("match_name").and_then(Value::as_str) == Some(image_graph::MATCH_NAME)
                        && matches!(v.value(STATE_ATTR), Some(Value::Bytes(b)) if &**b == added.source.as_bytes())
                })
            })
        {
            self.attach(cx, &path);
        }
        if self.source.bound.as_ref().is_some_and(|i| !i.valid(cx)) {
            self.switch(None);
            self.source.detached = true;
        }
    }

    pub(in super::super) fn after_add(
        &mut self,
        cx: &PanelContext<'_>,
        layer: &PrimPath,
        before: &[PrimPath],
        source: &str,
    ) {
        self.source.added = Some(Added {
            layer: layer.clone(),
            project: crate::common::session(cx.resources).lock().project,
            revision: cx.stage.revision(),
            before: before.to_vec(),
            source: source.to_owned(),
        });
    }

    pub(in super::super) fn offer(
        &mut self,
        cx: &PanelContext<'_>,
        layer: &PrimPath,
        effect: Option<&PrimPath>,
    ) {
        let Some(comp) = query::owning_comp(cx.stage, layer) else {
            return;
        };
        let project = crate::common::session(cx.resources).lock().project;
        let candidate = Instance {
            project,
            comp,
            layer: layer.clone(),
            effect: effect.cloned(),
        };
        self.source.candidate = Some(candidate);
    }

    pub(in super::super) fn attach(&mut self, cx: &PanelContext<'_>, effect: &PrimPath) {
        if let Some(layer) = query::owning_layer(cx.stage, effect) {
            self.offer(cx, &layer, Some(effect));
            self.switch(self.source.candidate.clone());
            self.prefs.folded = false;
        }
    }

    // Reuse one checkout for a pinned port and the independent output card.
    pub(super) fn prepare(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        graph: &Graph,
        edit: Edit,
        port: Option<Port>,
        divisor: u32,
    ) {
        let live = self.live();
        let branch = port.is_some();
        if branch {
            self.branch.refresh(graph, edit.clone(), port, live);
        }
        self.output.refresh(graph, edit, None, live);
        self.prepared = true;
        let sampled = self.output.sampled() || branch && self.branch.sampled();
        let camera = self.inspect_camera || self.output.camera() || branch && self.branch.camera();
        let status = self.source.update(ui, cx, divisor, sampled, camera);
        self.source.waiting = status == Ok(false);
        self.source.error = status.err().map(|e| tr(&e).to_owned());
        if self.source.waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
    }

    pub(super) fn source_menu(&mut self, ui: &mut Ui, cx: &PanelContext<'_>) {
        let src = &self.source;
        if !src.live() && src.candidate.is_none() && !src.detached {
            return;
        }
        let name = |i: &Instance| {
            let layer = query::display_name_of(cx.stage, &i.layer);
            format!("{} · {layer}", tr("Layer input"))
        };
        let hint = |i: &Instance| {
            let layer = query::display_name_of(cx.stage, &i.layer);
            if let Some(path) = &i.effect {
                let effect = query::display_name_of(cx.stage, path);
                format!("{layer} · {} {effect}\n{path}", tr("Before effect"))
            } else {
                format!("{layer} · {}", tr("After masks and effects"))
            }
        };
        let sample = tr("Sample input");
        let mut next = src.bound.clone();
        let shown = src.bound.as_ref().map_or_else(|| sample.to_owned(), name);
        let fps = src
            .comp(cx)
            .map_or(f64::from(Preview::FPS), |i| i.frame_rate.as_f64());
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 80.).max(52.);
            egui::ComboBox::from_id_salt("preview-source")
                .width(width)
                .truncate()
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.set_max_width(width.max(212.));
                    if let Some(layer) = src.candidate.as_ref().or(src.bound.as_ref()) {
                        ui.label(name(layer));
                        for (index, path) in bae_motion::effect::effects_of(cx.stage, &layer.layer)
                            .into_iter()
                            .enumerate()
                        {
                            if cx.stage.prim(&path).is_none_or(|v| {
                                v.value("match_name").and_then(Value::as_str)
                                    != Some(image_graph::MATCH_NAME)
                            }) {
                                continue;
                            }
                            let label = format!(
                                "{} {} · {}",
                                tr("Before effect"),
                                index + 1,
                                query::display_name_of(cx.stage, &path)
                            );
                            let i = Instance {
                                effect: Some(path),
                                ..layer.clone()
                            };
                            ui.selectable_value(&mut next, Some(i.clone()), label)
                                .on_hover_text(hint(&i));
                        }
                        let end = Instance {
                            effect: None,
                            ..layer.clone()
                        };
                        ui.selectable_value(&mut next, Some(end), tr("After masks and effects"));
                        ui.separator();
                    }
                    ui.selectable_value(&mut next, None, sample);
                })
                .response
                .on_hover_text(
                    src.bound
                        .as_ref()
                        .map_or_else(|| tr("Independent preview clock").to_owned(), hint),
                );
            if src.detached {
                ui.colored_label(paint::WARNING, tr("Unlinked"));
            } else {
                let n = format!("{fps:.3}");
                ui.small(format!(
                    "{} fps",
                    n.trim_end_matches('0').trim_end_matches('.')
                ));
            }
        });
        if next != self.source.bound {
            self.switch(next);
        }
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui, cx: &PanelContext<'_>, timed: bool) {
        let info = self.source.comp(cx);
        let session = crate::common::session(cx.resources);
        let (seconds, end, active) = if let Some(i) = &info {
            self.last_tick = None;
            let s = session.lock();
            (
                s.time(&i.path).as_seconds(),
                i.playhead_time(i.duration).as_seconds(),
                s.preview_time(&i.path).is_some(),
            )
        } else {
            if timed && self.playing {
                self.last_tick = Some(ui.input(|i| i.time));
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f32(1. / Preview::FPS));
            } else {
                self.last_tick = None;
            }
            (f64::from(self.seconds), 10., self.playing && timed)
        };
        ui.horizontal(|ui| {
            let (icon, tip) = match (active, info.is_some()) {
                (true, true) => (Icon::Pause, "Pause composition"),
                (false, true) => (Icon::Play, "Play composition"),
                (true, false) => (Icon::Pause, "Pause preview"),
                (false, false) => (Icon::Play, "Play preview"),
            };
            if ui
                .add_enabled_ui(timed || info.is_some(), |ui| {
                    icons::button(ui, icon, 20., active)
                })
                .inner
                .on_hover_text(tr(tip))
                .clicked()
            {
                if let Some(info) = &info {
                    let mut s = session.lock();
                    if active {
                        s.stop();
                    } else {
                        s.play(info);
                    }
                } else {
                    self.playing = !self.playing;
                    self.last_tick = None;
                }
                ui.ctx().request_repaint();
            }
            let label = format!("{seconds:.2}s");
            let (track, response) = ui.allocate_exact_size(
                vec2(
                    (ui.available_width() - 10. - 8. * label.len() as f32).max(20.),
                    20.,
                ),
                Sense::click_and_drag(),
            );
            if let Some(pos) = response.interact_pointer_pos() {
                let t = f64::from(((pos.x - track.left()) / track.width()).clamp(0., 1.)) * end;
                if let Some(info) = &info {
                    let mut s = session.lock();
                    if active {
                        s.stop();
                    }
                    s.set_time(info, Time::from_seconds(t));
                } else {
                    self.seconds = t as f32;
                    self.playing = false;
                }
                ui.ctx().request_repaint();
            }
            response.on_hover_text(if info.is_some() {
                tr("Scrub composition time")
            } else {
                tr("Scrub time")
            });
            let x = track.left()
                + track.width() * (seconds / end.max(f64::EPSILON)).clamp(0., 1.) as f32;
            let y = track.center().y;
            ui.painter()
                .hline(track.x_range(), y, Stroke::new(2., color::DIVIDER));
            ui.painter()
                .hline(track.left()..=x, y, Stroke::new(2., color::ACCENT));
            ui.painter()
                .circle_filled(pos2(x, y), 3.5, color::ACCENT_HOVER);
            ui.monospace(label);
        });
    }
}
