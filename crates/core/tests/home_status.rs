use plato_core::{
    battery::FakeBattery,
    context::Context,
    font::Fonts,
    framebuffer::Pixmap,
    frontlight::LightLevels,
    library::Library,
    metadata::{Info, ReaderInfo, SimpleStatus},
    settings::Settings,
    view::{home::Home, Bus, EntryId, Event, RenderQueue, View},
    wifi::{Radio, WifiManager, WifiMode},
};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

#[test]
fn a_status_set_from_the_list_is_on_disk_at_once() {
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let dir = std::env::temp_dir().join(format!("plato-home-status-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("book.txt"), "book").unwrap();
    let path = PathBuf::from("book.txt");
    let mut library = Library::new(&dir).unwrap();
    let mut info = Info::default();
    info.file.path = path.clone();
    library.add_document(info);
    library.flush();
    let mut settings = Settings::default();
    settings.libraries[0].path = dir.clone();
    let mut context = Context::new(
        Box::new(Pixmap::new(1072, 1448, 1)),
        None,
        library,
        settings,
        Fonts::load().unwrap(),
        Box::new(FakeBattery::new()),
        Box::new(LightLevels::default()),
        WifiManager::new(
            WifiMode::Off,
            Duration::from_secs(60),
            Radio::Off,
            Instant::now(),
        )
        .0,
    );
    let (hub, _events) = mpsc::channel();
    let mut home = Home::new(
        context.fb.rect(),
        &hub,
        &mut RenderQueue::new(),
        &mut context,
    )
    .unwrap();

    for status in [
        SimpleStatus::Reading,
        SimpleStatus::Finished,
        // With an annotation to keep, the state of an unread book is a file too.
        SimpleStatus::New,
    ] {
        if status == SimpleStatus::New {
            context.library.sync_reader_info(
                &path,
                &ReaderInfo {
                    annotations: vec![Default::default()],
                    ..ReaderInfo::default()
                },
            );
            context.library.flush();
        }
        home.handle_event(
            &Event::Select(EntryId::SetStatus(path.clone(), status)),
            &hub,
            &mut Bus::new(),
            &mut RenderQueue::new(),
            &mut context,
        );

        let on_disk = Library::new(&dir).unwrap();
        let info = on_disk.book(&path).unwrap();
        assert_eq!(info.simple_status(), status);
    }

    fs::remove_dir_all(&dir).unwrap();
}
