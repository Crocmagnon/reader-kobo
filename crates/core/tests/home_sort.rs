use plato_core::{
    battery::FakeBattery,
    context::Context,
    font::Fonts,
    framebuffer::Pixmap,
    frontlight::LightLevels,
    library::{Library, VirtualDirs},
    metadata::{Info, SortMethod},
    settings::Settings,
    view::{home::Home, Bus, EntryId, Event, RenderQueue, View, ViewId},
    wifi::{Radio, WifiManager, WifiMode},
};
use std::{
    fs,
    sync::mpsc,
    time::{Duration, Instant},
};

fn titles(home: &Home) -> Vec<&str> {
    home.visible_books()
        .iter()
        .map(|i| i.title.as_str())
        .collect()
}

#[test]
fn rank_gets_the_server_order_back() {
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).unwrap();
    let dir = std::env::temp_dir().join(format!("plato-home-sort-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // The server's order is neither that of the titles nor its reverse.
    let server = ["Mid one", "Zeta one", "Alpha two"];
    let mut library = Library::new(&dir).unwrap();
    for name in server {
        let file = format!("{name}.txt");
        fs::write(dir.join(&file), name).unwrap();
        let mut info = Info {
            title: name.to_string(),
            ..Default::default()
        };
        info.file.path = file.into();
        library.add_document(info);
    }
    let order = server.map(|name| format!("{name}.txt").into()).to_vec();
    library.set_virtual_dirs(Some(VirtualDirs {
        order: vec![("Readeck".into(), order)],
    }));
    let mut settings = Settings::default();
    settings.libraries[0].path = dir.clone();
    settings.libraries[0].sort_method = SortMethod::Rank;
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
    let mut send = |home: &mut Home, event: Event| {
        home.handle_event(
            &event,
            &hub,
            &mut Bus::new(),
            &mut RenderQueue::new(),
            &mut context,
        );
    };
    let by_title = Event::Select(EntryId::Sort(SortMethod::Title));
    let by_rank = Event::Select(EntryId::Sort(SortMethod::Rank));
    let reverse = Event::Select(EntryId::ReverseOrder);
    assert_eq!(titles(&home), server);

    send(&mut home, by_title.clone());
    assert_eq!(titles(&home), ["Alpha two", "Mid one", "Zeta one"]);
    send(&mut home, by_rank.clone());
    assert_eq!(titles(&home), server);

    send(&mut home, reverse.clone());
    assert_eq!(titles(&home), ["Alpha two", "Zeta one", "Mid one"]);
    send(&mut home, reverse);
    assert_eq!(titles(&home), server);

    send(
        &mut home,
        Event::Submit(ViewId::HomeSearchInput, "one".into()),
    );
    send(&mut home, by_title);
    send(&mut home, by_rank);
    assert_eq!(titles(&home), ["Mid one", "Zeta one"]);

    fs::remove_dir_all(dir).unwrap();
}
