//! The plug-ins there are, as cards with their picture.

use std::sync::Arc;

use bae_market::{Address, Listing};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::{self, color};
use bae_ui::{Accessible as _, dialog, tr, widgets};
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::panel::{MarketPanel, PAD};
use crate::service::Service;

const GAP: f32 = 14.0;
const NARROWEST: f32 = 214.0;
/// Below the picture: the name, who made it, two lines of what it is.
const TEXT_H: f32 = 92.0;
const RADIUS: f32 = 6.0;

/// What the button of a plug-in is for now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Offer {
    Install,
    Update,
    /// So much of it is here.
    Working(f32),
    There,
    Disabled,
}

pub(crate) fn offer(service: &Service, id: &str) -> Offer {
    let state = service.state();
    if let Some(job) = state.jobs.get(id) {
        return Offer::Working(job.progress());
    }
    match state.installed(id) {
        None => Offer::Install,
        Some(_) if state.update(id).is_some() => Offer::Update,
        Some(there) if !there.enabled => Offer::Disabled,
        Some(_) => Offer::There,
    }
}

/// The same for a repository.
fn offer_from(service: &Service, address: &Address) -> Offer {
    let state = service.state();
    if let Some(job) = state.jobs.get(&address.repository.key()) {
        return Offer::Working(job.progress());
    }
    match state.installed_from(&address.repository) {
        // (A version somebody names may be another one.)
        Some(_) if address.tag.is_none() => Offer::There,
        _ => Offer::Install,
    }
}

/// The button for `offer`, its right edge at `right`: whether it was clicked.
pub(crate) fn offer_button(ui: &mut Ui, offer: Offer, name: &str) -> bool {
    match offer {
        Offer::Install | Offer::Update => {
            let text = match offer {
                Offer::Install => "Install",
                _ => "Update",
            };
            let button = dialog::pill(ui, tr(text), true, true);
            button
                .labeled(egui::WidgetType::Button, &format!("{} {name}", tr(text)))
                .clicked()
        }
        Offer::Working(part) => {
            let (rect, resp) =
                ui.allocate_exact_size(vec2(64.0, dialog::CONTROL_H), Sense::click());
            let resp = resp.labeled(egui::WidgetType::Button, &format!("{} {name}", tr("Stop")));
            let p = ui.painter();
            let bar = Rect::from_center_size(rect.center(), vec2(64.0, 6.0));
            p.rect_filled(bar, 3.0, color::FIELD);
            let mut done = bar;
            done.set_width(bar.width() * part.clamp(0.04, 1.0));
            p.rect_filled(done, 3.0, color::ACCENT);
            if resp.hovered() {
                resp.clone().on_hover_text(tr("Stop"));
            }
            ui.ctx().request_repaint_after_secs(0.1);
            resp.clicked()
        }
        Offer::There | Offer::Disabled => {
            let there = offer == Offer::There;
            let text = tr(if there { "Installed" } else { "Disabled" });
            let galley =
                ui.painter()
                    .layout_no_wrap(text.to_owned(), theme::body(), Color32::WHITE);
            let mark = if there { 16.0 } else { 0.0 };
            let size = vec2(galley.size().x + mark, dialog::CONTROL_H);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let p = ui.painter();
            if there {
                let check =
                    Rect::from_center_size(rect.left_center() + vec2(5.0, 0.0), vec2(11.0, 11.0));
                icons::paint(p, check, Icon::Checkmark, color::CACHE_GREEN);
            }
            let at = pos2(rect.left() + mark, rect.center().y - galley.size().y / 2.0);
            p.galley_with_override_text_color(at, galley, color::TEXT_DIM);
            false
        }
    }
}

impl MarketPanel {
    /// Does what [`offer_button`] was clicked for.
    pub(crate) fn take(service: &Arc<Service>, offer: Offer, id: &str) {
        match offer {
            Offer::Install | Offer::Update => service.install(id),
            Offer::Working(_) => service.stop(id),
            Offer::There | Offer::Disabled => {}
        }
    }

    pub(crate) fn cards_ui(
        &mut self,
        ui: &mut Ui,
        service: &Arc<Service>,
        category: Option<&'static str>,
    ) {
        let (catalog, looking, offline) = {
            let state = service.state();
            (state.catalog.clone(), state.looking, state.offline.clone())
        };
        let area = ui.max_rect().shrink2(vec2(PAD, 0.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
        let ui = &mut ui;
        ui.add_space(12.0);
        if let Some(offline) = &offline {
            match catalog.as_ref().map(|c| c.published.as_str()) {
                Some(date) if offline.away => away_ui(ui, service, date),
                date => offline_ui(ui, service, &offline.why, date),
            }
        }
        let address = Address::parse(&self.search);
        let is_address = !matches!(address, Ok(None));
        match address {
            Ok(Some(address)) => address_ui(ui, service, &address),
            Err(problem) => strip(ui, |ui| {
                ui.add(egui::Label::new(problem.sentence()).wrap());
            }),
            Ok(None) => {}
        }
        let Some(catalog) = catalog else {
            if looking {
                empty(ui, tr("Asking the plug-in market..."));
            } else if offline.is_none() {
                empty(ui, tr("The plug-in market is empty."));
            }
            return;
        };
        let found = catalog.search(&self.search, category);
        if found.is_empty() {
            if !is_address {
                let text = tr(
                    "Nothing was found. The address of a repository on GitHub can be pasted here, too.",
                );
                empty(ui, text);
            }
            return;
        }
        let width = ui.available_width() - 10.0;
        let columns = (((width + GAP) / (NARROWEST + GAP)).floor() as usize).max(1);
        let card = (width - GAP * (columns - 1) as f32) / columns as f32;
        let picture_h = (card * 9.0 / 16.0).round();
        let size = vec2(card, picture_h + TEXT_H);
        let rows = found.len().div_ceil(columns);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("market cards", category))
            .show_viewport(ui, |ui, view| {
                let height = rows as f32 * (size.y + GAP) + 6.0;
                let (all, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                for (n, listing) in found.iter().enumerate() {
                    let at = vec2(
                        (n % columns) as f32 * (size.x + GAP),
                        (n / columns) as f32 * (size.y + GAP),
                    );
                    // (Only what is to be seen: pictures are fetched when they are.)
                    if at.y + size.y < view.top() || at.y > view.bottom() {
                        continue;
                    }
                    let rect = Rect::from_min_size(all.min + at, size);
                    self.card_ui(ui, service, listing, rect, picture_h);
                }
            });
    }

    fn card_ui(
        &mut self,
        ui: &mut Ui,
        service: &Arc<Service>,
        listing: &Listing,
        rect: Rect,
        picture_h: f32,
    ) {
        let id = ui.id().with(("market card", &listing.id));
        let name = listing.name.get();
        let resp = ui.interact(rect, id, Sense::click());
        let resp = resp.labeled(egui::WidgetType::Button, name);
        let hovered = ui.rect_contains_pointer(rect);
        let p = ui.painter();
        p.rect_filled(
            rect,
            RADIUS,
            if hovered {
                color::ROW
            } else {
                color::TIMELINE_BG
            },
        );
        let edge = if hovered {
            color::UNDERLINE
        } else {
            color::FIELD_BORDER
        };
        let mut picture = rect;
        picture.set_height(picture_h);
        self.picture(
            ui,
            service,
            listing.cover.as_ref(),
            picture.shrink(1.0),
            RADIUS - 1.0,
        );
        ui.painter()
            .rect_stroke(rect, RADIUS, Stroke::new(1.0, edge), StrokeKind::Inside);
        let text = Rect::from_min_max(pos2(rect.left(), picture.bottom()), rect.max)
            .shrink2(vec2(11.0, 9.0));
        // The button first: the name has what it leaves.
        let offer = offer(service, &listing.id);
        let mut row = text;
        row.set_height(dialog::CONTROL_H);
        let mut buttons = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .id_salt(&listing.id)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let taken = offer_button(&mut buttons, offer, name);
        let left = row.right() - buttons.min_rect().width() - 8.0;
        let bold = theme::bold(ui.ctx(), 12.5).unwrap_or_else(theme::body);
        let p = ui.painter();
        let room = Rect::from_min_max(row.min, pos2(left, row.bottom()));
        widgets::clipped_text(
            p,
            room.left_center(),
            name,
            bold,
            color::TEXT_STRONG,
            room.width(),
        );
        let failed = service.state().failed.get(&listing.id).cloned();
        let (words, ink) = match &failed {
            Some(problem) => (problem.as_str(), color::TRAFFIC_CLOSE),
            None => (listing.summary.get(), color::TEXT),
        };
        let about = lines(p, words, text.width(), 2, ink);
        p.galley(pos2(text.left(), row.bottom() + 5.0), about, ink);
        let by = format!("{} · {}", listing.author.name, kind_title(listing));
        p.text(
            text.left_bottom() + vec2(0.0, 2.0),
            Align2::LEFT_BOTTOM,
            by,
            theme::small(),
            color::TEXT_DIM,
        );
        if taken {
            Self::take(service, offer, &listing.id);
        } else if resp.clicked() {
            self.open(&listing.id);
        }
    }
}

pub(crate) fn kind_title(listing: &Listing) -> &'static str {
    use bae_market::catalog::Kind;
    tr(match listing.kind {
        Kind::Effect => "Effect",
        Kind::Preset => "Animation Presets",
        Kind::Template => "Project Template",
        Kind::Script => "Script",
    })
}

/// `text` in at most `rows` lines, the last one ending in "…" if there is more.
pub(crate) fn lines(
    p: &egui::Painter,
    text: &str,
    width: f32,
    rows: usize,
    ink: Color32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), theme::body(), ink, width);
    job.wrap.max_rows = rows;
    p.layout_job(job)
}

/// A line in the middle of an empty page.
pub(crate) fn empty(ui: &Ui, text: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.painter().text(
        pos2(rect.center().x, rect.top() + rect.height() * 0.4),
        Align2::CENTER_CENTER,
        text,
        theme::body(),
        color::TEXT_DIM,
    );
}

/// The market does not answer, and there is one to show: a line says of when it is.
fn away_ui(ui: &mut Ui, service: &Arc<Service>, date: &str) {
    let text = tr("GitHub cannot be reached now. This is the list of {date}.");
    let text = egui::RichText::new(text.replace("{date}", date));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(text.font(theme::small()).color(color::TEXT_DIM));
        if widgets::link(ui, tr("Try Again")).clicked() {
            service.look();
        }
    });
    ui.add_space(8.0);
}

/// The market does not answer: why, how old what is shown is, and trying again.
fn offline_ui(ui: &mut Ui, service: &Arc<Service>, problem: &str, date: Option<&str>) {
    let mut text = problem.to_owned();
    if let Some(date) = date {
        let old = tr("This is the list of {date}.").replace("{date}", date);
        text = format!("{text} {old}");
    }
    if strip_with_button(ui, &text, false, tr("Try Again")) {
        service.look();
    }
}

/// `text` with a button to its right, above what the page shows; in several lines if it `wraps`.
/// Whether the button was clicked.
pub(crate) fn strip_with_button(ui: &mut Ui, text: &str, wraps: bool, button: &str) -> bool {
    let mut clicked = false;
    strip(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = dialog::pill(ui, button, false, true).clicked();
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let label = egui::Label::new(text);
                    ui.add(if wraps {
                        label.wrap()
                    } else {
                        label.truncate()
                    });
                });
            });
        });
    });
    clicked
}

/// Something above the cards, as wide as they are.
fn strip(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(color::FIELD)
        .corner_radius(4.0)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width() - 10.0);
            content(ui);
        });
    ui.add_space(10.0);
}

/// Somebody typed or pasted where a repository is: installing from it, and whose it is.
fn address_ui(ui: &mut Ui, service: &Arc<Service>, address: &Address) {
    let offer = offer_from(service, address);
    let failed = service
        .state()
        .failed
        .get(&address.repository.key())
        .cloned();
    let bold = theme::bold(ui.ctx(), 12.5).unwrap_or_else(theme::body);
    let title = tr("Install {repository} from GitHub");
    let title = title.replace("{repository}", &address.to_string());
    let (about, ink) = match failed {
        Some(problem) => (problem, color::TRAFFIC_CLOSE),
        None => {
            let text = tr("Published by {owner}. Nobody at BAE has looked at it.");
            let text = text.replace("{owner}", address.repository.owner());
            let text = format!("{text} {}", tr(bae_market::github::MAY_HANG));
            (text, color::TEXT_DIM)
        }
    };
    strip(ui, |ui| {
        // (Two lines high: the button is in the middle of both.)
        let size = vec2(ui.available_width(), 34.0);
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            if offer_button(ui, offer, &address.to_string()) {
                match offer {
                    Offer::Working(_) => service.stop(&address.repository.key()),
                    _ => service.install_from(address),
                }
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let title = egui::RichText::new(title).font(bold);
                ui.add(egui::Label::new(title.color(color::TEXT_STRONG)).truncate());
                ui.add(egui::Label::new(egui::RichText::new(about).color(ink)).wrap());
            });
        });
    });
}
