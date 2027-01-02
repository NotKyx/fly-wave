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

/// The places with corners of their own, in both themes.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn theme_pictures() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (w, h) = (1440, 860);
    let (mut host, mut app, list) = stage(w, h, 1., &covers).await;
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    for (look, sharp, dark, plain) in
        [("fly", false, false, false), ("recto", true, false, false), ("negro", true, true, true)]
    {
        (app.0.extra.sharp, app.0.extra.dark, app.0.extra.plain) = (sharp, dark, plain);
        let mut shot = |app: &mut Show, name: &str| {
            for _ in 0..40 {
                host.step(app, 0.05, &[]);
            }
            image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                .save(dir.join(format!("{look}-{name}.png"))).unwrap();
        };
        app.0.go(Route::home());
        shot(&mut app, "inicio");
        app.0.v.pane = Pane::Queue;
        app.0.v.menu = Some(menus::Menu::track(song(1), None));
        app.0.v.menu_pos = vec2(620., 300.);
        shot(&mut app, "menu");
        app.0.v.menu = Some(menus::Menu::Logout);
        shot(&mut app, "aviso");
        app.0.v.menu = None;
        app.0.v.pane = Pane::None;
        app.0.go(list.clone());
        shot(&mut app, "lista");
        app.0.go(Route::home());
        app.0.dj_example(0., "algo tranquilo para la tarde", "Bajemos las revoluciones.");
        shot(&mut app, "dj");
        app.0.dj.open = false;
        app.0.v.expanded = true;
        shot(&mut app, "completa");
        app.0.show_mode(1, 0.);
        shot(&mut app, "letra");
        app.0.show_mode(0, 0.);
        app.0.v.expanded = false;
    }
    app.0.updater.pretend_unreachable();
    // Chosen in Settings, there and back.
    (app.0.extra.sharp, app.0.extra.dark, app.0.extra.plain) = (false, false, false);
    app.0.go(Route::Settings);
    let mut then = |app: &mut Show, events: &[E], name: &str| {
        for e in events {
            host.step(app, 0.05, std::slice::from_ref(e));
        }
        for _ in 0..40 {
            host.step(app, 0.05, &[]);
        }
        image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
            .save(dir.join(format!("ajustes-{name}.png"))).unwrap();
        app.0.extra.sharp
    };
    let down = || E::Scroll(vec2(0., -420.));
    let click = |x: f32| [E::PointerMoved(vec2(x, 357.)), E::PointerDown, E::PointerUp];
    then(&mut app, &[], "arriba");
    for name in ["1", "2", "3"] {
        then(&mut app, &[E::PointerMoved(vec2(700., 450.)), down()], name);
    }
    assert!(then(&mut app, &click(1333.), "minimalista"), "nothing was chosen");
    then(&mut app, &[E::PointerMoved(vec2(700., 450.)), E::Scroll(vec2(0., 420.))], "ecualizador");
    then(&mut app, &[down()], "vuelta");
    assert!(!then(&mut app, &click(1201.), "fly"));
    assert!(matches!(wing(30.), Corner::Wing { .. }));
    // The way out when GitHub does not answer.
    then(&mut app, &[E::PointerMoved(vec2(700., 450.)), E::Scroll(vec2(0., -9000.))], "final");
}

/// The menu of the photo and the listener's own page, also while they load,
/// when Spotify does not answer and in a small window.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn my_page_pictures() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    for (size, w, h) in [("grande", 1440, 860), ("chica", 900, 640)] {
        let (mut host, mut app, _) = stage(w, h, 1., &covers).await;
        let me = Route::User("spotify:user:demo".into());
        let person = |name: &str| Card {
            uri: format!("spotify:user:{name}"), subtitle: "Profile".into(), art: ImageSet::default(),
            ..card(EntityKind::Artist, "p", name, "", 0)
        };
        app.0.pages.insert(me.clone(), Arc::new(Page::User(UserProfileView {
            uri: "spotify:user:demo".into(), username: "demo".into(), display_name: "Fly Labs".into(),
            image: art(99), followers: 26, following: 113, is_current_user: true,
            public_playlists: vec![card(EntityKind::Playlist, "p", "Para volar bajo", "Fly Labs", 0)],
            total_public_playlists: 1, followers_list: vec![person("ana"), person("beto")],
            ..Default::default()
        })));
        let month = |n: usize| Arc::new(Page::Month(flywave_core::month::Month {
            artists: (0..n).map(|i| card(EntityKind::Artist, "artista", SONGS[i].1, "Artist", i)).collect(),
            songs: (0..n).map(song).collect(),
        }));
        host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
        let mut shot = |app: &mut Show, name: &str| {
            for _ in 0..40 {
                host.step(app, 0.05, &[]);
            }
            image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                .save(dir.join(format!("{size}-{name}.png"))).unwrap();
        };
        app.0.v.me_open = true;
        shot(&mut app, "menu-espera");
        app.0.pages.insert(Route::Month, month(12));
        shot(&mut app, "menu");
        app.0.go(me);
        assert!(!app.0.v.me_open, "the menu stays over another page");
        shot(&mut app, "perfil");
        let Some(Page::User(p)) = app.0.pages.get(&app.0.route).map(|p| p.as_ref().clone()) else { panic!() };
        app.0.edit_me(&mut Context::default(), &p);
        shot(&mut app, "perfil-editar");
        app.0.v.menu = None;
        app.0.pages.remove(&Route::Month);
        shot(&mut app, "perfil-espera");
        app.0.errors.insert(Route::Month, "Sin conexión.");
        shot(&mut app, "perfil-fallo");
        app.0.errors.clear();
        app.0.pages.insert(Route::Month, month(2));
        shot(&mut app, "perfil-poco");
    }
}

/// The window of a playlist's details and the menu that adds it to another.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn list_window_pictures() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (w, h) = (1180, 760);
    let (mut host, mut app, route) = stage(w, h, 1., &covers).await;
    let Some(Page::List(l)) = app.0.pages.get(&route).map(|p| p.as_ref().clone()) else { panic!() };
    let list = PlaylistPage { owner: "You".into(), ..l };
    app.0.pages.insert(route.clone(), Arc::new(Page::List(list.clone())));
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    app.0.go(route.clone());
    let mut shot = |app: &mut Show, name: &str, events: &[E], change: &mut dyn FnMut(&mut Desk, &mut Context)| {
        change(&mut app.0, &mut host.ctx);
        for e in events {
            host.step(app, 0.05, std::slice::from_ref(e));
        }
        for _ in 0..40 {
            host.step(app, 0.05, &[]);
        }
        image::RgbaImage::from_raw(w, h, host.pixels()).unwrap().save(dir.join(format!("lista-{name}.png"))).unwrap();
    };
    // Without a network every change fails sooner or later. Nobody listens to
    // that here, so that it does not depend on how fast the computer is.
    let (_quiet, answers) = mpsc::channel();
    app.0.rx = answers;
    // To keep a playlist of somebody else: three faces of one button.
    let theirs = Arc::new(Page::List(PlaylistPage { owner: "Ana".into(), ..list.clone() }));
    let mine = app.0.pages.insert(route.clone(), theirs).unwrap();
    let known = |d: &mut Desk, on| { d.v.membership.insert(list.uri.clone(), on); };
    let save = vec2(430., 379.);
    shot(&mut app, "guardar", &[], &mut |d, _| known(d, false));
    shot(&mut app, "recien", &[E::PointerMoved(save), E::PointerDown, E::PointerUp], &mut |_, _| ());
    assert!(app.0.pending.is_some() && app.0.v.just_kept.is_some(), "it is not pressed");
    app.0.pending = None;
    shot(&mut app, "guardado", &[E::PointerMoved(vec2(2., 700.))], &mut |d, _| known(d, true));
    assert!(app.0.v.just_kept.is_none());
    shot(&mut app, "quitar", &[E::PointerMoved(save)], &mut |_, _| ());
    app.0.pages.insert(route.clone(), mine);
    shot(&mut app, "portada", &[E::PointerMoved(vec2(400., 230.))], &mut |_, _| ());
    shot(&mut app, "editar-sin-saber", &[], &mut |d, ctx| d.edit_list(ctx, &list));
    let uri = list.uri.clone();
    shot(&mut app, "editar", &[], &mut |d, _| d.v.public_lists = Some(HashSet::from([uri.clone()])));
    // A photo of its own, saved with nothing else changed.
    let photo = covers.join("4.png");
    let click = |x: f32, y: f32| [E::PointerMoved(vec2(x, y)), E::PointerDown, E::PointerUp, E::PointerMoved(vec2(2., 700.))];
    shot(&mut app, "editar-foto", &[], &mut |d, ctx| d.photo_came(ctx, &uri, details::read(&photo).map(Some).ok_or(())));
    shot(&mut app, "guardada", &click(590. + 295. - 22. - 40., 380. + 183. - 22. - 20.), &mut |_, _| ());
    assert!(app.0.v.menu.is_none() && app.0.pending.is_some(), "it is not sent");
    let art = |d: &Desk| match d.pages.get(&route).map(AsRef::as_ref) {
        Some(Page::List(l)) => l.art.sources[0].url.clone(),
        _ => String::new(),
    };
    assert!(art(&app.0).starts_with("flywave:cover:"));
    // Spotify's old answer does not take it away, and no photo does.
    let mut late = Arc::new(Page::List(list.clone()));
    app.0.keep_covers(&mut late);
    assert!(matches!(late.as_ref(), Page::List(l) if l.art.sources[0].url.starts_with("flywave:cover:")));
    let said = app.0.finish_change(Ok(changes::Done::NoPhoto(uri.clone(), 1, 429))).unwrap().1;
    assert!(said.contains("429"), "{said}");
    assert_eq!(art(&app.0), list.art.sources[0].url);
    app.0.loading.clear();
    app.0.pages.insert(route.clone(), Arc::new(Page::List(list.clone())));
    shot(&mut app, "menu", &[], &mut |d, ctx| {
        d.popup(ctx, menus::Menu::Details(uri.clone(), list.title.clone(), true));
        d.v.menu_pos = vec2(420., 180.);
    });
}

/// The page of a Blend: to invite, to join, and when there is no room.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn blend_pictures() {
    use flywave_core::blend::{Invitation, Person, State};
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (w, h) = (1180, 760);
    let (mut host, mut app, _) = stage(w, h, 1., &covers).await;
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    let at = std::cell::Cell::new(None);
    let mut shot = |app: &mut Show, name: &str, change: &mut dyn FnMut(&mut Desk, &mut Context)| {
        change(&mut app.0, &mut host.ctx);
        if let Some(p) = at.take() {
            host.step(app, 0.05, &[E::PointerMoved(p)]);
        }
        for _ in 0..40 {
            host.step(app, 0.05, &[]);
        }
        image::RgbaImage::from_raw(w, h, host.pixels()).unwrap().save(dir.join(format!("fusion-{name}.png"))).unwrap();
    };
    let person = |name: &str| Person { uri: format!("spotify:user:{name}"), name: name.into(), photo: String::new() };
    let page = |state, n: usize| Arc::new(Page::Blend(Invitation {
        state,
        people: ["Ana", "Beto", "Caro", "Dani"][..n].iter().map(|n| person(n)).collect(),
        playlist: (state == State::Joined).then(|| "spotify:playlist:b".into()),
        ..Default::default()
    }));
    let of = |id: &str| Route::Blend(id.into());
    shot(&mut app, "menu", &mut |d, ctx| {
        d.popup(ctx, menus::Menu::Create);
        d.v.menu_pos = vec2(226., 296.);
        ctx.request_repaint();
    });
    at.set(Some(vec2(400., 400.)));
    shot(&mut app, "menu-encima", &mut |_, _| ());
    at.set(Some(vec2(2., 300.)));
    shot(&mut app, "invitar", &mut |d, _| {
        d.v.menu = None;
        d.pages.insert(of(""), page(State::Pending, 0));
        d.go(of(""));
    });
    shot(&mut app, "copiada", &mut |d, ctx| {
        d.v.blend_busy = true;
        d.blend_link_came(ctx, Ok("https://open.spotify.com/blend/taste-match/demo".into()));
        assert!(d.v.blend_link.is_some() && !d.v.blend_busy);
    });
    // Somebody joined: the library has the playlist, and the page goes to it.
    shot(&mut app, "lista", &mut |d, ctx| {
        let mut now = library();
        now.items.insert(0, LibraryItem {
            uri: "spotify:playlist:b".into(), kind: LibraryKind::Playlist, name: "Ana + Fly Labs".into(),
            subtitle: "Spotify".into(), ..Default::default()
        });
        let now = Page::Library(now);
        d.blend_ready(ctx, &now);
        assert_eq!(d.route, Route::item("spotify:playlist:b"));
        // Also when Spotify said before that it was not saved.
        d.v.membership.insert("spotify:playlist:b".into(), false);
        assert!(!d.saved("spotify:playlist:b"));
        d.pages.insert(Route::library(), Arc::new(now));
        assert!(d.saved("spotify:playlist:b"));
        // Taken out here, it stays out while the library is behind.
        d.v.taken_out.insert("spotify:playlist:b".into());
        assert!(!d.saved("spotify:playlist:b"));
        d.v.taken_out.clear();
    });
    for (id, state, n) in [("a", State::Ready, 1), ("b", State::Ready, 4), ("c", State::Full, 1), ("d", State::Joined, 2)] {
        shot(&mut app, id, &mut |d, _| {
            d.pages.insert(of(id), page(state, n));
            d.go(Route::link(&format!("Ana: https://open.spotify.com/blend/taste-match/{id}?si=x")).unwrap());
        });
    }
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
            let mut areas = Vec::new();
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
                areas.push(host.info.gpu.redrawn_px / 1000);
            }
            areas.sort_unstable();
            eprint!("{:4} kpx  ", areas[areas.len() / 2]);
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
    run("home and panel, cover", &mut |a, _| a.0.v.pane = Pane::Details);
    run("home and panel, video", &mut |a, t| {
        // Six seconds in which every picture is another one.
        let size = (worker::VW * worker::VH) as usize;
        let film = (0..120usize).map(|n| {
            let mut data: Vec<u8> = (0..size).map(|i| ((i % 288 + i / 288 + n * 5) % 220) as u8 + 16).collect();
            data.resize(size * 3 / 2, 128);
            Arc::new(data)
        });
        a.0.extra.canvas = true;
        a.0.movie.uri = song(0).uri;
        a.0.movie.video_loaded(t, film.collect());
    });
    run("list and panel, video", &mut |a, _| a.0.go(list.clone()));
    run("full screen, video", &mut |a, _| {
        a.0.v.pane = Pane::None;
        a.0.v.expanded = true;
    });
    run("full, video, no light", &mut |a, _| a.0.extra.plain = true);
    run("settings", &mut |a, _| {
        (a.0.extra.plain, a.0.v.expanded) = (false, false);
        a.0.extra.canvas = false;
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
    app.0.change(&mut host.ctx, changes::Change::Add(uri.into(), vec![song(0)], None));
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

/// The queue as the listener changes it: the cross, the drag and the button
/// that empties it, with pictures if there is a folder for them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and the demo session"]
async fn the_queue_takes_changes() {
    struct Live(Desk, ImageId);
    impl App for Live {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            self.0.loading.clear();
            self.0.tick(ctx);
            self.0.shell(ctx, self.1);
        }
    }
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let (w, h, scale) = (1860, 1230, 1.5);
    let (mut host, Show(mut desk, light, _), _) = stage(w, h, scale, &covers).await;
    let named = |n: usize, provider: &str| connect::RemoteTrackView {
        uri: song(n).uri, uid: format!("u{n}"), provider: provider.into(), ..Default::default()
    };
    let mut next: Vec<_> = [7, 8, 9].map(|n| named(n, "queue")).into();
    next.extend([1, 2, 3, 4, 5, 6].map(|n| named(n, "context")));
    desk.keep_names((0..12).map(song).collect::<Vec<_>>().iter());
    desk.extra.reduce = true;
    desk.v.pane = Pane::Queue;
    let mut app = Live(desk, light);
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(2., 300.))]);
    let desk = &mut app.0;
    desk.v.started = true;
    desk.v.connect.enabled = true;
    desk.v.connect.connected = true;
    let list = "spotify:playlist:demo";
    desk.v.connect.cluster = Some(connect::ClusterView {
        active_device_id: "phone".into(),
        player: connect::RemotePlayerView {
            context_uri: list.into(), track: named(0, "context"), next, duration_ms: 200_000,
            position_ms: 60_000, is_playing: true, is_paused: true, shuffle: true, ..Default::default()
        },
        devices: vec![connect::DeviceView { id: "phone".into(), name: "Phone".into(), is_active: true, can_play: true, ..Default::default() }],
        ..Default::default()
    });
    let mut shots = 0;
    let mut shot = |h: &Headless| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(w, 1230, h.pixels()).unwrap()
                .save(PathBuf::from(dir).join(format!("cola-{shots}.png"))).unwrap();
            shots += 1;
        }
    };
    let calm = |host: &mut Headless, app: &mut Live| for _ in 0..30 { host.step(app, 0.05, &[]) };
    let titles = |a: &Live| a.0.v.connect.cluster.as_ref().unwrap().player.next.iter()
        .map(|t| t.uri.trim_start_matches("spotify:track:demo").to_owned()).collect::<Vec<_>>().join(" ");
    calm(&mut host, &mut app);
    assert_eq!(titles(&app), "7 8 9 1 2 3 4 5 6");
    let row = |a: &Live, n: usize| {
        let uri = song(n).uri;
        a.0.v.right_targets.iter().rev().find_map(|(r, m)| match m {
            menus::Menu::Song(t, Some((from, _))) if t.uri == uri && from == menus::QUEUE => Some(*r),
            _ => None,
        }).expect("it is not in the queue")
    };
    // The cross of the second song, and not the song under it.
    let at = row(&app, 8);
    host.step(&mut app, 0.05, &[E::PointerMoved(at.center())]);
    calm(&mut host, &mut app);
    shot(&host);
    let cross = vec2(at.right() - 20., at.bottom() - 22.);
    host.step(&mut app, 0.05, &[E::PointerMoved(cross)]);
    host.step(&mut app, 0.05, &[E::PointerDown]);
    host.step(&mut app, 0.05, &[E::PointerUp]);
    calm(&mut host, &mut app);
    assert_eq!(titles(&app), "7 9 1 2 3 4 5 6");
    // The third of the list, dragged above the first.
    let (from, to) = (row(&app, 3).center(), row(&app, 1).center());
    host.step(&mut app, 0.05, &[E::PointerMoved(from)]);
    host.step(&mut app, 0.05, &[E::PointerDown]);
    for i in 1..=10 {
        host.step(&mut app, 0.05, &[E::PointerMoved(from.lerp(to - vec2(0., 12.), i as f32 / 10.))]);
    }
    shot(&host);
    host.step(&mut app, 0.05, &[E::PointerUp]);
    calm(&mut host, &mut app);
    assert_eq!(titles(&app), "7 9 3 1 2 4 5 6");
    // What the servers still say from before does not bring it back.
    app.0.queue_again();
    assert_eq!(titles(&app), "7 9 3 1 2 4 5 6");
    // Smart Shuffle marks its songs, and the button shows it.
    app.0.smart_demo(list, vec![song(2).uri, song(5).uri]);
    host.step(&mut app, 0.05, &[E::PointerMoved(vec2(2., 300.))]);
    calm(&mut host, &mut app);
    shot(&host);
    // Emptied, the list stays.
    let first = row(&app, 7);
    host.step(&mut app, 0.05, &[E::PointerMoved(vec2(first.right() - 24., first.top() - 16.))]);
    host.step(&mut app, 0.05, &[E::PointerDown]);
    host.step(&mut app, 0.05, &[E::PointerUp]);
    calm(&mut host, &mut app);
    assert_eq!(titles(&app), "3 1 2 4 5 6");
    shot(&host);
    // The DJ has the last word on its own songs.
    let player = &mut app.0.v.connect.cluster.as_mut().unwrap().player;
    player.context_uri = flywave_core::dj::URI.into();
    calm(&mut host, &mut app);
    assert_eq!(app.0.queue_change(), queue::Change::Nothing);
    app.0.queue_remove(&[0]);
    assert_eq!(titles(&app), "3 1 2 4 5 6");
}

/// Smart Shuffle from the button to its end, without asking Spotify.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the demo session"]
async fn smart_shuffle_comes_and_goes() {
    let session = AuthSession::from_default().await.ok().expect("demo session");
    let list = "spotify:playlist:demo";
    let ready = || {
        let mut desk = Desk::open_session(session.clone(), false);
        desk.extra.soloist = Some(true);
        desk.v.soloist.device_id = "pc".into();
        desk.v.connect_remote = "pc".into();
        let next = (1..12).map(|n| connect::RemoteTrackView {
            uri: song(n).uri, uid: format!("u{n}"), provider: "context".into(), ..Default::default()
        }).collect();
        desk.v.connect.cluster = Some(connect::ClusterView {
            active_device_id: "pc".into(),
            player: connect::RemotePlayerView { context_uri: list.into(), next, shuffle: true, ..Default::default() },
            ..Default::default()
        });
        let audio = Arc::make_mut(&mut desk.audio);
        (audio.context_uri, audio.shuffle, audio.now_playing) = (list.into(), true, Some(song(0)));
        desk
    };
    let added = |d: &Desk| d.v.connect.cluster.as_ref().unwrap().player.next.iter()
        .filter(|t| t.metadata.contains_key("provider")).map(|t| t.uri.clone()).collect::<Vec<_>>();
    let songs = || Some(["x", "y", "z"].map(|n| format!("spotify:track:{n}")).to_vec());
    let later = || std::thread::sleep(Duration::from_millis(650));
    let later_now = |d: &mut Desk| d.smart_due();

    let mut desk = ready();
    desk.next_shuffle();
    assert!(desk.smart() && desk.smart_loading() && desk.audio.shuffle);
    assert!(desk.smart_came("spotify:playlist:other", songs()).is_none() && desk.smart_loading());
    assert!(desk.smart_came(list, songs()).is_none() && !desk.smart_loading());
    later();
    desk.smart_tick();
    let sorted = |d: &Desk| { let mut all = added(d); all.sort_unstable(); all };
    assert_eq!(sorted(&desk), ["spotify:track:x", "spotify:track:y", "spotify:track:z"]);
    assert!(desk.recommended("spotify:track:y") && !desk.recommended(&song(3).uri));
    desk.smart_tick();
    assert_eq!(added(&desk).len(), 3);
    // The next press turns all of it off, and shows the list at once, also
    // while the servers still say what was before.
    let page: Vec<_> = (0..12).map(song).collect();
    desk.pages.insert(Route::item(list), Arc::new(Page::List(PlaylistPage { uri: list.into(), tracks: page, ..Default::default() })));
    let before = desk.v.connect.cluster.clone();
    desk.next_shuffle();
    assert!(!desk.smart());
    let coming = |d: &Desk| d.v.connect.cluster.as_ref().unwrap().player.next.iter().map(|t| t.uri.clone()).collect::<Vec<_>>();
    let whole: Vec<_> = (1..12).map(|n| song(n).uri).collect();
    assert_eq!(coming(&desk), whole);
    desk.v.connect.cluster = before.clone();
    desk.queue_again();
    assert_eq!(coming(&desk), whole, "the old songs flash by");
    // Its own answer counts, once it is there.
    let mut said = before.unwrap();
    (said.player.shuffle, said.player.next) = (false, said.player.next.split_off(9));
    desk.v.connect.cluster = Some(said.clone());
    desk.queue_again();
    assert_eq!(coming(&desk).len(), said.player.next.len());

    // Turned on again, those that were heard do not come first.
    let many: Vec<_> = (0..20).map(|n| format!("spotify:track:r{n}")).collect();
    let mut desk = ready();
    desk.next_shuffle();
    desk.smart_came(list, Some(many.clone()));
    let first = desk.smart_songs(list).unwrap().to_vec();
    assert_ne!(first, many, "always the same ones");
    for uri in &many[..15] {
        Arc::make_mut(&mut desk.audio).now_playing = Some(Track { uri: uri.clone(), ..song(0) });
        later_now(&mut desk);
        desk.smart_tick();
    }
    desk.next_shuffle();
    Arc::make_mut(&mut desk.audio).shuffle = true;
    (desk.v.starting, desk.v.modes) = (None, None);
    let mut fresh = ready();
    std::mem::swap(&mut fresh.v.smart_heard, &mut desk.v.smart_heard);
    fresh.next_shuffle();
    fresh.smart_came(list, Some(many.clone()));
    later_now(&mut fresh);
    fresh.smart_tick();
    let new = added(&fresh);
    assert!(!new.is_empty() && new.iter().all(|uri| many[15..].contains(uri)), "{new:?}");
    // When all were heard they begin again.
    fresh.v.smart_heard.insert(list.into(), many.iter().cloned().collect());
    fresh.v.smart = None;
    fresh.next_shuffle();
    fresh.smart_came(list, Some(many.clone()));
    later_now(&mut fresh);
    fresh.v.connect.cluster = ready().v.connect.cluster.clone();
    fresh.smart_tick();
    assert!(!added(&fresh).is_empty());

    // Another list, or shuffle turned off on the phone.
    for end in [|a: &mut PlayerState| a.context_uri = "spotify:album:demo".into(), |a: &mut PlayerState| a.shuffle = false] {
        let mut desk = ready();
        desk.next_shuffle();
        later();
        end(Arc::make_mut(&mut desk.audio));
        desk.smart_tick();
        assert!(!desk.smart());
    }
    // Nothing to add, or no answer: shuffle stays as it was.
    for none in [Some(Vec::new()), None] {
        let mut desk = ready();
        desk.next_shuffle();
        assert!(desk.smart_came(list, none).is_some());
        assert!(!desk.smart() && desk.audio.shuffle);
        // Then the next press is for turning it off, and does not ask again.
        desk.next_shuffle();
        assert!(!desk.smart(), "it can never be turned off");
    }
    // A song that is taken out does not come back.
    let mut desk = ready();
    desk.next_shuffle();
    desk.smart_came(list, songs());
    later();
    desk.smart_tick();
    let next = &desk.v.connect.cluster.as_ref().unwrap().player.next;
    let places = next.iter().enumerate().map(|(i, t)| flywave_player::UpcomingItem {
        source: flywave_player::UpcomingSource::Context(i),
        track: Track { uri: t.uri.clone(), ..Default::default() },
    }).collect();
    Arc::make_mut(&mut desk.audio).upcoming = Arc::new(places);
    let y = desk.audio.upcoming.iter().position(|u| u.track.uri == "spotify:track:y").unwrap();
    desk.queue_remove(&[y]);
    desk.smart_due();
    desk.smart_tick();
    let mut left = added(&desk);
    left.sort_unstable();
    assert_eq!(left, ["spotify:track:x", "spotify:track:z"]);
    // To go on with one of its songs the list has to say them all, also after
    // the app was closed.
    let audio = Arc::make_mut(&mut desk.audio);
    audio.now_playing = Some(Track { uri: "spotify:track:x".into(), ..song(0) });
    let named = |c: &serde_json::Value| c["context"]["url"].is_string();
    let (track, command) = desk.resume_command(0).unwrap();
    assert!(track.uri == "spotify:track:x" && !named(&command), "{command}");
    let last = desk.remember(1).unwrap();
    assert!(last.brought);
    let mut again = Desk::open_session(session.clone(), false);
    (again.extra.soloist, again.extra.player_settled) = (Some(true), true);
    again.recall(last);
    assert!(!named(&again.v.parked.as_ref().expect("nothing waits").command));
    // Closed and opened again, it goes on with the same songs in the same order.
    let coming: Vec<_> = desk.audio.upcoming.iter().map(|u| u.track.uri.clone()).collect();
    let mut last = desk.remember(1).unwrap();
    last.position_ms = 30_000;
    let last: last::Last = serde_json::from_slice(&serde_json::to_vec(&last).unwrap()).unwrap();
    let old: last::Last = serde_json::from_str("{}").unwrap();
    assert!(old.smart.is_none(), "files from before open too");
    let opened = || {
        let mut desk = Desk::open_session(session.clone(), false);
        (desk.extra.soloist, desk.extra.player_settled, desk.prefs.shuffle) = (Some(true), true, true);
        desk.recall(last.clone());
        desk.audio = desk.current_audio();
        desk
    };
    let mut again = opened();
    assert!(again.smart() && !again.smart_loading() && again.audio.shuffle);
    assert!(again.recommended("spotify:track:x"));
    later();
    again.smart_tick();
    assert!(again.smart(), "it ends before anything plays");
    again.toggle();
    let start = again.v.starting.as_ref().expect("nothing plays");
    let command = start.command.clone().unwrap();
    let sent: Vec<_> = command["context"]["pages"][0]["tracks"].as_array().unwrap().iter()
        .map(|t| t["uri"].as_str().unwrap().to_owned()).collect();
    assert_eq!((sent[0].as_str(), &sent[1..]), ("spotify:track:x", &coming[..]));
    assert_eq!(command["options"]["player_options_override"]["shuffling_context"], false);
    assert_eq!(command["options"]["seek_to"], 30_000);
    assert!(again.v.modes.is_some_and(|m| !m.shuffle), "Soloist would shuffle it again");
    let nameless = Track { title: tr("Loading track…").into(), ..song(11) };
    again.v.remote_tracks.remove(&nameless.uri);
    again.keep_names([nameless.clone()].iter());
    assert!(!again.v.remote_tracks.contains_key(&nameless.uri), "its name is never asked for");
    // There it still shows as shuffled, and gets more songs.
    let play = |desk: &mut Desk, now: &str| {
        desk.v.starting = None;
        desk.v.soloist.device_id = "pc".into();
        desk.v.connect_remote = "pc".into();
        let track = |uri: &str| connect::RemoteTrackView { uri: uri.into(), provider: "context".into(), ..Default::default() };
        let cluster = connect::ClusterView {
            active_device_id: "pc".into(),
            player: connect::RemotePlayerView {
                context_uri: desk.v.sent.context.clone(), track: track(now), is_playing: true,
                next: coming.iter().map(|uri| track(uri)).collect(), ..Default::default()
            },
            ..Default::default()
        };
        desk.v.modes = None;
        desk.audio = Arc::new(desk.build_remote_state(&cluster, &PlayerState::default(), 0));
        desk.v.connect.cluster = Some(cluster);
    };
    play(&mut again, "spotify:track:x");
    assert!(again.audio.shuffle && again.audio.context_uri == list);
    again.smart_tick();
    assert!(again.smart());
    // Repeat does not shuffle it, and turning shuffle off brings the list back.
    again.set_repeat_active(RepeatMode::Context);
    assert!(again.v.modes.is_some_and(|m| !m.shuffle) && again.audio.shuffle);
    let page: Vec<_> = (0..12).map(song).collect();
    again.pages.insert(Route::item(list), Arc::new(Page::List(PlaylistPage { uri: list.into(), tracks: page, ..Default::default() })));
    again.next_shuffle();
    assert!(!again.smart() && !again.audio.shuffle);
    let command = again.v.starting.as_ref().and_then(|s| s.command.clone()).expect("the order stays mixed");
    let sent = command["context"]["pages"][0]["tracks"].as_array().unwrap();
    assert_eq!(sent[0]["uri"], "spotify:track:x");
    assert_eq!((&sent[1]["uri"], &sent[2]["uri"]), (&serde_json::json!(song(0).uri), &serde_json::json!(song(1).uri)));
    // From one of its own songs the playlist itself plays.
    let mut again = opened();
    again.toggle();
    play(&mut again, &song(3).uri);
    again.next_shuffle();
    let start = again.v.starting.as_ref().unwrap();
    assert!(start.track.uri == song(3).uri && named(start.command.as_ref().unwrap()));
    // Songs that were saved without a name get it, also far down the queue.
    let mut unnamed = last.clone();
    let place = unnamed.next.len() as u8;
    unnamed.next.push((1, 40, Track { title: tr("Loading track…").into(), ..song(11) }));
    unnamed.next.push((1, 41, Track { uri: "spotify:track:far".into(), ..Default::default() }));
    let mut again = Desk::open_session(session.clone(), false);
    (again.extra.soloist, again.extra.player_settled, again.prefs.shuffle) = (Some(true), true, true);
    again.recall(unnamed);
    let title = |d: &Desk, n: u8| d.v.parked.as_ref().unwrap().shown.upcoming[n as usize].track.title.clone();
    again.name_waiting(10.);
    assert!(again.v.connect_fetching.contains("spotify:track:far"), "its name is never asked for");
    again.pages.insert(Route::item(list), Arc::new(Page::List(PlaylistPage { uri: list.into(), tracks: vec![song(11)], ..Default::default() })));
    again.v.connect_fetching.clear();
    again.name_waiting(11.);
    assert_eq!(title(&again, place), song(11).title);
    again.keep_names([Track { title: "Far".into(), ..Track { uri: "spotify:track:far".into(), ..Default::default() } }].iter());
    again.name_waiting(12.);
    assert_eq!(title(&again, place + 1), "Far");
    // Only for those the queue shows, and the rest is still there.
    let mut long = last.clone();
    long.next = (0..50).map(|n| (1, n, Track { uri: format!("spotify:track:n{n}"), ..Default::default() })).collect();
    let mut again = Desk::open_session(session.clone(), false);
    (again.extra.soloist, again.extra.player_settled, again.prefs.shuffle) = (Some(true), true, true);
    again.recall(long);
    again.name_waiting(10.);
    assert_eq!(again.v.connect_fetching.len(), 20);
    assert_eq!(again.v.parked.as_ref().unwrap().shown.upcoming.len(), 50);
    // Turned off while it waits, the queue is the list from there on, as it
    // will play, and not the shuffled one.
    let page: Vec<_> = (0..12).map(song).collect();
    let page = Arc::new(Page::List(PlaylistPage { uri: list.into(), tracks: page, ..Default::default() }));
    let shown = |d: &Desk| d.v.parked.as_ref().expect("nothing waits").shown.upcoming.iter().map(|u| u.track.uri.clone()).collect::<Vec<_>>();
    let from = |n: usize| (n..12).map(|n| song(n).uri).collect::<Vec<_>>();
    let mut last_own = last.clone();
    (last_own.song, last_own.brought) = (song(3), false);
    last_own.next.reverse();
    for late in [false, true] {
        let mut again = Desk::open_session(session.clone(), false);
        (again.extra.soloist, again.extra.player_settled, again.prefs.shuffle) = (Some(true), true, true);
        again.recall(last_own.clone());
        again.audio = again.current_audio();
        assert_ne!(shown(&again), from(4));
        if !late {
            again.pages.insert(Route::item(list), page.clone());
        }
        again.next_shuffle();
        if late {
            // The list is asked for, and comes later.
            again.pages.insert(Route::item(list), page.clone());
            again.hosted_tick(None);
        }
        assert_eq!(shown(&again), from(4), "it still shows the shuffled songs");
        // On again, it is shuffled here, and plays just so.
        again.audio = again.current_audio();
        again.next_shuffle();
        let mixed = shown(&again);
        assert!(mixed.len() == 11 && mixed != from(4) && !mixed.contains(&song(3).uri));
        again.audio = again.current_audio();
        again.toggle();
        let command = again.v.starting.as_ref().and_then(|s| s.command.clone()).expect("nothing plays");
        let sent: Vec<_> = command["context"]["pages"][0]["tracks"].as_array().expect("Soloist shuffles it again").iter()
            .map(|t| t["uri"].as_str().unwrap().to_owned()).collect();
        assert_eq!((&sent[0], &sent[1..]), (&song(3).uri, &mixed[..]));
    }
    // Turned off before play, its songs are gone.
    let mut again = opened();
    again.next_shuffle();
    again.audio = again.current_audio();
    assert!(!again.smart() && !again.audio.shuffle);
    assert!(again.audio.upcoming.iter().all(|u| u.track.uri.contains("demo")));

    Arc::make_mut(&mut desk.audio).now_playing = Some(song(2));
    desk.v.smart = None;
    desk.v.connect.cluster = None;
    assert!(named(&desk.resume_command(0).unwrap().1), "its own songs go on as before");
    // Liked Songs have it as well, and go on with it when the app opens again.
    let mut desk = ready();
    Arc::make_mut(&mut desk.audio).context_uri = LIKED.into();
    desk.v.connect.cluster.as_mut().unwrap().player.context_uri = "spotify:user:demo:collection".into();
    desk.next_shuffle();
    assert!(desk.smart_loading());
    desk.smart_came(LIKED, songs());
    later_now(&mut desk);
    desk.smart_tick();
    assert!(desk.smart() && added(&desk).len() == 3);
    let kept = desk.remember(1).unwrap();
    let mut again = Desk::open_session(session.clone(), false);
    (again.extra.soloist, again.extra.player_settled, again.prefs.shuffle) = (Some(true), true, true);
    again.recall(kept);
    assert!(again.smart() && again.smart_songs(LIKED).is_some());
    // Albums do not.
    let mut desk = ready();
    Arc::make_mut(&mut desk.audio).context_uri = "spotify:album:demo".into();
    desk.next_shuffle();
    assert!(!desk.smart());

    // Songs that were added before anything plays can be moved too.
    let mut desk = ready();
    let mut shown = PlayerState { now_playing: Some(song(0)), context_uri: list.into(), ..Default::default() };
    shown.upcoming = Arc::new(vec![flywave_player::UpcomingItem { source: flywave_player::UpcomingSource::Context(1), track: song(1) }]);
    desk.park(song(0), serde_json::json!({}), &shown);
    for n in [7, 8, 9] {
        assert!(desk.queue_waiting(&song(n), false));
    }
    let coming = |d: &Desk| d.v.parked.as_ref().unwrap().shown.upcoming.iter().map(|u| u.track.uri.clone()).collect::<Vec<_>>();
    assert_eq!(desk.queue_change(), queue::Change::Queued);
    desk.queue_move(2, 0, false);
    assert_eq!(coming(&desk), [9, 7, 8, 1].map(|n| song(n).uri));
    desk.queue_remove(&[1]);
    assert_eq!(coming(&desk), [9, 8, 1].map(|n| song(n).uri));
    assert_eq!(desk.v.queued.iter().map(|t| t.uri.clone()).collect::<Vec<_>>(), [9, 8].map(|n| song(n).uri));
}

/// The bell opens and closes in every way it should, and an album opens from it.
/// Writes pictures to FLYWAVE_SETUP_SHOTS, if there is one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA"]
async fn the_bell_shows_what_is_new() {
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let releases: Vec<_> = (0..SONGS.len()).map(|n| Release {
        card: Card { kind: EntityKind::Album, uri: format!("spotify:album:demo{n}"),
            ..card(EntityKind::Album, "", SONGS[n].2, SONGS[n].1, SONGS[n].4) },
        kind: ["Single", "Album", "EP"][n % 3].into(),
        date: ["2026-12-28", "2026-12-26", "2026-12-12", "2026-11-20", "2026"][n.min(4)].into(),
    }).collect();
    for (w, h, sharp) in [(1440, 860, false), (760, 540, true)] {
        let (mut host, mut app, songs_list) = stage(w, h, 1., &covers).await;
        app.0.extra.sharp = sharp;
        app.0.pages.insert(Route::News, Arc::new(Page::News(releases.clone())));
        app.0.v.asked_at.insert(Route::News, Instant::now());
        let mut then = |app: &mut Show, events: &[E], name: &str| {
            for e in events {
                host.step(app, 0.05, std::slice::from_ref(e));
            }
            for _ in 0..30 {
                host.step(app, 0.05, &[]);
            }
            if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
                image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                    .save(PathBuf::from(dir).join(format!("campana-{w}-{name}.png"))).unwrap();
            }
            app.0.v.news_open
        };
        let click = |at: Vec2| [E::PointerMoved(at), E::PointerDown, E::PointerUp];
        assert!(!then(&mut app, &[E::Focus(true)], "cerrada"));
        let bell = app.0.v.bell.center();
        assert!(then(&mut app, &click(bell), "artistas"));
        assert!(!then(&mut app, &click(bell), "otra-vez"), "the bell closes it");
        assert!(then(&mut app, &click(bell), "artistas"));
        assert!(!then(&mut app, &[E::Key(Key::Escape)], "escape"));
        assert!(then(&mut app, &click(bell), "artistas"));
        assert!(!then(&mut app, &click(vec2(300., 300.)), "fuera"), "a click elsewhere closes it");
        app.0.go(Route::home());
        app.0.v.news_tab = 0;
        // Somebody joined: a dot, and the bell opens where it is told.
        use flywave_core::notices::{Notice, Notices};
        let told = |id: &str, title: &str, new, both: bool| Notice {
            id: id.into(), title: title.into(), new, at_ms: Some(session::now_ms() - 240_000),
            uri: Some("spotify:playlist:demo".into()), cover: both.then(|| "demo:3".into()), face: Some("demo:4".into()),
        };
        let first = told("1", "Beto empezó a seguirte", false, false);
        let list = |all| Arc::new(Page::Notices(Notices { all, cursor: None }));
        app.0.pages.insert(Route::Notices, list(vec![first.clone()]));
        then(&mut app, &[], "avisos-nada");
        assert!(!app.0.v.notices_dot);
        app.0.pages.insert(Route::Notices, list(vec![told("2", "Ana aceptó tu invitación a la fusión", true, true), first]));
        then(&mut app, &[], "avisos-punto");
        assert!(app.0.v.notices_dot);
        assert!(then(&mut app, &click(bell), "avisos"));
        assert!(app.0.v.news_tab == notices::NOTICES && !app.0.v.notices_dot, "it is not seen");
        assert!(!then(&mut app, &click(bell), "cerrada"));
        app.0.v.news_tab = 2;
        assert!(then(&mut app, &click(bell), "fly-wave"));
        let inside = bell + vec2(-60., 200.);
        assert!(then(&mut app, &[E::PointerMoved(inside), E::Scroll(vec2(0., -900.))], "fly-wave-final"));
        app.0.v.news_tab = 0;
        let page = app.0.pages.insert(Route::News, Arc::new(Page::News(Vec::new())));
        assert!(then(&mut app, &[], "vacia"));
        app.0.pages.remove(&Route::News);
        app.0.errors.insert(Route::News, friendly(""));
        assert!(then(&mut app, &[], "error"));
        app.0.errors.clear();
        app.0.pages.insert(Route::News, page.unwrap());
        let album = AlbumPage {
            uri: "spotify:album:demo0".into(), title: SONGS[0].2.into(), art: art(0),
            artists: song(0).artists, artist_names: SONGS[0].1.into(), tracks: (0..4).map(song).collect(),
            total_ms: 720_000, year: "2026".into(), released: "2026-05-04".into(), ..Default::default()
        };
        app.0.pages.insert(Route::item(&album.uri), Arc::new(Page::Album(album)));
        // The first row is right below the tabs.
        let first = bell + vec2(-60., 19. + 10. + 14. + 34. + 10. + 36.);
        assert!(!then(&mut app, &click(first), "album"));
        assert_eq!(app.0.route, Route::item("spotify:album:demo0"));
        // The liked songs of an artist: a row on the page, which opens the list.
        let by = |n: usize| Track { artists: song(0).artists, ..song(n) };
        app.0.pages.insert(Route::item(LIKED), Arc::new(Page::List(PlaylistPage {
            uri: LIKED.into(), title: "Liked Songs".into(), tracks: vec![by(0), song(1), by(2), by(3)], ..Default::default()
        })));
        let artist = song(0).artists[0].clone();
        app.0.pages.insert(Route::item(&artist.uri), Arc::new(Page::Artist(ArtistPage {
            uri: artist.uri.clone(), name: artist.name, art: art(0), verified: true, monthly_listeners: 48_210, followers: 9_120,
            top_tracks: (0..5).map(by).collect(), ..Default::default()
        })));
        app.0.go(Route::item(&artist.uri));
        assert!(!then(&mut app, &[E::PointerMoved(vec2(2., 300.))], "artista"));
        let list = Route::item("spotify:collection:artist:demo0");
        app.0.go(list.clone());
        assert!(!then(&mut app, &[], "artista-lista"));
        let songs = |app: &Show| match app.0.pages.get(&list).map(AsRef::as_ref) {
            Some(Page::List(l)) => l.tracks.iter().map(|t| t.uri.clone()).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        assert_eq!(songs(&app), ["spotify:track:demo0", "spotify:track:demo2", "spotify:track:demo3"]);
        // It follows Liked Songs.
        app.0.pages.insert(Route::item(LIKED), Arc::new(Page::List(PlaylistPage {
            uri: LIKED.into(), tracks: vec![song(1), by(3)], ..Default::default()
        })));
        assert!(!then(&mut app, &[], "artista-menos"));
        assert_eq!(songs(&app), ["spotify:track:demo3"]);
        if w > 1000 {
            // Three songs are chosen and carried to a playlist that has one.
            let own = ["spotify:playlist:demolib0", "spotify:playlist:demolib1"];
            let mut lib = library();
            lib.items.iter_mut().filter(|i| own.contains(&i.uri.as_str())).for_each(|i| i.subtitle = "You".into());
            app.0.pages.insert(Route::library(), Arc::new(Page::Library(lib)));
            for (uri, has) in [(own[0], 1), (own[1], 9)] {
                app.0.pages.insert(Route::item(uri), Arc::new(Page::List(PlaylistPage {
                    uri: uri.into(), title: "Mía".into(), owner: "You".into(), tracks: vec![song(has)], ..Default::default()
                })));
            }
            app.0.go(songs_list.clone());
            then(&mut app, &[], "elegir-antes");
            let find = |app: &Show, uri: &str| app.0.v.right_targets.iter().rev().find_map(|(r, m)| match m {
                menus::Menu::Song(t, _) if t.uri == uri => Some(r.center()),
                menus::Menu::Library(i) if i.uri == uri => Some(r.center()),
                _ => None,
            }).unwrap_or_else(|| panic!("{uri} is not on screen"));
            let row = |app: &Show, n: usize| find(app, &song(n).uri);
            let keys = |ctrl, shift| E::Modifiers(rust_glass::input::Modifiers { ctrl, command: ctrl, shift, ..Default::default() });
            let press = |at: Vec2, k: E| [k, E::PointerMoved(at), E::PointerDown, E::PointerUp, keys(false, false)];
            // Not the first one: it plays, so the bar below has it too.
            let (first, last) = (row(&app, 1), row(&app, 3));
            let before = app.0.v.chose_at;
            then(&mut app, &press(first, keys(true, false)), "elegir-una");
            then(&mut app, &press(last, keys(false, true)), "elegir-tres");
            assert_eq!(app.0.v.chose_at, before, "choosing does not play");
            let target = find(&app, own[0]);
            then(&mut app, &[E::PointerMoved(last), E::PointerDown, E::PointerMoved(last + vec2(-20., 0.)), E::PointerMoved(target)], "llevar");
            then(&mut app, &[E::PointerUp], "soltar");
            assert!(matches!(&app.0.v.menu, Some(menus::Menu::Repeated(u, _, all, there))
                if u == own[0] && all.len() == 3 && *there == [song(1).uri]), "it asks first");
            assert!(app.0.v.picked.is_empty() && app.0.v.chose_at == before);
            // Escape leaves it as it was.
            then(&mut app, &[E::Key(Key::Escape)], "soltar-escape");
            assert!(app.0.v.menu.is_none() && app.0.pending.is_none());
            // One that is not chosen goes alone, and nothing has to be asked.
            let (one, target) = (row(&app, 2), find(&app, own[1]));
            then(&mut app, &[E::PointerMoved(one), E::PointerDown, E::PointerMoved(one + vec2(-20., 0.)), E::PointerMoved(target), E::PointerUp], "soltar-una");
            assert!(app.0.v.menu.is_none());
            // Let go on a page it only returns.
            then(&mut app, &[E::PointerMoved(one), E::PointerDown, E::PointerMoved(one + vec2(-20., 60.)), E::PointerUp], "soltar-nada");
            assert!(app.0.v.menu.is_none() && app.0.v.chose_at == before);
        }
        // Loading says so without motion too, and a long message fits.
        app.0.go(Route::item("spotify:album:none"));
        app.0.v.loading_since = Some(0.);
        host.ctx.theme.reduce_motion = true;
        let why = friendly("http status 403");
        host.ctx.toast(Some(Icon::Warning), why);
        for _ in 0..20 {
            host.step(&mut app, 0.05, &[]);
        }
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                .save(PathBuf::from(dir).join(format!("campana-{w}-aviso.png"))).unwrap();
        }
    }
}

/// Friends who play now have a button to listen along.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a GPU, FLYWAVE_DEMO_ART and an empty LOCALAPPDATA; writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn listening_along() {
    use flywave_core::friends::Friend;
    assert!(!user_data::data_dir().join("session.json").exists(), "use an empty LOCALAPPDATA");
    assert_eq!(std::env::var("SPOTIFY_ACCESS_TOKEN").as_deref(), Ok("demo"));
    assert!(std::env::var("HTTPS_PROXY").is_ok_and(|p| p.contains("127.0.0.1")), "keep it offline");
    let covers = PathBuf::from(std::env::var_os("FLYWAVE_DEMO_ART").expect("covers"));
    let friend = |name: &str, n: usize, playing| Friend {
        uri: format!("spotify:user:{name}"), name: name.into(), photo: art(n + 3), song: song(n),
        from: Some(("spotify:playlist:demo".into(), "Para correr".into())),
        at_ms: session::now_ms() - 3_600_000, playing,
    };
    let all = vec![friend("Ana", 0, true), friend("Beto", 1, true), friend("Carla", 2, false)];
    for (w, h, sharp) in [(1440, 860, false), (760, 540, true)] {
        let (mut host, mut app, _) = stage(w, h, 1., &covers).await;
        app.0.extra.sharp = sharp;
        app.0.pages.insert(Route::Friends, Arc::new(Page::Friends(all.clone())));
        app.0.v.asked_at.insert(Route::Friends, Instant::now());
        app.0.v.friends_open = true;
        for (name, held) in [("nadie", None), ("juntos", Some(false)), ("pausa", Some(true))] {
            let mut all = all.clone();
            all[0].playing = held != Some(true);
            app.0.pages.insert(Route::Friends, Arc::new(Page::Friends(all.clone())));
            app.0.v.together = held.map(|held| together::Together::shown(&all[0], held));
            for _ in 0..30 {
                host.step(&mut app, 0.05, &[]);
            }
            assert!(app.0.v.friends_open && app.0.v.together.is_some() == held.is_some());
            if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
                image::RgbaImage::from_raw(w, h, host.pixels()).unwrap()
                    .save(PathBuf::from(dir).join(format!("amigos-{w}-{name}.png"))).unwrap();
            }
        }
    }
}
