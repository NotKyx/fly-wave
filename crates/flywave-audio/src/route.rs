//! Puts the equalizer between Soloist and the output.
//!
//! Soloist plays on its own and offers no way to change its sound. While the
//! equalizer is on, its session is turned down to a level nobody hears, Windows
//! hands over what that one program plays, and this brings the level back,
//! equalizes and plays it. Samples are floats all the way, so turning down and
//! up again loses nothing. Nothing is saved, and with the equalizer off Soloist
//! plays by itself, untouched.
use crate::eq::{EqRuntime, EqShared};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RouteState {
    /// The player is heard directly.
    Direct,
    /// Wanted, and waiting for the player to make a sound.
    Waiting,
    Equalized,
    /// This computer did not allow it; the player is heard directly.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    /// The player's process; its children count too.
    pid: Option<u32>,
    on: bool,
    stop: bool,
}

struct Shared {
    wanted: Mutex<Wanted>,
    wake: Condvar,
    changed: AtomicBool,
    state: AtomicU8,
    late: AtomicU32,
    done: AtomicBool,
}

pub struct Route(Arc<Shared>);

impl Route {
    pub fn spawn(eq: Arc<EqShared>) -> Self {
        let shared = Arc::new(Shared {
            wanted: Mutex::default(),
            wake: Condvar::new(),
            changed: AtomicBool::new(false),
            state: AtomicU8::new(RouteState::Direct as u8),
            late: AtomicU32::new(0),
            done: AtomicBool::new(false),
        });
        let s = shared.clone();
        std::thread::spawn(move || {
            work(&s, eq);
            s.done.store(true, Ordering::Release);
        });
        Self(shared)
    }
    fn want(&self, change: impl FnOnce(&mut Wanted)) {
        let mut wanted = self.0.wanted.lock().unwrap_or_else(|e| e.into_inner());
        let before = wanted.clone();
        change(&mut wanted);
        if *wanted != before {
            self.0.changed.store(true, Ordering::Release);
            self.0.wake.notify_one();
        }
    }
    /// Says which process plays and whether its sound is to be equalized.
    pub fn set(&self, pid: Option<u32>, on: bool) {
        self.want(|w| (w.pid, w.on) = (pid, on));
    }
    pub fn state(&self) -> RouteState {
        match self.0.state.load(Ordering::Relaxed) {
            1 => RouteState::Waiting,
            2 => RouteState::Equalized,
            3 => RouteState::Failed,
            _ => RouteState::Direct,
        }
    }
    /// How much later than the player plays it the sound is heard, in
    /// milliseconds, for the words and the time shown to follow it.
    pub fn late_ms(&self) -> u64 {
        if self.state() == RouteState::Equalized {
            u64::from(self.0.late.load(Ordering::Relaxed))
        } else {
            0
        }
    }
    /// Gives the player its own level back. Windows remembers it for the next
    /// time, so this has to happen before the player ends.
    pub fn close(&self) {
        self.want(|w| w.stop = true);
        let start = Instant::now();
        while !self.0.done.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn work(shared: &Shared, eq: Arc<EqShared>) {
    let put = |s: RouteState| shared.state.store(s as u8, Ordering::Relaxed);
    #[cfg(windows)]
    let _com = windows_route::Com::new();
    let (mut healed, mut failures) = (None, 0u32);
    loop {
        let wanted = {
            let mut guard = shared.wanted.lock().unwrap_or_else(|e| e.into_inner());
            // With nothing left to look after, sleeps until something changes.
            let idle = guard.pid.is_none() || !guard.on && healed == guard.pid;
            if !shared.changed.swap(false, Ordering::AcqRel) {
                guard = if idle {
                    shared.wake.wait(guard).unwrap_or_else(|e| e.into_inner())
                } else {
                    let nap = Duration::from_millis(if failures > 3 { 5000 } else { 300 });
                    shared.wake.wait_timeout(guard, nap).unwrap_or_else(|e| e.into_inner()).0
                };
                shared.changed.store(false, Ordering::Release);
            } else {
                failures = 0;
            }
            guard.clone()
        };
        if wanted.stop {
            return put(RouteState::Direct);
        }
        let Some(pid) = wanted.pid else {
            healed = None;
            put(RouteState::Direct);
            continue;
        };
        #[cfg(windows)]
        if wanted.on {
            if failures == 0 {
                put(RouteState::Waiting);
            }
            let result = windows_route::run(pid, eq.clone(), &shared.changed, &shared.late, || {
                put(RouteState::Equalized)
            });
            match result {
                Ok(()) => failures = 0,
                Err(_) => {
                    failures += 1;
                    if failures > 3 {
                        put(RouteState::Failed);
                    }
                }
            }
            healed = None;
        } else {
            put(RouteState::Direct);
            // The app may have been ended while the player was turned down.
            if windows_route::heal(pid) {
                healed = Some(pid);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, &eq, &mut failures);
            healed = wanted.pid;
        }
    }
}

/// Whether one of these processes plays something.
pub fn sounding(pids: &[u32]) -> bool {
    #[cfg(windows)]
    return windows_route::sounding(pids);
    #[cfg(not(windows))]
    {
        let _ = pids;
        false
    }
}

#[cfg(windows)]
mod windows_route {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TryRecvError};
    use windows::core::*;
    use windows::Win32::{
        Foundation::*,
        Media::Audio::*,
        System::{
            Com::{StructuredStorage::*, *},
            Diagnostics::ToolHelp::*,
            Threading::*,
            Variant::VT_BLOB,
        },
    };

    /// The level the player's own sound is turned down to: 60 dB lower.
    const LOW: f32 = 0.001;
    /// Louder than this, the player is not turned down yet and is not played.
    const TOO_LOUD: f32 = LOW * 2.;
    /// How long after a change of level the sound still carries the old one.
    const SETTLE: Duration = Duration::from_millis(80);
    /// Stereo floats, which Windows converts from and to anything.
    const CONVERT: u32 = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

    /// What Windows itself takes to hand the sound over and play it, measured.
    const HANDED_OVER: u32 = 41;

    pub struct Com(bool);
    impl Com {
        pub fn new() -> Self {
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }

    struct Event(HANDLE);
    impl Event {
        fn new() -> Result<Self> {
            Ok(Self(unsafe { CreateEventW(None, false, false, None) }?))
        }
    }
    impl Drop for Event {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// `pid` and everything it started.
    fn family(pid: u32) -> Vec<u32> {
        let mut all = vec![pid];
        unsafe {
            let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return all;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut links = Vec::new();
            let mut more = Process32FirstW(list, &mut entry).is_ok();
            while more {
                links.push((entry.th32ParentProcessID, entry.th32ProcessID));
                more = Process32NextW(list, &mut entry).is_ok();
            }
            let _ = CloseHandle(list);
            let mut i = 0;
            while i < all.len() {
                let parent = all[i];
                for (_, child) in links.iter().filter(|(p, _)| *p == parent) {
                    if !all.contains(child) {
                        all.push(*child);
                    }
                }
                i += 1;
            }
        }
        all
    }

    struct Found {
        device: IMMDevice,
        volume: ISimpleAudioVolume,
        active: bool,
        key: String,
        output: String,
    }

    unsafe fn owned(name: PWSTR) -> String {
        let text = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as *const _));
        text
    }

    fn sessions(pids: &[u32]) -> Result<Vec<Found>> {
        let mut found = Vec::new();
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let devices = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let device = devices.Item(i)?;
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let output = owned(device.GetId()?);
                let list = manager.GetSessionEnumerator()?;
                for j in 0..list.GetCount()? {
                    let Ok(session) = list.GetSession(j).and_then(|s| s.cast::<IAudioSessionControl2>())
                    else {
                        continue;
                    };
                    if !session.GetProcessId().is_ok_and(|p| pids.contains(&p)) {
                        continue;
                    }
                    let state = session.GetState()?;
                    if state == AudioSessionStateExpired {
                        continue;
                    }
                    found.push(Found {
                        device: device.clone(),
                        volume: session.cast()?,
                        active: state == AudioSessionStateActive,
                        key: owned(session.GetSessionInstanceIdentifier()?),
                        output: output.clone(),
                    });
                }
            }
        }
        Ok(found)
    }

    pub fn sounding(pids: &[u32]) -> bool {
        let _com = Com::new();
        // What cannot be told may be in use.
        sessions(pids).map_or(true, |all| all.iter().any(|s| s.active))
    }

    /// Looks for the player's sessions on a thread of its own. Windows takes
    /// some milliseconds to answer, more when it is busy, and the thread that
    /// moves the sound has few to spare.
    struct Lookout {
        ask: SyncSender<()>,
        answers: Receiver<Answer>,
    }
    struct Answer(Result<Vec<Found>>);
    // SAFETY: both threads are in the multithreaded apartment, whose objects
    // may be used from any of its threads.
    unsafe impl Send for Answer {}
    impl Lookout {
        fn new(pids: Vec<u32>) -> Self {
            let (ask, asked) = sync_channel(1);
            let (tell, answers) = sync_channel(1);
            std::thread::spawn(move || {
                let _com = Com::new();
                // Ends when the other side does.
                while asked.recv().is_ok() && tell.send(Answer(sessions(&pids))).is_ok() {}
            });
            Self { ask, answers }
        }
        fn ask(&self) {
            let _ = self.ask.try_send(());
        }
        /// What was found since the last time, if there is an answer.
        fn answer(&self) -> Result<Option<Vec<Found>>> {
            match self.answers.try_recv() {
                Ok(Answer(found)) => found.map(Some),
                Err(TryRecvError::Empty) => Ok(None),
                Err(TryRecvError::Disconnected) => Err(E_FAIL.into()),
            }
        }
    }

    fn is_low(level: f32) -> bool {
        (level - LOW).abs() < LOW * 0.01
    }

    /// Undoes a level left behind. Returns whether the player has a session.
    pub fn heal(pid: u32) -> bool {
        let Ok(found) = sessions(&family(pid)) else {
            return false;
        };
        for s in &found {
            unsafe {
                if s.volume.GetMasterVolume().is_ok_and(is_low) {
                    let _ = s.volume.SetMasterVolume(1., std::ptr::null());
                }
            }
        }
        !found.is_empty()
    }

    /// The player's sessions while they are turned down. Dropping it gives each
    /// the level it had.
    struct Hushed(Vec<(String, ISimpleAudioVolume, f32)>);
    impl Hushed {
        fn add(&mut self, found: Vec<Found>) {
            for s in found {
                if self.0.iter().any(|(key, ..)| *key == s.key) {
                    continue;
                }
                let level = unsafe { s.volume.GetMasterVolume() }.unwrap_or(1.);
                self.0.push((s.key, s.volume, if is_low(level) { 1. } else { level }));
            }
        }
        /// Turns down what is not, such as after a change in Windows' mixer,
        /// whose new level is the one to keep. Returns whether all were low.
        fn hold(&mut self) -> Result<bool> {
            let mut all = true;
            for (_, volume, own) in &mut self.0 {
                unsafe {
                    let level = volume.GetMasterVolume()?;
                    if !is_low(level) {
                        *own = level;
                        volume.SetMasterVolume(LOW, std::ptr::null())?;
                        all = false;
                    }
                }
            }
            Ok(all)
        }
        fn level(&self) -> f32 {
            self.0.first().map_or(1., |s| s.2)
        }
    }
    impl Drop for Hushed {
        fn drop(&mut self) {
            for (_, volume, own) in &self.0 {
                let _ = unsafe { volume.SetMasterVolume(*own, std::ptr::null()) };
            }
        }
    }

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Activated(Arc<Event>);
    unsafe impl Send for Event {}
    unsafe impl Sync for Event {}
    impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
        fn ActivateCompleted(&self, _: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
            unsafe { SetEvent(self.0 .0) }
        }
    }

    /// What `pid` and its children play, and nothing else.
    fn listen(pid: u32) -> Result<IAudioClient> {
        unsafe {
            let mut wanted = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                ..Default::default()
            };
            wanted.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            };
            // Points at `wanted`, so it must not free it.
            let mut value = std::mem::ManuallyDrop::new(PROPVARIANT::default());
            let inner = &mut *value.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB {
                cbSize: std::mem::size_of_val(&wanted) as u32,
                pBlobData: &mut wanted as *mut _ as *mut u8,
            };
            let ready = Arc::new(Event::new()?);
            let handler: IActivateAudioInterfaceCompletionHandler = Activated(ready.clone()).into();
            let job = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&*value),
                &handler,
            )?;
            if WaitForSingleObject(ready.0, 3000) != WAIT_OBJECT_0 {
                // Windows may still read the request; it is small, so it stays.
                std::mem::forget(Box::new(wanted));
                return Err(E_FAIL.into());
            }
            let (mut result, mut client) = (HRESULT(0), None);
            job.GetActivateResult(&mut result, &mut client)?;
            result.ok()?;
            client.ok_or(Error::from(E_FAIL))?.cast()
        }
    }

    fn stereo(rate: u32) -> WAVEFORMATEX {
        WAVEFORMATEX {
            wFormatTag: 3, // floats
            nChannels: 2,
            nSamplesPerSec: rate,
            wBitsPerSample: 32,
            nBlockAlign: 8,
            nAvgBytesPerSec: rate * 8,
            cbSize: 0,
        }
    }

    #[cfg(test)]
    pub fn cpu_seconds() -> f64 {
        let mut t = [FILETIME::default(); 4];
        let [a, b, kernel, user] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, kernel, user) }.unwrap();
        let ticks = |t: &FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        (ticks(kernel) + ticks(user)) as f64 / 1e7
    }
    /// The left channel of what a program plays, at 48 kHz.
    #[cfg(test)]
    pub fn record(pid: u32, secs: f64) -> Result<Vec<f32>> {
        unsafe {
            let ear = listen(pid)?;
            let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | CONVERT;
            ear.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &stereo(48_000), None)?;
            let packets: IAudioCaptureClient = ear.GetService()?;
            ear.Start()?;
            let (mut all, start) = (Vec::new(), Instant::now());
            while start.elapsed().as_secs_f64() < secs + 0.1 {
                while packets.GetNextPacketSize()? > 0 {
                    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                    packets.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    for i in 0..frames as usize {
                        all.push(if silent { 0. } else { *(data as *const f32).add(i * 2) });
                    }
                    packets.ReleaseBuffer(frames)?;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(all.split_off(4800.min(all.len())))
        }
    }

    /// Runs until the wish changes, the output changes or something fails.
    pub fn run(
        pid: u32,
        eq: Arc<EqShared>,
        changed: &AtomicBool,
        late: &AtomicU32,
        mut playing: impl FnMut(),
    ) -> Result<()> {
        let pids = family(pid);
        let found = sessions(&pids)?;
        // One that is quiet is made ready too, so that no song starts without.
        let Some(s) = found.iter().find(|s| s.active).or(found.first()) else {
            return Ok(());
        };
        unsafe {
            let device = s.device.clone();
            let output = s.output.clone();
            let speaker: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix = speaker.GetMixFormat()?;
            let rate = (*mix).nSamplesPerSec;
            CoTaskMemFree(Some(mix as *const _));
            let format = stereo(rate);
            // Longer than this, Windows adds 10 ms of its own.
            speaker.Initialize(AUDCLNT_SHAREMODE_SHARED, CONVERT, 400_000, 0, &format, None)?;
            let room = speaker.GetBufferSize()? as usize;
            let out: IAudioRenderClient = speaker.GetService()?;

            let ear = listen(pid)?;
            let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | CONVERT;
            ear.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &format, None)?;
            let packets: IAudioCaptureClient = ear.GetService()?;
            let ready = Event::new()?;
            ear.SetEventHandle(ready.0)?;

            let mut task = 0;
            let raised = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task);
            let mut fx = EqRuntime::new(eq, rate as f32, 2);
            // Windows takes and hands over sound every 10 ms. Twice that waits in
            // the output: with once, a late turn of this thread left a gap.
            let period = (rate / 100) as usize;
            // The least that waited lately, and how many times it was looked at.
            let (mut least, mut looks) = (usize::MAX, 0);
            // Frames to leave out (or add, below zero), one in each packet.
            let mut trim = 0i32;
            let mut queue: VecDeque<f32> = VecDeque::with_capacity(rate as usize);
            ear.Start()?;
            let mut speaking = false;
            let mut hushed = Hushed(Vec::new());
            hushed.add(found);
            hushed.hold()?;
            let mut settled = Instant::now() + SETTLE;
            let (mut looked, mut last) = (Instant::now(), Instant::now());
            let (mut fade, step) = (0f32, 1. / (0.03 * rate as f32));
            let mut told = false;
            let lookout = Lookout::new(pids);
            let result = (|| -> Result<()> {
                loop {
                    if changed.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    WaitForSingleObject(ready.0, 50);
                    let rest = Duration::from_millis(if speaking { 800 } else { 5000 });
                    if looked.elapsed() > rest {
                        looked = Instant::now();
                        lookout.ask();
                    }
                    if let Some(now) = lookout.answer()? {
                        // The player ended or went to another output.
                        let elsewhere = now.iter().any(|s| s.active && s.output != output);
                        if elsewhere || !now.iter().any(|s| s.output == output) {
                            return Ok(());
                        }
                        hushed.add(now);
                        // Lets the output rest while nothing plays.
                        if speaking && last.elapsed() > Duration::from_secs(5) {
                            speaker.Stop()?;
                            speaker.Reset()?;
                            queue.clear();
                            speaking = false;
                        }
                    }
                    while packets.GetNextPacketSize()? > 0 {
                        let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                        packets.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                        let heard = if silent {
                            &[][..]
                        } else {
                            std::slice::from_raw_parts(data as *const f32, frames as usize * 2)
                        };
                        let peak = heard.iter().fold(0f32, |m, x| m.max(x.abs()));
                        // Asking Windows for the level is most of the work here,
                        // and in a pause there is nothing to be too loud.
                        if (speaking || peak > 0.) && !hushed.hold()? {
                            settled = Instant::now() + SETTLE;
                        }
                        if !(peak <= TOO_LOUD) {
                            settled = Instant::now() + SETTLE;
                        }
                        if Instant::now() < settled {
                            // Still at its own level: raising that would be a bang.
                            fade = 0.;
                        } else if !speaking && peak == 0. {
                            // At rest. Filters are slow with what fades to nothing.
                        } else if !silent {
                            let gain = hushed.level() / LOW;
                            fx.begin_buffer();
                            let n = frames as usize;
                            // A packet one frame shorter or longer: 0.2% for 10 ms.
                            let out_n = (n as i32 - trim.signum()).max(2) as usize;
                            trim -= trim.signum();
                            for i in 0..out_n {
                                fade = (fade + step).min(1.);
                                let mut frame = if out_n == n {
                                    [heard[i * 2], heard[i * 2 + 1]]
                                } else {
                                    let at = i as f32 * (n - 1) as f32 / (out_n - 1) as f32;
                                    let (a, part) = ((at as usize).min(n - 2), at.fract());
                                    let part = if at as usize > n - 2 { 1. } else { part };
                                    [0, 1].map(|c| {
                                        let (x, y) = (heard[a * 2 + c], heard[a * 2 + 2 + c]);
                                        x + (y - x) * part
                                    })
                                };
                                frame.iter_mut().for_each(|x| *x *= gain * fade);
                                fx.frame(&mut frame, 1.);
                                queue.extend(frame);
                            }
                            if peak > 0. {
                                last = Instant::now();
                                if !speaking {
                                    speaker.Start()?;
                                    speaking = true;
                                }
                            }
                            if !told {
                                told = true;
                                playing();
                            }
                        } else {
                            queue.extend(std::iter::repeat_n(0., frames as usize * 2));
                        }
                        packets.ReleaseBuffer(frames)?;
                    }
                    if !speaking {
                        // An echo or a reverb fades out before it gets here.
                        queue.clear();
                        continue;
                    }
                    let waiting = speaker.GetCurrentPadding()? as usize;
                    if queue.is_empty() {
                        continue;
                    }
                    if waiting == 0 {
                        // Starts, or starts again, with a little silence.
                        for _ in 0..period * 2 * 2 {
                            queue.push_front(0.); // two channels
                        }
                        late.store(HANDED_OVER + 20, Ordering::Relaxed);
                        (least, looks) = (usize::MAX, 0);
                    } else {
                        least = least.min(waiting);
                        looks += 1;
                    }
                    if looks == 100 {
                        late.store(HANDED_OVER + (least / (period / 10)) as u32, Ordering::Relaxed);
                        // Two clocks never agree exactly. The difference is taken
                        // up bit by bit, so it neither grows nor is heard.
                        let goal = period * 3 / 2;
                        let off = least as i32 - goal as i32;
                        if trim == 0 && off.unsigned_abs() as usize > period / 2 {
                            trim = off.clamp(-90, 90);
                        }
                        (least, looks) = (usize::MAX, 0);
                    }
                    if waiting + queue.len() / 2 > period * 12 {
                        // Far behind, such as after the computer slept.
                        let keep = period * 2;
                        let extra = queue.len() / 2 - keep.min(queue.len() / 2);
                        queue.drain(..extra * 2);
                    }
                    let n = (room - waiting).min(queue.len() / 2);
                    if n > 0 {
                        let to = std::slice::from_raw_parts_mut(
                            out.GetBuffer(n as u32)? as *mut f32,
                            n * 2,
                        );
                        for (t, s) in to.iter_mut().zip(queue.drain(..n * 2)) {
                            *t = s;
                        }
                        out.ReleaseBuffer(n as u32, 0)?;
                    }
                }
            })();
            let _ = speaker.Stop();
            let _ = ear.Stop();
            drop(hushed);
            if let Ok(raised) = raised {
                let _ = AvRevertMmThreadCharacteristics(raised);
            }
            result
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::f64::consts::TAU;

    /// Not a test: the program that the one below equalizes. 60 dB down, two tones.
    #[test]
    #[ignore = "started by the_equalizer_changes_another_program"]
    fn another_program() {
        if std::env::var_os("FLYWAVE_ROUTE_TONE").is_none() {
            return;
        }
        let device = cpal::default_host().default_output_device().unwrap();
        let config: cpal::StreamConfig = device.default_output_config().unwrap().config();
        let (rate, channels) = (config.sample_rate as f64, config.channels as usize);
        let clicks = std::env::var("FLYWAVE_ROUTE_TONE").is_ok_and(|v| v == "clicks");
        let pause = std::env::var("FLYWAVE_ROUTE_TONE").is_ok_and(|v| v == "pause");
        let mut n = 0u64;
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [f32], _| {
                    for frame in out.chunks_mut(channels) {
                        let t = TAU * n as f64 / rate;
                        // Three seconds of sound, eight of silence, and sound.
                        let at = n as f64 / rate;
                        let on = if clicks { at % 0.25 < 0.002 } else { !pause || !(3. ..11.).contains(&at) && at < 14. };
                        let tones = if clicks { (t * 1000.).cos() } else { (t * 60.).sin() + (t * 1000.).sin() };
                        frame.fill(if on { (0.0005 * tones) as f32 } else { 0. });
                        n += 1;
                    }
                },
                |_| {},
                None,
            )
            .unwrap();
        stream.play().unwrap();
        std::thread::sleep(Duration::from_secs(16));
    }

    /// The level in dB of each tone in what `pid` plays, and of all the rest.
    fn hear(pid: u32, secs: f64) -> (f64, f64, f64) {
        let x = windows_route::record(pid, secs).unwrap();
        let n = x.len() as f64;
        let win = |i: usize| 0.5 - 0.5 * (TAU * i as f64 / n).cos();
        let mut left: Vec<f64> = x.iter().map(|s| *s as f64).collect();
        let mut levels = [0.; 2];
        for (freq, level) in [60., 1000.].into_iter().zip(&mut levels) {
            let (mut a, mut b) = (0., 0.);
            for (i, s) in x.iter().enumerate() {
                let (sin, cos) = (TAU * freq * i as f64 / 48_000.).sin_cos();
                a += *s as f64 * sin * win(i) * 4. / n;
                b += *s as f64 * cos * win(i) * 4. / n;
            }
            for (i, s) in left.iter_mut().enumerate() {
                let (sin, cos) = (TAU * freq * i as f64 / 48_000.).sin_cos();
                *s -= a * sin + b * cos;
            }
            *level = 20. * (a * a + b * b).sqrt().log10();
        }
        let rest: f64 = left.iter().enumerate().map(|(i, s)| (s * win(i)).powi(2)).sum();
        (levels[0], levels[1], 10. * (rest / n).log10())
    }

    /// After a pause the song comes back equalized from its first moment.
    #[test]
    #[ignore = "plays two tones too quiet to hear on the default output for 25 seconds"]
    fn a_pause_does_not_let_the_plain_sound_through() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["route::tests::another_program", "--exact", "--ignored"])
            .env("FLYWAVE_ROUTE_TONE", "pause")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _com = windows_route::Com::new();
        std::thread::sleep(Duration::from_millis(700));
        let eq = Arc::new(EqShared::new());
        eq.configure(crate::eq::EqConfig { enabled: true, ..Default::default() });
        let route = Route::spawn(eq);
        let pid = child.id();
        route.set(Some(pid), true);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(route.state(), RouteState::Equalized);
        let plain = std::thread::spawn(move || {
            let _com = windows_route::Com::new();
            windows_route::record(pid, 11.).unwrap()
        });
        let both = windows_route::record(std::process::id(), 11.).unwrap();
        let mut sounds: Vec<(usize, usize)> = Vec::new();
        for (i, _) in both.iter().enumerate().filter(|(_, x)| x.abs() > 1e-5) {
            match sounds.last_mut() {
                Some(s) if i - s.1 < 480 => s.1 = i,
                _ => sounds.push((i, i)),
            }
        }
        let ms: Vec<_> = sounds.iter().map(|(a, b)| (a / 48, b / 48)).collect();
        eprintln!("sounds, in ms: {ms:?}");
        let state = route.state();
        // Quiet for a while again: watching it must cost next to nothing.
        std::thread::sleep(Duration::from_millis(7000));
        let before = windows_route::cpu_seconds();
        std::thread::sleep(Duration::from_millis(4000));
        eprintln!("quiet, costs {:.2}% of one core", (windows_route::cpu_seconds() - before) / 4. * 100.);
        route.close();
        child.kill().unwrap();
        child.wait().unwrap();
        let top = |s: &[f32]| s.iter().fold(0f32, |m, x| m.max(x.abs()));
        let loudest = top(&plain.join().unwrap());
        eprintln!("{state:?}, plain up to {loudest:e}");
        assert!(state == RouteState::Equalized && loudest < 2e-6);
        // The end of the first part and, unbroken, all of the second.
        assert!(sounds.len() == 2 && both.len() - sounds[1].1 < 960);
    }

    /// How much later the equalized sound leaves than the program played it.
    #[test]
    #[ignore = "plays clicks too quiet to hear on the default output for 14 seconds"]
    fn the_equalizer_keeps_time() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["route::tests::another_program", "--exact", "--ignored"])
            .env("FLYWAVE_ROUTE_TONE", "clicks")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _com = windows_route::Com::new();
        std::thread::sleep(Duration::from_millis(700));
        let eq = Arc::new(EqShared::new());
        eq.configure(crate::eq::EqConfig { enabled: true, ..Default::default() });
        let route = Route::spawn(eq);
        route.set(Some(child.id()), true);
        std::thread::sleep(Duration::from_millis(1000));
        // One ear hears both: the program, turned down, and later its copy.
        let heard = windows_route::record(std::process::id(), 11.).unwrap();
        let told = route.late_ms() as f64;
        route.close();
        child.kill().unwrap();
        child.wait().unwrap();
        let (mut quiet, mut first, mut late) = (0, None, Vec::new());
        for (i, x) in heard.iter().map(|x| x.abs()).enumerate() {
            if x > 1e-4 {
                if let Some(at) = first.take() {
                    late.push((i - at) as f64 / 48.);
                }
            } else if x > 1e-7 && quiet > 4800 {
                first = Some(i);
            }
            quiet = if x > 1e-7 { 0 } else { quiet + 1 };
        }
        let (min, max) = late.iter().fold((f64::MAX, 0f64), |(a, b), d| (a.min(*d), b.max(*d)));
        eprintln!("{} clicks, later by {min:.1} to {max:.1} ms, told {told}", late.len());
        assert!(late.len() > 38 && max < 85.);
        assert!((late.last().unwrap() - told).abs() < 12.);
    }

    #[test]
    #[ignore = "plays two tones too quiet to hear on the default output for 10 seconds"]
    fn the_equalizer_changes_another_program() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["route::tests::another_program", "--exact", "--ignored"])
            .env("FLYWAVE_ROUTE_TONE", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _com = windows_route::Com::new();
        std::thread::sleep(Duration::from_millis(700));
        let direct = hear(child.id(), 1.);
        eprintln!("direct {direct:.2?}");
        let eq = Arc::new(EqShared::new());
        let flat = crate::eq::EqConfig { enabled: true, ..Default::default() };
        eq.configure(flat);
        let route = Route::spawn(eq.clone());
        route.set(Some(child.id()), true);
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(route.state(), RouteState::Equalized);
        // The program itself is almost silent now, and this one plays instead.
        let hushed = hear(child.id(), 0.6);
        let me = std::process::id();
        let (busy, at) = (windows_route::cpu_seconds(), Instant::now());
        std::thread::sleep(Duration::from_secs(3));
        let cost = (windows_route::cpu_seconds() - busy) / at.elapsed().as_secs_f64();
        eprintln!("costs {:.2}% of one core", cost * 100.);
        let mut same = hear(me, 2.);
        eprintln!("hushed {hushed:.2?}\nequalizer flat {same:.2?}");
        let mut less = flat;
        less.gains[1] = -6.;
        eq.configure(less);
        std::thread::sleep(Duration::from_millis(400));
        let bass = hear(me, 1.);
        eprintln!("60 Hz lowered {bass:.2?}");
        route.close();
        std::thread::sleep(Duration::from_millis(300));
        let after = hear(child.id(), 0.6);
        eprintln!("after {after:.2?}");
        child.kill().unwrap();
        child.wait().unwrap();
        assert!((hushed.1 - direct.1 + 60.).abs() < 0.5);
        same.2 -= same.1;
        assert!((same.0 - direct.0).abs() < 0.1 && (same.1 - direct.1).abs() < 0.1);
        assert!(same.2 < -50., "clicks or noise: {} dB", same.2);
        assert!((bass.0 - direct.0 + 6.).abs() < 0.3 && (bass.1 - direct.1).abs() < 0.3);
        assert!((after.1 - direct.1).abs() < 0.1, "its own level did not come back");
    }
}
