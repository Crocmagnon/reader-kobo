use super::menu::{Menu, MenuKind};
use super::notification::Notification;
use super::{AppCmd, EntryId, EntryKind, RenderData, RenderQueue, View, ViewId};
use crate::battery::Status;
use crate::clock;
use crate::context::Context;
use crate::device::{Device, CURRENT_DEVICE};
use crate::framebuffer::UpdateMode;
use crate::geom::{Point, Rectangle};
use crate::settings::{ButtonScheme, RotationLock};
use crate::wifi::WifiMode;
use jiff::ZonedDateTime;
use std::sync::mpsc;

pub fn shift(view: &mut dyn View, delta: Point) {
    *view.rect_mut() += delta;
    for child in view.children_mut().iter_mut() {
        shift(child.as_mut(), delta);
    }
}

pub fn locate<T: View>(view: &dyn View) -> Option<usize> {
    for (index, child) in view.children().iter().enumerate() {
        if child.as_ref().is::<T>() {
            return Some(index);
        }
    }
    None
}

pub fn rlocate<T: View>(view: &dyn View) -> Option<usize> {
    for (index, child) in view.children().iter().enumerate().rev() {
        if child.as_ref().is::<T>() {
            return Some(index);
        }
    }
    None
}

pub fn locate_by_id(view: &dyn View, id: ViewId) -> Option<usize> {
    view.children()
        .iter()
        .position(|c| c.view_id().map_or(false, |i| i == id))
}

pub fn overlapping_rectangle(view: &dyn View) -> Rectangle {
    let mut rect = *view.rect();
    for child in view.children() {
        rect.absorb(&overlapping_rectangle(child.as_ref()));
    }
    rect
}

// Transfer the notifications from the view1 to the view2.
pub fn transfer_notifications(
    view1: &mut dyn View,
    view2: &mut dyn View,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    for index in (0..view1.len()).rev() {
        if view1.child(index).is::<Notification>() {
            let mut child = view1.children_mut().remove(index);
            if view2.rect() != view1.rect() {
                let (tx, _rx) = mpsc::channel();
                child.resize(*view2.rect(), &tx, rq, context);
            }
            view2.children_mut().push(child);
        }
    }
}

fn main_menu_entries(device: &Device, context: &Context) -> Vec<EntryKind> {
    let rotation = device.to_canonical(context.display.rotation);
    let angles = (0..4).map(|n| {
        EntryKind::RadioButton(
            (n as i16 * 90).to_string(),
            EntryId::Rotate(device.from_canonical(n)),
            n == rotation,
        )
    });
    let lock = context.settings.rotation_lock;
    let choice = |label: &str, value: Option<RotationLock>| {
        EntryKind::RadioButton(
            label.to_string(),
            EntryId::SetRotationLock(value),
            lock == value,
        )
    };
    let mut rotate = vec![
        choice("Auto", None),
        choice("Portrait", Some(RotationLock::Portrait)),
        choice("Paysage", Some(RotationLock::Landscape)),
        choice("Ignorer", Some(RotationLock::Current)),
        EntryKind::Separator,
    ];
    rotate.extend(angles);

    let scheme = context.settings.button_scheme;
    let schemes = [ButtonScheme::Natural, ButtonScheme::Inverted]
        .into_iter()
        .map(|s| EntryKind::RadioButton(s.to_string(), EntryId::SetButtonScheme(s), scheme == s))
        .collect();
    let mut entries = vec![
        EntryKind::SubMenu("Rotation".to_string(), rotate),
        EntryKind::SubMenu("Sens des boutons".to_string(), schemes),
    ];

    let mut system = vec![
        EntryKind::Command("À propos".to_string(), EntryId::About),
        EntryKind::Command("Informations système".to_string(), EntryId::SystemInfo),
    ];
    if let Some(ssh) = context.ssh.as_ref() {
        system.push(EntryKind::SubMenu(
            "SSH".to_string(),
            crate::ssh::menu_entries(&ssh.status()),
        ));
    }
    system.extend([
        EntryKind::Command(
            "Événements tactiles".to_string(),
            EntryId::Launch(AppCmd::TouchEvents),
        ),
        EntryKind::Command(
            "Valeurs de rotation".to_string(),
            EntryId::Launch(AppCmd::RotationValues),
        ),
    ]);

    let quit = vec![
        EntryKind::Command("Relancer".to_string(), EntryId::Restart),
        EntryKind::Command("Redémarrer".to_string(), EntryId::Reboot),
        EntryKind::Command("Quitter".to_string(), EntryId::Quit),
    ];

    entries.extend([
        EntryKind::Separator,
        EntryKind::Command("Lecteur USB".to_string(), EntryId::ConnectUsb),
        EntryKind::SubMenu("Système".to_string(), system),
        EntryKind::SubMenu("Quitter".to_string(), quit),
    ]);
    entries
}

pub fn toggle_main_menu(
    view: &mut dyn View,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::MainMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }

        let entries = main_menu_entries(&CURRENT_DEVICE, context);

        let main_menu = Menu::new(rect, ViewId::MainMenu, MenuKind::DropDown, entries, context);
        rq.add(RenderData::new(
            main_menu.id(),
            *main_menu.rect(),
            UpdateMode::Gui,
        ));
        view.children_mut()
            .push(Box::new(main_menu) as Box<dyn View>);
    }
}

fn battery_state(status: Status) -> &'static str {
    match status {
        Status::Discharging => "Décharge",
        Status::Charging => "En charge",
        Status::Charged => "Chargée",
        Status::Unknown => "État inconnu",
    }
}

pub fn toggle_battery_menu(
    view: &mut dyn View,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::BatteryMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }

        let mut entries = Vec::new();

        match context
            .battery
            .status()
            .ok()
            .zip(context.battery.capacity().ok())
        {
            Some((status, capacity)) => {
                for (i, (s, c)) in status.iter().zip(capacity.iter()).enumerate() {
                    entries.push(EntryKind::Message(
                        format!("{} {} %", battery_state(*s), c),
                        if i > 0 {
                            Some("cover".to_string())
                        } else {
                            None
                        },
                    ));
                }
            }
            _ => {
                entries.push(EntryKind::Message(
                    "Informations indisponibles".to_string(),
                    None,
                ));
            }
        }

        let battery_menu = Menu::new(
            rect,
            ViewId::BatteryMenu,
            MenuKind::DropDown,
            entries,
            context,
        );
        rq.add(RenderData::new(
            battery_menu.id(),
            *battery_menu.rect(),
            UpdateMode::Gui,
        ));
        view.children_mut()
            .push(Box::new(battery_menu) as Box<dyn View>);
    }
}

fn wifi_entries(context: &Context) -> Vec<EntryKind> {
    [
        (WifiMode::Always, "Toujours allumé"),
        (WifiMode::OnDemand, "Autorisé"),
        (WifiMode::Off, "Éteint"),
    ]
    .into_iter()
    .map(|(mode, label)| {
        EntryKind::RadioButton(
            label.to_string(),
            EntryId::SetWifiMode(mode),
            context.wifi.mode() == mode,
        )
    })
    .collect()
}

/// The Wi-Fi modes, opened from the top bar's indicator.
pub fn toggle_wifi_menu(
    view: &mut dyn View,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::WifiMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }
        let wifi_menu = Menu::new(
            rect,
            ViewId::WifiMenu,
            MenuKind::DropDown,
            wifi_entries(context),
            context,
        );
        rq.add(RenderData::new(
            wifi_menu.id(),
            *wifi_menu.rect(),
            UpdateMode::Gui,
        ));
        view.children_mut()
            .push(Box::new(wifi_menu) as Box<dyn View>);
    }
}

/// The date with French day and month names, which jiff only writes in English.
fn french_date(date: &ZonedDateTime, format: &str) -> String {
    const DAYS: [&str; 7] = [
        "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
    ];
    const MONTHS: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    // Plato's default, saved in every Settings.toml, has the English order.
    let format = if format == "%A, %B %-d, %Y" {
        "%A %-d %B %Y"
    } else {
        format
    };
    let format = format
        .replace("%A", DAYS[date.weekday().to_monday_zero_offset() as usize])
        .replace("%B", MONTHS[date.month() as usize - 1]);
    clock::format(date, &format)
}

pub fn toggle_clock_menu(
    view: &mut dyn View,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::ClockMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }
        let text = french_date(&clock::now(), &context.settings.date_format);
        let entries = vec![EntryKind::Message(text, None)];
        let clock_menu = Menu::new(
            rect,
            ViewId::ClockMenu,
            MenuKind::DropDown,
            entries,
            context,
        );
        rq.add(RenderData::new(
            clock_menu.id(),
            *clock_menu.rect(),
            UpdateMode::Gui,
        ));
        view.children_mut()
            .push(Box::new(clock_menu) as Box<dyn View>);
    }
}

pub fn toggle_input_history_menu(
    view: &mut dyn View,
    id: ViewId,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::InputHistoryMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }
        let entries = context.input_history.get(&id).map(|h| {
            h.iter()
                .map(|s| {
                    EntryKind::Command(s.to_string(), EntryId::SetInputText(id, s.to_string()))
                })
                .collect::<Vec<EntryKind>>()
        });
        if let Some(entries) = entries {
            let menu_kind = match id {
                ViewId::HomeSearchInput
                | ViewId::ReaderSearchInput
                | ViewId::DictionarySearchInput => MenuKind::DropDown,
                _ => MenuKind::Contextual,
            };
            let input_history_menu =
                Menu::new(rect, ViewId::InputHistoryMenu, menu_kind, entries, context);
            rq.add(RenderData::new(
                input_history_menu.id(),
                *input_history_menu.rect(),
                UpdateMode::Gui,
            ));
            view.children_mut()
                .push(Box::new(input_history_menu) as Box<dyn View>);
        }
    }
}

pub fn toggle_keyboard_layout_menu(
    view: &mut dyn View,
    rect: Rectangle,
    enable: Option<bool>,
    rq: &mut RenderQueue,
    context: &mut Context,
) {
    if let Some(index) = locate_by_id(view, ViewId::KeyboardLayoutMenu) {
        if let Some(true) = enable {
            return;
        }
        rq.add(RenderData::uncover(*view.child(index).rect()));
        view.children_mut().remove(index);
    } else {
        if let Some(false) = enable {
            return;
        }
        let entries = context
            .keyboard_layouts
            .keys()
            .map(|s| EntryKind::Command(s.to_string(), EntryId::SetKeyboardLayout(s.to_string())))
            .collect::<Vec<EntryKind>>();
        let keyboard_layout_menu = Menu::new(
            rect,
            ViewId::KeyboardLayoutMenu,
            MenuKind::Contextual,
            entries,
            context,
        );
        rq.add(RenderData::new(
            keyboard_layout_menu.id(),
            *keyboard_layout_menu.rect(),
            UpdateMode::Gui,
        ));
        view.children_mut()
            .push(Box::new(keyboard_layout_menu) as Box<dyn View>);
    }
}

/// return full save path name according to save_to_library setting
///        and index of said library or None
pub fn get_save_path(title: &str, kind: &str, context: &mut Context) -> (String, Option<usize>) {
    let mut path = format!(
        "{}  {}.{}",
        title.replace('/', "-"),
        clock::now().strftime("%Y%m%d-%H%M%S"),
        kind
    );

    let library_index = match context.settings.save_to_library {
        Some(ref name) => {
            if name.is_empty() {
                None
            } else {
                let index = context
                    .settings
                    .libraries
                    .iter()
                    .position(|x| x.name == *name);
                if index.is_some() {
                    index
                } else {
                    Some(0)
                }
            }
        }
        None => {
            // if save_to_library omitted, default to first
            Some(0)
        }
    };
    // prepend library's path to file name
    if let Some(idx) = library_index {
        let library = &context.settings.libraries[idx];
        let mut path1 = library.path.clone();
        path1.push(path);
        path = path1.display().to_string();
    }
    (path, library_index)
}

/// The About dialog's text (one line: the dialog does not wrap): this fork's version and Plato's.
pub fn about_text() -> String {
    format!(
        "reader-kobo {} — fork de Plato {}",
        crate::reader_hub::VERSION,
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_hub::test_support::TempDir;
    use crate::ssh::{Ssh, Status};
    use crate::view::intermission::tests::context;
    use crate::view::Event;
    use jiff::civil;
    use jiff::tz::TimeZone;
    use std::sync::mpsc::Sender;

    struct FakeSsh;

    impl Ssh for FakeSsh {
        fn status(&self) -> Status {
            Status {
                running: false,
                enabled: false,
                address: None,
                keys: 0,
            }
        }
        fn set(&self, _on: bool, _hub: &Sender<Event>) {}
        fn repair(&self, _hub: &Sender<Event>) {}
    }

    /// One entry per item, a submenu's entries between brackets, a separator as `-`.
    fn outline(entries: &[EntryKind]) -> String {
        entries
            .iter()
            .map(|entry| match entry {
                EntryKind::Separator => "-".to_string(),
                EntryKind::Message(..) => "…".to_string(),
                EntryKind::SubMenu(name, entries) => format!("{name}[{}]", outline(entries)),
                _ => entry.text().to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    #[test]
    fn the_date_is_written_in_french() {
        let date = civil::date(2026, 8, 2)
            .at(9, 5, 0, 0)
            .to_zoned_datetime(TimeZone::fixed(jiff::tz::offset(2)))
            .unwrap();
        for format in ["%A, %B %-d, %Y", "%A %-d %B %Y"] {
            assert_eq!(french_date(&date, format), "dimanche 2 août 2026");
        }
        assert_eq!(french_date(&date, "%d/%m %H:%M"), "02/08 09:05");
        assert_eq!(french_date(&date, "%A %:z"), "dimanche +02:00");
    }

    const ROTATE: &str = "0, 90, 180, 270";
    const GYRO: &str = "Auto, Portrait, Paysage, Ignorer, -";
    const SYSTEM: &str = "À propos, Informations système, Événements tactiles, Valeurs de rotation";
    const QUIT: &str = "Quitter[Relancer, Redémarrer, Quitter]";

    #[test]
    fn main_menu_with_ssh() {
        let library = TempDir::new("main-menu-full");
        let mut context = context(&library);
        context.ssh = Some(Box::new(FakeSsh));
        let menu = outline(&main_menu_entries(&Device::new("storm"), &context));
        assert_eq!(
            menu,
            format!(
                "Rotation[{GYRO}, {ROTATE}], Sens des boutons[Naturel, Inversé], -, Lecteur USB, \
             Système[À propos, Informations système, SSH[…, Activer], Événements tactiles, Valeurs de rotation], {QUIT}"
            )
        );
    }

    #[test]
    fn main_menu_without_ssh() {
        let library = TempDir::new("main-menu-bare");
        let context = context(&library);
        let menu = outline(&main_menu_entries(&Device::new("storm"), &context));
        assert_eq!(
            menu,
            format!(
                "Rotation[{GYRO}, {ROTATE}], Sens des boutons[Naturel, Inversé], -, Lecteur USB, \
             Système[{SYSTEM}], {QUIT}"
            )
        );
    }
}
