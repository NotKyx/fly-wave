//! Choosing several songs of a list, and dragging one or all of them to a
//! playlist in the sidebar.
use super::*;
use std::collections::BTreeMap;

/// How far the pointer moves before a press is a drag.
const SLOP: f32 = 6.;

/// The songs under the pointer, looked at in every frame.
#[derive(Clone)]
pub struct Songs(pub Arc<Vec<Track>>);

#[derive(Default)]
pub struct Picked {
    /// The list on screen that they are in.
    list: Option<Id>,
    /// Their places in it. One that has another song by now does not count.
    rows: BTreeMap<usize, String>,
    /// Where a range starts.
    from: Option<usize>,
    /// The row where the button went down.
    pressed: Option<(Id, usize)>,
}

impl Picked {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self { pressed: self.pressed, ..Self::default() };
    }
    pub fn has(&self, list: Id, row: usize, uri: &str) -> bool {
        self.list == Some(list) && self.rows.get(&row).is_some_and(|u| u == uri)
    }
    /// Adds one song or, if it is there, takes it out.
    fn toggle(&mut self, list: Id, row: usize, uri: &str) {
        if self.list != Some(list) {
            self.clear();
            self.list = Some(list);
        }
        if self.has(list, row, uri) {
            self.rows.remove(&row);
        } else {
            self.rows.insert(row, uri.to_owned());
        }
        self.from = Some(row);
    }
    /// Everything from the last one chosen to this one, as they are on screen.
    fn range(&mut self, list: Id, row: usize, shown: &[(usize, &str)]) {
        let at = |row| shown.iter().position(|(r, _)| *r == row);
        let from = self.from.filter(|_| self.list == Some(list)).and_then(at);
        let Some(to) = at(row) else { return };
        let from = from.unwrap_or(to);
        let start = shown[from].0;
        self.clear();
        self.list = Some(list);
        let part = &shown[from.min(to)..=from.max(to)];
        self.rows = part.iter().map(|(r, uri)| (*r, (*uri).to_owned())).collect();
        self.from = Some(start);
    }
}

/// Whether songs can be dropped on it. Those of others only take them from the
/// menu: the library does not say which of them can be changed.
fn takes_songs(item: &LibraryItem) -> bool {
    item.kind == LibraryKind::Playlist && item.subtitle == "You"
}

impl Desk {
    /// A press that is over is not the start of anything.
    pub fn picking_frame(&mut self, ctx: &Context) {
        if ctx.input.pressed || !ctx.input.down {
            self.v.picked.pressed = None;
        }
    }
    /// A click with Ctrl or Shift chooses instead of playing. `shown` has the
    /// rows on screen, in order.
    pub fn pick(&mut self, ctx: &Context, list: Id, row: usize, shown: &[(usize, &str)]) -> bool {
        let keys = ctx.input.modifiers;
        let uri = shown.iter().find(|(r, _)| *r == row).map_or("", |(_, uri)| uri);
        if keys.shift {
            self.v.picked.range(list, row, shown);
        } else if keys.command {
            self.v.picked.toggle(list, row, uri);
        } else {
            self.v.picked.clear();
            return false;
        }
        true
    }
    /// Lifts this row, with the others that are chosen, once the pointer pulls.
    pub fn carry<'a>(&mut self, ui: &mut Ui, list: Id, row: usize, b: Rect, song: impl Fn(usize) -> Option<&'a Track>) {
        if self.v.rendering_old {
            return;
        }
        if ui.ctx.input.pressed && ui.pointer_over(b) {
            self.v.picked.pressed = Some((list, row));
        }
        let input = &ui.ctx.input;
        let pulled = input.pointer.is_some_and(|p| (p - input.press_origin).length() > SLOP);
        if self.v.picked.pressed != Some((list, row)) || !input.down || !pulled || ui.ctx.dragged_id().is_some() {
            return;
        }
        self.v.picked.pressed = None;
        let Some(one) = song(row) else { return };
        let chosen = self.v.picked.has(list, row, &one.uri);
        let rows: Vec<usize> = if chosen { self.v.picked.rows.keys().copied().collect() } else { vec![row] };
        let picked = &self.v.picked;
        let songs: Vec<Track> = rows
            .into_iter()
            .filter_map(|r| song(r).filter(|t| !chosen || picked.has(list, r, &t.uri)))
            .filter(|t| hosted::ours(&t.uri))
            .cloned()
            .collect();
        if !chosen {
            self.v.picked.clear();
        }
        if !songs.is_empty() {
            let id = list.with(("carried", row));
            ui.ctx.start_drag(id, Box::new(Songs(Arc::new(songs))), Vec2::ZERO, b.size());
        }
    }
    /// How a playlist in the sidebar shows that songs are over it, or that it
    /// does not take them. Returns what was let go on it.
    pub fn drop_target(&mut self, ui: &mut Ui, b: Rect, item: &LibraryItem) -> Option<Songs> {
        ui.ctx.dragged::<Songs>()?;
        let takes = takes_songs(item);
        if !takes {
            ui.painter().fill(b, wing(13.), petrol().fade(0.62));
            return None;
        }
        let area = b.intersect(ui.clip);
        let over = ui.ctx.drag_over::<Songs>(area);
        ui.painter().fill(b, wing(13.), accent_color().fade(if over { 0.26 } else { 0.05 }));
        ui.painter().stroke(b, wing(13.), 1., accent_color().fade(if over { 0.9 } else { 0.25 }));
        ui.ctx.take_drop::<Songs>(area)
    }
    /// The songs beside the pointer, above everything.
    pub fn draw_carried(&mut self, ctx: &mut Context) {
        let (Some(Songs(songs)), Some(at)) = (ctx.dragged::<Songs>(), ctx.input.pointer) else {
            return;
        };
        ctx.cursor = rust_glass::context::Cursor::Grab;
        let (Some(first), screen) = (songs.first(), ctx.screen) else {
            return;
        };
        let name = match songs.len() {
            1 => item_title(&first.uri, &first.title).to_owned(),
            n => pages::song_count(n as u64),
        };
        let w = (ctx.measure(&name, 14., Weight::Semibold).x.ceil() + 66.).min(280.);
        let b = rect(at.x + 12., at.y + 10., w, 46.).clamp_inside(screen.shrink(6.));
        let id = Id::new("carried-songs");
        let layer = ctx.layer(id, Order::Tooltip);
        let mut ui = Ui::new(ctx, layer, id, screen);
        ui.painter().shadow(b.translate(vec2(0., 4.)), wing(14.), 12., Color::black(0.4));
        ui.painter().fill(b, wing(14.), petrol());
        ui.painter().stroke(b, wing(14.), 1., accent_color().fade(0.6));
        self.cover(&mut ui, sub(b, 6., 6., 34., 34.), &first.art, false, Icon::Music);
        text(&mut ui, sub(b, 50., 0., w - 62., 46.), &name, 14., Weight::Semibold, text_color());
    }
}

/// How fast a list goes on while something is held near its end, in points
/// per second. Below zero is up.
pub fn edge_speed(list: Rect, y: f32) -> f32 {
    const EDGE: f32 = 40.;
    let (up, down) = (list.top() + EDGE - y, y - (list.bottom() - EDGE));
    if list.height() < EDGE * 3. || y < list.top() - EDGE || y > list.bottom() + EDGE {
        0.
    } else if up > 0. {
        -560. * (up / EDGE).min(1.)
    } else if down > 0. {
        560. * (down / EDGE).min(1.)
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_are_chosen_one_by_one_and_in_ranges() {
        let list = Id::new("list");
        // Sorted or searched, the rows on screen are not one after another.
        let shown = [(4, "e"), (0, "a"), (7, "h"), (2, "c")];
        let mut p = Picked::default();
        p.toggle(list, 0, "a");
        p.toggle(list, 2, "c");
        assert!(p.has(list, 0, "a") && p.has(list, 2, "c") && !p.has(list, 7, "h"));
        p.toggle(list, 2, "c");
        assert!(!p.has(list, 2, "c"), "the second time takes it out");
        p.toggle(list, 0, "a");
        assert!(p.is_empty());
        // From the last one, both ways, and again from the same place.
        p.toggle(list, 7, "h");
        p.range(list, 4, &shown);
        assert_eq!(p.rows.keys().copied().collect::<Vec<_>>(), [0, 4, 7]);
        p.range(list, 2, &shown);
        assert_eq!(p.rows.keys().copied().collect::<Vec<_>>(), [2, 7]);
        // Without a first one it is only that row.
        let mut p = Picked::default();
        p.range(list, 7, &shown);
        assert!(p.has(list, 7, "h") && p.rows.len() == 1);
        // Another list starts over, and a row with another song is not chosen.
        p.toggle(Id::new("other"), 1, "b");
        assert!(!p.has(list, 7, "h") && p.rows.len() == 1);
        assert!(!p.has(Id::new("other"), 1, "z"));
    }

    #[test]
    fn only_own_playlists_take_songs() {
        let item = |kind, owner: &str| LibraryItem { kind, subtitle: owner.into(), ..Default::default() };
        assert!(takes_songs(&item(LibraryKind::Playlist, "You")));
        for (kind, owner) in [
            (LibraryKind::Playlist, "Spotify"), (LibraryKind::Album, "You"),
            (LibraryKind::Folder, "You"), (LibraryKind::Artist, "Artist"),
        ] {
            assert!(!takes_songs(&item(kind, owner)));
        }
    }

    #[test]
    fn a_list_goes_on_near_its_ends() {
        let list = rect(0., 100., 200., 400.);
        assert_eq!(edge_speed(list, 300.), 0.);
        assert!(edge_speed(list, 105.) < 0. && edge_speed(list, 495.) > 0.);
        assert!(edge_speed(list, 490.) > edge_speed(list, 470.));
        assert_eq!(edge_speed(list, 20.), 0., "far away");
        assert_eq!(edge_speed(rect(0., 100., 200., 90.), 105.), 0., "too small for it");
    }
}
