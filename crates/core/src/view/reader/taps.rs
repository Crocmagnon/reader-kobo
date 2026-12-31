use super::footnote_popup::{FootnotePopup, NoteStyle};
use super::layout_setting::LayoutSetting;
use super::{Reader, RECT_DIST_JITTER};
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::document::Location;
use crate::geom::Point;
use crate::geom::{CycleDir, DiagDir, Dir, Region};
use crate::reader_hub::qr::QrOverlay;
use crate::settings::{EastStripAction, SouthEastCornerAction, SouthStripAction, WestStripAction};
use crate::unit::scale_by_dpi;
use crate::view::common::locate;
use crate::view::top_bar::TopBar;
use crate::view::ViewId;
use crate::view::{Event, Hub, RenderQueue, View};
use regex::Regex;
use std::sync::atomic::Ordering as AtomicOrdering;

impl Reader {
    pub(super) fn on_tap(
        &mut self,
        center: Point,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        if self.focus.is_some() {
            return true;
        }

        if self.on_turn_label(center, &mut context.fonts) {
            self.book_turns.end_preview();
            self.progress_bar.book_turns = !self.progress_bar.book_turns;
            self.refresh_footer(rq);
            return true;
        }

        let mut nearest_link = None;
        let mut dmin = u32::MAX;
        let dmax = (scale_by_dpi(RECT_DIST_JITTER, CURRENT_DEVICE.dpi) as i32).pow(2) as u32;

        for chunk in &self.chunks {
            let (links, _) = self
                .doc
                .lock()
                .ok()
                .and_then(|mut doc| doc.links(Location::Exact(chunk.location)))
                .unwrap_or((Vec::new(), 0));
            for link in links {
                let rect = (link.rect * chunk.scale).to_rect() - chunk.frame.min + chunk.position;
                let d = center.rdist2(&rect);
                if d < dmax && d < dmin {
                    dmin = d;
                    nearest_link = Some(link.clone());
                }
            }
        }

        if let Some(link) = nearest_link.take() {
            let pdf_page = Regex::new(r"^#page=(\d+).*$").unwrap();
            let toc_page = Regex::new(r"^@(.+)$").unwrap();
            if let Some(caps) = toc_page.captures(&link.text) {
                let loc_opt = if caps[1].chars().all(|c| c.is_digit(10)) {
                    caps[1].parse::<usize>().map(Location::Exact).ok()
                } else {
                    Some(Location::Uri(caps[1].to_string()))
                };
                if let Some(location) = loc_opt {
                    self.quit(context);
                    hub.send(Event::Back).ok();
                    hub.send(Event::GoToLocation(location)).ok();
                }
            } else if let Some(caps) = pdf_page.captures(&link.text) {
                if let Ok(index) = caps[1].parse::<usize>() {
                    self.go_to_page(index.saturating_sub(1), true, hub, rq, context);
                }
            } else {
                let note = self
                    .doc
                    .lock()
                    .unwrap()
                    .note_html(self.current_page, &link.text);
                if let Some(note) = note {
                    let defaults = &context.settings.reader;
                    let font_family = defaults.font_family.clone();
                    let style = NoteStyle {
                        font_size: self.font_size,
                        font_family: &font_family,
                        font_weight: defaults.font_weight,
                        margin_width: defaults.margin_width,
                    };
                    if let Some(popup) = FootnotePopup::new(self.rect, &note, &style, rq, context) {
                        eprintln!(
                            "Note ouverte : {} ({} octets de HTML, image {:?}, {} pages).",
                            link.text,
                            note.html.len(),
                            note.image,
                            popup.pages()
                        );
                        self.children.push(Box::new(popup) as Box<dyn View>);
                        return true;
                    }
                    eprintln!(
                        "Note {} : aucun texte à afficher, saut vers la cible.",
                        link.text
                    );
                }
                let loc = Location::LocalUri(self.current_page, link.text.clone());
                self.show_loading_for(loc.clone(), rq, context);
                let mut doc = self.doc.lock().unwrap();
                if let Some(location) = doc.resolve_location(loc) {
                    hub.send(Event::GoTo(location)).ok();
                } else {
                    if context.reader_hub.is_some()
                        && (link.text.starts_with("https:") || link.text.starts_with("http:"))
                    {
                        let qr = QrOverlay::new(self.rect, link.text.clone(), rq);
                        self.children.push(Box::new(qr) as Box<dyn View>);
                    } else {
                        eprintln!("Can't resolve URI: {}.", link.text);
                    }
                }
            }
            return true;
        }

        match Region::from_point(
            center,
            self.rect,
            context.settings.reader.strip_width,
            context.settings.reader.corner_width,
        ) {
            Region::Corner(diag_dir) => match diag_dir {
                DiagDir::NorthWest => self.go_to_last_page(hub, rq, context),
                DiagDir::NorthEast => {
                    if self.search.is_some() {
                        let running = self
                            .search
                            .as_ref()
                            .is_some_and(|s| s.running.load(AtomicOrdering::Relaxed));
                        hub.send(if running {
                            Event::StopListSearch
                        } else {
                            Event::CloseListSearch
                        })
                        .ok();
                    } else if self.ephemeral {
                        self.quit(context);
                        hub.send(Event::Back).ok();
                    } else {
                        self.toggle_bookmark(rq);
                    }
                }
                DiagDir::SouthEast => {
                    if self.search.is_none() {
                        match context.settings.reader.south_east_corner {
                            SouthEastCornerAction::GoToPage => {
                                hub.send(Event::Toggle(ViewId::GoToPage)).ok();
                            }
                            SouthEastCornerAction::NextPage => {
                                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                            }
                        }
                    } else {
                        self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                    }
                }
                DiagDir::SouthWest => {
                    if self.search.is_none() {
                        if self.ephemeral {
                            self.quit(context);
                            hub.send(Event::Back).ok();
                        } else {
                            hub.send(Event::ToggleFrontlight).ok();
                        }
                    } else {
                        self.go_to_neighbor(CycleDir::Previous, hub, rq, context);
                    }
                }
            },
            Region::Strip(dir) => match dir {
                Dir::West => {
                    if self.search.is_none() {
                        match context.settings.reader.west_strip {
                            WestStripAction::PreviousPage => {
                                self.go_to_neighbor(CycleDir::Previous, hub, rq, context);
                            }
                            WestStripAction::NextPage => {
                                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                            }
                            WestStripAction::None => (),
                        }
                    } else {
                        self.go_to_results_neighbor(CycleDir::Previous, hub, rq, context);
                    }
                }
                Dir::East => {
                    if self.search.is_none() {
                        match context.settings.reader.east_strip {
                            EastStripAction::PreviousPage => {
                                self.go_to_neighbor(CycleDir::Previous, hub, rq, context);
                            }
                            EastStripAction::NextPage => {
                                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                            }
                            EastStripAction::None => (),
                        }
                    } else {
                        self.go_to_results_neighbor(CycleDir::Next, hub, rq, context);
                    }
                }
                Dir::South => {
                    if self.synthetic
                        && center.y
                            > self.rect.max.y - scale_by_dpi(70.0, CURRENT_DEVICE.dpi) as i32
                    {
                        self.progress_bar.enabled = !self.progress_bar.enabled;
                        if let Some(ref mut r) = self.info.reader {
                            r.show_progress_bar = Some(self.progress_bar.enabled);
                        }
                        let margin_width = context.settings.reader.margin_width;
                        self.apply_layout(
                            LayoutSetting::MarginWidth(margin_width),
                            hub,
                            rq,
                            context,
                        );
                    } else {
                        match context.settings.reader.south_strip {
                            SouthStripAction::ToggleBars => {
                                self.toggle_bars(None, hub, rq, context);
                            }
                            SouthStripAction::NextPage => {
                                self.go_to_neighbor(CycleDir::Next, hub, rq, context);
                            }
                        }
                    }
                }
                Dir::North => {
                    if let Some(_) = locate::<TopBar>(self) {
                        self.toggle_bars(None, hub, rq, context);
                    } else {
                        self.toggle_title_menu(rect![center, center], Some(true), rq, context);
                    }
                }
            },
            Region::Center => self.toggle_bars(None, hub, rq, context),
        }

        true
    }
}
