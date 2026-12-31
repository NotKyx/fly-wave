//! The page of a Blend: to invite somebody, or to join whoever invited.
use super::*;
use flywave_core::blend::{Invitation, State};

/// Two circles that overlap, as the tastes do.
const FACE: f32 = 150.;
const OVER: f32 = 26.;

enum Press {
    Invite,
    Join,
    Open(String),
}

/// Spotify's own words, if it sent any.
fn words<'a>(theirs: &'a str, ours: &'a str) -> &'a str {
    if theirs.is_empty() { ours } else { theirs }
}

impl Desk {
    pub fn blend_page(&mut self, ui: &mut Ui, id: &str, i: &Invitation) {
        let wide = ui.available_width();
        ui.space((ui.clip.height() * 0.12).clamp(8., 90.));
        let a = row(ui, FACE + 8.);
        let me = self.pages.get(&Route::Profile).cloned();
        let mine = match me.as_deref() {
            Some(Page::Profile(user)) => user.avatar.clone(),
            _ => ImageSet::default(),
        };
        // Whoever invited comes first, and then the listener.
        let faces: Vec<Option<ImageSet>> = match i.people.as_slice() {
            _ if id.is_empty() => vec![Some(mine), None],
            [] => vec![Some(ImageSet::default()), Some(mine)],
            [one] if i.state == State::Ready => vec![Some(one.art()), Some(mine)],
            [one] => vec![Some(one.art()), None],
            more => more.iter().take(5).map(|p| Some(p.art())).collect(),
        };
        let step = FACE - OVER;
        let size = if faces.len() > 2 { (wide / (faces.len() as f32 * step + OVER)).min(1.) } else { 1. };
        let (face, step) = (FACE * size, step * size);
        let left = a.center().x - (step * (faces.len() - 1) as f32 + face) * 0.5;
        for (n, art) in faces.iter().enumerate() {
            let b = rect(left + n as f32 * step, a.top() + 4., face, face);
            if n > 0 {
                ui.painter().fill(b.expand(5.), Corner::Capsule, petrol());
            }
            match art {
                Some(art) => self.cover(ui, b, art, true, Icon::User),
                None => {
                    ui.painter().fill(b, Corner::Capsule, selection(0.24));
                    ui.painter().stroke(b, Corner::Capsule, 1.5, selection(0.7));
                    ui.painter().icon(b.center(), 46., Icon::Plus, WHITE);
                }
            }
        }
        ui.space(12.);
        let (title, detail) = match i.state {
            State::Pending => (
                tr("Blend with a friend"),
                tr("Spotify makes a playlist from the taste of both, and keeps it up to date. Send the link to whoever you want."),
            ),
            State::Ready => (tr("Join this Blend"), tr("Spotify makes a playlist from the taste of everyone in it.")),
            State::Full => (tr("This Blend is full"), tr("You can start one of your own.")),
            State::Joined => (tr("You’re already in this Blend"), ""),
            State::Gone => (tr("This Blend is gone"), tr("You can start one of your own.")),
        };
        let middle = TextStyle::new(29.).weight(Weight::Bold).align(TextAlign::Center);
        let column = wide.min(520.);
        let within = |ui: &mut Ui, s: &str, style: TextStyle, color: Color| {
            let style = style.wrap(column);
            let h = ui.ctx.text.layout(s, &style).size.y;
            let a = row(ui, h + 4.);
            let b = sub(a, (a.width() - column) * 0.5, 0., column, h);
            ui.in_rect(("blend", s), b, |ui| {
                ui.styled_text(s, style, color);
            });
        };
        within(ui, words(&i.title, title), middle, text_color());
        let detail = words(&i.subtitle, detail);
        if !detail.is_empty() {
            within(ui, detail, TextStyle::new(15.).align(TextAlign::Center), muted_color());
        }
        ui.space(8.);

        let busy = self.v.blend_busy;
        let (label, icon, press) = match (i.state, &i.playlist) {
            (State::Joined, Some(uri)) => (tr("Open the Blend"), Icon::Play, Press::Open(uri.clone())),
            (State::Ready, _) => (tr("Join"), Icon::Check, Press::Join),
            _ if self.v.blend_link.is_some() => (tr("Copy again"), Icon::Copy, Press::Invite),
            _ => (tr("Copy an invitation"), Icon::Link, Press::Invite),
        };
        let a = row(ui, 44.);
        if busy {
            spinner(ui, a.center(), 0.9);
        } else {
            let w = pill_width(ui.ctx, label);
            let b = sub(a, (a.width() - w) * 0.5, 2., w, 40.);
            if pill(ui, "blend-go", b, label, Some(icon), true) {
                match press {
                    Press::Open(uri) => self.go(Route::item(&uri)),
                    Press::Join => {
                        self.v.blend_busy = true;
                        self.jobs.blend_join(id.to_owned());
                    }
                    Press::Invite => match self.v.blend_link.clone() {
                        Some(link) => self.copy_invitation(ui.ctx, &link),
                        None => {
                            self.v.blend_busy = true;
                            self.jobs.blend_link();
                        }
                    },
                }
            }
        }
        if matches!(i.state, State::Pending | State::Ready) {
            ui.space(2.);
            let note = tr("Up to 10 people. They see your name and photo, and you see theirs.");
            within(ui, words(&i.note, note), TextStyle::new(12.5).align(TextAlign::Center), faint_color());
        }
    }
    fn copy_invitation(&mut self, ctx: &mut Context, link: &str) {
        ctx.copy_text(tf("Join my Blend on Spotify: {link}", &[("link", link)]));
        ctx.toast(Some(Icon::Copy), tr("Invitation copied. Paste it in a chat."));
    }
    /// After inviting, a new playlist of Spotify's in the library is the Blend:
    /// somebody joined. Goes there, if its page still waits.
    pub fn blend_ready(&mut self, ctx: &mut Context, library: &Page) {
        if self.v.blend_link.is_none() || self.route != Route::Blend(String::new()) {
            return;
        }
        let before = self.pages.get(&Route::library()).map(AsRef::as_ref);
        let (Some(Page::Library(before)), Page::Library(now)) = (before, library) else {
            return;
        };
        if let Some(uri) = new_blend(&before.items, &now.items) {
            self.v.blend_link = None;
            self.go(Route::item(&uri));
            ctx.toast(Some(Icon::Check), tr("Your Blend is ready"));
        }
    }
    pub fn blend_link_came(&mut self, ctx: &mut Context, link: Result<String, u16>) {
        // Meanwhile the listener may have gone to another page.
        if !std::mem::take(&mut self.v.blend_busy) {
            return;
        }
        match link {
            Ok(link) => {
                self.copy_invitation(ctx, &link);
                self.v.blend_link = Some(link);
            }
            Err(number) => ctx.toast(
                Some(Icon::Warning),
                tf("Spotify didn’t give a link ({number}). Try again later.", &[("number", &number.to_string())]),
            ),
        }
    }
    pub fn blend_joined(&mut self, ctx: &mut Context, id: &str, playlist: Result<String, u16>) {
        let here = std::mem::take(&mut self.v.blend_busy) && self.route == Route::Blend(id.into());
        match playlist {
            Ok(uri) => {
                self.pages.remove(&Route::Blend(id.into()));
                self.reload(Route::library());
                ctx.toast(Some(Icon::Check), tr("You’re in the Blend"));
                if here {
                    self.go(Route::item(&uri));
                }
            }
            Err(number) => ctx.toast(
                Some(Icon::Warning),
                tf("Couldn’t join the Blend ({number}).", &[("number", &number.to_string())]),
            ),
        }
    }
}

fn new_blend(before: &[LibraryItem], now: &[LibraryItem]) -> Option<String> {
    let new = |i: &&LibraryItem| i.kind == LibraryKind::Playlist && !before.iter().any(|b| b.uri == i.uri);
    now.iter().filter(new).find(|i| i.subtitle == "Spotify").map(|i| i.uri.clone())
}

#[test]
fn a_blend_is_known_when_it_comes() {
    let item = |uri: &str, subtitle: &str| LibraryItem {
        uri: uri.into(), subtitle: subtitle.into(), kind: LibraryKind::Playlist, ..Default::default()
    };
    let before = [item("a", "You"), item("mix", "Spotify")];
    let with = |new: LibraryItem| [&[new], &before[..]].concat();
    assert_eq!(new_blend(&before, &with(item("b", "Spotify"))).as_deref(), Some("b"));
    assert_eq!(new_blend(&before, &with(item("b", "You"))), None, "one of their own");
    assert_eq!(new_blend(&before, &before), None);
}
