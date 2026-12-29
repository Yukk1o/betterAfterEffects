//! The panel: the categories on the left, a search field above, and on the right the plug-ins
//! there are, one of them, or those that are installed.

use std::collections::HashMap;
use std::sync::Arc;

use bae_market::Installed;
use bae_market::catalog::Remote;
use bae_plugin::manifest::MARKET_CATEGORIES;
use bae_ui::files::{OpenRequest, SharedFilePicker};
use bae_ui::i18n::{Lang, lang};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, Panel, PanelContext, dialog, tr, widgets};
use egui::{Align, Color32, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};

use crate::service::{Picture, SMALL, Service};

pub(crate) const SIDE_W: f32 = 176.0;
const BAR_H: f32 = 44.0;
const ENTRY_H: f32 = 26.0;
pub(crate) const PAD: f32 = 18.0;

/// What the right side shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    /// Every category, or one.
    Found(Option<&'static str>),
    Installed,
    /// One plug-in, by its id.
    One(String),
}

pub(crate) struct MarketPanel {
    pub(crate) page: Page,
    /// Where the way back from [`Page::One`] leads.
    pub(crate) before: Page,
    pub(crate) search: String,
    /// The plug-in whose removal is being asked about.
    pub(crate) removing: Option<String>,
    /// The template a new project is to begin from.
    pub(crate) begin: Option<std::path::PathBuf>,
    /// By what is in them, and whether it is the small one.
    textures: HashMap<(String, bool), egui::TextureHandle>,
}

impl MarketPanel {
    pub(crate) fn new(state: Option<&serde_json::Value>) -> Self {
        let installed = state.and_then(|s| s["installed"].as_bool()) == Some(true);
        let page = match installed {
            true => Page::Installed,
            false => Page::Found(None),
        };
        Self {
            before: page.clone(),
            page,
            search: String::new(),
            removing: None,
            begin: None,
            textures: HashMap::new(),
        }
    }

    pub(crate) fn open(&mut self, id: &str) {
        if !matches!(self.page, Page::One(_)) {
            self.before = self.page.clone();
        }
        self.page = Page::One(id.to_owned());
    }

    /// A picture of the catalog's in `rect`, filling it; its place while it is not here.
    pub(crate) fn picture(
        &mut self,
        ui: &Ui,
        service: &Arc<Service>,
        picture: Option<&Remote>,
        rect: Rect,
        radius: f32,
    ) {
        let p = ui.painter();
        if !ui.is_rect_visible(rect) {
            return;
        }
        let small = rect.width() * ui.pixels_per_point() <= SMALL as f32 * 1.2;
        let texture = picture.and_then(|picture| {
            let key = (picture.sha256.clone(), small);
            if let Some(texture) = self.textures.get(&key) {
                return Some(texture.clone());
            }
            let Picture::Ready(large, little) = service.picture(picture) else {
                return None;
            };
            let image = if small { little } else { large };
            let options = egui::TextureOptions::LINEAR;
            let texture = ui.ctx().load_texture("market picture", image, options);
            self.textures.insert(key, texture.clone());
            Some(texture)
        });
        let Some(texture) = texture else {
            p.rect_filled(rect, radius, color::FIELD);
            let icon = Rect::from_center_size(rect.center(), vec2(22.0, 22.0));
            icons::paint(p, icon, Icon::Graphic, color::TEXT_DISABLED);
            return;
        };
        // The middle of it, as much as fits the shape of `rect`.
        let size = texture.size_vec2();
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let part = rect.size() / (size * scale);
        let uv = Rect::from_center_size(pos2(0.5, 0.5), part);
        egui::Image::new(&texture)
            .uv(uv)
            .corner_radius(radius)
            .paint_at(ui, rect);
    }
}

/// The name of an installed plug-in in the user's language.
pub(crate) fn name_of(plugin: &Installed) -> &str {
    let zh = (lang() == Lang::Zh)
        .then(|| plugin.locale.get(&["plugin", "name"]))
        .flatten();
    zh.unwrap_or(&plugin.manifest.plugin.name)
}

pub(crate) fn category_title(category: &str) -> &'static str {
    match category {
        "stylize" => "Stylize",
        "blur-sharpen" => "Blur & Sharpen",
        "color" => "Color Correction",
        "distort" => "Distort",
        "generate" => "Generate",
        "transition" => "Transition",
        "text" => "Text",
        "motion" => "Motion",
        "template" => "Project Templates",
        "workflow" => "Tools and Scripts",
        _ => "Other",
    }
}

impl Panel for MarketPanel {
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let Some(service) = cx.resources.get::<Arc<Service>>().cloned() else {
            return;
        };
        service.shown();
        if service.state().offline.is_some() {
            ui.ctx().request_repaint_after(crate::service::AGAIN);
        }
        if std::mem::take(&mut service.state().show_installed) {
            self.page = Page::Installed;
        }
        let whole = ui.available_rect_before_wrap();
        let side = Rect::from_min_size(whole.min, vec2(SIDE_W, whole.height()));
        let right = Rect::from_min_max(pos2(side.right() + 1.0, whole.top()), whole.max);
        let bar = Rect::from_min_size(right.min, vec2(right.width(), BAR_H));
        let page = Rect::from_min_max(pos2(right.left(), bar.bottom()), right.max);
        let line = egui::Stroke::new(1.0, color::SEPARATOR);
        ui.painter()
            .vline(side.right() + 0.5, whole.y_range(), line);
        ui.painter()
            .hline(right.x_range(), bar.bottom() - 0.5, line);
        self.side_ui(&mut ui.new_child(UiBuilder::new().max_rect(side)), &service);
        if self.bar_ui(&mut ui.new_child(UiBuilder::new().max_rect(bar))) {
            let request = OpenRequest {
                title: tr("Install Plug-in").to_owned(),
                filters: vec![(tr("BAE plug-in").to_owned(), vec!["baeplugin".to_owned()])],
                multiple: true,
                folders: true,
            };
            for path in SharedFilePicker::open(cx.resources, &request) {
                self.page = Page::Installed;
                service.install_file(path);
            }
        }
        let mut page = ui.new_child(UiBuilder::new().max_rect(page));
        page.set_clip_rect(page.max_rect().intersect(ui.clip_rect()));
        match self.page.clone() {
            Page::Found(category) => self.cards_ui(&mut page, &service, category),
            Page::Installed => self.installed_ui(&mut page, &service),
            Page::One(id) => self.details_ui(&mut page, &service, &id),
        }
        ui.allocate_rect(whole, Sense::hover());
        crate::ask::ui(ui.ctx(), &service);
        if let Some(template) = self.begin.take() {
            let params = serde_json::json!({ "template": template });
            cx.invoke_with(bae_ui::action::ids::NEW_PROJECT, params);
        }
    }

    fn on_close(&mut self, cx: &mut PanelContext<'_>) {
        // Nobody can answer any more.
        if let Some(service) = cx.resources.get::<Arc<Service>>() {
            while !service.state().asked.is_empty() {
                service.answer(false);
            }
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(serde_json::json!({"installed": self.page == Page::Installed}))
    }
}

impl MarketPanel {
    fn side_ui(&mut self, ui: &mut Ui, service: &Arc<Service>) {
        let (updates, there) = {
            let state = service.state();
            let of = |c: &str| {
                let all = state.catalog.iter().flat_map(|k| &k.plugins);
                all.filter(|p| p.category == c && p.newest().is_some())
                    .count()
            };
            let there: Vec<_> = (MARKET_CATEGORIES.iter())
                .map(|c| (*c, of(c)))
                .filter(|(_, n)| *n > 0)
                .collect();
            (state.updates.len(), there)
        };
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add_space(10.0);
        let all = there.iter().map(|(_, n)| n).sum::<usize>();
        let shown = match &self.page {
            Page::One(_) => self.before.clone(),
            page => page.clone(),
        };
        let mut go = None;
        let mut entry = |ui: &mut Ui, text: &str, count: Option<(usize, bool)>, page: Page| {
            if side_entry(ui, text, count, shown == page).clicked() {
                go = Some(page);
            }
        };
        entry(
            ui,
            tr("All Plug-ins"),
            Some((all, false)),
            Page::Found(None),
        );
        let marked = (updates > 0).then_some((updates, true));
        entry(ui, tr("Installed"), marked, Page::Installed);
        ui.add_space(12.0);
        side_heading(ui, tr("Categories"));
        for (category, n) in there {
            entry(
                ui,
                tr(category_title(category)),
                Some((n, false)),
                Page::Found(Some(category)),
            );
        }
        if let Some(page) = go {
            self.page = page;
            self.removing = None;
        }
    }

    /// The search field, and whether a file is to be chosen.
    fn bar_ui(&mut self, ui: &mut Ui) -> bool {
        let row = ui.max_rect().shrink2(vec2(PAD, 0.0));
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(row)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let width = (row.width() - 190.0).clamp(120.0, 380.0);
        let before = self.search.clone();
        widgets::search_field(&mut ui, &mut self.search, width);
        // Whoever types looks for something, whatever is shown.
        if self.search != before && !matches!(self.page, Page::Found(_)) {
            self.page = Page::Found(None);
        }
        let button = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            dialog::pill(ui, tr("Install from File..."), false, true).clicked()
        });
        button.inner
    }
}

fn side_heading(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    ui.painter().text(
        rect.left_center() + vec2(16.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        theme::small(),
        color::TEXT_DIM,
    );
}

/// A line of the left side. `count`: how many, and whether they want something of the user.
fn side_entry(ui: &mut Ui, text: &str, count: Option<(usize, bool)>, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ENTRY_H), Sense::click());
    let resp = resp.labeled(egui::WidgetType::Button, text);
    let p = ui.painter();
    let inner = rect.shrink2(vec2(6.0, 0.0));
    let fill = match (on, resp.hovered()) {
        (true, _) => color::BUTTON_ON,
        (false, true) => color::HOVER,
        (false, false) => Color32::TRANSPARENT,
    };
    p.rect_filled(inner, 4.0, fill);
    let ink = if on { color::TEXT_STRONG } else { color::TEXT };
    p.text(
        inner.left_center() + vec2(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        theme::body(),
        ink,
    );
    if let Some((n, wants)) = count {
        let galley = p.layout_no_wrap(n.to_string(), theme::small(), Color32::WHITE);
        let center = inner.right_center() - vec2(14.0, 0.0);
        if wants {
            let width = (galley.size().x + 10.0).max(16.0);
            let badge = Rect::from_center_size(center, vec2(width, 16.0));
            p.rect_filled(badge, 8.0, color::ACCENT_DARK);
        }
        let ink = if wants {
            color::ON_ACCENT
        } else {
            color::TEXT_DIM
        };
        p.galley_with_override_text_color(center - galley.size() / 2.0, galley, ink);
    }
    resp
}
