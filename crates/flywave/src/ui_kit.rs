use super::*;
use std::hash::Hash;
pub const WHITE: Color = Color::hex(0xf3f8fc);
pub const MUTED: Color = Color::hex(0xb1c7d0);
pub const FAINT: Color = Color::hex(0x8aa6b1);
pub const ACCENT: Color = Color::hex(0x65ded5);
pub const INK: Color = Color::hex(0x06181e);
pub const PINK: Color = Color::hex(0xff83ac);
pub const PETROL: Color = Color::hex(0x0c252f);
pub const SKY: Color = Color::hex(0xc2dff8);
/// The Fly shape: two corners sweep round like a wing, two stay tight.
/// Straight corners, all alike, in the minimalist theme.
pub fn wing(r: f32) -> Corner {
    if css::sharp() { even(r) } else { fly_wing(r) }
}
/// Corners all alike, as round as the theme lets them.
pub fn even(r: f32) -> Corner {
    Corner::Radius(if css::sharp() { r.min(css::EDGE) } else { r })
}
/// The Fly shape in every theme, for the DJ.
pub fn fly_wing(r: f32) -> Corner {
    Corner::Wing {
        round: r,
        tight: (r * 0.26).max(3.5),
    }
}
/// The wing for a button: its sweeping corners take half the height.
pub fn blade(a: Rect) -> Corner {
    wing(a.width().min(a.height()) * 0.5)
}
pub const UV: Rect = rect(0., 0., 1., 1.);
pub fn accent_color() -> Color {
    css::active().accent.unwrap_or(ACCENT)
}
/// What cards and glass are tinted with.
pub fn petrol() -> Color {
    if css::dark() { Color::hex(0x161618) } else { PETROL }
}
/// Light blue for buttons and edges, or a light gray.
pub fn sky() -> Color {
    if css::dark() { Color::hex(0xd8dadc) } else { SKY }
}
/// Marks what is chosen, without color in the dark look.
pub fn selection(strength: f32) -> Color {
    if css::dark() { Color::white(strength * 0.6) } else { accent_color().fade(strength) }
}
pub fn text_color() -> Color {
    css::active().text.unwrap_or(WHITE)
}
pub fn muted_color() -> Color {
    css::active().muted.unwrap_or(MUTED)
}
pub fn faint_color() -> Color {
    css::active().faint.unwrap_or(FAINT)
}
pub fn ink_color() -> Color {
    css::active().ink.unwrap_or(INK)
}
pub fn glow(ctx: &mut Context) -> ImageId {
    load_mark(ctx);
    let mut pixels = Vec::with_capacity(256 * 256 * 4);
    for i in 0..65536 {
        let x = (i % 256) as f32 / 127.5 - 1.;
        let y = (i / 256) as f32 / 127.5 - 1.;
        let a = (1. - x * x - y * y).max(0.).powi(3);
        pixels.extend_from_slice(&[255, 255, 255, (255. * a) as u8])
    }
    ctx.add_image(256, 256, pixels)
}
pub fn background(ctx: &mut Context, g: ImageId, color: u32) {
    let s = ctx.screen;
    let (w, h) = (s.width(), s.height());
    let (hue, sat, _) = Color::hex(color).to_hsv();
    let c = Color::from_hsv(hue, sat.max(0.52), 0.84);
    let theme = css::active();
    let top = theme.bg_top.unwrap_or(Color::hex(0x0c252f));
    let bottom = theme.bg_bottom.unwrap_or(Color::hex(0x040f13));
    let glow_col = theme.bg_glow.unwrap_or_else(|| c.fade(0.46));
    let mut p = ctx.background();
    p.gradient(s, 0., top, bottom, vec2(0.25, 1.));
    if glow_col.a > 0.001 {
        p.image(
            Rect::from_center_size(vec2(w * 0.68, h * 0.04), vec2(w * 1.7, h * 1.6)),
            0.,
            g,
            UV,
            glow_col,
        );
    }
}
thread_local! {
    static MARK: std::cell::Cell<Option<ImageId>> = const { std::cell::Cell::new(None) };
}
/// Uploads the Fly Wave mark; [`logo`] draws it from then on.
fn load_mark(ctx: &mut Context) {
    let image = image::load_from_memory(include_bytes!("../../../assets/flywave-mark.png"))
        .expect("bundled mark")
        .into_rgba8();
    let (w, h) = image.dimensions();
    MARK.set(Some(ctx.add_image(w, h, image.into_raw())));
}
pub fn logo(ui: &mut Ui, a: Rect) {
    if let Some(mark) = MARK.get() {
        ui.painter().image(a, 0., mark, UV, Color::WHITE);
    }
}
/// As large as the window allows, up to a comfortable size.
pub fn welcome_size(screen: Rect) -> Vec2 {
    vec2(
        (screen.width() - 60.).clamp(534., 660.),
        (screen.height() - 64.).clamp(422., 500.),
    )
}
pub fn welcome_panel(id: impl Hash, screen: Rect, size: Vec2, t: f32, offset: f32) -> Panel {
    let area = Rect::from_center_size(
        screen.center() + vec2(0., offset + 15. * (1. - t)),
        size,
    );
    Panel::new(id, area).corner(wing(36.)).padding(29.).presence(t)
}

pub fn welcome_header(ui: &mut Ui, title: &str, subtitle: &str, t: f32, busy: bool) {
    let a = ui.available();
    let w = a.width();
    let area = sub(a, 0., 0., w, 58.);
    let time = (ui.ctx.time % 3600.) as f32;
    let moving = !ui.ctx.theme.reduce_motion;
    if moving && ui.ctx.input.focused {
        ui.ctx
            .request_repaint_after(Duration::from_millis(if ui.ctx.quality == Quality::Low {
                66
            } else {
                33
            }));
    }
    let mut p = ui.painter();
    for i in -19i32..=19 {
        let n = i.abs() as f32;
        if n <= 2. {
            continue; // The mark sits here.
        }
        let (x, width, height, alpha) = {
            // Stagger the peaks on each side without moving the mark.
            let level = if moving {
                let phase = time * 6. + i as f32 * 0.18;
                let wave = (phase - n * 0.72).sin();
                let beat = (phase * 1.91 + n * 1.53).sin();
                (0.53 + 0.29 * wave + 0.18 * beat).powi(2)
            } else {
                (n * 0.74).sin().powi(2) * 0.68
            };
            (
                i.signum() as f32 * (24. + 10. * n),
                4.,
                (5. + level * if busy { 35. } else { 29. }) * (0.25 + 0.75 * t),
                (20. - n) * (0.026 + 0.015 * level),
            )
        };
        let bar = Rect::from_center_size(area.center() + vec2(x, 0.), vec2(width, height));
        p.gradient(
            bar,
            Corner::Capsule,
            Color::hex(0xc2dff8).fade(alpha),
            Color::hex(0x65ded5).fade(alpha),
            vec2(0.2, 1.),
        );
    }
    drop(p);
    logo(
        ui,
        Rect::from_center_size(area.center() + vec2(2., -2.), vec2(66., 66.)),
    );
    center(ui, sub(a, 0., 66., w, 38.), title, 30., Weight::Bold, WHITE);
    center(
        ui,
        sub(a, 0., 105., w, 24.),
        subtitle,
        14.,
        Weight::Medium,
        MUTED,
    );
}

pub fn row(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate(vec2(ui.available_width(), h))
}
pub fn sub(a: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    rect(a.left() + x, a.top() + y, w, h)
}
fn themed_text_color(c: Color) -> Color {
    let theme = css::active();
    if c == WHITE {
        theme.text.unwrap_or(c)
    } else if c == MUTED {
        theme.muted.unwrap_or(c)
    } else if c == FAINT {
        theme.faint.unwrap_or(c)
    } else if c == ACCENT {
        theme.accent.unwrap_or(c)
    } else if c == INK {
        theme.ink.unwrap_or(c)
    } else {
        c
    }
}
pub fn text(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color) {
    draw_text(ui, a, s, size, weight, themed_text_color(c), false)
}
pub fn center(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color) {
    draw_text(ui, a, s, size, weight, themed_text_color(c), true)
}
fn draw_text(ui: &mut Ui, a: Rect, s: &str, size: f32, weight: Weight, c: Color, mid: bool) {
    if s.is_empty() || a.width() < 4. || !a.intersects(&ui.clip) {
        return;
    }
    let style = TextStyle::new(size).weight(weight);
    let s = s.lines().next().unwrap_or("");
    let mut l = ui.layout_text(s, &style);
    if l.size.x > a.width() + 0.05 {
        let id = Id::new(("fit", s, size.to_bits(), weight, a.width().to_bits()));
        let short = ui
            .ctx
            .try_get::<std::rc::Rc<String>>(id)
            .unwrap_or_else(|| {
                let (mut low, mut high) = (0, s.chars().count());
                while low < high {
                    let n = (low + high).div_ceil(2);
                    let t = format!("{}…", s.chars().take(n).collect::<String>());
                    if ui.layout_text(&t, &style).size.x <= a.width().floor() {
                        low = n
                    } else {
                        high = n - 1
                    }
                }
                let t = std::rc::Rc::new(format!("{}…", s.chars().take(low).collect::<String>()));
                ui.ctx.set(id, t.clone());
                t
            });
        l = ui.layout_text(&short, &style)
    }
    let x = if mid {
        a.center().x - l.size.x * 0.5
    } else {
        a.left()
    };
    ui.painter().text(
        vec2(x.round(), (a.center().y - l.size.y * 0.5).round()),
        &l,
        c,
    )
}
/// Draws clickable text that highlights and underlines on hover.
pub fn link_text_ex(
    ui: &mut Ui,
    key: impl Hash,
    a: Rect,
    label: &str,
    size: f32,
    weight: Weight,
    base: Color,
) -> (bool, bool) {
    if label.is_empty() || a.width() < 2. {
        return (false, false);
    }
    let w = ui.ctx.measure(label, size, weight).x.min(a.width());
    if w < 2. {
        return (false, false);
    }
    let b = rect(a.left(), a.top(), w, a.height());
    let (r, h) = hit(ui, key, b, label);
    let c = base.lerp(ACCENT, h);
    draw_text(ui, b, label, size, weight, c, false);
    if h > 0.01 {
        let y = a.center().y + size * 0.52 + 1.;
        ui.painter().line(
            vec2(b.left(), y),
            vec2(b.right(), y),
            1.25,
            ACCENT.fade(h.min(1.)),
        );
    }
    (r.clicked(), r.secondary_clicked)
}

pub struct ArtistHit {
    pub artist: ArtistRef,
    pub secondary: bool,
}

/// Renders a comma-separated artist line with individual hoverable links.
/// Returns the activated artist and whether it was a secondary (right) click.
pub fn artist_links(
    ui: &mut Ui,
    id: Id,
    a: Rect,
    artists: &[ArtistRef],
    fallback: &str,
    size: f32,
    weight: Weight,
    base: Color,
    targets: &mut Vec<(Rect, ArtistRef)>,
) -> Option<ArtistHit> {
    if artists.is_empty() {
        text(ui, a, label(fallback), size, weight, base);
        return None;
    }
    let mut clicked = None;
    let mut x = a.left();
    let style = TextStyle::new(size).weight(weight);
    let sep_w = ui.ctx.measure(", ", size, weight).x;
    for (i, ar) in artists.iter().enumerate() {
        if i > 0 {
            if a.right() - x < sep_w + 2. {
                break;
            }
            let l = ui.layout_text(", ", &style);
            let y = (a.center().y - l.size.y * 0.5).round();
            ui.painter().text(vec2(x.round(), y), &l, base);
            x += sep_w;
        }
        let max_w = a.right() - x;
        if max_w < 2. {
            break;
        }
        let w = ui.ctx.measure(&ar.name, size, weight).x;
        let b = rect(x, a.top(), w.min(max_w), a.height());
        let clickable = ar.uri.starts_with("spotify:") && !is_local_uri(&ar.uri);
        if clickable {
            targets.push((b, ar.clone()));
            let (left, right) =
                link_text_ex(ui, id.with(("artist", i)), b, &ar.name, size, weight, base);
            if left || right {
                clicked = Some(ArtistHit {
                    artist: ar.clone(),
                    secondary: right,
                });
            }
        } else {
            draw_text(ui, b, &ar.name, size, weight, base, false);
        }
        x += w;
        if w > max_w + 0.5 {
            break;
        }
    }
    clicked
}

/// Draws the explicit-content badge at the start of `a` and returns the
/// horizontal offset for the following text.
pub fn explicit_badge(ui: &mut Ui, a: Rect) -> f32 {
    let badge = rect(a.left(), a.center().y - 9., 19., 18.);
    ui.painter().fill(badge, even(5.5), Color::white(0.26));
    center(ui, badge, "E", 12.5, Weight::Bold, WHITE);
    24.
}

/// Says that Smart Shuffle brought a song. Returns the room it takes.
pub fn smart_mark(ui: &mut Ui, a: Rect) -> f32 {
    ui.painter().icon(vec2(a.left() + 7., a.center().y), 14., Icon::Sparkles, accent_color());
    19.
}

/// A short action beside a heading, against its right end.
pub fn quiet_button(ui: &mut Ui, key: impl Hash, heading: Rect, label: &str) -> bool {
    let w = ui.ctx.measure(label, 12.5, Weight::Semibold).x.ceil() + 22.;
    let a = rect(heading.right() - w, heading.top(), w, heading.height());
    let (r, h) = hit(ui, key, a, label);
    let b = a.shrink(press(ui, &r));
    ui.painter().fill(b, wing(9.), sky().fade(0.07 + 0.1 * h));
    center(ui, b, label, 12.5, Weight::Semibold, muted_color().lerp(text_color(), h));
    r.clicked()
}

/// Mint-green verified seal with a transparent check cutout (matches the badge asset).
pub fn verified_badge(ui: &mut Ui, center: Vec2, size: f32) {
    let mut p = ui.painter();
    p.icon(center, size, Icon::VerifiedBadge, Color::hex(0xc5f0c9));
}

#[derive(Clone)]
pub struct BioWord {
    pub text: String,
    pub uri: Option<String>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub semibold: bool,
}

pub struct BioLayout {
    pub words: Vec<BioWord>,
    pub height: f32,
    pub line_h: f32,
}

/// Parses Spotify biography HTML into paragraphs of inline text/link segments.
pub fn parse_bio_blocks(html: &str) -> Vec<Vec<(String, Option<String>)>> {
    let mut runs: Vec<(String, Option<String>)> = Vec::new();
    let mut link: Option<String> = None;
    let mut i = 0usize;
    let mut plain = String::new();
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with("<a ") || rest.starts_with("<a>") {
            if !plain.is_empty() {
                runs.push((decode_entities(&plain), link.take()));
                plain.clear();
            }
            let Some(end) = rest.find('>') else {
                break;
            };
            let tag = &rest[..end];
            let href = tag.find("href=\"").and_then(|p| {
                let after = &tag[p + 6..];
                after.find('"').map(|e| after[..e].to_string())
            });
            link = href;
            i += end + 1;
        } else if rest.starts_with("</a>") {
            if !plain.is_empty() {
                runs.push((decode_entities(&plain), link.take()));
                plain.clear();
            }
            link = None;
            i += 4;
        } else if rest.starts_with('<') {
            if let Some(end) = rest.find('>') {
                i += end + 1;
            } else {
                break;
            }
        } else {
            let next = rest.find('<').unwrap_or(rest.len());
            plain.push_str(&rest[..next]);
            i += next;
        }
    }
    if !plain.is_empty() {
        runs.push((decode_entities(&plain), link));
    } else if let Some(u) = link {
        // Nothing after an unclosed link tag.
        let _ = u;
    }
    let mut blocks: Vec<Vec<(String, Option<String>)>> = Vec::new();
    let mut cur: Vec<(String, Option<String>)> = Vec::new();
    for (text, uri) in runs {
        let mut parts = text.split('\n').peekable();
        while let Some(part) = parts.next() {
            let clean = part.trim_end_matches('\r');
            if !clean.is_empty() {
                if let Some(last) = cur.last_mut().filter(|(_, u)| *u == uri) {
                    last.0.push_str(clean);
                } else {
                    cur.push((clean.to_string(), uri.clone()));
                }
            }
            if parts.peek().is_some() && !cur.is_empty() {
                blocks.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        blocks.push(cur);
    }
    blocks
}

/// Lays out biography HTML with bold clickable inline links.
pub fn bio_layout(ui: &mut Ui, html: &str, width: f32) -> BioLayout {
    let size = 14.;
    let line_h = size * 1.42;
    let para_gap = size * 0.62;
    let space_w = ui.ctx.measure(" ", size, Weight::Regular).x.max(3.2);
    let blocks = parse_bio_blocks(html);
    let mut words = Vec::new();
    let mut y = 0f32;
    let mut first_block = true;
    let width = width.max(40.);
    for block in blocks {
        if !first_block {
            y += para_gap;
        }
        first_block = false;
        let mut tokens: Vec<(String, Option<String>, bool)> = Vec::new();
        let mut space = false;
        for (text, uri) in &block {
            let mut word = String::new();
            for ch in text.chars() {
                if ch.is_whitespace() {
                    if !word.is_empty() {
                        tokens.push((std::mem::take(&mut word), uri.clone(), space));
                    }
                    space = true;
                } else {
                    word.push(ch);
                }
            }
            if !word.is_empty() {
                tokens.push((word, uri.clone(), space));
                space = false;
            }
        }
        let mut x = 0f32;
        let mut line_has = false;
        for (word, uri, space_before) in tokens {
            let semibold = uri.is_some();
            let weight = if semibold {
                Weight::Semibold
            } else {
                Weight::Regular
            };
            let ww = ui.ctx.measure(&word, size, weight).x;
            let sp = if space_before && line_has {
                space_w
            } else {
                0.
            };
            if line_has && x + sp + ww > width {
                y += line_h;
                x = 0.;
            } else if line_has {
                x += sp;
            }
            words.push(BioWord {
                text: word,
                uri: uri.filter(|u| u.starts_with("spotify:") || u.starts_with("http")),
                x,
                y,
                width: ww,
                semibold,
            });
            x += ww;
            line_has = true;
        }
        if line_has {
            y += line_h;
        }
    }
    BioLayout {
        words,
        height: y.max(line_h),
        line_h,
    }
}

/// Draws a biography layout at `origin`. Returns a clicked link URI, if any.
pub fn draw_bio(
    ui: &mut Ui,
    id: Id,
    origin: Vec2,
    layout: &BioLayout,
    base: Color,
) -> Option<String> {
    let size = 14.;
    let mut clicked = None;
    for (i, w) in layout.words.iter().enumerate() {
        let style = TextStyle::new(size).weight(if w.semibold {
            Weight::Semibold
        } else {
            Weight::Regular
        });
        let l = ui.layout_text(&w.text, &style);
        let pos = vec2((origin.x + w.x).round(), (origin.y + w.y).round());
        if let Some(uri) = &w.uri {
            let a = rect(
                origin.x + w.x,
                origin.y + w.y,
                w.width.max(2.),
                layout.line_h,
            );
            let (r, h) = hit(ui, id.with(("bio-link", i)), a, &w.text);
            let c = WHITE.lerp(ACCENT, h);
            ui.painter().text(pos, &l, c);
            if h > 0.01 {
                let y = origin.y + w.y + size * 1.16;
                ui.painter().line(
                    vec2(a.left(), y),
                    vec2(a.left() + a.width(), y),
                    1.2,
                    ACCENT.fade(h.min(1.)),
                );
            }
            if r.clicked() {
                clicked = Some(uri.clone());
            }
        } else {
            ui.painter().text(pos, &l, base);
        }
    }
    clicked
}

pub fn title(ui: &mut Ui, s: &str) {
    let a = row(ui, 48.);
    text(ui, a, s, 33., Weight::Bold, text_color())
}
pub fn heading(ui: &mut Ui, s: &str) {
    let a = row(ui, 35.);
    text(ui, a, s, 22., Weight::Bold, text_color())
}
/// A choice between a few options, in the app's own colors.
pub fn segments<'a>(selected: &'a mut usize, labels: &'a [&'a str]) -> Segmented<'a> {
    Segmented::new(selected, labels)
        .thumb_color(Color::hex(if css::dark() { 0x3a3c3e } else { 0x2f6270 }))
        .track_color(if css::dark() { Color::white(0.05) } else { INK.fade(0.38) })
}
pub fn para(ui: &mut Ui, s: &str) {
    if !s.is_empty() {
        ui.styled_text(
            s,
            TextStyle::new(14.).wrap(ui.available_width()),
            muted_color(),
        );
    }
}
pub fn hit(ui: &mut Ui, key: impl Hash, a: Rect, label: &str) -> (Response, f32) {
    let id = ui.make_id(key);
    let r = ui.interact(id, a, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer
    }
    ui.ctx.focusable(id);
    if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, a) {
        n.label(label);
    }
    let t = ui
        .ctx
        .animate_bool(id.with("hover"), r.hovered, Tuning::SNAP);
    // Around the shape of what is there: a row, a button or a card.
    let round = if a.width() > a.height() * 5. { 14. } else { (a.width().min(a.height()) * 0.5).min(24.) };
    ui.focus_ring(id, a, wing(round + 3.5));
    (r, t)
}
pub fn press(ui: &mut Ui, r: &Response) -> f32 {
    ui.ctx
        .animate_bool(r.id.with("down"), r.held, Tuning::PRESS)
}
pub fn surface(ui: &mut Ui, a: Rect, r: f32, t: f32) {
    let theme = css::active();
    let op = theme.surface_opacity.unwrap_or(1.0);
    let top = theme
        .surface_bg
        .unwrap_or_else(|| sky().fade(0.085 + t * 0.085))
        .fade(op);
    let bottom = theme
        .surface_bg_bottom
        .or(theme.surface_bg)
        .unwrap_or_else(|| sky().fade(0.085 + t * 0.085))
        .fade(op);
    let border = theme
        .surface_border
        .unwrap_or_else(|| sky().fade(0.12 + t * 0.16))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(a, wing(r), top, bottom, vec2(0.4, 1.));
    p.stroke(a, wing(r), 1., border)
}
/// A card dark enough for its words to be read over any artwork.
pub fn panel(ui: &mut Ui, a: Rect, r: f32) {
    if css::active().surface_bg.is_none() {
        ui.painter().fill(a, wing(r), petrol().fade(0.46));
    }
    surface(ui, a, r, 0.);
}
pub fn icon(ui: &mut Ui, key: impl Hash, a: Rect, i: Icon, label: &str, on: bool) -> bool {
    let (r, h) = hit(ui, key, a, label);
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("on"), on, Tuning::SMOOTH);
    let b = a.shrink(d * 2.);
    let theme = css::active();
    let acc = accent_color();
    let txt = text_color();
    let mut_c = theme.icon_color.unwrap_or_else(muted_color);
    let c = if i == Icon::Heart { PINK } else { acc };
    let mode = matches!(i, Icon::Shuffle | Icon::Repeat | Icon::RepeatOne);
    let mut p = ui.painter();
    if mode {
        p.fill(b, blade(b), acc.fade(h * 0.12 + t * 0.12));
        p.stroke(b, blade(b), 1., acc.fade(t * 0.3));
    } else if let Some(hbg) = theme.icon_hover_bg {
        p.fill(b, blade(b), hbg.fade((h * 0.6 + t * 0.55).min(1.0)));
    } else {
        p.fill(b, blade(b), sky().fade(h * 0.14 + t * 0.08));
    }
    let side = a.width().min(a.height());
    let size = match i {
        Icon::TrackDetails
        | Icon::Lyrics
        | Icon::MusicQueue
        | Icon::Connect
        | Icon::ArrowsOut
        | Icon::ArrowsIn => {
            if a.width() >= 37. {
                22.
            } else {
                20.
            }
        }
        Icon::Volume | Icon::VolumeLow | Icon::VolumeX => 22.,
        _ if mode => side.min(40.) * 0.63,
        _ => side * 0.56,
    };
    p.icon(a.center(), size, i, mut_c.lerp(txt, h).lerp(c, t));
    if r.hovered && !label.is_empty() {
        tooltip(ui.ctx, r.id, r.rect, label)
    }
    r.clicked()
}
pub fn play(ui: &mut Ui, key: impl Hash, a: Rect, on: bool, loading: bool) -> bool {
    let (r, h) = hit(ui, key, a, if on { tr("Pause") } else { tr("Play") });
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("play"), on, Tuning::PRESS);
    let b = a.expand(1.45 * h - 2.8 * d);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let top = theme
        .play_bg
        .or(theme.button_active_bg)
        .unwrap_or_else(|| sky().lerp(accent_color(), h))
        .fade(op);
    let bottom = theme
        .play_bg_bottom
        .or(theme.play_bg)
        .or(theme.button_active_bg_bottom)
        .or(theme.button_active_bg)
        .unwrap_or_else(|| sky().lerp(accent_color(), h))
        .fade(op);
    let fg = theme
        .play_color
        .or(theme.button_active_color)
        .unwrap_or_else(ink_color)
        .fade(op);
    let mut p = ui.painter();
    p.shadow(b.translate(vec2(0., 3.)), blade(b), 9., Color::black(0.26 * op));
    p.gradient(b, blade(b), top, bottom, vec2(0.25, 1.));
    if !loading {
        for (i, k) in [(Icon::Pause, t), (Icon::Play, 1. - t)] {
            if k > 0.01 {
                p.icon(
                    a.center(),
                    b.width() * 0.55 * (0.6 + k * 0.4),
                    i,
                    fg.fade(k.min(1.)),
                )
            }
        }
    } else {
        ui.in_rect(r.id.with("wait"), a.shrink(a.width() * 0.24), |ui| {
            ui.add(Spinner::new().size(a.width() * 0.52).color(fg));
        });
    }
    r.clicked()
}
pub fn pill(ui: &mut Ui, key: impl Hash, a: Rect, s: &str, i: Option<Icon>, on: bool) -> bool {
    let (r, h) = hit(ui, key, a, s);
    let d = press(ui, &r);
    let t = ui.ctx.animate_bool(r.id.with("sel"), on, Tuning::SNAP);
    let b = a.shrink(1.7 * d - 0.7 * h);
    let theme = css::active();
    let op = theme.button_opacity.unwrap_or(1.0);
    let fg_normal = theme.button_color.unwrap_or_else(text_color);
    let fg_active = theme.button_active_color.unwrap_or_else(ink_color);
    let c = fg_normal.lerp(fg_active, t).fade(op);
    let base_top = theme
        .button_bg
        .unwrap_or_else(|| sky().fade(0.11 + h * 0.1));
    let base_bottom = theme
        .button_bg_bottom
        .or(theme.button_bg)
        .unwrap_or_else(|| sky().fade(0.11 + h * 0.1));
    let (norm_top, norm_bottom) = if let Some(hov) = theme.button_hover_bg {
        (base_top.lerp(hov, h), base_bottom.lerp(hov, h))
    } else if theme.button_bg.is_some() {
        (
            base_top.lerp(Color::white(base_top.a), h * 0.18),
            base_bottom.lerp(Color::white(base_bottom.a), h * 0.18),
        )
    } else {
        (base_top, base_bottom)
    };
    let act_top = theme.button_active_bg.unwrap_or(sky());
    let act_bottom = theme
        .button_active_bg_bottom
        .or(theme.button_active_bg)
        .unwrap_or(sky());
    let border = theme
        .button_border
        .unwrap_or_else(|| sky().fade(0.14 + h * 0.12))
        .fade(op);
    let mut p = ui.painter();
    p.gradient(
        b,
        blade(b),
        norm_top.lerp(act_top, t).fade(op),
        norm_bottom.lerp(act_bottom, t).fade(op),
        vec2(0.1, 1.),
    );
    p.stroke(b, blade(b), 1., border);
    let mut label = b.shrink2(vec2(8., 0.));
    if let Some(i) = i {
        let width = ui
            .ctx
            .measure(s, 14., Weight::Semibold)
            .x
            .min(b.width() - 43.);
        ui.painter().icon(
            vec2(b.center().x - width * 0.5 - 5., b.center().y),
            18.,
            i,
            c,
        );
        label.min.x += 23.;
    }
    center(ui, label, s, 14., Weight::Semibold, c);
    r.clicked()
}
const LEAVE: Color = Color::hex(0xd8274a);

/// What a button to keep something says: before, once it is kept, and with the
/// pointer over it then.
fn keep_words(follow: bool) -> [&'static str; 3] {
    match follow {
        true => [tr("Follow"), tr("Following"), tr("Unfollow")],
        false => [tr("Save"), tr("Saved"), tr("Remove")],
    }
}
/// Room for all that it says, so that nothing beside it moves.
pub fn keep_width(ctx: &mut Context, follow: bool) -> f32 {
    keep_words(follow).into_iter().map(|s| pill_width(ctx, s)).fold(112., f32::max)
}
/// Which of its words it says. Just pressed, the pointer is still there: it
/// turns red the next time that the pointer comes.
fn keep_state(on: bool, hovered: bool, just: bool) -> usize {
    match (on, hovered && !just) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    }
}
impl Desk {
    /// Save, or Saved, or a red Remove. `true` when it is pressed.
    pub fn keep_button(&mut self, ui: &mut Ui, key: impl Hash, a: Rect, follow: bool, on: bool) -> bool {
        let id = ui.make_id(key);
        let (r, h) = hit(ui, id, a, keep_words(follow)[if on { 2 } else { 0 }]);
        if self.v.just_kept == Some(r.id) && !r.hovered {
            self.v.just_kept = None;
        }
        let state = keep_state(on, r.hovered, self.v.just_kept == Some(r.id));
        let kept = ui.ctx.animate_bool(r.id.with("kept"), state == 1, Tuning::SNAP).clamp(0., 1.);
        let leave = ui.ctx.animate_bool(r.id.with("leave"), state == 2, Tuning::SNAP).clamp(0., 1.);
        let b = a.shrink(1.7 * press(ui, &r) - 0.7 * h);
        // To save calls for a press; kept is quiet, and only its mark has color.
        let new = (1. - kept - leave).clamp(0., 1.);
        let fill = sky().fade(0.11).lerp(sky(), new).lerp(LEAVE, leave);
        let edge = sky().fade(0.2).lerp(accent_color().fade(0.55), kept).lerp(LEAVE, leave);
        ui.painter().fill(b, blade(b), fill);
        ui.painter().stroke(b, blade(b), 1., edge);
        let label = keep_words(follow)[state];
        let mark = [Icon::Plus, Icon::Check, Icon::Close][state];
        let words = [ink_color(), text_color(), Color::WHITE][state];
        let width = ui.ctx.measure(label, 14., Weight::Semibold).x.min(b.width() - 43.);
        let at = vec2(b.center().x - width * 0.5 - 5., b.center().y);
        ui.painter().icon(at, 17., mark, if state == 1 { accent_color() } else { words });
        let mut line = b.shrink2(vec2(8., 0.));
        line.min.x += 23.;
        center(ui, line, label, 14., Weight::Semibold, words);
        if r.clicked() {
            self.v.just_kept = Some(r.id);
        }
        r.clicked()
    }
}

#[test]
fn a_kept_thing_is_not_red_right_away() {
    assert_eq!(keep_state(false, true, false), 0);
    assert_eq!(keep_state(true, true, true), 1, "the pointer is still there");
    assert_eq!(keep_state(true, false, false), 1);
    assert_eq!(keep_state(true, true, false), 2);
}

/// How wide a `pill` with an icon has to be for its whole label.
pub fn pill_width(ctx: &mut Context, label: &str) -> f32 {
    ctx.measure(label, 14., Weight::Semibold).x + 51.
}
pub fn action(ui: &mut Ui, label: &str, i: Icon, primary: bool) -> bool {
    let w = pill_width(ui.ctx, label);
    let a = ui.allocate(vec2(w, 36.));
    pill(ui, label, a, label, Some(i), primary)
}
pub fn empty(ui: &mut Ui, i: Icon, s: &str, detail: &str) {
    let a = row(ui, 144.);
    ui.painter()
        .icon(a.center() - vec2(0., 38.), 32., i, accent_color());
    center(ui, a, s, 19., Weight::Semibold, text_color());
    center(
        ui,
        a.translate(vec2(0., 30.)),
        detail,
        14.,
        Weight::Regular,
        muted_color(),
    )
}
pub fn spinner(ui: &mut Ui, mid: Vec2, alpha: f32) {
    sized_spinner(ui, mid, alpha, 16.);
}
pub fn sized_spinner(ui: &mut Ui, mid: Vec2, alpha: f32, radius: f32) {
    let tick = (ui.ctx.time * 12.) as usize;
    let mut p = ui.painter();
    for i in 0..12 {
        let a = i as f32 * std::f32::consts::TAU / 12.;
        let d = vec2(a.sin(), -a.cos());
        p.line(
            mid + d * (radius * 0.5625),
            mid + d * radius,
            3.5 * radius / 16.,
            Color::white(alpha * (1. - ((tick + 12 - i) % 12) as f32 * 0.073)),
        )
    }
    ui.ctx.request_repaint_after(Duration::from_millis(75));
}
struct ImageEntry {
    id: ImageId,
    bytes: usize,
    avg: u32,
    born: f64,
    seen: u64,
    aspect: f32,
    blur: ImageId,
}
// Base RGBA surfaces, before GPU mipmaps. Keep visible covers through transitions.
const ART_BUDGET: usize = 48 * 1024 * 1024;
const MAX_PENDING_ART: usize = 24;

#[derive(Default)]
pub struct Art {
    images: HashMap<String, ImageEntry>,
    bytes: usize,
    pending: HashSet<String>,
    failed: HashMap<String, f64>,
    wall: Option<ImageId>,
    previous: Option<ImageId>,
    since: f64,
}
impl Art {
    fn reserve(&mut self, url: &str, now: f64, avatar: bool) -> bool {
        !url.is_empty()
            && self.pending.len() < MAX_PENDING_ART + usize::from(avatar)
            && !self.images.contains_key(url)
            && !self.pending.contains(url)
            && self.failed.get(url).is_none_or(|t| now - t > 60.)
            && self.pending.insert(url.to_owned())
    }

    pub fn preload_avatar(&mut self, jobs: &Jobs, art: &ImageSet, now: f64) {
        if let Some(url) = art.pick(80).filter(|url| self.reserve(url, now, true)) {
            jobs.image(url, true);
        }
    }

    fn lookup(&mut self, ctx: &Context, jobs: &Jobs, url: String) -> Option<(ImageId, f64, f32)> {
        if let Some(e) = self.images.get_mut(&url) {
            e.seen = ctx.frame;
            return Some((e.id, e.born, e.aspect));
        }
        if self.reserve(&url, ctx.time, false) {
            jobs.image(url, false);
        }
        None
    }

    #[cfg(test)]
    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn clear(&mut self, ctx: &mut Context) {
        for (_, e) in self.images.drain() {
            ctx.remove_image(e.id);
            ctx.remove_image(e.blur)
        }
        *self = Self::default();
    }
    pub fn trim(&mut self, ctx: &mut Context) {
        while self.bytes > ART_BUDGET || self.images.len() > 160 {
            let Some(key) = self
                .images
                .iter()
                .filter(|(_, e)| {
                    ctx.frame.saturating_sub(e.seen) > 1
                        && Some(e.blur) != self.wall
                        && Some(e.blur) != self.previous
                })
                .min_by_key(|(_, e)| e.seen)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let e = self.images.remove(&key).unwrap();
            self.bytes -= e.bytes;
            ctx.remove_image(e.id);
            ctx.remove_image(e.blur);
        }
    }
    pub fn insert(
        &mut self,
        ctx: &mut Context,
        u: String,
        data: Option<(u32, u32, Vec<u8>, u32, Vec<u8>)>,
    ) {
        self.pending.remove(&u);
        if let Some((w, h, bytes, avg, backdrop)) = data {
            if self.images.contains_key(&u) {
                return;
            }
            self.failed.remove(&u);
            let size = bytes.len() + backdrop.len();
            self.bytes += size;
            self.images.insert(
                u,
                ImageEntry {
                    bytes: size,
                    blur: ctx.add_image(80, 80, backdrop),
                    id: ctx.add_image(w, h, bytes),
                    avg,
                    born: ctx.time,
                    seen: ctx.frame,
                    aspect: w as f32 / h as f32,
                },
            );
            self.trim(ctx);
            ctx.request_repaint()
        } else {
            self.failed.retain(|_, t| ctx.time - *t <= 60.);
            self.failed.insert(u, ctx.time);
        }
    }
    pub fn wallpaper(&mut self, ctx: &mut Context, art: Option<&ImageSet>, g: ImageId, color: u32) {
        let id = art.and_then(|art| {
            art.sources.iter().find_map(|s| {
                self.images.get_mut(&s.url).map(|e| {
                    e.seen = ctx.frame;
                    e.blur
                })
            })
        });
        let next = if art.is_none() {
            None
        } else {
            id.or(self.wall)
        };
        if next != self.wall {
            self.previous = self.wall;
            self.wall = next;
            self.since = ctx.time
        }
        let t = if ctx.theme.reduce_motion {
            1.
        } else {
            ((ctx.time - self.since) * 2.1).clamp(0., 1.) as f32
        };
        if t < 1. {
            ctx.request_repaint()
        } else {
            self.previous = None
        }
        let theme = css::active();
        let solid_custom_bg = theme.has_custom_bg()
            && theme.bg_top.map_or(true, |c| c.a >= 0.99)
            && theme.bg_bottom.map_or(true, |c| c.a >= 0.99);
        let wall_alpha = match theme.wallpaper_opacity {
            Some(op) => op.clamp(0., 1.),
            None if solid_custom_bg => 0.,
            None => 1.,
        };
        if theme.has_custom_bg()
            || self.wall.is_none()
            || (self.previous.is_none() && t < 1.)
            || wall_alpha < 0.999
        {
            background(ctx, g, color)
        }
        let s = ctx.screen;
        let mut p = ctx.background();
        let uv = rect(0.03, 0.06, 0.94, 0.88);
        if wall_alpha > 0.001 {
            if let Some(old) = self.previous {
                p.image(
                    s,
                    0.,
                    old,
                    uv,
                    Color::white((if self.wall.is_none() { 1. - t } else { 1. }) * wall_alpha),
                )
            }
            if let Some(new) = self.wall {
                p.image(
                    s,
                    0.,
                    new,
                    uv,
                    Color::white(t * t * (3. - 2. * t) * wall_alpha),
                )
            }
            if self.wall.is_some() || self.previous.is_some() {
                let ov = theme.bg_overlay_opacity.unwrap_or(1.);
                let (veil, top, bottom) = if css::dark() {
                    (Color::hex(0x0d0d0e), 0.79, 0.9)
                } else {
                    (INK, 0.62, 0.8)
                };
                p.gradient(
                    s,
                    0.,
                    veil.fade(top * wall_alpha * ov),
                    veil.fade(bottom * wall_alpha * ov),
                    vec2(-0.14, 1.),
                )
            }
        }
    }
    pub fn color(&self, art: &ImageSet) -> Option<u32> {
        art.sources
            .iter()
            .find_map(|s| self.images.get(&s.url).map(|i| i.avg))
    }
}
impl Desk {
    pub fn cover(&mut self, ui: &mut Ui, a: Rect, art: &ImageSet, round: bool, fallback: Icon) {
        self.cover_ex(ui, a, art, round, fallback, false, 1., 0.)
    }

    /// Cover art drawn without UV cropping (used for flip/squash transitions)
    /// with an optional darkening shade.
    pub fn cover_squashed(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        alpha_mul: f32,
        shade: f32,
    ) {
        self.cover_ex(ui, a, art, round, fallback, true, alpha_mul, shade)
    }

    /// Fits the whole image inside `area` preserving its real aspect ratio,
    /// with sharp square corners and no shadow (black letterbox bars show
    /// around it). Used by the artist gallery.
    pub fn cover_plain(&mut self, ui: &mut Ui, area: Rect, art: &ImageSet, fallback: Icon) {
        if !ui.clip.intersects(&area) || area.width() < 2. || area.height() < 2. {
            return;
        }
        let url = art.pick(if area.width() > 230. { 640 } else { 250 });
        let loaded = url.and_then(|url| self.art.lookup(ui.ctx, &self.jobs, url));
        let alpha = if ui.ctx.theme.reduce_motion {
            1.
        } else {
            loaded.map_or(0., |(_, born, _)| {
                ((ui.ctx.time - born) * 5.5).clamp(0., 1.) as f32
            })
        };
        if loaded.is_some() && alpha < 1. {
            ui.ctx.request_repaint();
        }
        let mut p = ui.painter();
        match loaded {
            Some((id, _, aspect)) => {
                let aspect = aspect.max(0.01);
                let target = area.width() / area.height();
                let size = if aspect > target {
                    vec2(area.width(), area.width() / aspect)
                } else {
                    vec2(area.height() * aspect, area.height())
                };
                let r = Rect::from_center_size(area.center(), size);
                p.image(r, 0., id, rect(0., 0., 1., 1.), WHITE.fade(alpha));
            }
            None => {
                p.icon(
                    area.center(),
                    area.height().min(200.) * 0.4,
                    fallback,
                    WHITE.fade(0.8),
                );
            }
        }
    }

    fn cover_ex(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        full_uv: bool,
        alpha_mul: f32,
        shade: f32,
    ) {
        if !ui.clip.intersects(&a) || a.width() < 0.5 || a.height() < 0.5 {
            return;
        }
        let corner = if round {
            Corner::Capsule
        } else {
            wing((a.width() * 0.17).min(42.))
        };
        let big = a.width() > 90.;
        let url = art.pick(if a.width() > 230. {
            520
        } else if big {
            250
        } else {
            80
        });
        let target_loaded = url
            .as_ref()
            .is_some_and(|u| self.art.images.contains_key(u));
        let mut loaded = url
            .as_ref()
            .and_then(|u| self.art.lookup(ui.ctx, &self.jobs, u.clone()));
        let mut instant = false;
        if target_loaded {
            instant = art.sources.iter().any(|s| {
                url.as_ref().is_some_and(|u| &s.url != u) && self.art.images.contains_key(&s.url)
            });
        } else {
            let mut best: Option<(String, u32)> = None;
            for s in &art.sources {
                if self.art.images.contains_key(&s.url) {
                    let w = s.width.or(s.height).unwrap_or(0);
                    if best.as_ref().is_none_or(|(_, bw)| w > *bw) {
                        best = Some((s.url.clone(), w));
                    }
                }
            }
            if let Some((u, _)) = best {
                if let Some(entry) = self.art.lookup(ui.ctx, &self.jobs, u) {
                    loaded = Some(entry);
                    instant = true;
                }
            }
        }
        let alpha = (if ui.ctx.theme.reduce_motion || instant {
            1.
        } else {
            loaded.map_or(0., |(_, born, _)| {
                ((ui.ctx.time - born) * 5.5).clamp(0., 1.) as f32
            })
        }) * alpha_mul;
        if loaded.is_some() && alpha < 1. && alpha_mul >= 1. && !instant {
            ui.ctx.request_repaint()
        }
        let mut p = ui.painter();
        if big && shade < 0.05 {
            p.shadow(a, corner, 19., Color::black(0.38))
        }
        if loaded.is_none() || (!instant && alpha < 1.) {
            let (hi, lo) = if fallback == Icon::Heart {
                (0x0f6f78, 0x65ded5)
            } else if css::dark() {
                (0x3a3c3e, 0x1a1b1c)
            } else {
                (0x31505a, 0x102b35)
            };
            p.gradient(a, corner, Color::hex(hi), Color::hex(lo), vec2(0.65, 1.));
            p.icon(
                a.center(),
                (a.width().min(a.height()) * 0.44).max(4.),
                fallback,
                WHITE.fade((1. - alpha).max(0.)),
            )
        }
        if let Some((id, _, aspect)) = loaded {
            let aspect = aspect.max(0.01);
            let target = (a.width() / a.height().max(1.)).max(0.01);
            let (ux, uy, uw, uh) = if full_uv {
                (0., 0., 1., 1.)
            } else if aspect > target {
                let w = target / aspect;
                ((1. - w) * 0.5, 0., w, 1.)
            } else {
                let h = aspect / target;
                (0., (1. - h) * 0.5, 1., h)
            };
            p.image(
                a,
                corner,
                id,
                rect(ux, uy, uw, uh),
                WHITE.fade(alpha.min(1.)),
            )
        }
        if shade > 0.001 {
            p.fill(a, corner, Color::black(shade));
        }
        p.stroke(a, corner, 1., Color::white(0.12))
    }

    /// Floating artwork used by shared-element page transitions. Prefers the
    /// largest already loaded source so the card never flashes its fallback.
    pub fn morph_cover(
        &mut self,
        ui: &mut Ui,
        a: Rect,
        art: &ImageSet,
        round: bool,
        fallback: Icon,
        alpha: f32,
    ) {
        if !ui.clip.intersects(&a) || a.width() < 0.5 {
            return;
        }
        let corner = if round {
            Corner::Capsule
        } else {
            wing((a.width() * 0.17).min(42.))
        };
        let target_url = art.pick(if a.width() > 230. {
            520
        } else if a.width() > 90. {
            250
        } else {
            80
        });
        let mut loaded = target_url
            .as_ref()
            .and_then(|u| self.art.lookup(ui.ctx, &self.jobs, u.clone()))
            .map(|(id, _, aspect)| (id, aspect));
        if loaded.is_none() {
            let mut best: Option<(String, u32)> = None;
            for s in &art.sources {
                if self.art.images.contains_key(&s.url) {
                    let w = s.width.or(s.height).unwrap_or(0);
                    if best.as_ref().is_none_or(|(_, bw)| w > *bw) {
                        best = Some((s.url.clone(), w));
                    }
                }
            }
            if let Some((u, _)) = best {
                loaded = self
                    .art
                    .lookup(ui.ctx, &self.jobs, u)
                    .map(|(id, _, aspect)| (id, aspect));
            }
        }
        let mut p = ui.painter();
        if a.width() > 90. {
            p.shadow(a, corner, 19., Color::black(0.38 * alpha));
        }
        if let Some((id, aspect)) = loaded {
            let aspect = aspect.max(0.01);
            let target = (a.width() / a.height().max(1.)).max(0.01);
            let (ux, uy, uw, uh) = if aspect > target {
                let w = target / aspect;
                ((1. - w) * 0.5, 0., w, 1.)
            } else {
                let h = aspect / target;
                (0., (1. - h) * 0.5, 1., h)
            };
            p.image(
                a,
                corner,
                id,
                rect(ux, uy, uw, uh),
                WHITE.fade(alpha.min(1.)),
            );
        } else {
            let (hi, lo) = if fallback == Icon::Heart {
                (0x0f6f78, 0x65ded5)
            } else if css::dark() {
                (0x3a3c3e, 0x1a1b1c)
            } else {
                (0x31505a, 0x102b35)
            };
            p.gradient(a, corner, Color::hex(hi), Color::hex(lo), vec2(0.65, 1.));
            p.icon(
                a.center(),
                (a.width().min(a.height()) * 0.44).max(4.),
                fallback,
                WHITE.fade(alpha),
            );
        }
        p.stroke(a, corner, 1., Color::white(0.12 * alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_photo_has_one_extra_slot_and_is_deduplicated() {
        let mut art = Art::default();
        for i in 0..MAX_PENDING_ART {
            assert!(art.reserve(&i.to_string(), 0., false));
        }
        assert!(!art.reserve("cover", 0., false));
        assert!(art.reserve("avatar", 0., true));
        assert!(!art.reserve("other", 0., true));
        art.pending.clear();
        assert!(art.reserve("avatar", 0., true));
        assert!(!art.reserve("avatar", 0., false));
        assert!(!art.reserve("avatar", 0., true));
        let mut ctx = Context::new();
        art.insert(
            &mut ctx,
            "avatar".into(),
            Some((1, 1, vec![0; 4], 0, vec![0; 80 * 80 * 4])),
        );
        assert!(!art.reserve("avatar", 1., true));
    }

    #[test]
    fn artwork_trim_keeps_visible_and_wallpaper() {
        let mut ctx = Context::new();
        let mut art = Art::default();
        for key in ["wall", "old", "visible"] {
            let image = (1, 1, vec![0; 4], 0, vec![0; 80 * 80 * 4]);
            art.insert(&mut ctx, key.into(), Some(image));
        }
        art.wall = Some(art.images["wall"].blur);
        ctx.frame += 3;
        art.images.get_mut("visible").unwrap().seen = ctx.frame - 1;
        art.images.get_mut("old").unwrap().bytes += ART_BUDGET;
        art.bytes += ART_BUDGET;
        art.trim(&mut ctx);
        assert_eq!(art.images.len(), 2);
        assert!(!art.images.contains_key("old"));
        assert_eq!(art.bytes, (4 + 80 * 80 * 4) * 2);
        art.clear(&mut ctx);
        assert_eq!(art.bytes, 0);
        assert!(art.images.is_empty() && art.wall.is_none());
    }

    #[test]
    fn parses_bio_links_paragraphs_and_entities() {
        let html = "Hello &#34;world&#34;.\n\nWith <a href=\"spotify:artist:a1\" data-name=\"A\">Artist One</a> and more.\n\nEnd.";
        let blocks = parse_bio_blocks(html);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0][0].0, "Hello \"world\".");
        assert_eq!(blocks[1].len(), 3);
        assert_eq!(blocks[1][0].0, "With ");
        assert_eq!(
            blocks[1][1],
            (
                "Artist One".to_string(),
                Some("spotify:artist:a1".to_string())
            )
        );
        assert_eq!(blocks[1][2].0, " and more.");
        assert_eq!(blocks[2][0].0, "End.");
    }
}
