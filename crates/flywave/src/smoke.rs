use super::*;
use rust_glass::{headless::Headless, input::Event as E};

struct Demo(Desk, ImageId);
impl App for Demo {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.0.tick(ctx);
        self.0.shell(ctx, self.1);
    }
}

#[test]
#[ignore = "renders sign-in with a simulated pairing code on a GPU"]
fn login_screens() {
    let mut host = Headless::new(760, 540, 1.).unwrap();
    host.ctx.theme.dark = true;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let mut app = FlyWave {
        window: None,
        auth: Auth::Start("Connect your Spotify account to get started."),
        rx: mpsc::channel().1,
        task: None,
        desk: None,
        glow: Some(glow(&mut host.ctx)),
        login_since: None,
        quiet: false,
        updater: Default::default(),
        manual_updates: false,
    };
    let save = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(760, 540, h.pixels())
                .unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    host.step(&mut app, 0.02, &[E::Focus(true)]);
    host.settle(&mut app, 0.6);
    save(&host, "login.png");
    app.auth = Auth::Waiting {
        code: "ABCD 1234".into(),
        url: "https://spotify.com/pair".into(),
        base: "spotify.com/pair".into(),
        end: Instant::now() + Duration::from_secs(180),
    };
    host.settle(&mut app, 0.3);
    save(&host, "pairing.png");
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(matches!(app.auth, Auth::Start(_)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session and a GPU to check the Home overlay"]
async fn live_home_news() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.news = Some(updater::News::default());
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    while !app.0.news.as_ref().unwrap().visible() {
        host.step(&mut app, 0.04, &[]);
        assert!(start.elapsed().as_secs() < 30, "Home did not load");
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert!(app.0.pages.contains_key(&Route::home()));
    host.settle(&mut app, 0.8);
    if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 260, 145, 580, 470)
            .to_image().save(PathBuf::from(dir).join("home-news.png")).unwrap();
    }
    host.step(&mut app, 0.04, &[E::Key(Key::F11)]);
    assert!(!app.0.v.fullscreen);
    host.step(&mut app, 0.04, &[E::PointerMoved(vec2(550., 535.))]);
    host.step(&mut app, 0.04, &[E::PointerDown]);
    host.step(&mut app, 0.04, &[E::PointerUp]);
    host.settle(&mut app, 0.5);
    assert!(app.0.news.is_none());
    assert_eq!(app.0.route, Route::home());
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a profile with a photo and a GPU; never calls login::logout"]
async fn live_profile_and_sign_out_dialog() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.focus_ring = false;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.extra.reduce = false;
    desk.go(Route::Settings);
    // Block the ordinary art queue until the photo arrives.
    let limit = desk.jobs.limit.clone();
    let slots = limit.acquire_many(limit.available_permits() as u32).await.unwrap();
    let mut app = Demo(desk, glow(&mut host.ctx));
    let start = Instant::now();
    let mut profile_at = None;
    loop {
        host.step(&mut app, 0.04, &[]);
        if let Some(Page::Profile(p)) = app.0.pages.get(&Route::Profile).map(AsRef::as_ref) {
            let ready = profile_at.get_or_insert_with(Instant::now);
            assert!(p.avatar.pick(80).is_some(), "test account needs a photo");
            if app.0.art.color(&p.avatar).is_some() {
                eprintln!("profile photo ready {} ms after profile, cover slots occupied", ready.elapsed().as_millis());
                break;
            }
        }
        assert!(start.elapsed().as_secs() < 25, "missing profile photo");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    drop(slots);
    host.settle(&mut app, 0.6);
    let open = |host: &mut Headless, app: &mut Demo| {
        app.0.popup(&mut host.ctx, menus::Menu::Logout);
        host.settle(app, 0.35);
        assert!(matches!(app.0.v.menu, Some(menus::Menu::Logout)));
    };
    let click = |host: &mut Headless, app: &mut Demo, pos| {
        host.step(app, 0.03, &[E::PointerMoved(pos)]);
        host.step(app, 0.03, &[E::PointerDown]);
        host.step(app, 0.03, &[E::PointerUp]);
    };
    let finish_cancel = |host: &mut Headless, app: &mut Demo| {
        assert!(app.0.v.menu_exit.is_some());
        host.step(app, 0.06, &[E::Key(Key::F11)]);
        assert!(app.0.v.menu.is_some() && !app.0.v.fullscreen);
        host.settle(app, 0.2);
        assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    };
    let dj = app.0.dj.anchor.center();
    open(&mut host, &mut app);
    if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 230, 180, 640, 400)
            .to_image().save(PathBuf::from(&dir).join("sign-out.png")).unwrap();
        image::imageops::crop_imm(&frame, dj.x as u32 - 60, dj.y as u32 - 48, 120, 96)
            .to_image().save(PathBuf::from(dir).join("sign-out-dj.png")).unwrap();
    }
    host.step(&mut app, 0.03, &[E::Key(Key::F11)]);
    assert!(!app.0.v.fullscreen);
    click(&mut host, &mut app, vec2(430., 425.));
    assert!(app.0.v.menu_exit.is_some());
    host.step(&mut app, 0.085, &[]);
    assert!(app.0.v.menu.is_some());
    if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
        let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
        image::imageops::crop_imm(&frame, 230, 180, 640, 400)
            .to_image().save(PathBuf::from(dir).join("sign-out-closing.png")).unwrap();
    }
    host.settle(&mut app, 0.2);
    assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    open(&mut host, &mut app);
    click(&mut host, &mut app, dj);
    finish_cancel(&mut host, &mut app);
    assert!(!app.0.dj.open);
    open(&mut host, &mut app);
    host.step(&mut app, 0.03, &[E::Key(Key::Escape)]);
    finish_cancel(&mut host, &mut app);
    app.0.popup(&mut host.ctx, menus::Menu::Clear);
    host.settle(&mut app, 0.35);
    click(&mut host, &mut app, vec2(560., 441.));
    finish_cancel(&mut host, &mut app);
    open(&mut host, &mut app);
    click(&mut host, &mut app, vec2(660., 425.));
    assert!(!app.0.v.logout);
    host.settle(&mut app, 0.22);
    assert!(app.0.v.menu.is_none() && app.0.v.logout);
    app.0.v.logout = false;
    app.0.extra.reduce = true;
    open(&mut host, &mut app);
    click(&mut host, &mut app, vec2(430., 425.));
    assert!(app.0.v.menu.is_none() && !app.0.v.logout);
    app.0.v.expanded = true;
    host.settle(&mut app, 0.35);
    click(&mut host, &mut app, dj);
    assert!(app.0.dj.open);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session with liked songs, Premium and a GPU"]
async fn live_memory_navigation() {
    async fn settle(host: &mut Headless, app: &mut Demo) {
        let start = Instant::now();
        loop {
            host.step(app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(40)).await;
            if start.elapsed().as_millis() > 900
                && app.0.loading.is_empty()
                && app.0.art.idle()
                && !app.0.movie.busy()
                && !app.0.audio.audio_loading
            {
                break;
            }
            assert!(start.elapsed().as_secs() < 30, "page load timed out");
        }
    }
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.extra.canvas = true;
    desk.player.set_auto_advance(false);
    desk.player.set_volume(0.);
    let mut app = Demo(desk, glow(&mut host.ctx));
    settle(&mut host, &mut app).await;
    eprintln!("home ready");
    let liked = Route::item(LIKED);
    let tracks = app.0.pages[&liked].playback().unwrap().2;
    let album = tracks
        .iter()
        .find_map(|t| t.album.as_ref())
        .unwrap()
        .uri
        .clone();
    let artist = tracks
        .iter()
        .find_map(|t| t.artists.first())
        .unwrap()
        .uri
        .clone();
    let songs = tracks.iter().take(3).cloned().collect::<Vec<_>>();
    assert!(!songs.is_empty());
    for (i, song) in songs.into_iter().enumerate() {
        eprintln!("track {i}");
        app.0.player.play_track(song);
        settle(&mut host, &mut app).await;
        assert!(app.0.audio.is_playing() && app.0.audio.position_ms > 200);
        assert!(app.0.movie.frames.is_empty());
    }
    for (label, route) in [
        ("liked", liked),
        ("album", Route::item(&album)),
        ("artist", Route::item(&artist)),
        ("home", Route::home()),
    ] {
        eprintln!("page {label}");
        app.0.go(route);
        settle(&mut host, &mut app).await;
        assert!(app.0.pages.contains_key(&app.0.route));
        for _ in 0..8 {
            host.step(
                &mut app,
                0.04,
                &[
                    E::PointerMoved(vec2(575., 410.)),
                    E::Scroll(vec2(0., -210.)),
                ],
            );
        }
        settle(&mut host, &mut app).await;
    }
    app.0.v.pane = Pane::Details;
    settle(&mut host, &mut app).await;
    eprintln!("details frames={}", app.0.movie.frames.len());
    if app.0.movie.frames.is_empty() {
        // Tracks without a Canvas still exercise texture upload and cleanup.
        app.0.movie.available = Some(true);
        let size = (worker::VW * worker::VH * 3 / 2) as usize;
        app.0.movie.frames.push(playback::Frame::Loaded(Arc::new(vec![128; size])));
        host.step(&mut app, 0.05, &[]);
    }
    // One that was shown is in the GPU and holds no memory here.
    let frame = match &app.0.movie.frames[0] {
        playback::Frame::Loaded(data) => Arc::downgrade(data),
        playback::Frame::Shown(..) => Default::default(),
    };
    app.0.v.pane = Pane::None;
    settle(&mut host, &mut app).await;
    settle(&mut host, &mut app).await;
    assert!(frame.upgrade().is_none());
    assert!(app.0.movie.frames.is_empty() && !app.0.movie.busy());
    app.0.player.stop();
    settle(&mut host, &mut app).await;
    eprintln!("idle");
    tokio::time::sleep(Duration::from_secs(2)).await;
}

/// The DJ's programme for Soloist, without Soloist: the app speaks (muted) and
/// the songs stay ready to be sent. No other device is touched.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, audio output and a GPU; the voice is muted"]
async fn live_dj_sets() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    crate::i18n::set(crate::i18n::Language::Spanish);
    desk.player.set_volume(0.);
    desk.extra.soloist = Some(true);
    desk.extra.skip_dj_speech = false;
    desk.extra.dj_heard.clear();
    desk.extra.dj_place = Default::default();
    desk.open_dj();
    let mut app = Demo(desk, glow(&mut host.ctx));
    fn shot(host: &Headless, name: &str) {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            let frame = image::RgbaImage::from_raw(1100, 760, host.pixels()).unwrap();
            frame.save(PathBuf::from(dir).join(name)).unwrap();
        }
    }
    async fn until(h: &mut Headless, app: &mut Demo, what: &str, ok: impl Fn(&Desk) -> bool) {
        let start = Instant::now();
        while !ok(&app.0) {
            h.step(app, 0.04, &[]);
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: {}", app.0.dj.said());
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        eprintln!("{what}: {:.1} s", start.elapsed().as_secs_f32());
    }
    until(&mut host, &mut app, "suggestions", |d| {
        d.pages.contains_key(&Route::item(LIKED)) && d.dj.tasted() && d.dj.suggested().iter().any(|s| s.starts_with("Mezcla éxitos"))
    }).await;
    eprintln!("suggestions {:?}", app.0.dj.suggested());
    host.settle(&mut app, 0.8);
    shot(&host, "dj-sugerencias.png");
    // The whole bar takes the click, also next to its edge.
    let b = app.0.dj.bounds;
    let edge = vec2(b.left() + 24., b.bottom() - 18.);
    host.step(&mut app, 0.04, &[E::PointerMoved(edge)]);
    host.step(&mut app, 0.04, &[E::PointerDown]);
    host.step(&mut app, 0.04, &[E::PointerUp]);
    host.settle(&mut app, 0.5);
    assert!(app.0.dj.editing, "the bar did not take the click");
    shot(&host, "dj-barra-foco.png");
    host.step(&mut app, 0.04, &[E::Text("Rock en español de los 90".into())]);
    host.settle(&mut app, 0.5);
    shot(&host, "dj-barra-texto.png");
    let long = app.0.dj.suggested()[0].clone();
    app.0.dj_example(host.ctx.time, &long, "Quieres canciones con energía.");
    host.settle(&mut app, 0.8);
    shot(&host, "dj-peticion.png");
    let mut seen = HashSet::new();
    for n in 0..3 {
        app.0.dj_pick(&mut host.ctx);
        assert!(app.0.dj.waiting());
        if n == 0 {
            host.settle(&mut app, 0.5);
            shot(&host, "dj-pensando.png");
        }
        until(&mut host, &mut app, "the DJ speaks", |d| d.dj.speaking() && d.audio.is_playing()).await;
        eprintln!("  {} says: {}", app.0.dj_name(), app.0.dj.said());
        assert!(!matches!(app.0.dj_name(), "" | "DJ"));
        // A greeting at first; later it answers to being asked for more.
        assert_eq!(app.0.dj.said().chars().count() > 70, n > 0, "wrong words");
        if n == 0 {
            host.settle(&mut app, 0.5);
            shot(&host, "dj-habla.png");
        }
        app.0.dj_skip_speech(&mut host.ctx);
        until(&mut host, &mut app, "songs for Soloist", |d| d.v.starting.is_some()).await;
        let command = app.0.v.starting.clone().unwrap().command.expect("a command");
        let songs: Vec<String> = command["context"]["pages"][0]["tracks"].as_array().unwrap().iter()
            .map(|t| t["uri"].as_str().unwrap().to_owned()).collect();
        assert!(songs.len() > 2 && app.0.dj_hosted_list());
        let again = songs.iter().filter(|s| !seen.insert((*s).clone())).count();
        assert!(again * 3 <= songs.len(), "the same set again");
        eprintln!("  {} songs, {again} heard before", songs.len());
    }
    assert!(app.0.extra.dj_heard.len() >= seen.len() && !app.0.extra.dj_place.0.is_empty());
    // As when the last song of the set ends.
    app.0.dj_follow(false);
    until(&mut host, &mut app, "the DJ goes on", |d| d.dj.speaking()).await;
    eprintln!("  says: {}", app.0.dj.said());
    app.0.dj_intro_stop();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, audio output and a GPU; sends a DJ request"]
async fn live_ui_dj() {
    let mut host = Headless::new(1100, 760, 1.).unwrap();
    host.ctx.theme.dark = true;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.player.set_volume(0.);
    desk.extra.skip_dj_speech = false;
    desk.player.send(PlayerCommand::SkipDjSpeech(false));
    let mut app = Demo(desk, glow(&mut host.ctx));
    fn preview(h: &Headless, name: &str) {
        let Ok(dir) = std::env::var("FLYWAVE_DJ_PREVIEW_DIR") else {
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        if let Some(frame) = image::RgbaImage::from_raw(1100, 760, h.pixels()) {
            let _ = frame.save(std::path::Path::new(&dir).join(name));
        }
    }
    fn click(h: &mut Headless, app: &mut Demo, x: f32, y: f32) {
        h.step(app, 0.04, &[E::PointerMoved(vec2(x, y))]);
        h.step(app, 0.04, &[E::PointerDown]);
        h.step(app, 0.04, &[E::PointerUp]);
    }
    fn advance(h: &mut Headless, app: &mut Demo, secs: f64) {
        for _ in 0..(secs * 60.).round() as usize {
            h.step(app, 1.0 / 60., &[]);
        }
    }
    async fn playing(h: &mut Headless, app: &mut Demo, voice: bool) {
        let start = Instant::now();
        loop {
            h.step(app, 0.06, &[]);
            let a = &app.0.audio;
            assert!(a.error.is_none(), "audio output failed: {:?}", a.error);
            if a.is_playing()
                && a.position_ms > 200
                && a.context_uri == flywave_core::dj::URI
                && a.now_playing
                    .as_ref()
                    .is_some_and(|t| t.narration.is_some() == voice)
            {
                return;
            }
            assert!(
                start.elapsed().as_secs() < 45,
                "DJ playback timed out (voice={voice})"
            );
            tokio::time::sleep(Duration::from_millis(70)).await;
        }
    }
    host.step(&mut app, 0.03, &[E::Focus(true)]);
    // Rapid toggles while the liquid is still moving must not drop a click.
    for i in 0..4 {
        click(&mut host, &mut app, 773., 699.);
        host.step(&mut app, 0.05, &[]);
        assert_eq!(app.0.dj.open, i % 2 == 0, "rapid DJ click {i}");
    }
    host.settle(&mut app, 0.5);
    assert!(!app.0.dj.open);
    click(&mut host, &mut app, 773., 699.);
    advance(&mut host, &mut app, 0.12);
    preview(&host, "opening.png");
    advance(&mut host, &mut app, 0.14);
    preview(&host, "opening2.png");
    advance(&mut host, &mut app, 0.16);
    preview(&host, "opening3.png");
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open && !app.0.audio.playing);
    preview(&host, "idle.png");
    click(&mut host, &mut app, 1092., 740.);
    assert!(!app.0.dj.open, "outside click should close DJ");
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open);
    click(&mut host, &mut app, 616., 521.);
    advance(&mut host, &mut app, 0.27);
    assert!(app.0.dj.waiting());
    preview(&host, "thinking.png");
    advance(&mut host, &mut app, 0.35);
    preview(&host, "thinking2.png");
    playing(&mut host, &mut app, true).await;
    host.settle(&mut app, 0.4);
    preview(&host, "speech.png");
    click(&mut host, &mut app, 616., 521.);
    playing(&mut host, &mut app, false).await;
    click(&mut host, &mut app, 953., 264.);
    assert!(!app.0.dj.open);
    advance(&mut host, &mut app, 0.12);
    preview(&host, "closing.png");
    host.settle(&mut app, 0.55);
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    click(&mut host, &mut app, 689., 598.);
    assert!(app.0.dj.editing);
    host.step(&mut app, 0.04, &[E::Text("Late night synthwave".into())]);
    host.settle(&mut app, 0.2);
    click(&mut host, &mut app, 960., 598.);
    assert!(app.0.dj.waiting());
    advance(&mut host, &mut app, 0.27);
    preview(&host, "sending.png");
    playing(&mut host, &mut app, true).await;
    host.settle(&mut app, 0.4);
    preview(&host, "reply.png");
    click(&mut host, &mut app, 905., 265.);
    assert!(app.0.extra.skip_dj_speech);
    playing(&mut host, &mut app, false).await;
    assert!(app
        .0
        .audio
        .upcoming
        .iter()
        .all(|u| u.track.narration.is_none()));
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(!app.0.dj.open && app.0.audio.is_playing());
    host.settle(&mut app, 0.5);
    click(&mut host, &mut app, 60., 699.);
    host.settle(&mut app, 0.6);
    click(&mut host, &mut app, 773., 699.);
    host.settle(&mut app, 0.55);
    assert!(app.0.dj.open);
    click(&mut host, &mut app, 689., 598.);
    assert!(app.0.dj.editing);
    preview(&host, "over-player.png");
    click(&mut host, &mut app, 960., 598.);
    assert!(!app.0.dj.waiting(), "an empty request must not be sent");
    click(&mut host, &mut app, 689., 598.);
    host.step(&mut app, 0.04, &[E::Text("Chill jazz for cooking".into())]);
    host.step(&mut app, 0.04, &[E::Key(Key::Enter)]);
    assert!(app.0.dj.waiting(), "Enter should submit the request");
    host.step(&mut app, 0.04, &[E::Key(Key::Escape)]);
    assert!(!app.0.dj.open);
    app.0.player.stop()
}

// Run explicitly on a signed-in development machine. Never print server payloads.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the current Spotify session"]
async fn live_catalog() {
    let s = AuthSession::from_default().await.ok().expect("session");
    let api = ApiClient::from_session(&s);
    let pf = Pathfinder::new(api.clone());
    let (songs, spoken) = load_search_with_shows(&pf, "Lex Fridman")
        .await
        .ok()
        .expect("search");
    assert!(!spoken.is_empty() || songs.top.is_some());
    let (plan, country) = actions::account_summary(&api).await.ok().expect("summary");
    assert!(!plan.is_empty() && !country.is_empty());
    let show = podcast::load_show(&pf, "spotify:show:6SL7O7EJ83lk4ONyCCyWY7", 0, 10)
        .await
        .ok()
        .expect("book");
    assert!(show.show.is_audiobook && !show.episodes.is_empty());
    let ep = podcast::load_episode(&pf, "spotify:episode:7Cc2IgwpnRm2OS32OWIPqX")
        .await
        .ok()
        .expect("episode");
    assert!(!ep.show_uri.is_empty());
    let info = canvas::load_canvas(&pf, "spotify:track:3zOYmiNOuyDL0ClxJcEJ0T")
        .await
        .ok()
        .flatten()
        .expect("canvas");
    let bytes = canvas::download_canvas(&api, &info)
        .await
        .ok()
        .expect("clip");
    let frames = native::decode_canvas(bytes).expect("decoder");
    println!("{} frames", frames.len());
    assert!(frames.len() > 5 && frames[0] != frames[5]);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in session and a GPU to scroll through search results"]
async fn live_search_scroll() {
    let mut host = Headless::new(1400, 900, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.glass_tint = 0.22;
    host.ctx.theme.thick.blur = 32.;
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.news = None;
    let route = Route::Search("hello world".into());
    desk.go(route.clone());
    desk.v.search_filter = 3;
    let mut app = Demo(desk, glow(&mut host.ctx));
    let save = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1400, 900, h.pixels())
                .unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    let cards = |app: &Demo| match app.0.pages.get(&route).map(AsRef::as_ref) {
        Some(Page::Search(s, _)) => s.playlists.iter().map(|c| c.uri.clone()).collect(),
        _ => Vec::new(),
    };
    let more = |app: &Demo| {
        matches!(app.0.pages.get(&route).map(AsRef::as_ref),
            Some(Page::Search(s, _)) if s.next.contains_key(&SearchGroup::Playlists))
    };
    let offset = |app: &Demo| {
        let key = (route.clone(), app.0.v.search_filter);
        app.0.v.search_scroll.get(&key).map_or(0., |p| p.y)
    };
    host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(800., 600.))]);
    let start = Instant::now();
    while cards(&app).len() <= 30 {
        host.step(&mut app, 0.03, &[]);
        assert!(start.elapsed().as_secs() < 30, "no second page");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    host.settle(&mut app, 1.);
    save(&host, "search-top.png");

    // Frame cost near the start and far down the list.
    let mut cost = Vec::new();
    let mut frames = Vec::new();
    while cards(&app).len() < 400 && more(&app) {
        host.step(&mut app, 1. / 60., &[E::Scroll(vec2(0., -60.))]);
        frames.push(host.info.last.ui_ms);
        if frames.len() == 60 {
            frames.sort_by(f32::total_cmp);
            cost.push((cards(&app).len(), frames[30], frames[57]));
            frames.clear();
        }
        assert!(start.elapsed().as_secs() < 60, "stuck at {} results", cards(&app).len());
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    for (n, mid, high) in &cost {
        println!("{n} results: ui {mid:.2} ms median, {high:.2} ms p95");
    }
    host.settle(&mut app, 1.5);
    save(&host, "search-deep.png");
    let (all, y) = (cards(&app), offset(&app));
    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "duplicates");
    assert!(y > 2000., "{y}");

    // Folding the sidebar fits more cards in a row. The same ones stay in view.
    let item = |app: &Demo| app.0.v.search_scroll[&(route.clone(), 3)].item;
    let first = item(&app);
    app.0.extra.compact = true;
    host.settle(&mut app, 1.);
    save(&host, "search-folded.png");
    assert!(offset(&app) < y - 500. && item(&app) == first);
    app.0.extra.compact = false;
    host.settle(&mut app, 1.);
    assert!((offset(&app) - y).abs() < 1. && item(&app) == first);
    // Another filter starts at its own top, and this one stays where it was.
    app.0.v.search_filter = 2;
    host.settle(&mut app, 0.5);
    save(&host, "search-albums.png");
    assert_eq!(offset(&app), 0.);
    app.0.v.search_filter = 3;
    host.settle(&mut app, 0.5);
    assert!((offset(&app) - y).abs() < 1., "{} {y}", offset(&app));

    // Opening a result and going back keeps the results and the position, even
    // after the scroll area itself is forgotten.
    app.0.go(Route::item(&all[0]));
    host.settle(&mut app, 1.);
    host.ctx.set_retention(Duration::ZERO);
    for _ in 0..1900 {
        host.step(&mut app, 1., &[]);
    }
    app.0.history_back();
    host.settle(&mut app, 1.);
    save(&host, "search-back.png");
    assert!(app.0.route == route);
    assert!(cards(&app).starts_with(&all));
    assert!((offset(&app) - y).abs() < 1., "{} {y}", offset(&app));
}

/// The window buttons at rest, under the pointer and in a maximized window.
#[cfg(windows)]
#[test]
#[ignore = "needs a GPU; writes pictures to FLYWAVE_SETUP_SHOTS"]
fn window_buttons() {
    struct Strip(bool, Option<usize>, ImageId);
    impl App for Strip {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            background(ctx, self.2, 0x7a0c1e);
            if let Some(n) = chrome::draw_controls(ctx, self.0, self.0) {
                self.1 = Some(n);
            }
        }
    }
    let mut host = Headless::new(900, 180, 3.).unwrap();
    host.ctx.theme.dark = true;
    let glow = glow(&mut host.ctx);
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("folder"));
    for (n, x) in [(0, 205.), (1, 239.), (2, 273.)] {
        let mut app = Strip(n == 2, None, glow);
        host.step(&mut app, 0.02, &[E::Focus(true), E::PointerMoved(vec2(20., 50.))]);
        host.settle(&mut app, 0.5);
        if n == 0 {
            image::RgbaImage::from_raw(900, 180, host.pixels()).unwrap().save(dir.join("botones.png")).unwrap();
        }
        host.step(&mut app, 0.02, &[E::PointerMoved(vec2(x, 21.))]);
        host.settle(&mut app, 0.5);
        image::RgbaImage::from_raw(900, 180, host.pixels()).unwrap().save(dir.join(format!("botones-{n}.png"))).unwrap();
        host.step(&mut app, 0.03, &[E::PointerDown]);
        host.step(&mut app, 0.03, &[E::PointerUp]);
        assert_eq!(app.1, Some(n));
    }
}

/// Runs the whole path through Soloist without a sound: volume stays at zero.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in Premium account, a paired Soloist and a GPU; plays at volume 0"]
async fn live_soloist() {
    let mut host = Headless::new(1280, 800, 1.).unwrap();
    host.ctx.theme.dark = true;
    let session = AuthSession::from_default().await.ok().expect("session");
    let mut desk = Desk::open_session(session, false);
    desk.player.set_volume(0.);
    // Another folder with a paired Soloist, to leave the app's own alone.
    if let Some(root) = std::env::var_os("FLYWAVE_SOLOIST_ROOT") {
        desk.soloist = soloist::Soloist::spawn_in(
            root.into(),
            "",
            soloist::Config::default(),
        );
    }
    // The app's own Soloist, or one that already runs with this device ID.
    let outside = std::env::var("FLYWAVE_SOLOIST_ID").ok();
    if let Some(id) = &outside {
        desk.extra.soloist = Some(true);
        connect::hide(true);
        desk.connect.enable(true);
        std::thread::sleep(Duration::from_millis(300));
        desk.soloist.adopt(id, true);
    } else {
        desk.set_soloist(true);
        desk.soloist.configure(soloist::Config { on: true, ..Default::default() });
    }
    let mut app = Demo(desk, glow(&mut host.ctx));
    let shot = |h: &Headless, name: &str| {
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1280, 800, h.pixels())
                .unwrap().save(PathBuf::from(dir).join(name)).unwrap();
        }
    };
    async fn until(h: &mut Headless, app: &mut Demo, what: &str, secs: u64, ok: impl Fn(&Desk) -> bool) {
        let start = Instant::now();
        loop {
            h.step(app, 0.05, &[]);
            if ok(&app.0) {
                eprintln!("{what}: {:.1} s", start.elapsed().as_secs_f32());
                return;
            }
            let a = &app.0.audio;
            assert!(
                start.elapsed() < Duration::from_secs(secs),
                "{what}: soloist {:?}, connected {} ({}), remote {}, song {:?}, context {}, loading {}, error {:?}",
                app.0.v.soloist, app.0.v.connect.connected, app.0.v.connect.status, app.0.playing_here(),
                a.now_playing.as_ref().map(|t| &t.uri), a.context_uri, a.audio_loading, app.0.v.connect.error
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let on = |d: &Desk, uri: &str| {
        d.playing_here() && d.v.starting.is_none() && d.audio.is_playing()
            && d.audio.now_playing.as_ref().is_some_and(|t| t.uri == uri)
    };
    let list = "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M";
    app.0.go(Route::item(list));
    until(&mut host, &mut app, "playlist page", 30, |d| d.pages.contains_key(&Route::item(list))).await;
    let Page::List(page) = app.0.pages[&Route::item(list)].as_ref().clone() else { panic!() };
    // Asked for before Soloist is up: it has to wait and then play.
    app.0.start(&page.title, list, &page.tracks, 2);
    until(&mut host, &mut app, "soloist signed in", 45, |d| {
        assert_ne!(d.v.soloist.state, soloist::State::Pairing, "the pairing was lost");
        d.v.soloist.state == soloist::State::Ready
    }).await;
    until(&mut host, &mut app, "playlist from row 3", 45, |d| on(d, &page.tracks[2].uri)).await;
    assert_eq!(app.0.audio.context_uri, list);
    let id = app.0.v.soloist.device_id.clone();
    app.0.connect.set_volume(&id, 0.);
    let at = app.0.audio.position_ms;
    until(&mut host, &mut app, "position moves", 10, |d| d.audio.position_ms > at + 2000).await;
    shot(&host, "soloist-playing.png");
    // The slider: many levels at once, then what Spotify reports.
    let reported = |d: &Desk| d.v.connect.cluster.as_ref().and_then(|c| c.active()).map(|d| d.volume());
    for step in (0..=40).chain((1..=40).rev()) {
        app.0.set_volume_active(step as f32 / 1000.);
        host.step(&mut app, 0.01, &[]);
        assert!(app.0.audio.volume <= 0.041);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    app.0.set_volume_active(0.03);
    until(&mut host, &mut app, "level reaches Soloist", 5, |d| reported(d).is_some_and(|v| (v - 0.03).abs() < 0.006)).await;
    for _ in 0..40 {
        host.step(&mut app, 0.05, &[]);
        assert!((app.0.audio.volume - 0.03).abs() < 0.001, "the slider moved by itself");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Another app changes it.
    app.0.connect.set_volume(&id, 0.01);
    until(&mut host, &mut app, "level from another app", 5, |d| (d.audio.volume - 0.01).abs() < 0.001).await;
    app.0.set_volume_active(0.);
    until(&mut host, &mut app, "mute", 5, |d| reported(d) == Some(0.)).await;
    let next = app.0.audio.upcoming[2].track.uri.clone();
    assert!(app.0.play_upcoming_hosted(2));
    until(&mut host, &mut app, "jump in the queue", 12, |d| on(d, &next)).await;
    let a = &page.tracks;
    app.0.start("Results", "spotify:search:test", &[a[5].clone(), a[1].clone(), a[7].clone()], 1);
    until(&mut host, &mut app, "own list", 15, |d| on(d, &a[1].uri)).await;
    assert_eq!(app.0.audio.context_uri, "spotify:search:test");
    assert_eq!(app.0.audio.context_label, "Results");
    app.0.skip(1);
    until(&mut host, &mut app, "next in own list", 12, |d| on(d, &a[7].uri)).await;
    app.0.toggle();
    until(&mut host, &mut app, "pause", 12, |d| d.audio.paused && !d.audio.is_playing()).await;
    app.0.toggle();
    until(&mut host, &mut app, "resume", 12, |d| d.audio.is_playing()).await;
    app.0.ensure(&Route::item(LIKED));
    until(&mut host, &mut app, "liked page", 40, |d| d.pages.contains_key(&Route::item(LIKED))).await;
    let Page::List(liked) = app.0.pages[&Route::item(LIKED)].as_ref().clone() else { panic!() };
    let order = app.0.playlist_tracks_ordered(&liked);
    app.0.start(&liked.title, LIKED, &order, 4);
    until(&mut host, &mut app, "liked songs from row 5", 15, |d| on(d, &order[4].uri)).await;
    assert_eq!(app.0.audio.context_uri, LIKED);
    assert_eq!(app.0.audio.upcoming[0].track.uri, order[5].uri);
    let dj = flywave_core::dj::URI;
    app.0.play_route(&mut host.ctx, Route::item(dj));
    until(&mut host, &mut app, "DJ speaks", 20, |d| {
        d.dj.speaking() && d.audio.context_uri == dj && d.audio.is_playing()
            && d.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_some())
    }).await;
    eprintln!("DJ name {:?}", app.0.extra.dj_name);
    host.settle(&mut app, 0.6);
    shot(&host, "soloist-dj.png");
    for _ in 0..3 {
        if app.0.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none()) { break }
        app.0.dj_skip_speech(&mut host.ctx);
        for _ in 0..40 {
            host.step(&mut app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    until(&mut host, &mut app, "DJ plays a song", 12, |d| {
        d.audio.is_playing() && d.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none())
    }).await;
    eprintln!("speech hidden in queue: {}", app.0.audio.upcoming.iter().filter(|u| u.track.narration.is_some()).count());
    app.0.dj_ask(&mut host.ctx, "baby monster");
    // The DJ answers in its own voice first, and the music waits for it.
    let mut said = Vec::<String>::new();
    let mut loud = 0f32;
    let start = Instant::now();
    while app.0.v.starting.is_none() || app.0.dj.introducing() || !app.0.dj_hosted_list() {
        host.step(&mut app, 0.03, &[]);
        let d = &app.0;
        if d.dj.speaking() && d.audio.is_playing() && d.v.connect_remote.is_empty() {
            let uri = d.audio.now_playing.as_ref().unwrap().uri.clone();
            assert!(d.audio.now_playing.as_ref().unwrap().narration.is_some() && d.audio.context_uri == dj);
            loud = loud.max(d.audio.dj_level);
            if said.last() != Some(&uri) {
                eprintln!("  voice {uri} at {:.1} s, {} ms: {}", start.elapsed().as_secs_f32(), d.audio.duration_ms, d.dj.said());
                said.push(uri);
                host.settle(&mut app, 0.4);
                shot(&host, "soloist-answer.png");
            }
        }
        assert!(start.elapsed() < Duration::from_secs(45), "no answer");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    eprintln!("answer over at {:.1} s, level {loud:.2}", start.elapsed().as_secs_f32());
    assert!(!said.is_empty() && loud > 0.1, "the DJ said nothing");
    until(&mut host, &mut app, "requested songs", 40, |d| {
        d.playing_here() && d.v.starting.is_none() && d.audio.is_playing() && d.dj_hosted_list()
            && d.audio.now_playing.as_ref().is_some_and(|t| t.artist_names.contains("BABYMONSTER"))
    }).await;
    until(&mut host, &mut app, "the rest of the request", 15, |d| {
        d.audio.upcoming.iter().filter(|u| u.track.artist_names.contains("BABYMONSTER")).count() > 5
    }).await;
    host.settle(&mut app, 0.6);
    shot(&host, "soloist-request.png");
    // After the last song the DJ goes on by itself, with something else.
    let songs: HashSet<String> = app.0.audio.upcoming.iter().map(|u| u.track.uri.clone())
        .chain(app.0.audio.now_playing.iter().map(|t| t.uri.clone())).collect();
    let end = app.0.audio.upcoming.last().unwrap().track.uri.clone();
    assert!(app.0.play_upcoming_hosted(app.0.audio.upcoming.len() - 1));
    until(&mut host, &mut app, "last song of the request", 15, |d| on(d, &end)).await;
    app.0.seek_active(app.0.audio.duration_ms - 9000);
    let start = Instant::now();
    let mut seen = String::new();
    while start.elapsed() < Duration::from_secs(22) {
        host.step(&mut app, 0.05, &[]);
        let d = &app.0;
        let p = d.v.connect.cluster.as_ref().map(|c| &c.player);
        let now = format!("song {:?} uid {:?} provider {:?} context {:?} playing {} paused {} here {} starting {} upcoming {:?}",
            d.audio.now_playing.as_ref().map(|t| format!("{} - {}", t.artist_names, t.title)),
            p.map(|p| &p.track.uid), p.map(|p| &p.track.provider), p.map(|p| &p.context_uri), d.audio.playing, d.audio.paused, d.playing_here(),
            d.v.starting.is_some(), d.audio.upcoming.iter().take(3).map(|u| (&u.track.title, songs.contains(&u.track.uri))).collect::<Vec<_>>());
        if now != seen {
            eprintln!("  {:.1} s at {} of {}: {now} ({})", start.elapsed().as_secs_f32(), d.audio.position_ms, d.audio.duration_ms, d.audio.upcoming.len());
            seen = now;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    until(&mut host, &mut app, "the DJ goes on", 30, |d| {
        d.playing_here() && d.v.starting.is_none() && d.audio.is_playing()
            && d.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none() && !songs.contains(&t.uri))
    }).await;
    host.settle(&mut app, 0.6);
    shot(&host, "soloist-after-request.png");
    // Again with the window hidden, skipping the last song by hand.
    app.0.dj_ask(&mut host.ctx, "baby monster");
    until(&mut host, &mut app, "second answer", 40, |d| d.dj.speaking() && d.audio.is_playing()).await;
    app.0.toggle();
    until(&mut host, &mut app, "answer paused", 5, |d| d.audio.paused && d.dj.speaking()).await;
    app.0.toggle();
    until(&mut host, &mut app, "answer goes on", 5, |d| d.audio.is_playing() && d.dj.speaking()).await;
    app.0.dj_skip_speech(&mut host.ctx);
    until(&mut host, &mut app, "second request", 40, |d| {
        d.playing_here() && d.v.starting.is_none() && d.audio.is_playing() && d.dj_hosted_list() && d.audio.upcoming.len() > 5
    }).await;
    let end = app.0.audio.upcoming.last().unwrap().track.uri.clone();
    assert!(app.0.play_upcoming_hosted(app.0.audio.upcoming.len() - 1));
    until(&mut host, &mut app, "last song again", 15, |d| on(d, &end)).await;
    app.0.skip(1);
    let start = Instant::now();
    loop {
        app.0.hosted_tick(None);
        app.0.audio = app.0.current_audio();
        app.0.dj_hosted_tick(None);
        let d = &app.0;
        if d.playing_here() && d.v.starting.is_none() && d.audio.is_playing()
            && d.audio.now_playing.as_ref().is_some_and(|t| t.narration.is_none() && t.uri != end) { break }
        assert!(start.elapsed() < Duration::from_secs(40), "the DJ did not go on without the window");
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    eprintln!("DJ goes on without the window: {:.1} s", start.elapsed().as_secs_f32());
    app.0.dj_escape(&mut host.ctx);
    app.0.go(Route::Settings);
    host.settle(&mut app, 1.0);
    shot(&host, "soloist-settings.png");
    app.0.toggle();
    until(&mut host, &mut app, "pause at the end", 12, |d| !d.audio.is_playing()).await;
    app.0.connect.close();
    app.0.soloist.close();
    if outside.is_none() {
        assert_eq!(app.0.soloist.status().state, soloist::State::Off);
    }
}

/// Opens next to an app that plays and only watches: while its Soloist counts
/// as quiet, the song that Spotify's servers remember must not show.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in account with something in its player and a GPU; sends no commands"]
async fn live_quiet_start() {
    let mut host = Headless::new(1280, 800, 1.).unwrap();
    host.ctx.theme.dark = true;
    let session = AuthSession::from_default().await.ok().expect("session");
    let mut desk = Desk::open_session(session, false);
    let id = std::fs::read_to_string(user_data::data_dir().join("soloist/data/.device_id")).unwrap();
    desk.extra.soloist = Some(true);
    connect::hide(true);
    desk.connect.enable(true);
    desk.soloist.adopt(id.trim(), false);
    let mut app = Demo(desk, glow(&mut host.ctx));
    let (mut known, start) = (0, Instant::now());
    while known < 100 {
        host.step(&mut app, 0.05, &[]);
        let d = &app.0;
        if let Some(c) = d.v.connect.cluster.as_ref().filter(|_| d.v.connect.connected) {
            if known == 0 {
                eprintln!("this computer {}, a song {}, playing {}, loading {}",
                    c.active_device_id == id.trim(), !c.player.track.uri.is_empty(),
                    c.player.is_active_playing(), c.player.is_buffering);
                assert_eq!(c.active_device_id, id.trim(), "play something in Fly Wave first");
            }
            known += 1;
        }
        assert!(d.audio.now_playing.is_none() && !d.audio.audio_loading, "opens with a song");
        assert!(start.elapsed() < Duration::from_secs(25), "no connection: {}", d.v.connect.status);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
        image::RgbaImage::from_raw(1280, 800, host.pixels())
            .unwrap().save(PathBuf::from(dir).join("arranque.png")).unwrap();
    }
    app.0.soloist.adopt(id.trim(), true);
    for _ in 0..10 {
        host.step(&mut app, 0.05, &[]);
    }
    assert!(app.0.audio.now_playing.is_some(), "a song that plays has to show");
    assert!(!app.0.audio.audio_loading);
}

/// The real pages with a song that only pretends to play.
struct Tour(Desk, ImageId, Option<Track>, bool);
impl App for Tour {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.0.tick(ctx);
        if let Some(t) = &self.2 {
            let a = Arc::make_mut(&mut self.0.audio);
            a.now_playing = Some(t.clone());
            (a.playing, a.paused, a.audio_loading) = (true, !self.3, false);
            (a.position_ms, a.duration_ms) = (t.duration_ms * 2 / 5, t.duration_ms);
        }
        self.0.shell(ctx, self.1);
        #[cfg(windows)]
        chrome::draw_controls(ctx, false, self.0.updater.offered().is_some() && !self.0.updater.visible());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses a signed-in account and a GPU; plays nothing and writes pictures to FLYWAVE_SETUP_SHOTS"]
async fn live_tour() {
    async fn rest(host: &mut Headless, app: &mut Tour, least: u128) {
        let start = Instant::now();
        loop {
            host.step(app, 0.05, &[]);
            tokio::time::sleep(Duration::from_millis(25)).await;
            let ms = start.elapsed().as_millis();
            let ready = app.0.loading.is_empty() && app.0.art.idle();
            if ms > least && ready || ms > 9000 {
                break;
            }
        }
    }
    let dir = PathBuf::from(std::env::var_os("FLYWAVE_SETUP_SHOTS").expect("FLYWAVE_SETUP_SHOTS"));
    let (w, h) = if std::env::var_os("FLY_TOUR_SMALL").is_some() { (960, 640) } else { (1440, 860) };
    let mut host = Headless::new(w, h, 1.).unwrap();
    host.ctx.theme.dark = true;
    host.ctx.theme.focus_ring = false;
    host.ctx.theme.body_size = 15.;
    css::apply_to_context(&mut host.ctx, ACCENT);
    let mut desk = Desk::new(AuthSession::from_default().await.ok().expect("session"));
    desk.player.set_auto_advance(false);
    if let Ok(language) = std::env::var("FLY_TOUR_LANG") {
        // As someone who plays through Soloist and picks another language.
        desk.extra.soloist = Some(true);
        desk.soloist.adopt("tour", true);
        desk.change_language(i18n::Language::from_locale(&language));
        // Any switch counts as something to save.
        desk.mark_saved();
        assert!(!desk.unsaved());
        desk.extra.compact ^= true;
        assert!(desk.unsaved());
        desk.extra.compact ^= true;
        assert!(!desk.unsaved());
    }
    let mut app = Tour(desk, glow(&mut host.ctx), None, true);
    let save = |host: &Headless, name: &str| {
        image::RgbaImage::from_raw(w, h, host.pixels())
            .unwrap().save(dir.join(format!("{name}-{w}.png"))).unwrap();
    };
    let liked = Route::item(LIKED);
    app.0.go(liked.clone());
    rest(&mut host, &mut app, 1500).await;
    app.2 = app.0.pages.get(&liked).and_then(|p| p.playback()).and_then(|p| p.2.first().cloned());
    for (name, route) in [("inicio", Route::home()), ("lista", liked), ("biblioteca", Route::library()), ("ajustes", Route::Settings)] {
        app.0.go(route);
        rest(&mut host, &mut app, 1300).await;
        // Shows the scroll bar, with the pointer on it at the end.
        host.step(&mut app, 0.05, &[E::PointerMoved(vec2(w as f32 * 0.6, h as f32 * 0.5)), E::Scroll(vec2(0., -160.))]);
        rest(&mut host, &mut app, 350).await;
        save(&host, name);
    }
    let step = -(h as f32 - 320.);
    for (name, wheel) in [("ajustes1b", step), ("ajustes2", step), ("ajustes2b", step), ("ajustes3", step), ("ajustes3b", step)] {
        host.step(&mut app, 0.05, &[E::Scroll(vec2(0., wheel))]);
        rest(&mut host, &mut app, 500).await;
        save(&host, name);
    }
    app.0.updater.pretend("99.0.0");
    rest(&mut host, &mut app, 300).await;
    save(&host, "ajustes4");
    app.0.go(Route::home());
    app.0.v.pane = Pane::Queue;
    app.3 = false;
    rest(&mut host, &mut app, 1300).await;
    save(&host, "cola-pausa");
    app.0.v.pane = Pane::None;
    app.3 = true;
    app.0.v.expanded = true;
    rest(&mut host, &mut app, 1500).await;
    save(&host, "completa");
    app.0.updater.pretend("99.0.0");
    let now = host.ctx.time;
    app.0.show_mode(1, now);
    rest(&mut host, &mut app, 1500).await;
    save(&host, "letra");
    let now = host.ctx.time;
    app.0.updater.open(now);
    rest(&mut host, &mut app, 700).await;
    save(&host, "actualizar");
    let now = host.ctx.time;
    app.0.updater.dismiss(now);
    app.0.v.expanded = false;
    app.0.popup(&mut host.ctx, menus::Menu::Create);
    rest(&mut host, &mut app, 900).await;
    save(&host, "menu");
}
