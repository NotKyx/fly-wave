//! Pictures for the README: the real pages with invented songs and no account.
use super::*;
use flywave_core::{actions::UserProfile, catalog::*, lyrics};
use flywave_player::{UpcomingItem, UpcomingSource};
use rust_glass::{headless::Headless, input::Event as E};

const SONGS: [(&str, &str, &str, u64, usize); 12] = [
    ("Marea de cobre", "Lirio Austral", "Costa adentro", 214, 0),
    ("Neón en la ventana", "Club Neblina", "Horas largas", 187, 1),
    ("Edificios que respiran", "Mateo Quiral", "Plano general", 236, 2),
    ("Luna de guardia", "Noche Impar", "Cordillera", 251, 3),
    ("Girasol eléctrico", "Las Brújulas Rotas", "Fiesta de patio", 198, 4),
    ("Bosque de papel", "Lirio Austral", "Hojas sueltas", 223, 5),
    ("Mosaico", "Trío Azulejo", "Piezas", 174, 6),
    ("Radio del sur", "Vera Montaraz", "Onda corta", 205, 7),
    ("Frecuencia ala", "Fénix de Bolsillo", "Señal", 192, 8),
    ("Triángulo de sol", "Club Neblina", "Horas largas", 167, 9),
    ("Vuelta y vuelta", "Mateo Quiral", "Lado B", 219, 10),
    ("Velero de domingo", "Vera Montaraz", "Onda corta", 243, 11),
];
const VERSE: [&str; 9] = [
    "Salí a buscar la costa con los audífonos puestos",
    "y el viento me fue contando lo que no dicen los puertos",
    "Cada faro es un compás",
    "cada ola, una respuesta",
    "Marea de cobre, llévame despacio",
    "que la noche es grande y me sobra espacio",
    "Marea de cobre, no apagues la luz",
    "que vengo volando desde el sur",
    "Y si amanece, que nos pille cantando",
];

fn art(n: usize) -> ImageSet {
    ImageSet {
        sources: vec![ImageSource { url: format!("demo:{n}"), width: Some(500), height: Some(500) }],
    }
}
fn song(n: usize) -> Track {
    let (title, artist, album, secs, cover) = SONGS[n % SONGS.len()];
    Track {
        uri: format!("spotify:track:demo{n}"),
        title: title.into(),
        artists: vec![ArtistRef { uri: format!("spotify:artist:demo{n}"), name: artist.into() }],
        artist_names: artist.into(),
        album: Some(AlbumRef { uri: format!("spotify:album:demo{n}"), name: album.into() }),
        duration_ms: secs * 1000,
        art: art(cover),
        playable: true,
        track_number: n as u32 + 1,
        disc_number: 1,
        added_at: format!("2026-11-{:02}T12:00:00Z", 28 - n),
        ..Default::default()
    }
}
fn card(kind: EntityKind, id: &str, title: &str, subtitle: &str, cover: usize) -> Card {
    let name = if kind == EntityKind::Artist { "artist" } else { "playlist" };
    Card {
        uri: format!("spotify:{name}:{id}{cover}"),
        kind,
        title: title.into(),
        subtitle: subtitle.into(),
        art: art(cover),
        color: None,
        round: kind == EntityKind::Artist,
        track: None,
    }
}
fn section(title: &str, cards: Vec<Card>) -> HomeSection {
    HomeSection { title: title.into(), subtitle: String::new(), cards }
}
fn home() -> HomeData {
    let list = |id: &'static str, rows: &[(&str, &str, usize)]| {
        rows.iter().map(|r| card(EntityKind::Playlist, id, r.0, r.1, r.2)).collect::<Vec<_>>()
    };
    let artists = [0usize, 1, 3, 4, 6, 7, 8, 2].iter()
        .map(|&n| card(EntityKind::Artist, "artista", SONGS[n].1, "Artista", SONGS[n].4)).collect();
    HomeData {
        greeting: "Buenas tardes".into(),
        chips: [("musica", "Música"), ("podcasts", "Podcasts")]
            .map(|(id, label)| HomeChip { id: id.into(), label: label.into() }).into(),
        sections: vec![
            section("", list("rapida", &[
                ("Para volar bajo", "Lista", 0), ("Horas largas", "Club Neblina", 1),
                ("Cordillera", "Noche Impar", 3), ("Señal", "Fénix de Bolsillo", 8),
                ("Onda corta", "Vera Montaraz", 11), ("Piezas", "Trío Azulejo", 6),
            ])),
            section("Hecho para ti", list("mezcla", &[
                ("Mezcla de la tarde", "Lirio Austral, Vera Montaraz", 11),
                ("Mezcla nocturna", "Noche Impar, Club Neblina", 3),
                ("Mezcla con ritmo", "Las Brújulas Rotas y más", 4),
                ("Mezcla tranquila", "Mateo Quiral, Lirio Austral", 5),
                ("Descubrimientos", "Canciones nuevas cada semana", 10),
                ("Mezcla eléctrica", "Fénix de Bolsillo y más", 8),
                ("Mezcla de viaje", "Trío Azulejo, Vera Montaraz", 9),
            ])),
            section("Tus artistas favoritos", artists),
            section("Vuelve a escuchar", list("volver", &[
                ("Plano general", "Mateo Quiral", 2), ("Fiesta de patio", "Las Brújulas Rotas", 4),
                ("Hojas sueltas", "Lirio Austral", 5), ("Lado B", "Mateo Quiral", 10),
                ("Costa adentro", "Lirio Austral", 0), ("Onda corta", "Vera Montaraz", 7),
                ("Piezas", "Trío Azulejo", 6),
            ])),
        ],
    }
}
fn library() -> LibraryV3 {
    use LibraryKind::*;
    let items: Vec<_> = [
        (Playlist, "Para volar bajo", "Lista", 0), (Playlist, "Trabajo sin prisa", "Lista", 6),
        (Artist, "Noche Impar", "Artista", 3), (Album, "Horas largas", "Club Neblina", 1),
        (Playlist, "Ruta de domingo", "Lista", 11), (Album, "Señal", "Fénix de Bolsillo", 8),
        (Artist, "Las Brújulas Rotas", "Artista", 4), (Playlist, "Bosque y lluvia", "Lista", 5),
        (Album, "Onda corta", "Vera Montaraz", 7), (Playlist, "Gimnasio", "Lista", 9),
        (Album, "Plano general", "Mateo Quiral", 2), (Playlist, "Lado B", "Lista", 10),
    ].into_iter().enumerate().map(|(i, (kind, name, subtitle, cover))| {
        let word = match kind { Artist => "artist", Album => "album", _ => "playlist" };
        LibraryItem {
            uri: format!("spotify:{word}:demolib{i}"), kind, name: name.into(),
            subtitle: subtitle.into(), art: art(cover), count: Some(24), ..Default::default()
        }
    }).collect();
    LibraryV3 { total_count: items.len() as u64, items }
}

/// With a time, the song plays on instead of standing still.
struct Show(Desk, ImageId, bool);
thread_local!(static PLAYS: std::cell::RefCell<Option<Arc<PlayerState>>> = const { std::cell::RefCell::new(None) });
/// What plays in the pictures, if they are being made.
pub fn plays() -> Option<Arc<PlayerState>> {
    PLAYS.with_borrow(Clone::clone)
}
thread_local!(static SONG_MS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });
impl App for Show {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let t = song(0);
        let mut a = PlayerState::default();
        (a.playing, a.paused, a.audio_loading) = (true, false, false);
        (a.position_ms, a.duration_ms, a.volume) =
            (SONG_MS.get().unwrap_or(86_000), t.duration_ms, 0.7);
        a.context_label = "Para volar bajo".into();
        a.upcoming = Arc::new((1..12)
            .map(|n| UpcomingItem { source: UpcomingSource::Context(n), track: song(n) }).collect());
        a.now_playing = Some(t);
        PLAYS.set(Some(Arc::new(a)));
        // What is asked for without a network never comes.
        self.0.loading.clear();
        self.0.v.history_loading = false;
        self.0.tick(ctx);
        self.0.shell(ctx, self.1);
        #[cfg(windows)]
        chrome::draw_controls(ctx, false, self.2, None);
    }
}

async fn stage(w: u32, h: u32, scale: f32, covers: &std::path::Path) -> (Headless, Show, Route) {
    let mut host = Headless::new(w, h, scale).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.focus_ring = false;
    host.ctx.theme.body_size = 15.;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("demo session"));
    assert_eq!(desk.jobs.user, "");
    i18n::set(i18n::Language::Spanish);
    desk.news = None;
    // Whatever was asked for at start can't arrive any more.
    desk.loading.clear();
    desk.errors.clear();
    let list = Route::item("spotify:playlist:demo");
    let tracks: Vec<_> = (0..SONGS.len()).map(song).collect();
    let lines = VERSE.iter().enumerate().map(|(i, words)| lyrics::LyricLine {
        start_ms: 62_000 + i as u64 * 5_400,
        end_ms: Some(67_400 + i as u64 * 5_400),
        words: (*words).into(),
        syllables: Vec::new(),
    }).collect();
    let pages = [
        (Route::home(), Page::Home(home())),
        (Route::library(), Page::Library(library())),
        (Route::Profile, Page::Profile(UserProfile {
            uri: "spotify:user:demo".into(), username: "demo".into(), display_name: "Fly Labs".into(),
            account_id: None, avatar: art(99), avatar_color: None,
        })),
        (list.clone(), Page::List(PlaylistPage {
            uri: "spotify:playlist:demo".into(), title: "Para volar bajo".into(),
            description: "Canciones para la tarde, sin apuro.".into(), owner: "Fly Labs".into(), owner_id: String::new(),
            art: art(0), color: Some(0x2b8a8c), total_tracks: tracks.len() as u64,
            total_ms: tracks.iter().map(|t| t.duration_ms).sum(), tracks, uids: Vec::new(),
        })),
        (Route::Lyrics(song(0).uri), Page::Lyrics(lyrics::Lyrics {
            sync_type: "LINE_SYNCED".into(), lines, provider: None,
            provider_display_name: Some("Letra de ejemplo".into()),
            language: Some("es".into()), is_rtl: false,
        })),
    ];
    for (route, page) in pages {
        desk.pages.insert(route, Arc::new(page));
    }
    for n in 0..SONGS.len() {
        desk.likes.insert(song(n).uri);
        let image = worker::decode_art(std::fs::read(covers.join(format!("{n}.png"))).unwrap());
        assert!(image.is_some());
        desk.art.insert(&mut host.ctx, format!("demo:{n}"), image);
    }
    let logo = worker::decode_art(std::fs::read(covers.join("perfil.png")).unwrap());
    desk.art.insert(&mut host.ctx, "demo:99".into(), logo);
    let app = Show(desk, glow(&mut host.ctx), false);
    (host, app, list)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn readme_pictures() {
    // These pictures are published: refuse to run where there is an account.
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (w, h, scale) = (2160, 1290, 1.5);
    let (mut host, mut app, list) = stage(w, h, scale, &covers).await;
    let save = |host: &Headless, name: &str| {
        image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
            .save(dir.join(format!("{name}.png"))).unwrap();
    };
    let calm = |host: &mut Headless, app: &mut Show| {
        for _ in 0..50 {
            host.step(app, 0.05, &[]);
        }
    };
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    for (name, route) in [("inicio", Route::home()), ("lista", list), ("biblioteca", Route::library())] {
        app.0.go(route);
        calm(&mut host, &mut app);
        save(&host, name);
    }
    app.0.go(Route::home());
    app.0.v.pane = Pane::Queue;
    calm(&mut host, &mut app);
    save(&host, "cola");
    app.0.v.pane = Pane::None;
    app.0.dj_example(host.ctx.time, "algo tranquilo para la tarde",
        "Bajemos las revoluciones. Empezamos con Lirio Austral y luego nos vamos al sur con Vera Montaraz.");
    calm(&mut host, &mut app);
    save(&host, "dj");
    app.0.dj.open = false;
    app.0.v.expanded = true;
    calm(&mut host, &mut app);
    save(&host, "completa");
    let now = host.ctx.time;
    app.0.show_mode(1, now);
    calm(&mut host, &mut app);
    save(&host, "letra");
}

/// Draws each page for some seconds of a playing song, only when it asks to
/// be drawn, and says how often that was and what it took of the processor.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement; needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; run it with --release"]
async fn what_each_page_costs() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (mut host, mut app, list) = stage(1340, 844, 1., &covers).await;
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    let mut run = |name: &str, change: &mut dyn FnMut(&mut Show, f64)| {
        change(&mut app, host.ctx.time);
        let mut watch = |seconds: f64| {
            let (start, from) = (host.ctx.time, std::time::Instant::now());
            let (mut frames, mut ui, mut encode) = (0, 0f64, 0f64);
            while host.ctx.time - start < seconds {
                let now = host.ctx.time;
                let wait = if host.ctx.wants_repaint() {
                    1. / 60.
                } else {
                    host.ctx.repaint_deadline().map_or(0.4, |at| at - now).clamp(1. / 60., 0.4)
                };
                SONG_MS.set(Some(66_000 + ((now + wait - start) * 1000.) as u64));
                host.step(&mut app, wait, &[]);
                frames += 1;
                ui += host.info.last.ui_ms as f64;
                encode += host.info.last.encode_ms as f64;
            }
            (frames, ui, encode, from.elapsed().as_secs_f64())
        };
        watch(3.);
        let (frames, ui, encode, _) = watch(12.);
        let n = frames as f64;
        eprintln!(
            "{name:22} {:5.1} frames/s  ui {:.2} ms  draw {:.2} ms  = {:.2}% of one core",
            n / 12., ui / n, encode / n, (ui + encode) / 120.
        );
    };
    run("home", &mut |a, _| a.0.go(Route::home()));
    run("list", &mut |a, _| a.0.go(list.clone()));
    run("home and queue", &mut |a, _| {
        a.0.go(Route::home());
        a.0.v.pane = Pane::Queue;
    });
    run("home and lyrics", &mut |a, _| a.0.v.pane = Pane::Lyrics);
    run("settings", &mut |a, _| {
        a.0.v.pane = Pane::None;
        a.0.go(Route::Settings);
    });
    run("dj", &mut |a, t| a.0.dj_example(t, "algo tranquilo", "Bajemos las revoluciones."));
    run("full screen", &mut |a, _| {
        a.0.dj.open = false;
        a.0.v.expanded = true;
    });
    run("full screen, lyrics", &mut |a, t| a.0.show_mode(1, t));
}

/// A long list shows its first songs, and plays only once all are there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and an empty LOCALAPPDATA; uses no account"]
async fn a_list_fills_in() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    struct Bare(Desk, ImageId);
    impl App for Bare {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            self.0.tick(ctx);
            self.0.shell(ctx, self.1);
        }
    }
    let mut host = Headless::new(1280, 800, 1.).unwrap();
    host.ctx.theme.dark = true;
    let light = glow(&mut host.ctx);
    let session = AuthSession::from_default().await.ok().expect("demo session");
    let fresh = || {
        let mut desk = Desk::open_session(session.clone(), false);
        desk.news = None;
        desk.extra.player_settled = true;
        // Out of reach of the servers: what it would play stays here to see.
        desk.extra.soloist = Some(true);
        desk.prefs.shuffle = false;
        Bare(desk, light)
    };
    // The song it was asked for, and the order for Soloist.
    let asked = |app: &Bare| {
        let start = app.0.v.starting.as_ref()?;
        Some((start.track.uri.clone(), start.command.clone()?))
    };
    let mut app = fresh();
    let uri = "spotify:playlist:demo";
    let route = Route::item(uri);
    // Every song twice in a row.
    let page = |n: usize, start: bool| {
        let tracks: Vec<_> = (0..n).map(|i| Track { uri: format!("spotify:track:demo{}", i / 2), ..song(i % 12) }).collect();
        Arc::new(Page::List(PlaylistPage {
            uri: uri.into(), title: "Para volar bajo".into(), owner: "Fly Labs".into(), total_tracks: 300,
            uids: if start { Vec::new() } else { (0..n).map(|i| i.to_string()).collect() },
            total_ms: if start { 0 } else { 60_000_000 }, tracks, ..Default::default()
        }))
    };
    let shot = |host: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1280, 800, host.pixels()).unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    let open = |app: &mut Bare| {
        app.0.pages.remove(&route);
        app.0.errors.clear();
        app.0.go(Route::library());
        app.0.go(route.clone());
        // The network is not there: the answers are given here.
        app.0.serial += 1;
        let id = app.0.serial;
        app.0.loading.insert(route.clone(), id);
        id
    };
    let send = |app: &mut Bare, e: Event| app.0.jobs.tx.send(e).unwrap();
    let step = |host: &mut Headless, app: &mut Bare| {
        for _ in 0..12 {
            // Its own thread says that it is off when it gets to run.
            app.0.soloist.adopt("demo", false);
            host.step(app, 0.05, &[]);
        }
    };

    // Row 8 of the first songs: the second copy of its song.
    let id = open(&mut app);
    send(&mut app, Event::Preview(route.clone(), id - 1, page(50, true)));
    step(&mut host, &mut app);
    assert!(app.0.shown(&route).is_none(), "of another request");
    send(&mut app, Event::Preview(route.clone(), id, page(50, true)));
    step(&mut host, &mut app);
    assert!(app.0.shown(&route).is_some() && !app.0.pages.contains_key(&route));
    shot(&host, "lista-parcial.png");
    let Some(Page::List(l)) = app.0.shown(&route).as_deref().cloned() else { panic!() };
    let entered = app.0.v.entered;
    app.0.play_index("Para volar bajo", uri, &l.tracks, 7);
    step(&mut host, &mut app);
    assert!(app.0.v.pending_play.is_some() && asked(&app).is_none());
    send(&mut app, Event::Page(route.clone(), id, Ok(page(300, false))));
    step(&mut host, &mut app);
    assert!(app.0.v.pending_play.is_none() && app.0.v.preview.is_none());
    assert_eq!(app.0.v.entered, entered, "it came in twice");
    shot(&host, "lista-entera.png");
    let (first, order) = asked(&app).expect("nothing plays");
    assert_eq!((app.0.v.sent.uri.as_str(), first.as_str()), (uri, "spotify:track:demo3"));
    assert_eq!(order["options"]["skip_to"], serde_json::json!({ "track_index": 7, "track_uid": "fw7" }));
    assert_eq!(order["context"]["pages"][0]["tracks"].as_array().map(Vec::len), Some(300));
    // Any song of the whole list, mixed also if the mode was lost meanwhile.
    let mut app = fresh();
    let id = open(&mut app);
    send(&mut app, Event::Preview(route.clone(), id, page(50, true)));
    step(&mut host, &mut app);
    app.0.start("Para volar bajo", uri, &l.tracks, 3);
    app.0.v.pending_at = Some(StartAt::Any(299));
    app.0.player.set_shuffle(false);
    step(&mut host, &mut app);
    shot(&host, "lista-espera.png");
    assert!(app.0.v.pending_play.is_some() && !app.0.audio.shuffle && asked(&app).is_none());
    send(&mut app, Event::Page(route.clone(), id, Ok(page(300, false))));
    step(&mut host, &mut app);
    let (last, order) = asked(&app).expect("nothing plays");
    assert!(app.0.audio.shuffle, "not mixed");
    assert_eq!((app.0.v.sent.uri.as_str(), last.as_str()), (uri, "spotify:track:demo149"));
    assert_eq!(order["options"]["skip_to"]["track_uri"], "spotify:track:demo149");

    // What comes late stays out.
    send(&mut app, Event::Preview(route.clone(), id, page(50, true)));
    step(&mut host, &mut app);
    assert!(app.0.v.preview.is_none());

    // A change while the rest loads: the whole list is asked for again.
    let id = open(&mut app);
    send(&mut app, Event::Preview(route.clone(), id, page(50, true)));
    step(&mut host, &mut app);
    app.0.change(&mut host.ctx, changes::Change::Add(uri.into(), song(0), None));
    assert!(!app.0.loading.contains_key(&route));
    app.0.start("Para volar bajo", uri, &l.tracks, 3);
    app.0.finish_change(Ok(changes::Done::Saved));
    assert!(app.0.loading.contains_key(&route) && app.0.v.pending_play.is_some());

    // If the rest never comes, the few songs do not pass for the list.
    let id = open(&mut app);
    send(&mut app, Event::Preview(route.clone(), id, page(50, true)));
    step(&mut host, &mut app);
    send(&mut app, Event::Page(route.clone(), id, Err("Request timed out. Try again.")));
    step(&mut host, &mut app);
    assert!(app.0.shown(&route).is_none());
}

/// The song from before waits, paused at its second, and goes on from there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the demo session"]
async fn the_last_song_waits_paused() {
    let session = AuthSession::from_default().await.expect("demo session");
    let fresh = || {
        let mut desk = Desk::open_session(session.clone(), false);
        (desk.extra.soloist, desk.extra.player_settled, desk.prefs.shuffle) = (Some(true), true, false);
        desk
    };
    let list: Vec<_> = (0..5).map(song).collect();
    let mut desk = fresh();
    assert!(desk.remember(1).is_none(), "nothing plays");
    desk.start("Para volar bajo", "spotify:playlist:demo", &list, 2);
    desk.audio = desk.current_audio();
    Arc::make_mut(&mut desk.audio).position_ms = 61_000;
    desk.v.soloist.device_id = "pc".into();
    let last = desk.remember(50_000).unwrap();
    let last: last::Last = serde_json::from_slice(&serde_json::to_vec(&last).unwrap()).unwrap();

    let mut desk = fresh();
    desk.recall(last.clone());
    desk.audio = desk.current_audio();
    let a = desk.audio.clone();
    assert_eq!(a.now_playing.as_ref().map(|t| &t.uri), Some(&list[2].uri));
    assert!(a.paused && !a.is_playing() && a.position_ms == 61_000);
    assert_eq!((a.context_uri.as_str(), a.upcoming.len()), ("spotify:playlist:demo", 2));
    assert!(desk.v.starting.is_none(), "it plays by itself");
    desk.toggle();
    let command = desk.v.starting.as_ref().and_then(|s| s.command.clone()).expect("nothing plays");
    assert_eq!(command["options"]["seek_to"], 61_000);
    assert_eq!(command["options"]["skip_to"]["track_uri"], list[2].uri.as_str());

    // Another device took its place for a moment, and is quiet again.
    let mut desk = fresh();
    desk.recall(last.clone());
    desk.v.parked = None;
    desk.audio = desk.current_audio();
    assert!(desk.audio.now_playing.is_none());
    desk.pages.insert(Route::item(LIKED), Arc::new(Page::List(PlaylistPage {
        uri: LIKED.into(), tracks: vec![song(9)], ..Default::default()
    })));
    desk.toggle();
    let start = desk.v.starting.as_ref().expect("nothing plays");
    assert_eq!(start.track.uri, list[2].uri, "it began with the first liked song");
    assert_eq!(start.position_ms, 61_000);

    // Songs added meanwhile wait for Soloist, and the list goes whole.
    let mut desk = fresh();
    desk.recall(last.clone());
    desk.queue_track_active(&song(7), false).unwrap();
    desk.queue_track_active(&song(8), true).unwrap();
    desk.audio = desk.current_audio();
    let coming: Vec<_> = desk.audio.upcoming.iter().map(|u| u.track.uri.clone()).collect();
    assert_eq!(coming, [song(8), song(7), list[3].clone(), list[4].clone()].map(|t| t.uri));
    desk.skip(1);
    let start = desk.v.starting.as_ref().unwrap();
    let command = start.command.clone().unwrap();
    assert!(command["context"]["url"].as_str().unwrap().contains("spotify:playlist:demo"));
    assert_eq!(command["options"]["skip_to"]["track_uri"], list[2].uri.as_str());
    assert_eq!(desk.v.queued.len(), 2, "nothing is lost before it plays");

    // Heard on the phone since, which is closed now.
    let mut desk = fresh();
    desk.recall(last.clone());
    let at = |ms: i64, playing: bool, device: &str| connect::ClusterView {
        active_device_id: device.into(),
        player: connect::RemotePlayerView {
            context_uri: "spotify:album:demo7".into(),
            track: connect::RemoteTrackView { uri: list[4].uri.clone(), ..Default::default() },
            timestamp_ms: ms,
            position_ms: 9_000,
            duration_ms: 100_000,
            playback_speed: 1.,
            is_playing: true,
            is_paused: !playing,
            ..Default::default()
        },
        ..Default::default()
    };
    desk.v.connect.connected = true;
    desk.v.connect.cluster = Some(at(55_000, false, ""));
    assert!(!desk.newer_elsewhere(), "the file is as new");
    // Closed in the middle of a song, the servers think that it still plays
    // here, and Soloist did not say its name yet.
    desk.v.connect.cluster = Some(at(90_000, true, "pc"));
    assert!(desk.v.soloist.device_id.is_empty() && !desk.newer_elsewhere());
    desk.hosted_tick(None);
    assert!(desk.v.parked.is_some(), "it is gone");
    // The same song, not further than here.
    let mut same = at(90_000, false, "");
    same.player.track.uri = list[2].uri.clone();
    desk.v.connect.cluster = Some(same.clone());
    assert!(!desk.newer_elsewhere(), "it loses the second");
    same.player.position_ms = 70_000;
    desk.v.connect.cluster = Some(same);
    assert!(desk.newer_elsewhere());
    desk.v.connect.cluster = Some(at(90_000, true, "phone"));
    assert!(!desk.newer_elsewhere(), "it still plays there");
    desk.hosted_tick(None);
    assert!(desk.v.parked.is_none(), "it hides the phone");
    for (playing, device) in [(false, "phone"), (true, "")] {
        let mut desk = fresh();
        desk.recall(last.clone());
        desk.v.connect.connected = true;
        desk.v.connect.cluster = Some(at(90_000, playing, device));
        assert!(desk.newer_elsewhere());
        desk.recall_newer();
        let shown = |d: &Desk| d.v.parked.as_ref().map(|p| (p.track.uri.clone(), p.shown.position_ms));
        assert_eq!(shown(&desk), Some((list[2].uri.clone(), 61_000)), "without its name");
        desk.v.remote_tracks.insert(list[4].uri.clone(), list[4].clone());
        desk.recall_newer();
        assert_eq!(shown(&desk), Some((list[4].uri.clone(), 9_000)));
        assert!(!desk.newer_elsewhere(), "again and again");
        // What the listener chooses stays.
        desk.single(&list[0]);
        assert!(!desk.newer_elsewhere());
    }
}

/// A radio that takes long does not replace what was chosen meanwhile.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and the demo session"]
async fn a_late_radio_stays_out() {
    struct Bare(Desk);
    impl App for Bare {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            self.0.tick(ctx);
        }
    }
    let mut host = Headless::new(760, 540, 1.).unwrap();
    let session = AuthSession::from_default().await.expect("demo session");
    let mut desk = Desk::open_session(session, false);
    desk.extra.soloist = Some(true);
    let mut app = Bare(desk);
    let going = |app: &Bare| app.0.v.starting.as_ref().map(|s| s.track.uri.clone());
    let answer = |host: &mut Headless, app: &mut Bare, request: u64, n: usize| {
        app.0.jobs.tx.send(Event::Radio(request, "Radio".into(), "spotify:artist:demo".into(), Ok(vec![song(n)]))).unwrap();
        for _ in 0..4 {
            app.0.soloist.adopt("demo", false);
            host.step(app, 0.05, &[]);
        }
    };
    // Something else was chosen.
    app.0.v.radio = Some(1);
    app.0.single(&song(0));
    answer(&mut host, &mut app, 1, 5);
    assert_eq!(going(&app), Some(song(0).uri));
    // Of two, the last one asked for.
    app.0.v.radio = Some(3);
    answer(&mut host, &mut app, 2, 5);
    assert_eq!(going(&app), Some(song(0).uri));
    answer(&mut host, &mut app, 3, 6);
    assert_eq!(going(&app), Some(song(6).uri));
    assert!(app.0.v.radio.is_none());
}

/// Songs from Spotify wait for Soloist, whichever way they are asked for. Files
/// that someone added to a list say why they do not play.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the demo session"]
async fn songs_wait_for_soloist() {
    let session = AuthSession::from_default().await.ok().expect("demo session");
    let fresh = || {
        let mut desk = Desk::open_session(session.clone(), false);
        (desk.extra.soloist, desk.prefs.shuffle) = (None, false);
        desk.player.set_volume(0.);
        assert!(!desk.v.guide.pairing());
        desk
    };
    let file = |n: usize| Track { uri: format!("spotify:local:none{n}"), ..song(n) };
    let list = [song(0), file(1), song(2), file(3)];
    type Ask = fn(&mut Desk, &[Track]);
    let asks: [Ask; 4] = [
        |d, l| d.start("List", "spotify:playlist:demo", l, 2),
        |d, l| d.single(&l[0]),
        |d, l| assert!(d.queue_track_active(&l[0], false).is_err()),
        |d, l| assert!(d.queue_track_active(&l[0], true).is_err()),
    ];
    for (n, ask) in asks.into_iter().enumerate() {
        let mut desk = fresh();
        ask(&mut desk, &list);
        assert!(desk.v.guide.pairing(), "{n}: no guide");
        std::thread::sleep(Duration::from_millis(60));
        assert!(desk.player.snapshot().now_playing.is_none(), "{n}: it reached the player");
    }
    // Set up, the same song goes to Soloist and there is no guide.
    let ready = || {
        let mut desk = fresh();
        desk.extra.soloist = Some(true);
        desk
    };
    let going = |desk: &Desk| desk.v.starting.as_ref().map(|s| s.track.uri.clone());
    let mut desk = ready();
    desk.start("List", "spotify:playlist:demo", &list, 2);
    assert!(!desk.v.guide.pairing() && desk.v.notice.is_none());
    assert_eq!(going(&desk).as_deref(), Some(list[2].uri.as_str()));
    // What was chosen for it is kept, also once it no longer plays here.
    desk.v.snapshot_ready = true;
    desk.toggle_shuffle_active();
    desk.set_repeat_active(RepeatMode::Track);
    std::thread::sleep(Duration::from_millis(60));
    desk.v.starting = None;
    desk.unsaved();
    assert!(desk.prefs.shuffle && desk.prefs.repeat == "track");
    // A file gives way to the next song. By itself there is nothing to play.
    let mut desk = ready();
    desk.start("List", "spotify:playlist:demo", &list, 1);
    assert!(desk.v.notice.is_some());
    assert_eq!(going(&desk).as_deref(), Some(list[2].uri.as_str()));
    let alone: [Ask; 3] = [
        |d, l| d.start("List", "spotify:playlist:demo", &l[1..2], 0),
        |d, l| d.single(&l[1]),
        |d, l| d.v.notice = d.queue_track_active(&l[1], false).err(),
    ];
    for ask in alone {
        let mut desk = ready();
        ask(&mut desk, &list);
        assert!(desk.v.notice.is_some() && going(&desk).is_none() && !desk.v.guide.pairing());
    }
}

/// The app is not reachable from the guide, but a new version and the way out
/// of an account that cannot play are.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and the demo session"]
async fn the_guide_is_no_trap() {
    struct Bare(Desk, ImageId);
    impl App for Bare {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            self.0.tick(ctx);
            // It waits for the phone, which an account without Premium cannot do.
            self.0.v.soloist.state = soloist::State::Pairing;
            self.0.shell(ctx, self.1);
            assert!(!matches!(self.0.update_tick(Some(ctx.time)), updater::Tick::Restart));
        }
    }
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let light = glow(&mut host.ctx);
    let session = AuthSession::from_default().await.ok().expect("demo session");
    let mut desk = Desk::open_session(session, false);
    (desk.extra.soloist, desk.extra.player_settled, desk.news) = (Some(true), false, None);
    desk.extra.reduce = false;
    desk.open_guide();
    desk.updater = updater::tests::found(false);
    let mut app = Bare(desk, light);
    let shot = |host: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    let click = |host: &mut Headless, app: &mut Bare, pos| {
        host.step(app, 0.03, &[E::PointerMoved(pos)]);
        host.step(app, 0.03, &[E::PointerDown]);
        host.step(app, 0.03, &[E::PointerUp]);
    };
    host.settle(&mut app, 0.6);
    assert!(app.0.updater.visible(), "the new version does not show");
    shot(&host, "guia-version.png");
    let now = host.ctx.time;
    app.0.updater.dismiss(now);
    host.settle(&mut app, 0.6);
    assert!(!app.0.updater.visible(), "it comes back by itself");
    shot(&host, "guia-app.png");

    let leave = vec2(550. - 390. + 90., 380. + 8. + 280. - 58.);
    click(&mut host, &mut app, leave);
    host.settle(&mut app, 0.4);
    assert!(matches!(app.0.v.menu, Some(menus::Menu::Logout)));
    for language in i18n::Language::ALL {
        i18n::set(language);
        host.settle(&mut app, 0.1);
        shot(&host, &format!("guia-salir-{language:?}.png"));
    }
    i18n::set(i18n::Language::English);
    click(&mut host, &mut app, vec2(430., 425.));
    host.settle(&mut app, 0.4);
    assert!(app.0.v.menu.is_none() && !app.0.v.logout && app.0.v.guide.pairing());
    click(&mut host, &mut app, leave);
    host.settle(&mut app, 0.4);
    click(&mut host, &mut app, vec2(660., 425.));
    host.settle(&mut app, 0.4);
    assert!(app.0.v.logout);
}

/// The taskbar's heart with the window minimized: nothing is drawn meanwhile.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the demo session"]
async fn likes_go_on_while_minimized() {
    let desk = &mut Desk::new(AuthSession::from_default().await.ok().expect("demo session"));
    assert_eq!(desk.jobs.user, "");
    let plays = |desk: &mut Desk, n: usize| {
        let mut state = (*desk.audio).clone();
        state.now_playing = Some(song(n));
        desk.audio = Arc::new(state);
    };
    let liked = Route::item(LIKED);
    let (a, b) = (song(0).uri, song(1).uri);
    desk.likes.clear();
    desk.pages.remove(&liked);
    plays(desk, 0);
    #[cfg(windows)]
    assert_eq!(desk.playing_liked(), None, "nobody knows yet");
    desk.like_playing();
    assert!(desk.pending.is_none() && desk.likes.is_empty());

    desk.pages.insert(liked.clone(), Arc::new(Page::List(PlaylistPage {
        uri: LIKED.into(), ..Default::default()
    })));
    desk.like_playing();
    assert!(desk.pending.is_some() && desk.saved(&a));
    // Whatever else arrives keeps its place for the window.
    desk.jobs.send(Event::Saved("first".into(), 0, true));
    desk.jobs.send(Event::Changed(Ok(changes::Done::Saved)));
    desk.jobs.send(Event::Saved("second".into(), 0, true));
    desk.finish_edits();
    assert!(desk.pending.is_none() && desk.saved(&a));
    let held: Vec<_> = desk.held.iter().filter_map(|e| match e {
        Event::Saved(u, ..) => Some(u.as_str()),
        _ => None,
    }).collect();
    assert_eq!(held, ["first", "second"]);

    // The next song at once. The one that fails goes back.
    plays(desk, 1);
    desk.like_playing();
    assert!(desk.pending.is_some() && desk.saved(&b));
    desk.jobs.send(Event::Changed(Err("no")));
    desk.finish_edits();
    assert!(desk.saved(&a) && !desk.saved(&b));
}

/// The video button works with Canvas off, and says when there is no video.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and the demo session"]
async fn the_video_button_turns_canvas_on() {
    use rust_glass::input::Event as E;
    let mut host = Headless::new(1280, 800, 1.).unwrap();
    host.ctx.theme.dark = true;
    let light = glow(&mut host.ctx);
    let desk = Desk::new(AuthSession::from_default().await.ok().expect("demo session"));
    assert_eq!(desk.jobs.user, "");
    let mut app = Show(desk, light, false);
    app.0.news = None;
    app.0.extra.player_settled = true;
    app.0.extra.canvas = false;
    app.0.v.expanded = true;
    for _ in 0..40 { host.step(&mut app, 0.05, &[]); }
    assert!(app.0.movie.available.is_none());
    let press = |host: &mut Headless, app: &mut Show| {
        for e in [E::PointerMoved(vec2(1060., 74.)), E::PointerDown, E::PointerUp] {
            host.step(app, 0.05, &[e]);
        }
    };
    press(&mut host, &mut app);
    assert!(app.0.extra.canvas, "the button does nothing");
    assert!(app.0.v.expanded && app.0.v.stage.mode == 0 && app.0.movie.asked);
    // Spotify's answer, instead of the network that isn't there.
    let answer = |host: &mut Headless, app: &mut Show, found| {
        let m = &mut app.0.movie;
        let token = m.next_token();
        m.meta_task = Some(tokio::spawn(async {}));
        app.0.jobs.send(Event::Canvas(m.uri.clone(), token, Ok(found)));
        for _ in 0..5 { host.step(app, 0.05, &[]); }
    };
    answer(&mut host, &mut app, None);
    assert!(app.0.movie.available == Some(false) && !app.0.movie.asked);
    // Now it is known: off again, the button no longer answers.
    app.0.extra.canvas = false;
    press(&mut host, &mut app);
    assert!(!app.0.extra.canvas);
    // With a video, reaching for the button is enough to fetch it. Not to show it.
    host.step(&mut app, 0.05, &[E::PointerMoved(vec2(640., 660.))]);
    host.step(&mut app, 0.05, &[]);
    answer(&mut host, &mut app, Some(canvas::CanvasInfo::default()));
    assert!(app.0.movie.available == Some(true) && app.0.movie.task.is_none());
    host.step(&mut app, 0.05, &[E::PointerMoved(vec2(1060., 74.))]);
    host.step(&mut app, 0.05, &[]);
    assert!(app.0.movie.near && app.0.movie.task.is_some() && !app.0.extra.canvas);
    host.step(&mut app, 0.05, &[E::PointerMoved(vec2(640., 660.))]);
    host.step(&mut app, 0.05, &[]);
    assert!(app.0.movie.task.is_none(), "it goes on without a reason");
}

/// Off, the equalizer shows its curve and nothing but the switch answers.
/// Writes pictures to FLYWAVE_SETUP_SHOTS, if there is one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and the demo session"]
async fn the_equalizer_answers_only_when_on() {
    use rust_glass::input::Event as E;
    struct Card(Show);
    impl App for Card {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let area = Rect::from_min_size(vec2(20., 20.), vec2(1000., 520.));
            let id = Id::new("card");
            let layer = ctx.layer(id, Order::Window);
            let mut ui = Ui::new(ctx, layer, id, area);
            self.0 .0.equalizer(&mut ui);
        }
    }
    let (w, h) = (1040, 560);
    let mut host = Headless::new(w, h, 1.).unwrap();
    host.ctx.theme.dark = true;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let light = glow(&mut host.ctx);
    let desk = Desk::new(AuthSession::from_default().await.unwrap_or_else(|_| panic!("no demo session")));
    assert_eq!(desk.jobs.user, "");
    i18n::set(i18n::Language::Spanish);
    let mut app = Card(Show(desk, light, false));
    let e = &mut app.0 .0.extra;
    (e.eq_enabled, e.eq_pro, e.eq_gains) = (false, false, [6., 4., 3., 1., 0., 0.]);
    let mut click = |app: &mut Card, x: f32, y: f32, name: &str| {
        for e in [E::PointerMoved(vec2(x, y)), E::PointerDown, E::PointerUp, E::PointerMoved(vec2(5., 5.))] {
            host.step(app, 0.05, &[e]);
        }
        for _ in 0..40 {
            host.step(app, 0.05, &[]);
        }
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                .save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
        }
    };
    let (band, reset, switch) = (vec2(450., 160.), vec2(950., 97.), vec2(975., 51.));
    let off = app.0 .0.extra.clone();
    click(&mut app, band.x, band.y, "eq-apagado");
    click(&mut app, reset.x, reset.y, "eq-apagado");
    let e = &app.0 .0.extra;
    assert!(!e.eq_enabled && e.eq_gains == off.eq_gains, "{:?}", e.eq_gains);
    click(&mut app, switch.x, switch.y, "eq-encendido");
    assert!(app.0 .0.extra.eq_enabled && app.0 .0.extra.eq_gains == off.eq_gains);
    click(&mut app, band.x, band.y, "eq-movido");
    let e = &app.0 .0.extra;
    assert!(e.eq_gains != off.eq_gains && e.eq_gains.iter().any(|g| *g > 6.), "{:?}", e.eq_gains);
    click(&mut app, reset.x, reset.y, "eq-plano");
    assert_eq!(app.0 .0.extra.eq_gains, [0.; 6]);
    click(&mut app, switch.x, switch.y, "eq-apagado-plano");
    assert!(!app.0 .0.extra.eq_enabled);
}

/// Each picture of the video leaves memory once it was shown, and the video
/// goes on the same from the GPU.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU and the demo session"]
async fn a_shown_video_leaves_memory() {
    let mut host = Headless::new(1280, 800, 1.).unwrap();
    host.ctx.theme.dark = true;
    let light = glow(&mut host.ctx);
    let desk = Desk::new(AuthSession::from_default().await.unwrap_or_else(|_| panic!("no demo session")));
    assert_eq!(desk.jobs.user, "");
    let mut app = Show(desk, light, false);
    app.0.news = None;
    app.0.extra.player_settled = true;
    app.0.extra.canvas = true;
    app.0.v.expanded = true;
    for _ in 0..60 { host.step(&mut app, 0.05, &[]); }
    let size = (worker::VW * worker::VH * 3 / 2) as usize;
    let data: Vec<_> = [40u8, 90, 140, 190].map(|n| Arc::new(vec![n; size])).into();
    let memory: Vec<_> = data.iter().map(Arc::downgrade).collect();
    app.0.movie.video_loaded(host.ctx.time, data);
    // The middle of the picture, where nothing else is drawn.
    let mut look = |app: &mut Show| {
        host.step(app, 1. / worker::FPS, &[]);
        let light = app.0.movie.light().expect("no light");
        let at = (300 * 1280 + 640) * 4;
        (host.pixels()[at..at + 3].to_vec(), light, host.info.gpu.redrawn_px)
    };
    look(&mut app);
    assert!(memory[0].upgrade().is_none() || memory[1].upgrade().is_none());
    for _ in 0..7 { look(&mut app); }
    assert!(memory.iter().all(|m| m.upgrade().is_none()), "still in memory");
    let first: Vec<_> = (0..4).map(|_| look(&mut app)).collect();
    let second: Vec<_> = (0..4).map(|_| look(&mut app)).collect();
    // The light over the video moves on its own, by a shade or two.
    let apart = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    for i in 0..4 {
        assert!(apart(&first[i].0, &second[i].0) <= 2, "another picture");
        assert_eq!(first[i].1, second[i].1, "another light");
        assert!(apart(&first[i].0, &first[(i + 1) % 4].0) > 10, "the video stands still");
        assert!(second[i].2 > 0);
    }
    app.0.movie.release_video(&mut host.ctx);
    assert!(app.0.movie.frames.is_empty() && app.0.movie.light().is_none());
}

/// What can be asked of the song from before while it waits: its queue, its list
/// in an order of the listener's own, and another device.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the demo session"]
async fn the_waiting_song_takes_orders() {
    let session = AuthSession::from_default().await.expect("demo session");
    let fresh = || {
        let mut desk = Desk::open_session(session.clone(), false);
        (desk.extra.soloist, desk.extra.player_settled, desk.prefs.shuffle) = (Some(true), true, false);
        desk
    };
    let list: Vec<_> = (0..12).map(song).collect();
    let uri = "spotify:playlist:demo";
    let mut desk = fresh();
    desk.start("Lista", uri, &list, 2);
    desk.audio = desk.current_audio();
    Arc::make_mut(&mut desk.audio).position_ms = 61_000;
    let mut last = desk.remember(50_000).unwrap();
    last.next.truncate(3);
    let command = |d: &Desk| d.v.starting.as_ref().and_then(|s| s.command.clone()).expect("nothing plays");

    // Queue, and Next before play.
    let mut desk = fresh();
    desk.recall(last.clone());
    desk.queue_track_active(&song(7), false).unwrap();
    desk.queue_track_active(&song(8), true).unwrap();
    desk.audio = desk.current_audio();
    let coming: Vec<_> = desk.audio.upcoming.iter().map(|u| u.track.uri.clone()).collect();
    assert_eq!(coming, [song(8), song(7), song(3), song(4), song(5)].map(|t| t.uri));
    desk.skip(1);
    let c = command(&desk);
    assert!(c["context"]["url"].as_str().unwrap().contains(uri), "{c}");
    assert_eq!(c["options"]["skip_to"]["track_uri"], song(2).uri.as_str());
    assert_eq!(desk.v.queued.len(), 2);
    // A song of the list, past the queue.
    let mut desk = fresh();
    desk.recall(last.clone());
    desk.queue_track_active(&song(7), false).unwrap();
    desk.audio = desk.current_audio();
    assert!(desk.play_upcoming_hosted(2));
    assert_eq!(command(&desk)["options"]["skip_to"]["track_uri"], song(4).uri.as_str());
    assert_eq!(desk.v.queued.len(), 1);

    // In an order of the listener's own the list is asked for, and waited for.
    let mut desk = fresh();
    desk.extra.playlist_sort.insert(uri.into(), PlaylistSortSetting::new(PlaylistSort::Title));
    desk.recall(last.clone());
    let route = Route::item(uri);
    assert!(desk.loading.contains_key(&route), "it is not asked for");
    desk.toggle();
    assert!(desk.v.starting.is_none() && desk.current_audio().audio_loading, "it does not wait");
    desk.toggle();
    assert!(!desk.current_audio().audio_loading, "a second press is a pause");
    desk.toggle();
    desk.loading.remove(&route);
    desk.pages.insert(route, Arc::new(Page::List(PlaylistPage { uri: uri.into(), tracks: list.clone(), ..Default::default() })));
    desk.hosted_tick(None);
    let c = command(&desk);
    assert_eq!(c["context"]["pages"][0]["tracks"].as_array().map(Vec::len), Some(12), "it is cut short");
    assert_eq!(c["options"]["seek_to"], 61_000);
    // One in Spotify's order needs nothing.
    let mut desk = fresh();
    desk.recall(last.clone());
    assert!(!desk.loading.contains_key(&Route::item(uri)));
    desk.toggle();
    assert!(command(&desk)["context"]["url"].is_string());

    // To another device.
    let mut desk = fresh();
    assert!(!desk.send_waiting("phone", 1.), "there is nothing to send");
    desk.recall(last.clone());
    desk.queue_track_active(&song(7), false).unwrap();
    assert!(desk.send_waiting("phone", 1.));
    assert!(desk.v.parked.is_some() && desk.v.starting.is_none());
    assert_eq!(desk.v.connect_pending, Some(("phone".into(), 1.)));
    // The queue waits here until the other device has the song.
    let cluster = |device: &str, uri: &str| connect::ClusterView {
        active_device_id: device.into(),
        player: connect::RemotePlayerView {
            track: connect::RemoteTrackView { uri: uri.into(), ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    };
    desk.v.connect.connected = true;
    desk.hosted_tick(None);
    assert_eq!(desk.v.queued.len(), 1, "the queue is lost if it does not answer");
    desk.v.connect.cluster = Some(cluster("phone", &song(2).uri));
    desk.hosted_tick(None);
    assert!(desk.v.queued.is_empty() && desk.v.parked.is_none() && desk.v.connect_pending.is_none());
    assert!(desk.v.started);
    // One that was in use shows its old song until it takes this one.
    let mut desk = fresh();
    desk.v.connect.connected = true;
    desk.recall(last.clone());
    desk.queue_track_active(&song(7), false).unwrap();
    desk.v.connect.cluster = Some(cluster("phone", &song(9).uri));
    assert!(desk.send_waiting("phone", 1.));
    desk.hosted_tick(None);
    assert!(desk.v.queued.len() == 1 && desk.v.parked.is_some(), "it did not get there yet");
    desk.v.connect.cluster = Some(cluster("phone", &song(2).uri));
    desk.hosted_tick(None);
    assert!(desk.v.queued.is_empty() && desk.v.parked.is_none());
}
