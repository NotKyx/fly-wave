//! When a panel takes or gives back its place beside the page, the page is
//! laid out once for its new width, and what was on screen glides there.
use super::*;

/// As long as the panel takes to come in.
const FOR: f64 = 0.36;
/// What is further to the right leaves a little later.
const WAVE: f32 = 0.04;

#[derive(Default)]
pub struct Glide {
    /// When it began, and how wide the page was. Zero: never.
    since: f64,
    width: f32,
    /// Where everything was then, was drawn last, and is drawn now.
    from: HashMap<Id, Rect>,
    last: HashMap<Id, Rect>,
    now: HashMap<Id, Rect>,
    /// How far what the reader looks at moved down with the new layout.
    moved: Option<f32>,
    looking: bool,
}

/// Whether something is drawn again after a while away. Then it starts where it
/// belongs, and does not run there from where it was left.
pub fn came_back(ctx: &mut Context, id: Id) -> bool {
    let now = ctx.time;
    let last = ctx.try_get::<f64>(id);
    ctx.set(id, now);
    last.is_none_or(|t| now - t > 0.5)
}

/// From rest to rest, without going too far.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    1. - (1. - x).powi(3) * (1. + 3. * x)
}

fn between(a: Rect, b: Rect, t: f32) -> Rect {
    Rect { min: a.min.lerp(b.min, t), max: a.max.lerp(b.max, t) }
}

/// Where to draw something, and how much of it shows. What was not there, or
/// goes to another row, appears in its place instead of crossing the others.
fn place(from: Option<Rect>, to: Rect, t: f32) -> (Rect, f32) {
    match from.filter(|f| (f.min.y - to.min.y).abs() <= to.height() * 0.8) {
        Some(from) => (between(from, to, t), 1.),
        // Early, so that no place stays empty.
        None => (to.translate(vec2(22. * (1. - t), 0.)), (t * 2.).min(1.)),
    }
}

impl Glide {
    /// Before anything of a frame is drawn.
    pub fn frame(&mut self) {
        self.last = std::mem::take(&mut self.now);
    }
    pub fn start(&mut self, time: f64, width: f32) {
        self.from = self.last.clone();
        (self.since, self.width) = (time, width);
        (self.moved, self.looking) = (None, true);
    }
    pub fn moves(&self, time: f64) -> bool {
        self.since > 0. && time - self.since < FOR
    }
    /// How far it is, for something at `x` between the left edge and the right.
    fn at(&self, time: f64, x: f32) -> f32 {
        if !self.moves(time) {
            return 1.;
        }
        let gone = ((time - self.since) / FOR) as f32;
        ease((gone - WAVE * x.clamp(0., 1.)) / (1. - WAVE))
    }
}

impl Desk {
    /// Where something of the page is drawn now, and how much of it shows.
    pub fn glide(&mut self, ui: &mut Ui, id: Id, to: Rect) -> (Rect, f32) {
        let time = ui.ctx.time;
        if self.v.rendering_old {
            return (to, 1.);
        }
        let mut drawn = (to, 1.);
        if !self.extra.reduce && self.v.glide.moves(time) {
            let from = self.v.glide.from.get(&id).copied();
            if let Some(from) = from.filter(|f| self.v.glide.looking && f.top() >= ui.clip.top()) {
                self.v.glide.looking = false;
                self.v.glide.moved = Some(to.top() - from.top());
            }
            let t = self.v.glide.at(time, (to.left() - ui.clip.left()) / self.v.glide.width.max(1.));
            drawn = place(from, to, t);
            ui.ctx.request_repaint();
        }
        self.v.glide.now.insert(id, drawn.0);
        drawn
    }
    /// The width of something that fills the page.
    pub fn glide_width(&self, ui: &Ui, to: f32) -> f32 {
        let (g, time) = (&self.v.glide, ui.ctx.time);
        if self.extra.reduce || self.v.rendering_old || !g.moves(time) || g.width <= 0. {
            return to;
        }
        to + (g.width - to) * (1. - g.at(time, 0.))
    }
    /// How many more cards of a row were there, to see them leave.
    pub fn glide_more(&self, ui: &Ui, count: usize) -> usize {
        let g = &self.v.glide;
        match !self.extra.reduce && !self.v.rendering_old && g.moves(ui.ctx.time) {
            true => card_columns(g.width).0.saturating_sub(count),
            false => 0,
        }
    }
    /// How much shows of a card that has no place any more: soon nothing.
    pub fn glide_out(&self, ui: &Ui) -> f32 {
        (1. - self.v.glide.at(ui.ctx.time, 0.) * 2.).max(0.)
    }
    /// Keeps in place what the reader looks at: how far to scroll, once.
    pub fn glide_scroll(&mut self) -> Option<f32> {
        self.v.glide.moved.take().filter(|d| d.abs() > 0.5)
    }
}

#[test]
fn cards_glide_to_their_new_place() {
    let (a, b) = (rect(0., 0., 160., 200.), rect(100., 40., 140., 180.));
    assert_eq!(place(Some(a), b, 0.), (a, 1.));
    assert_eq!(place(Some(a), b, 1.), (b, 1.));
    let (half, shown) = place(Some(a), b, 0.5);
    assert_eq!((half.left(), half.width(), shown), (50., 150., 1.));
    // One that is new, or that goes to another row, does not fly over the rest.
    assert_eq!(place(None, b, 0.).1, 0.);
    assert_eq!(place(None, b, 1.), (b, 1.));
    assert_eq!(place(Some(a.translate(vec2(500., 400.))), b, 0.).1, 0.);
}

#[test]
fn what_was_away_comes_back_in_its_place() {
    let mut ctx = Context::new();
    let mut at = |time: f64| {
        ctx.begin_frame(vec2(400., 200.), 1., time, &[]);
        came_back(&mut ctx, Id::new("lyrics"))
    };
    assert!(at(1.), "the first time");
    // While it plays it is drawn several times a second.
    assert!(!at(1.02) && !at(1.27) && !at(1.52));
    assert!(at(9.) && !at(9.1));
}

#[test]
fn a_glide_starts_and_ends_at_rest() {
    assert_eq!((ease(0.), ease(1.), ease(7.)), (0., 1., 1.));
    // It hardly moves in the first and the last frame.
    assert!(ease(0.03) < 0.01 && ease(0.97) > 0.999);
    assert!((1..=100).all(|n| ease(n as f32 / 100.) >= ease((n - 1) as f32 / 100.)));
    let mut g = Glide::default();
    assert!(!g.moves(5.) && g.at(5., 0.) == 1., "nothing began");
    let id = Id::new("card");
    g.now.insert(id, rect(0., 0., 10., 10.));
    g.frame();
    g.start(5., 900.);
    assert!(g.from.contains_key(&id) && g.moves(5.1) && !g.moves(5.4));
    assert!(g.at(5.1, 0.) > g.at(5.1, 1.), "a wave from the left");
    assert_eq!((g.at(5., 0.), g.at(5.6, 1.)), (0., 1.));
}
