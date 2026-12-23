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
        chrome::draw_controls(ctx, false, self.2);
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
    desk.player.set_auto_advance(false);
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
