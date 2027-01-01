mod bottom_bar;
mod waiting;

use self::bottom_bar::BottomBar;
use self::waiting::Waiting;
use crate::color::BLACK;
use crate::context::Context;
use crate::device::CURRENT_DEVICE;
use crate::dictionary::Dictionary as Source;
use crate::document::html::HtmlDocument;
use crate::document::{Document, Location};
use crate::font::Fonts;
use crate::framebuffer::{Framebuffer, Pixmap, UpdateMode};
use crate::geom::{halves, CycleDir, Dir, Point, Rectangle};
use crate::gesture::GestureEvent;
use crate::helpers::trim_non_alphanumeric;
use crate::input::{ButtonCode, ButtonStatus, DeviceEvent};
use crate::unit::scale_by_dpi;
use crate::view::common::{locate, locate_by_id};
use crate::view::common::{
    toggle_battery_menu, toggle_clock_menu, toggle_main_menu, toggle_wifi_menu,
};
use crate::view::filler::Filler;
use crate::view::image::Image;
use crate::view::keyboard::Keyboard;
use crate::view::menu::{Menu, MenuKind};
use crate::view::named_input::NamedInput;
use crate::view::search_bar::SearchBar;
use crate::view::top_bar::TopBar;
use crate::view::{Bus, Event, Hub, RenderData, RenderQueue, View};
use crate::view::{EntryId, EntryKind, Id, ViewId, ID_FEEDER};
use crate::view::{BIG_BAR_HEIGHT, SMALL_BAR_HEIGHT, THICKNESS_MEDIUM};
use regex::Regex;
use std::borrow::Cow;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::LazyLock;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::Duration;

const VIEWER_STYLESHEET: &str = "css/dictionary.css";
const USER_STYLESHEET: &str = "css/dictionary-user.css";
// A search done within this delay is drawn at once, without a flash of the waiting screen.
const PATIENCE: Duration = Duration::from_millis(300);
const ANIMATION_STEP: Duration = Duration::from_millis(600);

// A search taking place in its own thread. Dropping it gives up on it.
struct Search {
    content: Receiver<String>,
    wanted: Arc<()>,
    // The definitions the waiting screen stands for.
    previous: Option<Box<dyn View>>,
}

pub struct Dictionary {
    id: Id,
    rect: Rectangle,
    children: Vec<Box<dyn View>>,
    doc: HtmlDocument,
    location: usize,
    fuzzy: bool,
    query: String,
    language: String,
    target: Option<String>,
    focus: Option<ViewId>,
    is_stand_alone: bool,
    search: Option<Search>,
    has_content: bool,
}

// A book's language comes from its metadata as written by its publisher: `fr-FR`, `en-us`, but
// also ISO 639-2 codes (`fra`, `eng`) or names (`French`). Dictionaries are tied to languages
// with IETF tags (`fr`, `en-US`).
fn primary_language(tag: &str) -> String {
    let primary = tag
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    match primary.as_str() {
        "fra" | "fre" | "french" | "français" | "francais" => "fr".to_string(),
        "eng" | "english" | "anglais" => "en".to_string(),
        _ => primary,
    }
}

fn language_matches(language: &str, languages: &[String]) -> bool {
    let language = primary_language(language);
    !language.is_empty() && languages.iter().any(|l| primary_language(l) == language)
}

// HtmlDocument parses XML: an unclosed <br> would swallow what follows it.
fn close_void_elements(html: &str) -> Cow<'_, str> {
    static VOID_ELEMENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)<((?:br|hr)(?:\s[^>]*[^>\s/])?)\s*(/?)>").expect("a valid pattern")
    });
    VOID_ELEMENT.replace_all(html, |caps: &regex::Captures| {
        if caps[2].is_empty() {
            format!("<{}/>", &caps[1])
        } else {
            caps[0].to_string()
        }
    })
}

// regex does not support back reference so this will have to do
static DETECT_HTML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<[a-zA-Z]+(\s+[^>]+)?>[^<]+</[a-zA-Z]+>").expect("a valid pattern")
});

struct Request {
    query: String,
    language: String,
    target: Option<String>,
    dictionaries: Vec<(String, Arc<Mutex<Source>>)>,
    none_present: bool,
}

impl Request {
    fn new(query: &str, language: &str, target: Option<&String>, context: &Context) -> Request {
        let languages = &context.settings.dictionary.languages;
        let dictionaries = context
            .dictionaries
            .iter()
            .filter(|(name, _)| match target {
                Some(target) => target == *name,
                None => {
                    language.is_empty()
                        || !languages.contains_key(*name)
                        || language_matches(language, &languages[*name])
                }
            })
            .map(|(name, dict)| (name.clone(), Arc::clone(dict)))
            .collect();
        Request {
            query: query.to_string(),
            language: language.to_string(),
            target: target.cloned(),
            dictionaries,
            none_present: context.dictionaries.is_empty(),
        }
    }
}

fn query_to_content(request: &Request, fuzzy: bool, wanted: &Weak<()>) -> String {
    let Request {
        query,
        language,
        target,
        dictionaries,
        none_present,
    } = request;
    let mut content = String::new();

    for (name, dict) in dictionaries {
        if wanted.strong_count() == 0 {
            return content;
        }

        let mut dict = dict.lock().unwrap_or_else(PoisonError::into_inner);
        // Given up on while another search was reading this dictionary.
        if wanted.strong_count() == 0 {
            return content;
        }

        if let Some(results) = dict
            .lookup(query, fuzzy)
            .map_err(|e| eprintln!("Can't search dictionary: {:#}.", e))
            .ok()
            .filter(|r| !r.is_empty())
        {
            if target.is_none() {
                content.push_str(&format!(
                    "<h1 class=\"dictname\">{}</h1>\n",
                    name.replace('<', "&lt;").replace('>', "&gt;")
                ));
            }
            for [head, body] in results {
                if !body.trim_start().starts_with("<h2") {
                    content.push_str(&format!(
                        "<h2 class=\"headword\">{}</h2>\n",
                        head.replace('<', "&lt;").replace('>', "&gt;")
                    ));
                }
                if DETECT_HTML.is_match(&body) {
                    content.push_str(&close_void_elements(&body));
                } else {
                    content.push_str(&format!(
                        "<pre>{}</pre>",
                        body.replace('<', "&lt;").replace('>', "&gt;")
                    ));
                }
            }
        }
    }

    if dictionaries.is_empty() && !fuzzy && !none_present {
        eprintln!("Dictionary: none tied to the language {:?}.", language);
    }

    if content.is_empty() {
        if *none_present {
            content.push_str("<p class=\"info\">Aucun dictionnaire.</p>");
        } else {
            // if non fuzzy lookup fails let's give fuzzy a shot
            if !fuzzy && !query.contains(" ") {
                content = query_to_content(request, true, wanted);
            } else {
                content.push_str("<p class=\"info\">Aucune définition trouvée.</p>");
            }
        }
    }

    content
}

impl Dictionary {
    pub fn new(
        rect: Rectangle,
        query: &str,
        language: &str,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> Dictionary {
        let id = ID_FEEDER.next();
        let mut children = Vec::new();
        let dpi = CURRENT_DEVICE.dpi;
        let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);

        let top_bar = TopBar::new(
            rect![
                rect.min.x,
                rect.min.y,
                rect.max.x,
                rect.min.y + small_height - small_thickness
            ],
            Event::Back,
            "Dictionnaire".to_string(),
            context,
        );
        children.push(Box::new(top_bar) as Box<dyn View>);

        let separator = Filler::new(
            rect![
                rect.min.x,
                rect.min.y + small_height - small_thickness,
                rect.max.x,
                rect.min.y + small_height + big_thickness
            ],
            BLACK,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let search_bar = SearchBar::new(
            rect![
                rect.min.x,
                rect.min.y + small_height + big_thickness,
                rect.max.x,
                rect.min.y + 2 * small_height - small_thickness
            ],
            ViewId::DictionarySearchInput,
            "",
            query,
            true,
            context,
        );
        children.push(Box::new(search_bar) as Box<dyn View>);

        let separator = Filler::new(
            rect![
                rect.min.x,
                rect.min.y + 2 * small_height - small_thickness,
                rect.max.x,
                rect.min.y + 2 * small_height + big_thickness
            ],
            BLACK,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let langs = &context.settings.dictionary.languages;
        let matches = context
            .dictionaries
            .keys()
            .filter(|&k| langs.contains_key(k) && language_matches(language, &langs[k]))
            .collect::<Vec<&String>>();
        let target = if matches.len() == 1 {
            Some(matches[0].clone())
        } else {
            if context.dictionaries.len() == 1 {
                context.dictionaries.keys().next().cloned()
            } else {
                None
            }
        };

        let image_rect = rect![
            rect.min.x,
            rect.min.y + 2 * small_height + big_thickness,
            rect.max.x,
            rect.max.y - small_height - small_thickness
        ];

        let image = Image::new(image_rect, Pixmap::new(1, 1, 1));
        children.push(Box::new(image) as Box<dyn View>);

        let mut doc = HtmlDocument::new_from_memory("");
        doc.layout(
            image_rect.width(),
            image_rect.height(),
            context.settings.dictionary.font_size,
            dpi,
        );
        doc.set_margin_width(context.settings.dictionary.margin_width, false);
        doc.set_viewer_stylesheet(VIEWER_STYLESHEET);
        doc.set_user_stylesheet(USER_STYLESHEET);

        let separator = Filler::new(
            rect![
                rect.min.x,
                rect.max.y - small_height - small_thickness,
                rect.max.x,
                rect.max.y - small_height + big_thickness
            ],
            BLACK,
        );
        children.push(Box::new(separator) as Box<dyn View>);

        let bottom_bar = BottomBar::new(
            rect![
                rect.min.x,
                rect.max.y - small_height + big_thickness,
                rect.max.x,
                rect.max.y
            ],
            target.as_deref().unwrap_or("Tous"),
            false,
            false,
        );
        children.push(Box::new(bottom_bar) as Box<dyn View>);

        rq.add(RenderData::new(id, rect, UpdateMode::Gui));

        let is_stand_alone = query.is_empty();

        if is_stand_alone {
            hub.send(Event::Focus(Some(ViewId::DictionarySearchInput)))
                .ok();
        } else {
            hub.send(Event::Define(query.to_string())).ok();
        }

        Dictionary {
            id,
            rect,
            children,
            doc,
            location: 0,
            fuzzy: false,
            query: query.to_string(),
            language: language.to_string(),
            target,
            focus: None,
            is_stand_alone,
            search: None,
            has_content: false,
        }
    }

    pub fn toggle_title_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::TitleMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }
            let entries = vec![EntryKind::Command(
                "Recharger les dictionnaires".to_string(),
                EntryId::ReloadDictionaries,
            )];
            let title_menu = Menu::new(
                rect,
                ViewId::TitleMenu,
                MenuKind::DropDown,
                entries,
                context,
            );
            rq.add(RenderData::new(
                title_menu.id(),
                *title_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(title_menu) as Box<dyn View>);
        }
    }

    fn toggle_search_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::SearchMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }
            let entries = vec![EntryKind::CheckBox(
                "Recherche approchée".to_string(),
                EntryId::ToggleFuzzy,
                self.fuzzy,
            )];
            let search_menu = Menu::new(
                rect,
                ViewId::SearchMenu,
                MenuKind::Contextual,
                entries,
                context,
            );
            rq.add(RenderData::new(
                search_menu.id(),
                *search_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children.push(Box::new(search_menu) as Box<dyn View>);
        }
    }

    fn toggle_search_target_menu(
        &mut self,
        rect: Rectangle,
        enable: Option<bool>,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::SearchTargetMenu) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);
        } else {
            if let Some(false) = enable {
                return;
            }
            let mut entries = context
                .dictionaries
                .keys()
                .map(|k| {
                    EntryKind::RadioButton(
                        k.to_string(),
                        EntryId::SetSearchTarget(Some(k.to_string())),
                        self.target == Some(k.to_string()),
                    )
                })
                .collect::<Vec<EntryKind>>();
            if !entries.is_empty() {
                entries.push(EntryKind::Separator);
            }
            entries.push(EntryKind::RadioButton(
                "Tous".to_string(),
                EntryId::SetSearchTarget(None),
                self.target.is_none(),
            ));
            let search_target_menu = Menu::new(
                rect,
                ViewId::SearchTargetMenu,
                MenuKind::DropDown,
                entries,
                context,
            );
            rq.add(RenderData::new(
                search_target_menu.id(),
                *search_target_menu.rect(),
                UpdateMode::Gui,
            ));
            self.children
                .push(Box::new(search_target_menu) as Box<dyn View>);
        }
    }

    fn toggle_keyboard(
        &mut self,
        enable: bool,
        id: Option<ViewId>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate::<Keyboard>(self) {
            if enable {
                return;
            }

            let mut rect = *self.child(index).rect();
            rect.absorb(self.child(index - 1).rect());
            self.children.drain(index - 1..=index);

            context.kb_rect = Rectangle::default();
            rq.add(RenderData::expose(rect, UpdateMode::Gui));
            hub.send(Event::Focus(None)).ok();
        } else {
            if !enable {
                return;
            }

            let dpi = CURRENT_DEVICE.dpi;
            let (small_height, big_height) = (
                scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
                scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
            );
            let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
            let (small_thickness, big_thickness) = halves(thickness);

            let mut kb_rect = rect![
                self.rect.min.x,
                self.rect.max.y - (small_height + 3 * big_height) as i32 + big_thickness,
                self.rect.max.x,
                self.rect.max.y - small_height - small_thickness
            ];

            let number = id == Some(ViewId::GoToPageInput);
            let index =
                locate::<BottomBar>(self).expect("the dictionary always has its bottom bar") + 1;

            let keyboard = Keyboard::new(&mut kb_rect, number, context);
            self.children
                .insert(index, Box::new(keyboard) as Box<dyn View>);

            let separator = Filler::new(
                rect![
                    self.rect.min.x,
                    kb_rect.min.y - thickness,
                    self.rect.max.x,
                    kb_rect.min.y
                ],
                BLACK,
            );
            self.children
                .insert(index, Box::new(separator) as Box<dyn View>);

            for i in index..=index + 1 {
                rq.add(RenderData::new(
                    self.child(i).id(),
                    *self.child(i).rect(),
                    UpdateMode::Gui,
                ));
            }
        }
    }

    fn toggle_edit_languages(
        &mut self,
        enable: Option<bool>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(index) = locate_by_id(self, ViewId::EditLanguages) {
            if let Some(true) = enable {
                return;
            }

            rq.add(RenderData::expose(
                *self.child(index).rect(),
                UpdateMode::Gui,
            ));
            self.children.remove(index);

            if self
                .focus
                .map(|focus_id| focus_id == ViewId::EditLanguagesInput)
                .unwrap_or(false)
            {
                self.toggle_keyboard(false, None, hub, rq, context);
            }
        } else {
            if let Some(false) = enable {
                return;
            }

            let mut edit_languages = NamedInput::new(
                "Langues".to_string(),
                ViewId::EditLanguages,
                ViewId::EditLanguagesInput,
                16,
                context,
            );
            if let Some(langs) = self
                .target
                .as_ref()
                .and_then(|name| context.settings.dictionary.languages.get(name))
                .filter(|langs| !langs.is_empty())
            {
                edit_languages.set_text(&langs.join(", "), &mut RenderQueue::new(), context);
            }

            rq.add(RenderData::new(
                edit_languages.id(),
                *edit_languages.rect(),
                UpdateMode::Gui,
            ));
            hub.send(Event::Focus(Some(ViewId::EditLanguagesInput)))
                .ok();

            self.children
                .push(Box::new(edit_languages) as Box<dyn View>);
        }
    }

    fn reseed(&mut self, rq: &mut RenderQueue, context: &mut Context) {
        if let Some(top_bar) = self.child_mut(0).downcast_mut::<TopBar>() {
            top_bar.reseed(rq, context);
        }

        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Gui));
    }

    fn go_to_neighbor(&mut self, dir: CycleDir, hub: &Hub, rq: &mut RenderQueue) {
        if self.search.is_some() {
            return;
        }

        let location = match dir {
            CycleDir::Previous => Location::Previous(self.location),
            CycleDir::Next => Location::Next(self.location),
        };
        if let Some(loc) = self.doc.resolve_location(location) {
            self.go_to_location(Location::Exact(loc), rq);
        } else {
            if self.is_stand_alone {
                match dir {
                    CycleDir::Previous => self.go_to_location(Location::Exact(usize::MAX), rq),
                    CycleDir::Next => self.go_to_location(Location::Exact(0), rq),
                }
            } else {
                hub.send(Event::Back).ok();
            }
        }
    }

    fn go_to_location(&mut self, location: Location, rq: &mut RenderQueue) {
        if let Some(image) = self.children[4].downcast_mut::<Image>() {
            if let Some((pixmap, loc)) =
                self.doc
                    .pixmap(location, 1.0, CURRENT_DEVICE.color_samples())
            {
                image.update(pixmap, rq);
                self.location = loc;
            }
        }
        if let Some(bottom_bar) = self.children[6].downcast_mut::<BottomBar>() {
            bottom_bar.update_icons(
                self.doc
                    .resolve_location(Location::Previous(self.location))
                    .is_some(),
                self.doc
                    .resolve_location(Location::Next(self.location))
                    .is_some(),
                rq,
            );
        }
    }

    fn define(
        &mut self,
        text: Option<&str>,
        hub: &Hub,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) {
        if let Some(query) = text {
            self.query = query.to_string();
            if let Some(search_bar) = self.children[2].downcast_mut::<SearchBar>() {
                search_bar.set_text(query, rq, context);
            }
        }

        let previous = self.search.take().and_then(|search| search.previous);
        let request = Request::new(&self.query, &self.language, self.target.as_ref(), context);
        let fuzzy = self.fuzzy;
        let wanted = Arc::new(());
        let still_wanted = Arc::downgrade(&wanted);
        let (sender, content) = mpsc::channel();
        let hub2 = hub.clone();
        thread::spawn(move || {
            let content = query_to_content(&request, fuzzy, &still_wanted);
            if sender.send(content).is_ok() {
                hub2.send(Event::DictionaryTick).ok();
            }
        });
        let search = Search {
            content,
            wanted,
            previous,
        };

        match search.content.recv_timeout(PATIENCE) {
            Ok(content) => {
                self.restore(search.previous, rq);
                self.show(&content, rq);
            }
            Err(RecvTimeoutError::Disconnected) => self.restore(search.previous, rq),
            Err(RecvTimeoutError::Timeout) => self.wait(search, hub, rq),
        }
    }

    fn wait(&mut self, mut search: Search, hub: &Hub, rq: &mut RenderQueue) {
        if search.previous.is_none() {
            let waiting = Waiting::new(*self.children[4].rect());
            rq.add(RenderData::new(
                waiting.id(),
                *waiting.rect(),
                UpdateMode::Gui,
            ));
            search.previous = Some(std::mem::replace(&mut self.children[4], Box::new(waiting)));
        }

        let wanted = Arc::downgrade(&search.wanted);
        let hub = hub.clone();
        thread::spawn(move || loop {
            thread::sleep(ANIMATION_STEP);
            if wanted.strong_count() == 0 || hub.send(Event::DictionaryTick).is_err() {
                break;
            }
        });
        self.search = Some(search);
    }

    // Puts the definitions back where the waiting screen is.
    fn restore(&mut self, previous: Option<Box<dyn View>>, rq: &mut RenderQueue) {
        if let Some(mut previous) = previous {
            *previous.rect_mut() = *self.children[4].rect();
            rq.add(RenderData::new(
                previous.id(),
                *previous.rect(),
                UpdateMode::Gui,
            ));
            self.children[4] = previous;
            // The screen may have turned since they were drawn.
            self.go_to_location(Location::Exact(self.location), rq);
        }
    }

    fn tick(&mut self, rq: &mut RenderQueue) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        match search.content.try_recv() {
            Err(TryRecvError::Empty) => {
                if let Some(waiting) = self.children[4].downcast_mut::<Waiting>() {
                    waiting.turn(rq);
                }
            }
            result => {
                let previous = self.search.take().and_then(|search| search.previous);
                self.restore(previous, rq);
                if let Ok(content) = result {
                    self.show(&content, rq);
                }
            }
        }
    }

    // Gives the hand back: to the definitions shown before, or else to the book.
    fn cancel(&mut self, hub: &Hub, rq: &mut RenderQueue) {
        let Some(search) = self.search.take() else {
            return;
        };
        self.restore(search.previous, rq);
        if !self.has_content && !self.is_stand_alone {
            hub.send(Event::Back).ok();
        }
    }

    fn show(&mut self, content: &str, rq: &mut RenderQueue) {
        self.has_content = true;
        self.doc.update(content);
        if let Some(image) = self.children[4].downcast_mut::<Image>() {
            if let Some((pixmap, loc)) =
                self.doc
                    .pixmap(Location::Exact(0), 1.0, CURRENT_DEVICE.color_samples())
            {
                image.update(pixmap, rq);
                self.location = loc;
            }
        }
        if let Some(bottom_bar) = self.children[6].downcast_mut::<BottomBar>() {
            bottom_bar.update_icons(
                false,
                self.doc
                    .resolve_location(Location::Next(self.location))
                    .is_some(),
                rq,
            );
        }
    }

    fn underlying_word(&mut self, pt: Point) -> Option<String> {
        if self.search.is_some() {
            return None;
        }

        let dpi = CURRENT_DEVICE.dpi;
        let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (_, big_thickness) = halves(thickness);
        let offset = pt!(
            self.rect.min.x,
            self.rect.min.y + 2 * small_height + big_thickness
        );

        if let Some((words, _)) = self.doc.words(Location::Exact(self.location)) {
            for word in words {
                let rect = word.rect.to_rect() + offset;
                if rect.includes(pt) {
                    return Some(word.text);
                }
            }
        }

        None
    }

    fn follow_link(&mut self, pt: Point, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let dpi = CURRENT_DEVICE.dpi;
        let small_height = scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32;
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (_, big_thickness) = halves(thickness);
        let offset = pt!(
            self.rect.min.x,
            self.rect.min.y + 2 * small_height + big_thickness
        );

        if let Some((links, _)) = self.doc.links(Location::Exact(self.location)) {
            for link in links {
                let rect = link.rect.to_rect() + offset;
                if rect.includes(pt) && link.text.starts_with('?') {
                    self.define(Some(&link.text[1..]), hub, rq, context);
                    return;
                }
            }
        }

        let half_width = self.rect.width() as i32 / 2;
        if pt.x - offset.x < half_width {
            self.go_to_neighbor(CycleDir::Previous, hub, rq);
        } else {
            self.go_to_neighbor(CycleDir::Next, hub, rq);
        }
    }
}

impl View for Dictionary {
    fn handle_event(
        &mut self,
        evt: &Event,
        hub: &Hub,
        _bus: &mut Bus,
        rq: &mut RenderQueue,
        context: &mut Context,
    ) -> bool {
        match *evt {
            Event::DictionaryTick => {
                self.tick(rq);
                true
            }
            Event::Cancel => {
                self.cancel(hub, rq);
                true
            }
            Event::Define(ref query) => {
                self.define(Some(query), hub, rq, context);
                true
            }
            Event::Submit(ViewId::DictionarySearchInput, ref text) => {
                if !text.is_empty() {
                    self.toggle_keyboard(false, None, hub, rq, context);
                    self.define(Some(text), hub, rq, context);
                }
                true
            }
            Event::Page(dir) => {
                self.go_to_neighbor(dir, hub, rq);
                true
            }
            Event::Gesture(GestureEvent::Swipe { dir, start, .. }) if self.rect.includes(start) => {
                match dir {
                    Dir::West => self.go_to_neighbor(CycleDir::Next, hub, rq),
                    Dir::East => self.go_to_neighbor(CycleDir::Previous, hub, rq),
                    _ => (),
                }
                true
            }
            Event::Device(DeviceEvent::Button {
                code,
                status: ButtonStatus::Released,
                ..
            }) => {
                match code {
                    ButtonCode::Backward => self.go_to_neighbor(CycleDir::Previous, hub, rq),
                    ButtonCode::Forward => self.go_to_neighbor(CycleDir::Next, hub, rq),
                    _ => (),
                }
                true
            }
            Event::Gesture(GestureEvent::Tap(center)) if self.rect.includes(center) => {
                self.follow_link(center, hub, rq, context);
                true
            }
            Event::Gesture(GestureEvent::HoldFingerLong(pt, _)) => {
                if let Some(text) = self.underlying_word(pt) {
                    let query = trim_non_alphanumeric(&text);
                    self.define(Some(&query), hub, rq, context);
                }
                true
            }
            Event::Select(EntryId::SetSearchTarget(ref target)) => {
                if *target != self.target {
                    self.target = target.clone();
                    let name = self.target.as_deref().unwrap_or("Tous");
                    if let Some(bottom_bar) = self.children[6].downcast_mut::<BottomBar>() {
                        bottom_bar.update_name(name, rq);
                    }
                    if !self.query.is_empty() {
                        self.define(None, hub, rq, context);
                    }
                }
                true
            }
            Event::Select(EntryId::ToggleFuzzy) => {
                self.fuzzy = !self.fuzzy;
                if !self.query.is_empty() {
                    self.define(None, hub, rq, context);
                }
                true
            }
            Event::Select(EntryId::ReloadDictionaries) => {
                context.dictionaries.clear();
                context.load_dictionaries();
                if let Some(name) = self.target.as_ref() {
                    if !context.dictionaries.contains_key(name) {
                        self.target = None;
                        if let Some(bottom_bar) = self.child_mut(6).downcast_mut::<BottomBar>() {
                            bottom_bar.update_name("Tous", rq);
                        }
                    }
                }
                true
            }
            Event::EditLanguages => {
                if self.target.is_some() {
                    self.toggle_edit_languages(None, hub, rq, context);
                }
                true
            }
            Event::Submit(ViewId::EditLanguagesInput, ref text) => {
                if let Some(name) = self.target.as_ref() {
                    let re = Regex::new(r"\s*,\s*").expect("a valid pattern");
                    context
                        .settings
                        .dictionary
                        .languages
                        .insert(name.clone(), re.split(text).map(String::from).collect());
                    if self.target.is_none() && !self.query.is_empty() {
                        self.define(None, hub, rq, context);
                    }
                }
                true
            }
            Event::Close(ViewId::EditLanguages) => {
                self.toggle_keyboard(false, None, hub, rq, context);
                false
            }
            Event::Close(ViewId::SearchBar) => {
                hub.send(Event::Back).ok();
                true
            }
            Event::Focus(v) => {
                self.focus = v;
                if v.is_some() {
                    self.toggle_keyboard(true, v, hub, rq, context);
                }
                true
            }
            Event::ToggleNear(ViewId::TitleMenu, rect) => {
                self.toggle_title_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::SearchMenu, rect) => {
                self.toggle_search_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::SearchTargetMenu, rect) => {
                self.toggle_search_target_menu(rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::MainMenu, rect) => {
                toggle_main_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::BatteryMenu, rect) => {
                toggle_battery_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::WifiMenu, rect) => {
                toggle_wifi_menu(self, rect, None, rq, context);
                true
            }
            Event::ToggleNear(ViewId::ClockMenu, rect) => {
                toggle_clock_menu(self, rect, None, rq, context);
                true
            }
            Event::Reseed => {
                self.reseed(rq, context);
                true
            }
            Event::Gesture(GestureEvent::Cross(_)) => {
                hub.send(Event::Back).ok();
                true
            }
            _ => false,
        }
    }

    fn render(&self, _fb: &mut dyn Framebuffer, _rect: Rectangle, _fonts: &mut Fonts) {}

    fn resize(&mut self, rect: Rectangle, hub: &Hub, rq: &mut RenderQueue, context: &mut Context) {
        let dpi = CURRENT_DEVICE.dpi;
        let (small_height, big_height) = (
            scale_by_dpi(SMALL_BAR_HEIGHT, dpi) as i32,
            scale_by_dpi(BIG_BAR_HEIGHT, dpi) as i32,
        );
        let thickness = scale_by_dpi(THICKNESS_MEDIUM, dpi) as i32;
        let (small_thickness, big_thickness) = halves(thickness);

        self.children[0].resize(
            rect![
                rect.min.x,
                rect.min.y,
                rect.max.x,
                rect.min.y + small_height - small_thickness
            ],
            hub,
            rq,
            context,
        );

        self.children[1].resize(
            rect![
                rect.min.x,
                rect.min.y + small_height - small_thickness,
                rect.max.x,
                rect.min.y + small_height + big_thickness
            ],
            hub,
            rq,
            context,
        );

        self.children[2].resize(
            rect![
                rect.min.x,
                rect.min.y + small_height + big_thickness,
                rect.max.x,
                rect.min.y + 2 * small_height - small_thickness
            ],
            hub,
            rq,
            context,
        );

        self.children[3].resize(
            rect![
                rect.min.x,
                rect.min.y + 2 * small_height - small_thickness,
                rect.max.x,
                rect.min.y + 2 * small_height + big_thickness
            ],
            hub,
            rq,
            context,
        );

        let image_rect = rect![
            rect.min.x,
            rect.min.y + 2 * small_height + big_thickness,
            rect.max.x,
            rect.max.y - small_height - small_thickness
        ];
        self.doc.layout(
            image_rect.width(),
            image_rect.height(),
            context.settings.dictionary.font_size,
            dpi,
        );
        if let Some(image) = self.children[4].downcast_mut::<Image>() {
            if let Some((pixmap, loc)) = self.doc.pixmap(
                Location::Exact(self.location),
                1.0,
                CURRENT_DEVICE.color_samples(),
            ) {
                image.update(pixmap, &mut RenderQueue::new());
                self.location = loc;
            }
        }
        self.children[4].resize(image_rect, hub, rq, context);

        self.children[5].resize(
            rect![
                rect.min.x,
                rect.max.y - small_height - small_thickness,
                rect.max.x,
                rect.max.y - small_height + big_thickness
            ],
            hub,
            rq,
            context,
        );

        self.children[6].resize(
            rect![
                rect.min.x,
                rect.max.y - small_height + big_thickness,
                rect.max.x,
                rect.max.y
            ],
            hub,
            rq,
            context,
        );
        if let Some(bottom_bar) = self.children[6].downcast_mut::<BottomBar>() {
            bottom_bar.update_icons(
                self.doc
                    .resolve_location(Location::Previous(self.location))
                    .is_some(),
                self.doc
                    .resolve_location(Location::Next(self.location))
                    .is_some(),
                &mut RenderQueue::new(),
            );
        }
        let mut index = 7;
        if self.len() >= 9 {
            if self.children[8].is::<Keyboard>() {
                let kb_rect = rect![
                    rect.min.x,
                    rect.max.y - (small_height + 3 * big_height) as i32 + big_thickness,
                    rect.max.x,
                    rect.max.y - small_height - small_thickness
                ];
                self.children[8].resize(kb_rect, hub, rq, context);
                let kb_rect = *self.children[8].rect();
                self.children[7].resize(
                    rect![
                        rect.min.x,
                        kb_rect.min.y - thickness,
                        rect.max.x,
                        kb_rect.min.y
                    ],
                    hub,
                    rq,
                    context,
                );
                index = 9;
            }
        }

        for i in index..self.children.len() {
            self.children[i].resize(rect, hub, rq, context);
        }

        self.rect = rect;
        rq.add(RenderData::new(self.id, self.rect, UpdateMode::Full));
    }

    fn rect(&self) -> &Rectangle {
        &self.rect
    }

    fn rect_mut(&mut self) -> &mut Rectangle {
        &mut self.rect
    }

    fn children(&self) -> &Vec<Box<dyn View>> {
        &self.children
    }

    fn children_mut(&mut self) -> &mut Vec<Box<dyn View>> {
        &mut self.children
    }

    fn id(&self) -> Id {
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::waiting::Waiting;
    use super::{
        close_void_elements, language_matches, query_to_content, Dictionary, Request, Source,
    };
    use crate::context::Context;
    use crate::dictionary::load_dictionary_from_file;
    use crate::document::html::HtmlDocument;
    use crate::document::{Document, Location};
    use crate::framebuffer::Pixmap;
    use crate::geom::Rectangle;
    use crate::reader_hub::test_support::TempDir;
    use crate::view::intermission::tests::context;
    use crate::view::{Event, Hub, RenderQueue, View};
    use std::collections::VecDeque;
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    const WIKDICT_BODY: &str = "<div>/<font color=\"gray\">dɹæb</font>/<br>\n<div><font class=\"grammar\" color=\"green\">adjective</font></div><ol><li>brownish yellow<ol><li><div>beigeâtre</div></li></ol></li></ol></div>";

    fn rendered_words(html: &str) -> Vec<String> {
        let mut doc = HtmlDocument::new_from_memory(html);
        doc.load_test_fonts();
        let (words, _) = doc.words(Location::Exact(0)).unwrap();
        words.into_iter().map(|w| w.text).collect()
    }

    #[test]
    fn closes_br_and_hr_written_without_a_slash() {
        assert_eq!(
            close_void_elements("a<br>b<br >c<BR>d"),
            "a<br/>b<br/>c<BR/>d"
        );
        assert_eq!(close_void_elements("<hr class=\"x\">"), "<hr class=\"x\"/>");
        assert_eq!(
            close_void_elements("<hr class=\"x\" >"),
            "<hr class=\"x\"/>"
        );
    }

    #[test]
    fn leaves_closed_and_other_elements_alone() {
        for html in [
            "<br/>",
            "<br />",
            "<hr class=\"x\"/>",
            "<b>x</b>",
            "<brx>y</brx>",
            "<hrule>z</hrule>",
        ] {
            assert_eq!(close_void_elements(html), html);
        }
    }

    #[test]
    fn closing_the_br_makes_the_definition_render() {
        let words = rendered_words(&close_void_elements(WIKDICT_BODY));
        assert!(words.iter().any(|w| w == "beigeâtre"), "{:?}", words);
    }

    fn langs(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn matches_a_book_language_written_another_way() {
        let french = langs(&["fr"]);
        for book in [
            "fr", "fr-FR", "fr-fr", "FR", "fra", "fre", "French", "fr_CA",
        ] {
            assert!(language_matches(book, &french), "{}", book);
        }
        let english = langs(&["en", "en-US"]);
        for book in ["en", "en-us", "en-GB", "eng", "English"] {
            assert!(language_matches(book, &english), "{}", book);
        }
    }

    #[test]
    fn does_not_match_another_language() {
        assert!(!language_matches("en", &langs(&["fr"])));
        assert!(!language_matches("fry", &langs(&["fr"])));
        assert!(!language_matches("frm", &langs(&["fr"])));
        assert!(!language_matches("", &langs(&["fr"])));
    }

    fn screen() -> Rectangle {
        rect![0, 0, 600, 800]
    }

    // A dictionary of one word, and the view looking it up while something else holds it.
    fn searching(
        dir: &TempDir,
        hub: &Hub,
    ) -> (Context, Dictionary, Arc<Mutex<Source>>, RenderQueue) {
        let index = dir.join("one.index");
        let content = dir.join("one.dict");
        std::fs::write(&index, "word\tA\tE\n").unwrap();
        std::fs::write(&content, "A definition").unwrap();
        let source = load_dictionary_from_file(&content, &index).unwrap();
        let source = Arc::new(Mutex::new(source));
        let mut context = context(dir);
        context
            .dictionaries
            .insert("One".to_string(), Arc::clone(&source));
        let mut rq = RenderQueue::new();
        let mut view = Dictionary::new(screen(), "word", "", hub, &mut rq, &mut context);
        view.doc.load_test_fonts();
        (context, view, source, rq)
    }

    fn send(view: &mut Dictionary, event: Event, hub: &Hub, context: &mut Context) {
        view.handle_event(
            &event,
            hub,
            &mut VecDeque::new(),
            &mut RenderQueue::new(),
            context,
        );
    }

    fn is_waiting(view: &Dictionary) -> bool {
        view.children[4].is::<Waiting>()
    }

    #[test]
    fn a_long_search_shows_the_waiting_screen_until_its_end() {
        let dir = TempDir::new("dictionary-waiting");
        let (hub, events) = mpsc::channel();
        let (mut context, mut view, source, mut rq) = searching(&dir, &hub);
        let held = source.lock().unwrap();

        view.define(None, &hub, &mut rq, &mut context);
        assert!(is_waiting(&view));
        assert!(!view.has_content);

        // The clock turns while the search goes on.
        let timeout = Duration::from_secs(10);
        while !matches!(events.recv_timeout(timeout).unwrap(), Event::DictionaryTick) {}
        send(&mut view, Event::DictionaryTick, &hub, &mut context);
        assert!(is_waiting(&view));

        drop(held);
        while is_waiting(&view) {
            events.recv_timeout(timeout).unwrap();
            send(&mut view, Event::DictionaryTick, &hub, &mut context);
        }
        assert!(view.has_content);
        assert!(view.search.is_none());
    }

    #[test]
    fn cancelling_a_search_gives_the_hand_back_at_once() {
        let dir = TempDir::new("dictionary-cancel");
        let (hub, events) = mpsc::channel();
        let (mut context, mut view, source, mut rq) = searching(&dir, &hub);
        let held = source.lock().unwrap();
        view.define(None, &hub, &mut rq, &mut context);

        // The search still waits for the dictionary.
        send(&mut view, Event::Cancel, &hub, &mut context);
        assert!(!is_waiting(&view));
        assert!(!view.has_content);
        // It was asked from the book, with nothing to show: back to it.
        assert!(events.try_iter().any(|event| matches!(event, Event::Back)));
        drop(held);
    }

    // The definitions hidden by the waiting screen were drawn for the screen before it turned.
    #[test]
    fn cancelling_after_a_rotation_draws_the_definitions_again() {
        let dir = TempDir::new("dictionary-rotation");
        let (hub, _events) = mpsc::channel();
        let (mut context, mut view, source, mut rq) = searching(&dir, &hub);
        view.define(None, &hub, &mut rq, &mut context);
        assert!(view.has_content);

        let held = source.lock().unwrap();
        view.define(None, &hub, &mut rq, &mut context);
        assert!(is_waiting(&view));
        let turned = rect![0, 0, 800, 600];
        view.resize(turned, &hub, &mut rq, &mut context);
        send(&mut view, Event::Cancel, &hub, &mut context);

        let mut fb = Pixmap::new(800, 600, 1);
        view.children[4].render(&mut fb, turned, &mut context.fonts);
        drop(held);
    }

    #[test]
    fn a_search_given_up_while_waiting_for_a_dictionary_does_not_read_it() {
        let dir = TempDir::new("dictionary-given-up");
        let (hub, _events) = mpsc::channel();
        let (context, _view, source, _rq) = searching(&dir, &hub);
        let request = Request::new("word", "", None, &context);
        let wanted = Arc::new(());
        let still_wanted = Arc::downgrade(&wanted);

        let held = source.lock().unwrap();
        let search = thread::spawn(move || query_to_content(&request, false, &still_wanted));
        // Long enough for the search to be waiting for the dictionary.
        thread::sleep(Duration::from_millis(200));
        drop(wanted);
        drop(held);

        assert_eq!(search.join().unwrap(), "");
    }
}
