//! Network and blocking work live outside the render loop. Each signed-in
//! session owns a separate channel, so a late reply cannot reach a new account.
use super::*;
use flywave_core::mix::{load_mix, Mix};
use native::decode_canvas;

pub enum Event {
    Outputs(Vec<(String, String)>),
    Account(String, String),
    Saved(String, u64, bool),
    Page(Route, u64, Result<Arc<Page>, &'static str>),
    /// Spotify can be reached. Says whether it could not be before.
    Online(bool),
    SearchMore(Route, SearchGroup, u64, Result<SearchData, &'static str>),
    Art(String, Option<(u32, u32, Vec<u8>, u32, Vec<u8>)>),
    Canvas(String, u64, Result<Option<canvas::CanvasInfo>, ()>),
    Movie(String, u64, Vec<Arc<Vec<u8>>>),
    History(Option<Vec<RecentItem>>),
    Changed(Result<changes::Done, &'static str>),
    /// A photo for this playlist: none was chosen, or it can't be used.
    Photo(String, Result<Option<details::Picture>, ()>),
    /// The playlists that the listener's profile shows, if Spotify says so.
    PublicLists(Option<HashSet<String>>),
    /// The lists that are out of the listener's taste.
    NoTaste(HashSet<String>),
    /// A link to invite to a Blend, or the number of the error.
    BlendLink(Result<String, u16>),
    /// The invitation, and the playlist or the number of the error.
    BlendJoined(String, Result<String, u16>),
    Cache(u64),
    ArtistYear(String, Option<u32>),
    DjAccess(Option<bool>),
    /// The account's crossfade was changed on some device.
    CrossfadeMoved,
    CrossfadeRead(u64, Option<crossfade::Crossfade>),
    CrossfadeSaved(bool),
    /// The device, the quality sent for it, and whether Spotify took it.
    QualityKept(String, u8, bool),
    /// The artists on the listener's profile and the credits of their last songs.
    Tastes(Vec<(String, String)>, Vec<String>),
    Radio(u64, String, String, Result<Vec<Track>, &'static str>),
    LibraryFolder(String, u64, Result<Vec<LibraryItem>, &'static str>),
    Credits(String, Result<TrackCredits, &'static str>),
    ConnectTracks(Vec<String>, Vec<Track>),
    /// The first songs of a list that is still loading.
    Preview(Route, u64, Arc<Page>),
    /// Spotify said then that this page has changed.
    Elsewhere(Route, Instant),
    /// Whether a playlist is mixed, and how.
    Mix(String, Option<Arc<Mix>>),
    /// The songs of Smart Shuffle for a playlist. `None` without an answer.
    Smart(String, Option<Vec<String>>),
}
/// All that is said of an error: its text can have more in it.
fn number(e: SpotifyError) -> u16 {
    if let SpotifyError::Status { status, .. } = e { status } else { 0 }
}
#[derive(Clone)]
pub struct Jobs {
    pub api: ApiClient,
    pub user: String,
    pub tx: mpsc::Sender<Event>,
    pub limit: Arc<tokio::sync::Semaphore>,
    /// Names of friends and of what they play, for the next time.
    pub friends: Arc<tokio::sync::Mutex<flywave_core::friends::Known>>,
    pub line: Arc<together::Line>,
}
/// The artists the listener likes most: those with more liked songs, and with
/// more of the last ones played. `profile` adds who is not among the likes yet.
/// Gives names and addresses, the favorite first.
pub fn favorites(
    liked: &[Track],
    profile: &[(String, String)],
    songs: &[String],
) -> Vec<(String, String)> {
    let mut likes: HashMap<&str, (&str, usize)> = HashMap::new();
    // Only the main artist: guests would come up as if they were liked too.
    for a in liked.iter().filter_map(|t| t.artists.first()) {
        if !a.uri.is_empty() && !a.name.is_empty() {
            likes.entry(&a.uri).or_insert((&a.name, 0)).1 += 1;
        }
    }
    for (name, uri) in profile {
        if !uri.is_empty() && !matches!(name.as_str(), "" | "Unknown") {
            likes.entry(uri).or_insert((name, 0));
        }
    }
    // Credits come joined by commas, which some names have too.
    let plays = |name: &str| {
        let whole = |s: &&String| {
            s.match_indices(name).any(|(i, _)| {
                let end = i + name.len();
                (i == 0 || s[..i].ends_with(", ")) && (end == s.len() || s[end..].starts_with(", "))
            })
        };
        songs.iter().filter(whole).count()
    };
    // With few liked songs, one of them says little about an artist.
    let most = likes.values().map(|(_, n)| *n).max().unwrap_or(0).max(5) as f32;
    let mut out: Vec<_> = likes
        .into_iter()
        .map(|(uri, (name, n))| {
            // Who is on the profile was played lately, which decides a draw.
            let lately = profile.iter().any(|(_, u)| u == uri) as u8 as f32 * 0.1;
            (n as f32 / most + plays(name).min(5) as f32 / 5. + lately, name, uri)
        })
        .collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)));
    out.truncate(10);
    out.into_iter()
        .map(|(_, name, uri)| (name.to_owned(), uri.to_owned()))
        .collect()
}
fn folder_size(dir: &std::path::Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(m) if m.is_dir() => folder_size(&entry.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

static SCREEN: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
/// How to show at once what an answer changed.
pub fn on_answer(show: impl Fn() + Send + Sync + 'static) {
    let _ = SCREEN.set(Box::new(show));
}

pub fn show() {
    if let Some(show) = SCREEN.get() {
        show()
    }
}

impl Jobs {
    /// The window wakes up for it, so that it does not have to look.
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(event);
        show()
    }
    /// Answers once Spotify can be reached.
    pub fn await_online(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let mut was_out = false;
            while !tokio::task::spawn_blocking(soloist::reachable).await.unwrap_or(false) {
                was_out = true;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            j.send(Event::Online(was_out))
        });
    }
    pub fn dj_access(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let available = flywave_core::dj::available(&j.api).await;
            j.send(Event::DjAccess(available))
        });
    }
    /// `moves` comes back with the answer, to know what it is older than.
    pub fn load_crossfade(&self, moves: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            j.send(Event::CrossfadeRead(moves, crossfade::load(&j.api).await.ok()))
        });
    }
    pub fn save_crossfade(&self, value: crossfade::Crossfade) {
        let j = self.clone();
        tokio::spawn(async move {
            j.send(Event::CrossfadeSaved(crossfade::save(&j.api, value).await.is_ok()))
        });
    }
    pub fn save_quality(&self, device: String, level: u8) {
        let j = self.clone();
        tokio::spawn(async move {
            let taken = flywave_core::quality::save(&j.api, &device, level).await.is_ok();
            j.send(Event::QualityKept(device, level, taken))
        });
    }
    pub fn tastes(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let sp = SpClient::new(j.api.clone());
            let (profile, recents) = tokio::join!(
                load_user_profile(&sp, &j.user),
                load_recents(&pf, 0, 50)
            );
            let artists = profile.map(|p| p.recent_artists).unwrap_or_default();
            let songs = recents.map(|r| r.items).unwrap_or_default();
            if !artists.is_empty() || !songs.is_empty() {
                j.send(Event::Tastes(
                    artists.into_iter().map(|a| (a.title, a.uri)).collect(),
                    songs
                        .into_iter()
                        .filter(|s| s.kind == EntityKind::Track && !s.subtitle.is_empty())
                        .map(|s| s.subtitle)
                        .collect(),
                ));
            }
        });
    }
    pub fn artist_year(&self, uri: String, total: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let year = flywave_core::catalog::load_artist_first_year(&pf, &uri, total).await;
            j.send(Event::ArtistYear(uri, year));
        });
    }
    pub fn load(&self, r: Route, id: u64) {
        let j = self.clone();
        if r == Route::Profile {
            let profile = self.clone();
            tokio::spawn(async move {
                if let Ok((plan, market)) = actions::account_summary(&profile.api).await {
                    profile.send(Event::Account(plan, market))
                }
            });
        }
        tokio::spawn(async move {
            let data = tokio::time::timeout(Duration::from_secs(40), j.fetch(&r))
                .await
                .map_err(|_| tr("Request timed out. Try again."))
                .and_then(|x| x.map(Arc::new).map_err(|e| friendly(&e.to_string())));
            j.send(Event::Page(r, id, data));
        });
    }
    /// Reads the photo in this file, or in one that the listener chooses now.
    pub fn photo(&self, playlist: String, path: Option<PathBuf>) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            let photo = match path.or_else(|| native::pick_photo().map(PathBuf::from)) {
                Some(path) => details::read(&path).map(Some).ok_or(()),
                None => Ok(None),
            };
            j.send(Event::Photo(playlist, photo));
        });
    }
    pub fn public_lists(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let known = actions::public_playlists(&j.api, &j.user).await.ok().flatten();
            j.send(Event::PublicLists(known));
        });
        let j = self.clone();
        tokio::spawn(async move {
            if let Ok(all) = actions::without_taste(&j.api, &j.user).await {
                j.send(Event::NoTaste(all));
            }
        });
    }
    pub fn notices_seen(&self, cursor: String) {
        let j = self.clone();
        tokio::spawn(async move {
            // If it does not get there they stay new in Spotify, and no more.
            let _ = flywave_core::notices::seen(&j.api, &cursor).await;
        });
    }
    pub fn blend_link(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let asked = tokio::time::timeout(Duration::from_secs(20), flywave_core::blend::new_link(&j.api));
            let link = asked.await.map_err(|_| 0).and_then(|r| r.map_err(number));
            j.send(Event::BlendLink(link));
        });
    }
    pub fn blend_join(&self, id: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let asked = tokio::time::timeout(Duration::from_secs(20), flywave_core::blend::join(&j.api, &id));
            let list = asked.await.map_err(|_| 0).and_then(|r| r.map_err(number));
            j.send(Event::BlendJoined(id, list));
        });
    }
    pub fn mix(&self, playlist: String) {
        let j = self.clone();
        tokio::spawn(async move {
            // Without an answer what was known stays.
            if let Ok(found) = load_mix(&j.api, &playlist).await {
                j.send(Event::Mix(playlist, found.map(Arc::new)));
            }
        });
    }
    pub fn smart(&self, playlist: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let songs = flywave_core::smart::load_smart(&j.api, &playlist).await.ok();
            j.send(Event::Smart(playlist, songs));
        });
    }
    pub fn preview(&self, r: Route, id: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let user = (!j.user.is_empty()).then_some(j.user.as_str());
            if let Some(page) = load_playlist_start(&pf, r.uri(), user).await {
                j.send(Event::Preview(r, id, Arc::new(Page::List(page))));
            }
        });
    }
    pub fn search_more(&self, r: Route, query: String, group: SearchGroup, offset: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let data = tokio::time::timeout(
                Duration::from_secs(40),
                load_search_page(&pf, &query, group, offset),
            )
            .await
            .map_err(|_| tr("Request timed out. Try again."))
            .and_then(|x| x.map_err(|e| friendly(&e.to_string())));
            j.send(Event::SearchMore(r, group, offset, data));
        });
    }
    pub(crate) async fn fetch(&self, r: &Route) -> Result<Page, SpotifyError> {
        let api = &self.api;
        let pf = Pathfinder::new(api.clone());
        let sp = SpClient::new(api.clone());
        let user = (!self.user.is_empty()).then_some(self.user.as_str());
        Ok(match r {
            Route::Home(f) => Page::Home(load_home(&pf, f, &time_zone()).await?),
            Route::Search(q) if q.is_empty() => Page::Browse(load_browse(&pf).await?),
            Route::Search(q) => {
                let (s, shows) = load_search_with_shows(&pf, q).await?;
                Page::Search(s, shows)
            }
            Route::Library(f) => Page::Library(if f.is_empty() {
                load_library_v3(&pf, user).await?
            } else {
                load_library_folder(&pf, user, Some(f)).await?
            }),
            Route::Item(u, offset) => match u.split(':').nth(1) {
                Some("album") => Page::Album(load_album(&pf, u).await?),
                Some("artist") => Page::Artist(load_artist(&pf, u).await?),
                Some("show") => {
                    let p = podcast::load_show(&pf, u, *offset, 40).await?;
                    let tracks = p.episodes.iter().map(|e| e.as_track()).collect();
                    Page::Show(p, tracks)
                }
                Some("episode") => Page::Episode(podcast::load_episode(&pf, u).await?),
                Some("track") => Page::Track(load_track(&pf, u).await?),
                Some("collection") if u == LIKED => {
                    Page::List(load_liked_songs_for(&sp, api, user).await?)
                }
                _ => Page::List(load_playlist_for(&sp, api, u, user).await?),
            },
            Route::User(u) => {
                let (profile, follow) = tokio::join!(
                    load_user_profile(&sp, u),
                    actions::is_following_users(api, std::slice::from_ref(u))
                );
                let mut profile = profile?;
                if let Ok(f) = follow {
                    if let Some((_, on)) = f.first() {
                        profile.is_following = *on;
                    }
                }
                Page::User(profile)
            }
            Route::News => Page::News(load_releases(&pf).await?),
            Route::Friends => Page::Friends(flywave_core::friends::load_friends(api, &self.friends).await?),
            Route::Blend(id) if id.is_empty() => Page::Blend(Default::default()),
            Route::Blend(id) => Page::Blend(flywave_core::blend::load_invitation(api, id).await?),
            Route::Notices => Page::Notices(flywave_core::notices::load_notices(api).await?),
            Route::Month => Page::Month(flywave_core::month::load_month(&pf).await?),
            Route::Recents(n) => Page::Recent(load_recents(&pf, *n, 50).await?),
            Route::Profile | Route::Settings => Page::Profile(actions::load_profile(api).await?),
            Route::Lyrics(u) => Page::Lyrics(lyrics::load_lyrics(api, u).await?),
        })
    }
    pub fn image(&self, url: String, avatar: bool) {
        let j = self.clone();
        tokio::spawn(async move {
            // The profile photo has its own slot, even while Home is fetching covers.
            let _slot = if avatar {
                None
            } else {
                let Ok(slot) = j.limit.acquire().await else {
                    return;
                };
                Some(slot)
            };
            let data = tokio::time::timeout(
                Duration::from_secs(14),
                j.api
                    .get_public_bytes(&url, &[("User-Agent", "Spotify/1.3.14.3042")]),
            )
            .await
            .ok()
            .and_then(Result::ok);
            let img = tokio::task::spawn_blocking(move || decode_art(data?))
                .await
                .ok()
                .flatten();
            j.send(Event::Art(url, img));
        });
    }
    pub fn outputs(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || j.send(Event::Outputs(Player::outputs())));
    }
    /// How much room Soloist's songs take.
    pub fn cache(&self) {
        let j = self.clone();
        tokio::task::spawn_blocking(move || {
            j.send(Event::Cache(folder_size(&soloist::cache_dir())))
        });
    }
    /// Versions up to 0.2.6 could play on their own and kept songs for it.
    pub fn drop_old_audio(&self) {
        tokio::task::spawn_blocking(flywave_core::old_audio::clear);
    }
    pub fn history(&self) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let searches = load_recent_searches(&pf).await.ok();
            j.send(Event::History(searches));
        });
    }
    pub fn remove_recent_searches(&self, uris: Vec<String>) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let _ = remove_recent_searches(&pf, &uris).await;
        });
    }
    pub fn save_recent_search(&self, uri: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let _ = save_recent_searches(&pf, &[uri]).await;
        });
    }
    pub fn radio(&self, request: u64, label: String, context: String, seed: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let sp = SpClient::new(j.api.clone());
            let pf = Pathfinder::new(j.api.clone());
            let mut seed = seed;
            if seed.is_empty() && context.starts_with("spotify:artist:") {
                if let Ok(artist) = load_artist(&pf, &context).await {
                    seed = artist
                        .top_tracks
                        .first()
                        .map(|t| t.uri.clone())
                        .unwrap_or_default();
                }
            }
            if seed.is_empty() {
                seed = context.clone();
            }
            let result = load_autoplay(&sp, &j.api, &context, &seed)
                .await
                .map_err(|_| tr("Couldn't start radio. Try again."));
            j.send(Event::Radio(request, label, context, result));
        });
    }
    pub fn library_folder(&self, folder: String, request: u64) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let user = (!j.user.is_empty()).then_some(j.user.as_str());
            let result = load_library_folder(&pf, user, Some(&folder))
                .await
                .map(|library| library.items)
                .map_err(|_| tr("Couldn't load this folder."));
            j.send(Event::LibraryFolder(folder, request, result));
        });
    }
    pub fn credits(&self, uri: String) {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let result = load_track_credits(&pf, &uri)
                .await
                .map_err(|_| tr("Couldn't load credits."));
            j.send(Event::Credits(uri, result));
        });
    }
    pub fn connect_tracks(&self, uris: Vec<String>) {
        let j = self.clone();
        tokio::spawn(async move {
            let mut out = Vec::new();
            let tracks: Vec<String> = uris
                .iter()
                .filter(|u| u.starts_with("spotify:track:"))
                .cloned()
                .collect();
            if !tracks.is_empty() {
                out.extend(
                    load_tracks(&j.api, &tracks)
                        .await
                        .into_iter()
                        // What plays has a name, also if it is said not to.
                        .filter(|t| t.title != "Unavailable track" && (t.playable || t.title != "Unknown track")),
                );
            }
            let pf = Pathfinder::new(j.api.clone());
            for uri in uris.iter().filter(|u| u.starts_with("spotify:episode:")) {
                if let Ok(ep) = podcast::load_episode(&pf, uri).await {
                    out.push(ep.as_track());
                }
            }
            j.send(Event::ConnectTracks(uris, out));
        });
    }
    pub fn canvas_meta(&self, u: String, token: u64) -> tokio::task::JoinHandle<()> {
        let j = self.clone();
        tokio::spawn(async move {
            let pf = Pathfinder::new(j.api.clone());
            let result = canvas::load_canvas(&pf, &u).await.map_err(|_| ());
            j.send(Event::Canvas(u, token, result));
        })
    }
    pub fn movie(
        &self,
        u: String,
        info: canvas::CanvasInfo,
        token: u64,
    ) -> tokio::task::JoinHandle<()> {
        let j = self.clone();
        tokio::spawn(async move {
            let frames = async {
                let bytes = canvas::download_canvas(&j.api, &info).await.ok()?;
                if bytes.len() > 24 * 1024 * 1024 {
                    return None;
                }
                tokio::task::spawn_blocking(move || decode_canvas(bytes))
                    .await
                    .ok()?
            }
            .await
            .unwrap_or_default();
            j.send(Event::Movie(u, token, frames));
        })
    }
}

// Only short public Canvas clips. No audio, network protocols or persistent files.
// Native NV12 uploads reuse one GPU texture for the whole loop.
pub const VW: u32 = 288;
pub const VH: u32 = 512;
pub const FPS: f64 = 20.;
/// The cover, its average color and a small blurred copy for the background.
pub fn decode_art(data: Vec<u8>) -> Option<(u32, u32, Vec<u8>, u32, Vec<u8>)> {
    let img = image::load_from_memory(&data).ok()?;
    drop(data);
    let avg = img.thumbnail_exact(1, 1).to_rgb8().get_pixel(0, 0).0;
    let mut backdrop = img.thumbnail_exact(80, 80).blur(3.2).to_rgba8().into_raw();
    // Lift dark covers and preserve the original hue under the contrast scrim.
    for px in backdrop.chunks_exact_mut(4) {
        let l = (px[0] as f32 + px[1] as f32 + px[2] as f32) / 3.;
        for c in &mut px[..3] {
            *c = (l * 1.12 + (*c as f32 - l) * 1.62).clamp(0., 255.) as u8
        }
    }
    let (w, h, rgba) = if img.width().max(img.height()) > 600 {
        let thumb = img.thumbnail(600, 600);
        drop(img);
        (thumb.width(), thumb.height(), thumb.into_rgba8().into_raw())
    } else {
        (img.width(), img.height(), img.into_rgba8().into_raw())
    };
    Some((
        w,
        h,
        rgba,
        u32::from_be_bytes([0, avg[0], avg[1], avg[2]]),
        backdrop,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_open_in_every_format_spotify_sends() {
        use image::ImageFormat::{Jpeg, Png, WebP};
        let cover = image::RgbImage::from_pixel(300, 300, image::Rgb([200, 40, 40]));
        for format in [Jpeg, Png, WebP] {
            let mut file = std::io::Cursor::new(Vec::new());
            cover.write_to(&mut file, format).unwrap();
            let (w, h, ..) = decode_art(file.into_inner()).unwrap_or_else(|| panic!("{format:?}"));
            assert_eq!((w, h), (300, 300));
        }
    }

    #[test]
    fn favorites_are_who_the_listener_likes_and_plays() {
        let by = |names: &[&str]| Track {
            artists: names
                .iter()
                .map(|n| ArtistRef { name: (*n).into(), uri: format!("spotify:artist:{n}") })
                .collect(),
            ..Default::default()
        };
        let liked = [by(&["Ana"]), by(&["Ana", "Leo"]), by(&["Ana"]), by(&["Zoe"]), by(&["Leo"])];
        let profile = [("Mia".to_owned(), "spotify:artist:Mia".to_owned())];
        let songs = ["Leo, Tyler, The Creator", "Leo", "Anabel", "Mia"].map(str::to_owned);
        let names = |f: Vec<(String, String)>| f.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names(favorites(&liked, &profile, &songs)), ["Ana", "Leo", "Mia", "Zoe"]);
        assert_eq!(names(favorites(&[], &profile, &songs)), ["Mia"]);
        let tyler = [("Tyler, The Creator".to_owned(), "t".to_owned()), profile[0].clone()];
        assert_eq!(names(favorites(&[], &tyler, &songs[..2])), ["Tyler, The Creator", "Mia"]);
        assert!(favorites(&[], &[], &songs).is_empty());
    }
}

/// Where the clock of this computer is, by the name Spotify knows.
fn time_zone() -> String {
    #[cfg(windows)]
    if let Ok(zone) =
        windows::Globalization::Calendar::new().and_then(|calendar| calendar.GetTimeZone())
    {
        if !zone.is_empty() {
            return zone.to_string();
        }
    }
    "UTC".into()
}

#[test]
fn the_time_zone_is_the_one_of_this_computer() {
    let zone = time_zone();
    println!("{zone}");
    assert!(zone == "UTC" || zone.contains('/'), "{zone}");
}
