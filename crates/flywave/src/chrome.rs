use super::*;

#[cfg(windows)]
/// The width of a window button, and of the three together.
#[cfg(windows)]
const BUTTON: f32 = 34.;
#[cfg(windows)]
const CONTROLS: f32 = 3. * BUTTON + 4.;
#[cfg(windows)]
const UPDATE: f32 = 128.;
#[cfg(windows)]
const TIMER: f32 = 100.;
/// What the update button and the sleep timer take from the strip that drags
/// the window, as the bits of an `f32`.
#[cfg(windows)]
static ASIDE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What was pressed in the title strip, apart from the window's own buttons.
pub enum Pressed {
    Update,
    TimerOff,
    PrivateOff,
}

/// How large the interface is drawn, as the bits of an `f32`.
#[cfg(windows)]
static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1f32.to_bits());

#[cfg(windows)]
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(windows)]
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[cfg(windows)]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: isize,
        attr: u32,
        value: *const core::ffi::c_void,
        size: u32,
    ) -> i32;
}

// Native non-client hit tests run before press/move events can be batched
// by the frame limiter. No Rust pointers are retained by the window.
#[cfg(windows)]
pub fn native_frame(w: &Window, enabled: bool) {
    if let Ok(handle) = w.window_handle() {
        if let RawWindowHandle::Win32(raw) = handle.as_raw() {
            let hwnd = HWND(raw.hwnd.get() as _);
            unsafe {
                if enabled {
                    let _ = SetWindowSubclass(hwnd, Some(test_frame), 1, 0);
                    // Windows 11 DWM rounds the borderless window corners.
                    let corner: i32 = 2; // DWMWCP_ROUND
                    let _ = DwmSetWindowAttribute(
                        hwnd.0 as isize,
                        33, // DWMWA_WINDOW_CORNER_PREFERENCE
                        (&corner as *const i32).cast(),
                        std::mem::size_of::<i32>() as u32,
                    );
                } else {
                    let _ = RemoveWindowSubclass(hwnd, Some(test_frame), 1);
                }
            }
        }
    }
}

#[cfg(not(windows))]
pub fn native_frame(_w: &Window, _enabled: bool) {}

#[cfg(windows)]
unsafe extern "system" fn test_frame(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(test_frame), id);
    }
    if msg == WM_NCHITTEST {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
            let x = (lp.0 as i16 as i32 - r.left) as f32 / scale;
            let y = ((lp.0 >> 16) as i16 as i32 - r.top) as f32 / scale;
            let w = (r.right - r.left) as f32 / scale;
            let h = (r.bottom - r.top) as f32 / scale;
            if !IsZoomed(hwnd).as_bool() {
                let edge = match (x < 7., x > w - 7., y < 7., y > h - 7.) {
                    (true, _, true, _) => Some(HTTOPLEFT),
                    (true, _, _, true) => Some(HTBOTTOMLEFT),
                    (_, true, true, _) => Some(HTTOPRIGHT),
                    (_, true, _, true) => Some(HTBOTTOMRIGHT),
                    (true, _, _, _) => Some(HTLEFT),
                    (_, true, _, _) => Some(HTRIGHT),
                    (_, _, true, _) => Some(HTTOP),
                    (_, _, _, true) => Some(HTBOTTOM),
                    _ => None,
                };
                if let Some(code) = edge {
                    return LRESULT(code as isize);
                }
            }
            let aside = f32::from_bits(ASIDE.load(std::sync::atomic::Ordering::Relaxed));
            // The strip and its buttons grow with the interface; the edges don't.
            let zoom = f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed));
            if y < 38. * zoom && x < w - (CONTROLS + 12. + aside) * zoom {
                return LRESULT(HTCAPTION as isize);
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(windows)]
/// `timer`: how long until the music stops. `private`: a private session is on.
pub fn controls(ctx: &mut Context, w: &Window, update: bool, timer: Option<&str>, private: bool) -> Option<Pressed> {
    let aside = if update { UPDATE + 8. } else { 0. }
        + if timer.is_some() { TIMER + 8. } else { 0. }
        + if private { private_width(ctx) + 8. } else { 0. };
    ASIDE.store(aside.to_bits(), std::sync::atomic::Ordering::Relaxed);
    let zoom = ctx.pixels_per_point / w.scale_factor() as f32;
    ZOOM.store(zoom.to_bits(), std::sync::atomic::Ordering::Relaxed);
    if w.fullscreen().is_some() {
        return None;
    }
    let whole = w.is_maximized();
    match draw_controls(ctx, whole, update, timer, private) {
        Some(0) => w.set_minimized(true),
        Some(1) => w.set_maximized(!whole),
        Some(3) => return Some(Pressed::Update),
        Some(4) => return Some(Pressed::TimerOff),
        Some(5) => return Some(Pressed::PrivateOff),
        Some(_) => ctx
            .host_commands
            .push(rust_glass::context::HostCommand::Close),
        None => {}
    }
    None
}

/// As wide as its name in this language.
#[cfg(windows)]
fn private_width(ctx: &mut Context) -> f32 {
    ctx.measure(tr("Private session"), 13., Weight::Bold).x.ceil() + 62.
}

/// Draws the title strip. Returns the button that was clicked.
#[cfg(windows)]
pub fn draw_controls(ctx: &mut Context, whole: bool, update: bool, timer: Option<&str>, private: bool) -> Option<usize> {
    let a = ctx.screen;
    let id = Id::new("chrome");
    let layer = ctx.layer(id, Order::Bar);
    let top = sub(a, 6., 6., a.width() - 12., 29.);
    let mut ui = Ui::new(ctx, layer, id, top);
    text(
        &mut ui,
        rect(24., 7., 100., 26.),
        "Fly Wave",
        13.,
        Weight::Bold,
        WHITE,
    );
    // One petrol pill with the brand's own marks: minimizing leaves a wave.
    let pill = rect(a.right() - CONTROLS - 10., 7., CONTROLS, 28.);
    let mut p = ui.painter();
    p.fill(pill, blade(pill), petrol().fade(0.82));
    p.stroke(pill, blade(pill), 1., sky().fade(0.16));
    let mut clicked = None;
    for (n, (label, i)) in [
        ("Minimize window", Icon::Wave),
        (
            "Maximize window",
            if whole { Icon::Restore } else { Icon::Maximize },
        ),
        ("Close window", Icon::Close),
    ]
    .into_iter()
    .enumerate()
    {
        let b = sub(pill, 2. + n as f32 * BUTTON, 2., BUTTON, 24.);
        if window_button(&mut ui, label, b, i, n == 2) {
            clicked = Some(n);
        }
    }
    let mut left = pill.left();
    if let Some(timer) = timer {
        let b = rect(left - TIMER - 8., 7., TIMER, 28.);
        left = b.left();
        let mut p = ui.painter();
        p.fill(b, blade(b), petrol().fade(0.82));
        p.stroke(b, blade(b), 1., sky().fade(0.16));
        p.icon(vec2(b.left() + 16., b.center().y), 13., Icon::Moon, sky());
        center(&mut ui, sub(b, 26., 0., 46., b.height()), timer, 13., Weight::Bold, WHITE);
        if window_button(&mut ui, "Turn off timer", sub(b, TIMER - 27., 2., 25., 24.), Icon::Close, true) {
            clicked = Some(4);
        }
    }
    if private {
        let width = private_width(ui.ctx);
        let b = rect(left - width - 8., 7., width, 28.);
        left = b.left();
        let mut p = ui.painter();
        p.fill(b, blade(b), petrol().fade(0.82));
        p.stroke(b, blade(b), 1., accent_color().fade(0.45));
        // An eye that does not look.
        let eye = vec2(b.left() + 17., b.center().y);
        p.icon(eye, 15., Icon::Eye, accent_color());
        p.line(eye + vec2(-6., -6.), eye + vec2(6., 6.), 1.5, accent_color());
        text(&mut ui, sub(b, 30., 0., width - 58., b.height()), tr("Private session"), 13., Weight::Bold, WHITE);
        if window_button(&mut ui, "Turn off private session", sub(b, width - 27., 2., 25., 24.), Icon::Close, true) {
            clicked = Some(5);
        }
    }
    if update {
        let b = rect(left - UPDATE - 8., 7., UPDATE, 28.);
        let label = tr("Update");
        let (r, t) = hit(&mut ui, "update", b, label);
        let d = press(&mut ui, &r);
        let b = b.shrink(d);
        let mut p = ui.painter();
        p.fill(b, blade(b), sky().lerp(accent_color(), t.clamp(0., 1.)));
        p.icon(vec2(b.left() + 17., b.center().y), 14., Icon::Download, INK);
        center(
            &mut ui,
            sub(b, 26., 0., b.width() - 34., b.height()),
            label,
            13.,
            Weight::Bold,
            INK,
        );
        if r.clicked() {
            clicked = Some(3);
        }
    }
    clicked
}

/// A mark in light blue that lights up in the brand's turquoise, or in violet
/// when it closes something.
pub fn window_button(ui: &mut Ui, label: &str, b: Rect, icon: Icon, closes: bool) -> bool {
    let (r, t) = hit(ui, label, b, tr(label));
    let d = press(ui, &r);
    let t = t.clamp(0., 1.);
    let lit = Color::hex(if closes { 0xd4c6ff } else { 0x65ded5 });
    let mut p = ui.painter();
    if t > 0.01 {
        p.fill(b.shrink(d), blade(b), lit.fade(t));
    }
    p.icon(b.center(), 14. - d, icon, sky().lerp(INK, t));
    r.clicked()
}

#[cfg(not(windows))]
pub fn controls(_ctx: &mut Context, _w: &Window, _update: bool, _timer: Option<&str>, _private: bool) -> Option<Pressed> {
    None
}

/// The app icon, also used by the tray.
pub fn app_icon() -> rust_glass::WindowIcon {
    let rgba = image::load_from_memory(include_bytes!("../../../assets/flywave-64.png"))
        .expect("bundled icon")
        .into_rgba8()
        .into_raw();
    rust_glass::WindowIcon {
        width: 64,
        height: 64,
        rgba,
    }
}

/// Opening the app again shows the window that hides in the tray, from the
/// other copy: winit does not hear of it, and hides the window again the next
/// time that it is minimized or maximized.
#[cfg(windows)]
pub fn note_shown(w: &Window) {
    if w.is_visible() == Some(true) {
        w.set_visible(true);
    }
}
#[cfg(not(windows))]
pub fn note_shown(_w: &Window) {}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Drawn apart, without a window or an account.
    #[test]
    #[ignore = "needs a GPU"]
    fn the_timer_sits_by_the_buttons_and_turns_off() {
        use rust_glass::{headless::Headless, input::Event as E};
        struct Strip(Option<usize>);
        impl App for Strip {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                self.0 = draw_controls(ctx, false, true, Some("60:00"), false).or(self.0);
            }
        }
        let mut host = Headless::new(1520, 120, 2.).unwrap();
        host.ctx.theme.dark = true;
        css::apply_to_context(&mut host.ctx, ACCENT);
        let mut app = Strip(None);
        host.settle(&mut app, 0.5);
        if let Some(dir) = std::env::var_os("FLYWAVE_SETUP_SHOTS") {
            image::RgbaImage::from_raw(1520, 120, host.pixels()).unwrap().save(PathBuf::from(dir).join("temporizador.png")).unwrap();
        }
        // In the middle of the pill is only the time.
        let left = 760. - CONTROLS - 10. - TIMER - 8.;
        let mut press = |x: f32| {
            app.0 = None;
            for e in [E::PointerMoved(vec2(x, 21.)), E::PointerDown, E::PointerUp] {
                host.step(&mut app, 0.04, &[e]);
            }
            host.settle(&mut app, 0.2);
            app.0
        };
        assert_eq!(press(left + 45.), None);
        assert_eq!(press(left + TIMER - 14.), Some(4));
        assert_eq!(press(left - 60.), Some(3), "the update button is beside it");
    }

    /// A window of its own for a moment, hidden and shown from outside.
    #[test]
    #[ignore = "opens a window"]
    fn a_window_shown_from_outside_is_minimized_and_not_hidden() {
        use rust_glass::winit::{
            application::ApplicationHandler,
            event::WindowEvent,
            event_loop::{ActiveEventLoop, EventLoop},
            platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
            window::WindowId,
        };
        #[derive(Default)]
        struct Host(Option<Window>);
        impl ApplicationHandler for Host {
            fn resumed(&mut self, el: &ActiveEventLoop) {
                let look = Window::default_attributes().with_title("Fly Wave (prueba)");
                self.0 = Some(el.create_window(look).unwrap());
            }
            fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        }
        let mut el = EventLoop::builder().with_any_thread(true).build().unwrap();
        let mut host = Host::default();
        let mut pump = |host: &mut Host| {
            for _ in 0..12 {
                el.pump_app_events(Some(Duration::from_millis(25)), host);
            }
        };
        pump(&mut host);
        for maximize in [false, true] {
            let w = host.0.as_ref().unwrap();
            w.set_visible(false);
            let RawWindowHandle::Win32(raw) = w.window_handle().unwrap().as_raw() else { panic!() };
            // SAFETY: our own window, on its own thread.
            unsafe { let _ = ShowWindow(HWND(raw.hwnd.get() as _), SW_SHOW); }
            pump(&mut host);
            let w = host.0.as_ref().unwrap();
            note_shown(w);
            if maximize { w.set_maximized(true) } else { w.set_minimized(true) }
            pump(&mut host);
            let w = host.0.as_ref().unwrap();
            assert_eq!(w.is_visible(), Some(true), "it left the taskbar, maximize: {maximize}");
            assert_eq!(w.is_minimized(), Some(!maximize));
            w.set_minimized(false);
            pump(&mut host);
        }
    }
}
