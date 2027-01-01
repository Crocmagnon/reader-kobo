use crate::battery::Battery;
use crate::clock;
use crate::dictionary::{load_dictionary_from_file, Dictionary};
use crate::font::Fonts;
use crate::framebuffer::{Display, Framebuffer};
use crate::frontlight::Frontlight;
use crate::geom::Rectangle;
use crate::helpers::load_json;
use crate::library::Library;
use crate::notices::Notices;
use crate::rtc::Rtc;
use crate::settings::Settings;
use crate::ssh::Ssh;
use crate::view::keyboard::Layout;
use crate::view::ViewId;
use crate::wifi::{Radio, WifiManager};
use rand_core::SeedableRng;
use rand_xoshiro::Xoroshiro128Plus;
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use walkdir::WalkDir;

const KEYBOARD_LAYOUTS_DIRNAME: &str = "keyboard-layouts";
const DICTIONARIES_DIRNAME: &str = "dictionaries";
const INPUT_HISTORY_SIZE: usize = 32;

pub struct Context {
    pub fb: Box<dyn Framebuffer>,
    pub rtc: Option<Rtc>,
    pub display: Display,
    pub settings: Settings,
    pub library: Library,
    pub fonts: Fonts,
    pub dictionaries: BTreeMap<String, Arc<Mutex<Dictionary>>>,
    pub keyboard_layouts: BTreeMap<String, Layout>,
    pub input_history: FxHashMap<ViewId, VecDeque<String>>,
    pub frontlight: Box<dyn Frontlight>,
    pub battery: Box<dyn Battery>,
    pub notices: Notices,
    pub kb_rect: Rectangle,
    pub rng: Xoroshiro128Plus,
    pub plugged: bool,
    pub covered: bool,
    pub shared: bool,
    pub online: bool,
    pub wifi: WifiManager,
    pub reader_hub: Option<crate::reader_hub::ui::Session>,
    /// `None`: the machine has no ssh server.
    pub ssh: Option<Box<dyn Ssh>>,
}

impl Context {
    pub fn new(
        fb: Box<dyn Framebuffer>,
        rtc: Option<Rtc>,
        library: Library,
        settings: Settings,
        fonts: Fonts,
        battery: Box<dyn Battery>,
        frontlight: Box<dyn Frontlight>,
        wifi: WifiManager,
    ) -> Context {
        let dims = fb.dims();
        let rotation = fb.rotation();
        let rng = Xoroshiro128Plus::seed_from_u64(clock::now().subsec_nanosecond() as u64);
        // A radio left connected (by Nickel) raises no `NetUp`.
        let online = matches!(wifi.radio(), Radio::Connected(_));
        Context {
            fb,
            rtc,
            display: Display { dims, rotation },
            library,
            settings,
            fonts,
            dictionaries: BTreeMap::new(),
            keyboard_layouts: BTreeMap::new(),
            input_history: FxHashMap::default(),
            battery,
            frontlight,
            kb_rect: Rectangle::default(),
            rng,
            plugged: false,
            covered: false,
            shared: false,
            online,
            wifi,
            reader_hub: None,
            notices: Notices::default(),
            ssh: None,
        }
    }

    pub fn batch_import(&mut self) {
        self.library.import(&self.settings.import);
        let selected_library = self.settings.selected_library;
        for (index, library_settings) in self.settings.libraries.iter().enumerate() {
            if index == selected_library {
                continue;
            }
            if let Ok(mut library) =
                Library::new(&library_settings.path).map_err(|e| eprintln!("{:#?}", e))
            {
                library.import(&self.settings.import);
                library.flush();
            }
        }
    }

    pub fn reimport(&mut self, index: usize) {
        let selected_library = self.settings.selected_library;
        if index == selected_library {
            self.library.import(&self.settings.import);
        } else {
            let library_settings = &self.settings.libraries[index];
            if let Ok(mut library) =
                Library::new(&library_settings.path).map_err(|e| eprintln!("{:#?}", e))
            {
                library.import(&self.settings.import);
            }
        }
    }

    pub fn load_keyboard_layouts(&mut self) {
        for entry in WalkDir::new(Path::new(KEYBOARD_LAYOUTS_DIRNAME))
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !e.is_hidden())
        {
            let Ok(entry) = entry.map_err(|e| eprintln!("Can't list: {e:#}.")) else {
                continue;
            };
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            if let Ok(layout) = load_json::<Layout, _>(path)
                .map_err(|e| eprintln!("Can't load {}: {:#?}.", path.display(), e))
            {
                self.keyboard_layouts.insert(layout.name.clone(), layout);
            }
        }
    }

    pub fn load_dictionaries(&mut self) {
        for entry in WalkDir::new(Path::new(DICTIONARIES_DIRNAME))
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| !e.is_hidden())
        {
            let Ok(entry) = entry.map_err(|e| eprintln!("Can't list: {e:#}.")) else {
                continue;
            };
            if entry.path().extension().is_none_or(|e| e != "index") {
                continue;
            }
            let index_path = entry.path().to_path_buf();
            let mut content_path = index_path.clone();
            content_path.set_extension("dict.dz");
            if !content_path.exists() {
                content_path.set_extension("");
            }
            match load_dictionary_from_file(&content_path, &index_path) {
                Ok(mut dict) => {
                    let name = dict.short_name().ok().unwrap_or_else(|| {
                        index_path
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                    self.dictionaries.insert(name, Arc::new(Mutex::new(dict)));
                }
                Err(e) => eprintln!("Can't load {}: {:#}.", content_path.display(), e),
            }
        }
    }

    pub fn record_input(&mut self, text: &str, id: ViewId) {
        if text.is_empty() {
            return;
        }

        let history = self.input_history.entry(id).or_insert_with(VecDeque::new);

        if history.front().map(String::as_str) != Some(text) {
            history.push_front(text.to_string());
        }

        if history.len() > INPUT_HISTORY_SIZE {
            history.pop_back();
        }
    }

    pub fn set_frontlight(&mut self, enable: bool) {
        self.settings.frontlight = enable;

        if enable {
            let levels = self.settings.frontlight_levels;
            self.frontlight.set_warmth(levels.warmth);
            self.frontlight.set_intensity(levels.intensity);
        } else {
            self.settings.frontlight_levels = self.frontlight.levels();
            self.frontlight.set_intensity(0.0);
            self.frontlight.set_warmth(0.0);
        }
    }
}
