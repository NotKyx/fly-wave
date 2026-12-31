//! What a playlist is called, how it looks and who sees it, in one window, and
//! a whole playlist added to another.
use super::*;
use changes::{Change, Details};

/// What Spotify's public API takes, counted in Base64. Enough for a cover.
const MOST: usize = 256_000;
const LARGEST_FILE: u64 = 20 * 1024 * 1024;
pub const SIZE: Vec2 = vec2(590., 366.);
const PHOTO: f32 = 196.;

/// A photo of the listener's own, ready to send and to show.
pub struct Picture {
    pub jpeg: Vec<u8>,
    pub shown: (u32, u32, Vec<u8>, u32, Vec<u8>),
}

/// The middle of the photo as a square JPEG that Spotify takes.
fn prepare(file: &[u8]) -> Option<Picture> {
    use image::{codecs::jpeg::JpegEncoder, DynamicImage, ImageDecoder, ImageReader};
    let mut reader = ImageReader::new(std::io::Cursor::new(file)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(12_000), Some(12_000));
    limits.max_alloc = Some(400 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    // Phones keep how they were held apart from the picture.
    let turned = decoder.orientation().ok()?;
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(turned);
    let side = img.width().min(img.height());
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    // Spotify takes no photo of a person under 300.
    let img = match side {
        641.. => img.thumbnail(640, 640),
        0..300 => img.resize_exact(300, 300, image::imageops::FilterType::Triangle),
        _ => img,
    };
    // A JPEG has no transparency.
    let mut flat = image::RgbImage::new(img.width(), img.height());
    for (to, from) in flat.pixels_mut().zip(img.to_rgba8().pixels()) {
        let a = u32::from(from[3]);
        to.0 = [0, 1, 2].map(|i| ((u32::from(from[i]) * a + 255 * (255 - a)) / 255) as u8);
    }
    let flat = DynamicImage::ImageRgb8(flat);
    let jpeg = [(640, 90), (640, 75), (480, 75), (300, 70)].into_iter().find_map(|(size, quality)| {
        let img = if flat.width() > size { flat.thumbnail(size, size) } else { flat.clone() };
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, quality).encode_image(&img).ok()?;
        (out.len().div_ceil(3) * 4 <= MOST).then_some(out)
    })?;
    let shown = worker::decode_art(jpeg.clone())?;
    Some(Picture { jpeg, shown })
}

/// Reads a photo from the disk. Not for the window's own thread.
pub fn read(path: &std::path::Path) -> Option<Picture> {
    let known = std::fs::metadata(path).ok()?;
    if !known.is_file() || known.len() > LARGEST_FILE {
        return None;
    }
    prepare(&std::fs::read(path).ok()?)
}

/// The playlist in the window.
pub struct Editing {
    uri: String,
    art: ImageSet,
    /// Its name and description as they are in Spotify.
    before: (String, String),
    /// Chosen here; until then it is as Spotify has it.
    public: Option<bool>,
    jpeg: Option<Arc<Vec<u8>>>,
    /// A photo is being chosen or read.
    busy: bool,
    failed: bool,
}

/// A cover that was changed here, until Spotify's servers have it too.
pub struct NewCover {
    before: Vec<String>,
    art: ImageSet,
}

/// A playlist whose songs go to another once they are all known.
pub struct Pour {
    from: Route,
    to: String,
    name: String,
    /// The other one was just made, so there is nothing to ask.
    fresh: bool,
}

/// Stands for all the songs of a playlist where a song is expected.
pub fn whole(uri: &str, name: &str) -> Track {
    Track { uri: uri.into(), title: name.into(), ..Default::default() }
}
pub fn is_whole(t: &Track) -> bool {
    t.uri.starts_with("spotify:playlist:")
}

fn own_art(url: String) -> ImageSet {
    ImageSet { sources: vec![ImageSource { url, width: Some(640), height: Some(640) }] }
}

impl NewCover {
    /// Puts it over a cover that is still the one from before.
    fn over(&self, art: &mut ImageSet) {
        if art.sources.iter().all(|s| self.before.contains(&s.url)) {
            *art = self.art.clone();
        }
    }
}

impl Desk {
    /// Opens the window with what is known of a playlist of the listener's.
    pub fn edit_list(&mut self, ctx: &mut Context, l: &PlaylistPage) {
        self.v.editing_list = Some(Editing {
            uri: l.uri.clone(),
            art: l.art.clone(),
            before: (l.title.clone(), l.description.clone()),
            public: None,
            jpeg: None,
            busy: false,
            failed: false,
        });
        self.popup(ctx, menus::Menu::Edit {
            uri: l.uri.clone(),
            name: l.title.clone(),
            desc: l.description.clone(),
            folder: false,
        });
    }
    /// The same window for the listener's own name and photo.
    pub fn edit_me(&mut self, ctx: &mut Context, p: &UserProfileView) {
        self.v.editing_list = Some(Editing {
            uri: p.uri.clone(),
            art: p.image.clone(),
            before: (p.display_name.clone(), String::new()),
            public: None,
            jpeg: None,
            busy: false,
            failed: false,
        });
        let (uri, name) = (p.uri.clone(), p.display_name.clone());
        self.popup(ctx, menus::Menu::Edit { uri, name, desc: String::new(), folder: false });
    }
    fn choose_photo(&mut self) {
        if let Some(e) = self.v.editing_list.as_mut().filter(|e| !e.busy) {
            (e.busy, e.failed) = (true, false);
            self.jobs.photo(e.uri.clone(), None);
        }
    }
    /// A file that was dropped on the window.
    pub fn photo_dropped(&mut self, path: &std::path::Path) {
        let open = matches!(&self.v.menu, Some(menus::Menu::Edit { uri, .. }) if !uri.is_empty());
        if let Some(e) = self.v.editing_list.as_mut().filter(|e| open && !e.busy) {
            (e.busy, e.failed) = (true, false);
            self.jobs.photo(e.uri.clone(), Some(path.to_owned()));
        }
    }
    /// The photo was read, or none was chosen, or it is not one.
    pub fn photo_came(&mut self, ctx: &mut Context, uri: &str, photo: Result<Option<Picture>, ()>) {
        let Some(e) = self.v.editing_list.as_mut().filter(|e| e.uri == uri) else {
            return;
        };
        (e.busy, e.failed) = (false, photo.is_err());
        if let Ok(Some(p)) = photo {
            self.serial += 1;
            let url = format!("flywave:cover:{}", self.serial);
            self.art.insert(ctx, url.clone(), Some(p.shown));
            (e.art, e.jpeg) = (own_art(url), Some(Arc::new(p.jpeg)));
        }
    }
    /// Shows covers changed here also on what Spotify still sends without them.
    pub fn keep_covers(&self, page: &mut Arc<Page>) {
        if self.v.new_covers.is_empty() && self.v.new_name.is_none() {
            return;
        }
        let me = self.my_uri();
        match Arc::make_mut(page) {
            Page::List(l) => {
                if let Some(new) = self.v.new_covers.get(&l.uri) {
                    new.over(&mut l.art);
                }
            }
            Page::Library(l) => {
                for i in &mut l.items {
                    if let Some(new) = self.v.new_covers.get(&i.uri) {
                        new.over(&mut i.art);
                    }
                }
            }
            Page::User(p) if me.as_ref() == Some(&p.uri) => self.keep_me(&p.uri, &mut p.display_name, &mut p.image),
            Page::Profile(p) => self.keep_me(&p.uri, &mut p.display_name, &mut p.avatar),
            _ => (),
        }
    }
    fn keep_me(&self, uri: &str, name: &mut String, art: &mut ImageSet) {
        if let Some(new) = self.v.new_covers.get(uri) {
            new.over(art);
        }
        if let Some((_, new)) = self.v.new_name.as_ref().filter(|(old, _)| old == name) {
            *name = new.clone();
        }
    }
    /// Remembers what the covers of the playlist were until now.
    fn cover_changes(&mut self, uri: &str, art: &ImageSet) {
        let places = [Route::item(uri), Route::library(), Route::User(uri.into()), Route::Profile];
        let old = places.iter().filter_map(|r| changes::art_in(self.pages.get(r)?, uri));
        let mut before: Vec<String> = old.flat_map(|a| a.sources).map(|s| s.url).collect();
        if let Some(old) = self.v.new_covers.remove(uri) {
            before.extend(old.before);
        }
        self.v.new_covers.insert(uri.into(), NewCover { before, art: art.clone() });
    }
    /// The photo did not get there after all.
    pub fn cover_stays(&mut self, uri: &str) {
        self.v.new_covers.remove(uri);
    }

    /// The window. Returns the change once it is confirmed.
    pub fn details_window(&mut self, ui: &mut Ui, name: &mut String, desc: &mut String, close: &mut bool) -> Option<Change> {
        let a = ui.available();
        let me = self.v.editing_list.as_ref()?.uri.starts_with("spotify:user:");
        heading(ui, if me { tr("Edit profile") } else { tr("Edit playlist") });
        let body = sub(a, 0., 50., a.width(), a.height() - 50. - 54.);
        let e = self.v.editing_list.as_ref()?;
        let (uri, art, busy, failed) = (e.uri.clone(), e.art.clone(), e.busy, e.failed);
        let known = self.v.public_lists.as_ref().map(|all| all.contains(&uri));
        let chosen = e.public.or(known);

        let photo = sub(body, 0., 0., PHOTO, PHOTO);
        let (r, h) = hit(ui, "edit-photo", photo, tr("Change photo"));
        self.cover(ui, photo, &art, me, if me { Icon::User } else { Icon::Music });
        let t = if busy { 1. } else { h };
        let shape = if me { Corner::Capsule } else { wing((PHOTO * 0.17).min(42.)) };
        ui.painter().fill(photo, shape, Color::black(0.58 * t));
        if busy {
            spinner(ui, photo.center(), 1.);
        } else if h > 0.01 {
            ui.painter().icon(photo.center() - vec2(0., 13.), 34., Icon::Camera, Color::WHITE.fade(h));
            center(ui, sub(photo, 0., PHOTO * 0.5 + 12., PHOTO, 22.), tr("Change photo"), 14., Weight::Semibold, Color::WHITE.fade(h));
        }
        if r.clicked() {
            self.choose_photo();
        }
        let (hint, color) = match failed {
            true => (tr("That photo can’t be used."), PINK),
            false => (tr("Or drop a photo here"), faint_color()),
        };
        center(ui, sub(body, 0., PHOTO + 6., PHOTO, 20.), hint, 12.5, Weight::Medium, color);

        let right = sub(body, PHOTO + 22., 0., body.width() - PHOTO - 22., body.height());
        ui.in_rect("edit-words", right, |ui| {
            ui.spacing = 10.;
            let w = right.width();
            let r = ui.add(TextEdit::new(name).width(w).hint(tr("Name")));
            if self.v.menu_focus {
                ui.ctx.set_focus(Some(r.id));
                self.v.menu_focus = false;
            }
            if me {
                ui.space(2.);
                para(ui, tr("This is how others see you on Spotify, also in the app of your phone."));
                return;
            }
            ui.add(TextEdit::new(desc).width(w).rows(3).hint(tr("Description")));
            // Until Spotify says how it is there is nothing to choose from.
            if let Some(public) = chosen {
                let mut at = usize::from(!public);
                ui.add(segments(&mut at, &[tr("Public"), tr("Private")]).width(w));
                if let Some(e) = self.v.editing_list.as_mut().filter(|_| at != usize::from(!public)) {
                    e.public = Some(at == 0);
                }
                let what = if at == 0 { tr("It shows on your profile.") } else { tr("It doesn’t show on your profile.") };
                let line = row(ui, 18.);
                text(ui, line, what, 12.5, Weight::Medium, faint_color());
            }
        });
        let save = menus::buttons(ui, a, tr("Save"), tr("Cancel"), close);
        let (name, desc) = (name.trim(), desc.trim());
        if !save || name.is_empty() || busy {
            return None;
        }
        // It stays, for the window to be drawn while it closes.
        let e = self.v.editing_list.as_ref()?;
        let words = (name.to_owned(), desc.to_owned());
        let old_name = e.before.0.clone();
        let change = Details {
            words: (words != (e.before.0.trim().to_owned(), e.before.1.trim().to_owned())).then_some(words),
            public: e.public.filter(|p| Some(*p) != known),
            photo: e.jpeg.clone().map(|jpeg| (jpeg, art)),
        };
        if change.words.is_none() && change.public.is_none() && change.photo.is_none() {
            *close = true;
            return None;
        }
        if let Some((_, art)) = &change.photo {
            self.cover_changes(&uri, art);
        }
        if let Some((name, _)) = change.words.as_ref().filter(|_| me) {
            self.v.new_name = Some((old_name, name.clone()));
        }
        Some(Change::Details(uri, change))
    }
    /// The cover on the page of a playlist of the listener's own: it opens the
    /// window.
    pub fn cover_button(&mut self, ui: &mut Ui, l: &PlaylistPage) {
        let here = self.v.hero_current.as_ref().filter(|(r, _)| *r == self.route).map(|(_, a)| *a);
        let Some(a) = here.filter(|a| !self.v.rendering_old && a.intersects(&ui.clip)) else {
            return;
        };
        if self.morph_hides_hero(ui.ctx.time) || !self.pages.contains_key(&Route::item(&l.uri)) {
            return;
        }
        if edit_over(ui, a, wing((a.width() * 0.17).min(42.)), tr("Edit playlist")) {
            self.edit_list(ui.ctx, l);
        }
    }

    /// Adds every song of a playlist to another, once they are all here.
    pub fn pour(&mut self, ctx: &mut Context, from: &str, to: String, name: String, fresh: bool) {
        let from = Route::item(from);
        // One that failed gets another chance.
        self.errors.remove(&from);
        self.ensure(&from);
        if !self.pages.contains_key(&from) {
            ctx.toast(Some(Icon::Clock), tr("Loading its songs…"));
        }
        self.v.pour = Some(Pour { from, to, name, fresh });
    }
    pub fn pour_tick(&mut self, ctx: &mut Context) {
        if let Some((from, to)) = self.v.new_list.take() {
            self.pour(ctx, &from, to, String::new(), true);
        }
        let Some(p) = self.v.pour.as_ref().filter(|_| self.pending.is_none()) else {
            return;
        };
        let songs = match self.pages.get(&p.from).map(AsRef::as_ref) {
            Some(Page::List(l)) => songs_of(l),
            _ if self.errors.contains_key(&p.from) => {
                self.v.pour = None;
                ctx.toast(Some(Icon::Warning), tr("Couldn’t load its songs. Try again."));
                return;
            }
            // Its page can be let go of while it waits.
            _ => {
                let from = p.from.clone();
                return self.ensure(&from);
            }
        };
        let Some(p) = self.v.pour.take() else {
            return;
        };
        if songs.is_empty() {
            ctx.toast(Some(Icon::Info), tr("It has no songs to add."));
        } else if p.fresh {
            self.change(ctx, Change::Add(p.to, songs, None));
        } else {
            self.add_to_list(ctx, p.to, p.name, songs);
        }
    }
}

/// Over a picture that leads to its window: says so under the pointer.
pub fn edit_over(ui: &mut Ui, a: Rect, shape: Corner, label: &str) -> bool {
    let (r, h) = hit(ui, "own-cover", a, label);
    if h > 0.01 {
        ui.painter().fill(a, shape, Color::black(0.5 * h));
        ui.painter().icon(a.center() - vec2(0., 12.), 32., Icon::Pencil, Color::WHITE.fade(h));
        center(ui, sub(a, 0., a.height() * 0.5 + 12., a.width(), 22.), label, 14., Weight::Semibold, Color::WHITE.fade(h));
    }
    r.clicked()
}

/// What another playlist can take of this one.
fn songs_of(l: &PlaylistPage) -> Vec<Track> {
    let takes = |t: &&Track| ["spotify:track:", "spotify:episode:"].iter().any(|k| t.uri.starts_with(k));
    l.tracks.iter().filter(takes).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(w: u32, h: u32, format: image::ImageFormat, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(pixel(x, y)));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn any_photo_becomes_a_small_square() {
        // Noise hardly gets smaller, which is the worst case.
        let mut seed = 7u32;
        let noise: Vec<u8> = (0..1600 * 900 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let at = |x: u32, y: u32| ((y * 1600 + x) * 4) as usize;
        let png = file(1600, 900, image::ImageFormat::Png, |x, y| [noise[at(x, y)], noise[at(x, y) + 1], noise[at(x, y) + 2], 255]);
        let p = prepare(&png).unwrap();
        assert!(p.jpeg.starts_with(&[0xff, 0xd8]) && p.jpeg.len().div_ceil(3) * 4 <= MOST);
        assert_eq!(p.shown.0, p.shown.1);
        // The middle stays, and what is transparent is white.
        let sides = file(900, 300, image::ImageFormat::Png, |x, _| if (300..600).contains(&x) { [0, 0, 0, 0] } else { [255, 0, 0, 255] });
        let p = prepare(&sides).unwrap();
        assert_eq!((p.shown.0, p.shown.1), (300, 300));
        assert!(p.shown.2.chunks(4).all(|c| c[..3].iter().all(|v| *v > 240)));
        assert!(prepare(b"not a photo").is_none());
    }

    #[test]
    fn a_new_cover_stays_until_spotify_has_one() {
        let new = NewCover { before: vec!["old".into(), "small".into()], art: own_art("mine".into()) };
        let after = |url: &str| {
            let mut art = own_art(url.into());
            new.over(&mut art);
            art.sources[0].url.clone()
        };
        assert_eq!((after("old"), after("small"), after("theirs")), ("mine".into(), "mine".into(), "theirs".into()));
        let mut none = ImageSet::default();
        new.over(&mut none);
        assert_eq!(none.sources[0].url, "mine");
    }

    #[test]
    fn only_what_a_playlist_takes_goes_to_the_other() {
        let of = |uri: &str| whole(uri, "");
        let l = PlaylistPage {
            tracks: ["spotify:track:a", "spotify:local:b", "", "spotify:episode:c", "spotify:track:a"].map(of).to_vec(),
            ..Default::default()
        };
        let uris: Vec<_> = songs_of(&l).into_iter().map(|t| t.uri).collect();
        assert_eq!(uris, ["spotify:track:a", "spotify:episode:c", "spotify:track:a"]);
        assert!(is_whole(&of("spotify:playlist:p")) && !is_whole(&of("spotify:track:a")));
    }
}
