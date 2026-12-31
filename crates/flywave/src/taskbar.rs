//! Playback buttons under the window's preview in the Windows taskbar.
use super::*;
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass,
                TaskbarList, THBF_DISABLED, THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON,
                THB_TOOLTIP, THUMBBUTTON,
            },
            WindowsAndMessaging::{
                CreateIcon, DestroyIcon, PostMessageW, RegisterWindowMessageW, HICON, SM_CXSMICON,
                WM_COMMAND, WM_COPYDATA, WM_NCDESTROY, WM_NULL, WM_SETTINGCHANGE,
            },
        },
    },
};

const SUBCLASS: usize = 3;
/// Far from the ids a menu of the window could use.
const FIRST: u32 = 0x4C0;
const COMMANDS: [tray::Command; 4] = [
    tray::Command::Like,
    tray::Command::Previous,
    tray::Command::Toggle,
    tray::Command::Next,
];

/// "TaskbarButtonCreated": Windows made a new taskbar button, without ours.
static CREATED: AtomicU32 = AtomicU32::new(0);
static MISSING: AtomicBool = AtomicBool::new(true);
/// The taskbar may have turned light or dark.
static RECOLOR: AtomicBool = AtomicBool::new(true);

thread_local! {
    static WINDOW: RefCell<Option<Arc<Window>>> = const { RefCell::new(None) };
    static BAR: RefCell<Option<Bar>> = const { RefCell::new(None) };
}

/// What the buttons depend on. By default nobody is signed in.
#[derive(Clone, Copy, Default)]
pub struct State {
    pub ready: bool,
    pub song: bool,
    pub playing: bool,
    /// Nothing when it isn't known or can't change.
    pub liked: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Button {
    icon: Icon,
    lit: bool,
    tip: &'static str,
    on: bool,
}

fn buttons(s: State) -> [Button; 4] {
    let button = |icon, tip, on| Button {
        icon,
        lit: false,
        tip,
        on,
    };
    let liked = s.liked == Some(true);
    [
        Button {
            lit: liked,
            ..button(
                Icon::Heart,
                tr(if liked { "Remove from Liked Songs" } else { "Like" }),
                s.liked.is_some(),
            )
        },
        button(Icon::Backward, tr("Previous"), s.song),
        if s.playing {
            button(Icon::Pause, tr("Pause"), s.ready)
        } else {
            button(Icon::Play, tr("Play"), s.ready)
        },
        button(Icon::Forward, tr("Next"), s.song),
    ]
}

/// The command behind a `WM_COMMAND`, if one of our buttons sent it.
fn clicked(wp: usize) -> Option<tray::Command> {
    if (wp >> 16) as u32 & 0xffff != THBN_CLICKED {
        return None;
    }
    let n = (wp as u32 & 0xffff).checked_sub(FIRST)?;
    COMMANDS.get(n as usize).copied()
}

/// Straight BGRA. A heart that isn't lit is only an outline.
fn pixels(icon: Icon, lit: bool, size: u32, color: [u8; 3]) -> Vec<u8> {
    let (mut mask, ..) = icon.rasterize(size);
    if icon == Icon::Heart && !lit {
        let edge = (size / 8).max(1);
        let (hole, n, _) = icon.rasterize(size.saturating_sub(2 * edge));
        for y in 0..n {
            for x in 0..n {
                let at = ((y + edge) * size + x + edge) as usize;
                if let Some(v) = mask.get_mut(at) {
                    *v = v.saturating_sub(hole[(y * n + x) as usize]);
                }
            }
        }
    }
    let [r, g, b] = color;
    mask.into_iter().flat_map(|a| [b, g, r, a]).collect()
}

struct Glyph(HICON);
impl Glyph {
    fn new(b: &Button, size: u32, color: [u8; 3]) -> Option<Self> {
        let bgra = pixels(b.icon, b.lit, size, color);
        // The old one-bit mask, in rows of whole words; the alpha decides.
        let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
        // SAFETY: both buffers hold `size` rows and are only read by this call.
        let icon = unsafe {
            CreateIcon(None, size as i32, size as i32, 1, 32, mask.as_ptr(), bgra.as_ptr())
        };
        icon.ok().map(Self)
    }
}
impl Drop for Glyph {
    fn drop(&mut self) {
        // SAFETY: made by `CreateIcon` and owned by this value alone.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// How the icons are drawn, whatever they show.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    size: u32,
    neutral: [u8; 3],
    accent: [u8; 3],
}
impl Look {
    fn now(window: HWND, neutral: [u8; 3]) -> Self {
        // SAFETY: plain questions about our own window.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(window).max(96)) };
        let c = accent_color();
        Self {
            size: size.clamp(16, 64) as u32,
            neutral,
            accent: [c.r, c.g, c.b].map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
        }
    }
}

struct Bar {
    window: HWND,
    list: ITaskbarList3,
    look: Look,
    shown: Option<[Button; 4]>,
    glyphs: Vec<Option<Glyph>>,
}

fn light_taskbar() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .is_ok_and(|v| v == 1)
}

pub fn init(window: Arc<Window>) {
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else { return };
    let hwnd = HWND(raw.hwnd.get() as _);
    // SAFETY: called on the thread that owns the window; the procedure keeps
    // no pointers. Without the taskbar the app just has no buttons there.
    unsafe {
        CREATED.store(RegisterWindowMessageW(w!("TaskbarButtonCreated")), Relaxed);
        let list = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            .and_then(|list: ITaskbarList3| list.HrInit().map(|_| list));
        let Ok(list) = list else { return };
        if !SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, 0).as_bool() {
            return;
        }
        BAR.set(Some(Bar {
            window: hwnd,
            list,
            look: Look::now(hwnd, [255; 3]),
            shown: None,
            glyphs: Vec::new(),
        }));
    }
    WINDOW.set(Some(window));
}

/// What was sent, not posted, does not wake the loop by itself.
fn look_now(window: HWND) {
    // SAFETY: a message without anything in it.
    let _ = unsafe { PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)) };
    WINDOW.with_borrow(|w| {
        if let Some(w) = w {
            w.request_redraw()
        }
    });
}

/// Only notes what happened: the taskbar is never called from in here.
pub unsafe extern "system" fn procedure(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_COMMAND {
        if let Some(command) = clicked(wp.0) {
            tray::press(command);
            look_now(window);
            return LRESULT(0);
        }
    }
    if msg != 0 && msg == CREATED.load(Relaxed) {
        MISSING.store(true, Relaxed);
    }
    if msg == WM_COPYDATA && crate::links::receive(lp) {
        look_now(window);
        return LRESULT(1);
    }
    if msg == WM_SETTINGCHANGE {
        RECOLOR.store(true, Relaxed);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(window, Some(procedure), id);
    }
    DefSubclassProc(window, msg, wp, lp)
}

/// Brings the buttons up to date. Costs nothing while they already are.
pub fn sync(state: State) {
    // Out of its cell: a call to the taskbar can bring messages back in.
    let Some(mut bar) = BAR.take() else { return };
    let neutral = match RECOLOR.swap(false, Relaxed) {
        true if light_taskbar() => [32; 3],
        true => [255; 3],
        false => bar.look.neutral,
    };
    let look = Look::now(bar.window, neutral);
    let redraw = std::mem::replace(&mut bar.look, look) != look;
    let missing = MISSING.swap(false, Relaxed);
    let next = buttons(state);
    if missing || redraw || bar.shown != Some(next) {
        let _ = bar.show(next, missing);
    }
    BAR.set(Some(bar));
}

/// Lets go of the taskbar while Windows still answers, not as the process ends.
pub fn shutdown() {
    let Some(bar) = BAR.take() else { return };
    // SAFETY: on the window's own thread, which is where it was installed.
    let _ = unsafe { RemoveWindowSubclass(bar.window, Some(procedure), SUBCLASS) };
    drop(bar);
    WINDOW.set(None);
}

impl Bar {
    fn show(&mut self, next: [Button; 4], missing: bool) -> Result<()> {
        let Look { size, neutral, accent } = self.look;
        let glyphs: Vec<_> = next
            .iter()
            .map(|b| Glyph::new(b, size, if b.lit { accent } else { neutral }))
            .collect();
        let mut list = [THUMBBUTTON::default(); 4];
        for (n, ((slot, b), glyph)) in list.iter_mut().zip(&next).zip(&glyphs).enumerate() {
            slot.dwMask = THB_FLAGS | THB_TOOLTIP;
            slot.iId = FIRST + n as u32;
            slot.dwFlags = if b.on { THBF_ENABLED } else { THBF_DISABLED };
            if let Some(glyph) = glyph {
                slot.dwMask |= THB_ICON;
                slot.hIcon = glyph.0;
            }
            // The last unit stays zero.
            for (to, unit) in slot.szTip[..259].iter_mut().zip(b.tip.encode_utf16()) {
                *to = unit;
            }
        }
        // Buttons are added once per taskbar button and changed from then on.
        // SAFETY: the icons outlive the call, and stay until the next change.
        let result = unsafe {
            if missing && self.list.ThumbBarAddButtons(self.window, &list).is_ok() {
                Ok(())
            } else {
                self.list.ThumbBarUpdateButtons(self.window, &list)
            }
        };
        self.shown = Some(next);
        self.glyphs = glyphs;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_is_told_from_other_commands() {
        let click = |id: u32| clicked(((THBN_CLICKED << 16) | id) as usize);
        assert_eq!(click(FIRST), Some(tray::Command::Like));
        assert_eq!(click(FIRST + 1), Some(tray::Command::Previous));
        assert_eq!(click(FIRST + 2), Some(tray::Command::Toggle));
        assert_eq!(click(FIRST + 3), Some(tray::Command::Next));
        assert_eq!(click(FIRST + 4), None);
        assert_eq!(click(0), None);
        assert_eq!(clicked(FIRST as usize), None);
    }

    #[test]
    fn buttons_say_what_can_be_done() {
        assert!(buttons(State::default()).iter().all(|b| !b.on));
        let playing = State { ready: true, song: true, playing: true, liked: Some(true) };
        let [like, _, play, _] = buttons(playing);
        assert!(like.lit && like.on);
        assert_eq!(play.icon, Icon::Pause);
        // Liked Songs is still loading, or a file from this computer.
        let [like, back, play, next] = buttons(State { playing: false, liked: None, ..playing });
        assert!(!like.lit && !like.on);
        assert!(back.on && play.on && next.on);
        assert_eq!(play.icon, Icon::Play);
    }

    #[test]
    fn a_heart_is_hollow_until_it_is_liked() {
        for size in [16, 20, 24, 32] {
            let ink = |lit| {
                let all = pixels(Icon::Heart, lit, size, [1, 2, 3]);
                assert_eq!(all.len(), (size * size * 4) as usize);
                all.chunks(4).map(|p| p[3] as u32).sum::<u32>()
            };
            assert!(ink(false) * 2 < ink(true), "{size}");
            let all = pixels(Icon::Heart, false, size, [1, 2, 3]);
            let middle = ((size / 2 * size + size / 2) * 4) as usize;
            assert_eq!(all[middle..middle + 4], [3, 2, 1, 0]);
        }
    }

    /// A window of its own for a moment. Windows itself says whether it took
    /// the buttons, also after the window was away.
    #[test]
    #[ignore = "opens a window"]
    fn windows_takes_the_buttons() {
        use rust_glass::winit::{
            application::ApplicationHandler,
            event::WindowEvent,
            event_loop::{ActiveEventLoop, EventLoop},
            platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
            window::WindowId,
        };
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        #[derive(Default)]
        struct Host(Option<Arc<Window>>);
        impl ApplicationHandler for Host {
            fn resumed(&mut self, el: &ActiveEventLoop) {
                let look = Window::default_attributes().with_title("Fly Wave (prueba)");
                self.0 = Some(Arc::new(el.create_window(look).unwrap()));
            }
            fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
        }
        let mut el = EventLoop::builder().with_any_thread(true).build().unwrap();
        let mut host = Host::default();
        let mut pump = |host: &mut Host| {
            for _ in 0..40 {
                el.pump_app_events(Some(Duration::from_millis(25)), host);
            }
        };
        pump(&mut host);
        let window = host.0.clone().unwrap();
        init(window.clone());
        let state = State { ready: true, song: true, playing: true, liked: Some(false) };
        let show = |state, missing| {
            let mut bar = BAR.take().unwrap();
            let result = bar.show(buttons(state), missing);
            assert!(bar.glyphs.iter().all(Option::is_some));
            BAR.set(Some(bar));
            result
        };
        show(state, true).unwrap();
        show(State { playing: false, liked: Some(true), ..state }, false).unwrap();
        MISSING.store(false, Relaxed);
        window.set_minimized(true);
        pump(&mut host);
        show(state, false).unwrap();
        window.set_visible(false);
        pump(&mut host);
        window.set_visible(true);
        window.set_minimized(false);
        pump(&mut host);
        assert!(MISSING.swap(false, Relaxed), "back without buttons");
        show(state, true).unwrap();
        let hwnd = BAR.with_borrow(|bar| bar.as_ref().unwrap().window);
        while tray::next().is_some() {}
        let wp = WPARAM(((THBN_CLICKED << 16) | (FIRST + 3)) as usize);
        // SAFETY: our own window, on its own thread.
        unsafe { SendMessageW(hwnd, WM_COMMAND, Some(wp), Some(LPARAM(0))) };
        assert!(tray::waiting());
        assert_eq!(tray::next(), Some(tray::Command::Next));
        assert!(!tray::waiting());
        shutdown();
        // SAFETY: as above.
        unsafe { SendMessageW(hwnd, WM_COMMAND, Some(wp), Some(LPARAM(0))) };
        assert!(!tray::waiting(), "still listening");
        sync(state);
    }
}
