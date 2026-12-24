use crate::eq::{EqRuntime, EqShared, EQ_BANDS};
use crate::resample::Resampler;
use crate::StreamDecoder;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FADE_SECS: f32 = 0.12;
/// How much sound waits decoded, for when the computer is busy. Volume, pause
/// and equalizer come after it, so it delays none of them.
const RESERVE_SECS: usize = 1;

/// Asks Windows to run this thread on time, as it does for sound.
fn raise_output_thread() {
    #[cfg(windows)]
    {
        use windows::{core::w, Win32::System::Threading::AvSetMmThreadCharacteristicsW};
        let mut task = 0;
        // SAFETY: a constant name and a local number. It ends with the thread.
        let _ = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) };
    }
}

/// The decoder shares a lock with the output, which must not wait for it.
fn raise_decoder_thread() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::*;
        // SAFETY: changes only the calling thread.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    }
}

/// How much sound a volume lets through: half a decibel per percent, as in
/// Spotify's own player, and a straight line to silence below 10%.
fn loudness(volume: f32) -> f32 {
    let v = volume.clamp(0., 1.5);
    if v >= 1. {
        v
    } else if v >= 0.1 {
        10f32.powf((v - 1.) * 2.5)
    } else {
        v * 10. * 10f32.powf(-2.25)
    }
}

pub struct Player {
    inner: PlayerInner,
    lost: Arc<AtomicBool>,
}

enum PlayerInner {
    Full(FullInner),
    Stream(StreamInner),
}

struct FullInner {
    _stream: cpal::Stream,
    _device: cpal::Device,
    out_rate: u32,
    src_frames: u64,
    src_rate: u32,
    position: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    volume: Arc<AtomicU32>,
    gain: Arc<AtomicU32>,
    eq: Arc<EqShared>,
}

#[derive(Default)]
struct StreamQueue {
    samples: VecDeque<f32>,
    eof: bool,
    error: Option<String>,
    generation: u64,
    target: u64,
    stop: bool,
}

struct StreamShared {
    queue: Mutex<StreamQueue>,
    wake: Condvar,
    position_out: AtomicU64,
    playing: AtomicBool,
    finished: AtomicBool,
    volume: AtomicU32,
    gain: AtomicU32,
    eq: Arc<EqShared>,
}

struct StreamInner {
    _stream: cpal::Stream,
    _device: cpal::Device,
    shared: Arc<StreamShared>,
    out_rate: u32,
    duration_ms: u64,
}

impl Drop for StreamInner {
    fn drop(&mut self) {
        if let Ok(mut q) = self.shared.queue.lock() {
            q.stop = true;
            self.shared.wake.notify_one();
        }
    }
}

fn run_stream_producer(
    mut reader: StreamDecoder,
    shared: Arc<StreamShared>,
    out_rate: u32,
    out_channels: u16,
) {
    raise_decoder_thread();
    let src_rate = reader.rate as u64;
    let src_ch = reader.channels;
    let dst_ch = out_channels as usize;
    let dst_rate = out_rate as u64;
    let limit = (out_rate as usize * RESERVE_SECS).max(1) * dst_ch;
    let mut generation = 0;
    let mut phase = 0;
    let rates = Resampler::new(reader.rate, out_rate);
    // Starts with silence where the first samples look back.
    let lead = rates.before();
    let mut buf = vec![0.; lead * src_ch];
    let mut chunk = Vec::with_capacity(limit);
    let mut packet = Ok(true);
    loop {
        let mut q = shared.queue.lock().unwrap();
        while !q.stop && generation == q.generation && (q.samples.len() >= limit || q.eof) {
            q = shared.wake.wait(q).unwrap();
        }
        if q.stop {
            return;
        }
        let current = q.generation;
        let target = q.target;
        let space = limit - q.samples.len();
        drop(q);
        if current != generation {
            generation = current;
            buf.clear();
            buf.resize(lead * src_ch, 0.);
            phase = 0;
            packet = reader.seek(target.saturating_mul(src_rate) / dst_rate);
        }
        // Carry the last source frame and fractional phase across packet boundaries.
        // Decode and resample outside the callback's queue lock.
        let ahead = rates.after() + 1;
        if matches!(packet, Ok(true))
            && phase / dst_rate + ahead as u64 >= (buf.len() / src_ch - lead) as u64
        {
            buf.extend_from_slice(reader.samples());
            packet = reader.advance();
        }
        let ready = matches!(packet, Ok(true));
        chunk.clear();
        let frames = buf.len() / src_ch - lead;
        if !ready {
            // Silence after the end, for the last samples to look ahead.
            buf.resize((lead + frames + ahead) * src_ch, 0.);
        }
        while chunk.len() < space {
            let i = (phase / dst_rate) as usize;
            if i >= frames || (ready && i + ahead > frames) {
                break;
            }
            let at = chunk.len();
            chunk.resize(at + dst_ch, 0.);
            rates.frame(&buf, src_ch, i, phase % dst_rate, &mut chunk[at..]);
            phase += src_rate;
        }
        let used = (phase / dst_rate).min(frames as u64);
        phase -= used * dst_rate;
        buf.truncate((lead + frames) * src_ch);
        buf.drain(..used as usize * src_ch);
        let mut q = shared.queue.lock().unwrap();
        if generation == q.generation {
            q.samples.extend(chunk.iter().copied());
            if !ready && used == frames as u64 {
                // Stay asleep at EOF so repeat-one can seek back to the start.
                q.error = packet.as_ref().err().cloned();
                q.eof = true;
            }
        }
    }
}

fn connected(id: &str) -> Option<cpal::Device> {
    cpal::default_host().device_by_id(&id.parse().ok()?)
}

/// The chosen device or, while it is unplugged, the system's.
fn output(id: Option<&str>) -> Result<cpal::Device, String> {
    id.and_then(connected)
        .or_else(|| cpal::default_host().default_output_device())
        .ok_or_else(|| "audio output device unavailable".into())
}

/// Errors after which the callback never runs again. The others, such as a
/// short underrun, leave the stream alive.
fn ends_stream(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::*;
    matches!(kind, DeviceNotAvailable | StreamInvalidated | HostUnavailable)
}

fn on_stream_error(lost: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    let lost = lost.clone();
    move |err| {
        eprintln!("audio stream error: {err}");
        if ends_stream(err.kind()) {
            lost.store(true, Ordering::Relaxed);
        }
    }
}

impl Player {
    /// Stable host ID and user-facing name of each local audio output.
    pub fn outputs() -> Vec<(String, String)> {
        let host = cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        devices
            .filter_map(|d| {
                Some((
                    d.id().ok()?.to_string(),
                    d.description().ok()?.name().to_owned(),
                ))
            })
            .collect()
    }

    /// Whether the device with this ID is connected.
    pub fn has_output(id: &str) -> bool {
        connected(id).is_some()
    }

    /// Whether there is anything to play on at all.
    pub fn any_output() -> bool {
        cpal::default_host().default_output_device().is_some()
    }

    pub fn play(samples: &[f32], sample_rate: u32, channels: u16) -> Result<Self, String> {
        Self::play_on(samples, sample_rate, channels, None)
    }

    pub fn play_on(
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
    ) -> Result<Self, String> {
        Self::play_with_eq(
            samples,
            sample_rate,
            channels,
            id,
            Arc::new(EqShared::new()),
        )
    }

    pub fn play_with_eq(
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
        eq: Arc<EqShared>,
    ) -> Result<Self, String> {
        Self::play_owned(samples.to_vec(), sample_rate, channels, id, eq, 1.)
    }

    pub fn play_owned(
        source: Vec<f32>,
        sample_rate: u32,
        channels: u16,
        id: Option<&str>,
        eq: Arc<EqShared>,
        initial_volume: f32,
    ) -> Result<Self, String> {
        let device = output(id)?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default output config: {e}"))?;
        let config: cpal::StreamConfig = supported.config();
        let out_rate = config.sample_rate;
        let out_channels = config.channels;
        let src_channels = channels.max(1) as usize;
        let src_rate = sample_rate.max(1);
        let src_frames = (source.len() / src_channels) as u64;
        let source = Resampler::new(src_rate, out_rate).all(source, src_channels);
        let total_out_frames = (source.len() / src_channels) as u64;
        let lost = Arc::new(AtomicBool::new(false));
        let position = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(AtomicBool::new(true));
        let finished = Arc::new(AtomicBool::new(false));
        let volume = Arc::new(AtomicU32::new(initial_volume.clamp(0., 1.5).to_bits()));
        let gain = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let pos = position.clone();
        let plying = playing.clone();
        let fin = finished.clone();
        let vol = volume.clone();
        let gain_state = gain.clone();
        let eq_rt = eq.clone();
        let fade_step = 1.0 / (FADE_SECS * out_rate.max(1) as f32).max(1.0);
        let mut fx = EqRuntime::new(eq_rt, out_rate as f32, out_channels as usize);
        let mut raised = false;
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], _| {
                    if !std::mem::replace(&mut raised, true) {
                        raise_output_thread();
                    }
                    fx.begin_buffer();
                    let frames = output.len() / out_channels as usize;
                    let out_ch = out_channels as usize;
                    let playing_now = plying.load(Ordering::Relaxed);
                    let mut fade = f32::from_bits(gain_state.load(Ordering::Relaxed));
                    if !playing_now && fade <= 0.0001 {
                        gain_state.store(0f32.to_bits(), Ordering::Relaxed);
                        for x in output.iter_mut() {
                            *x = 0.0;
                        }
                        return;
                    }
                    let target = if playing_now { 1.0 } else { 0.0 };
                    let volume = loudness(f32::from_bits(vol.load(Ordering::Relaxed)));
                    let mut frame = pos.load(Ordering::Relaxed);
                    for i in 0..frames {
                        if !playing_now && fade <= 0.0001 {
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        if fade < target {
                            fade = (fade + fade_step).min(target);
                        } else if fade > target {
                            fade = (fade - fade_step).max(target);
                        }
                        if !playing_now && fade <= 0.0001 {
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        if frame >= total_out_frames {
                            fin.store(true, Ordering::Relaxed);
                            for x in &mut output[i * out_ch..] {
                                *x = 0.0;
                            }
                            break;
                        }
                        let base = frame as usize * src_channels;
                        let effective = volume * fade;
                        for c in 0..out_ch {
                            let sc = c % src_channels;
                            output[i * out_ch + c] = source.get(base + sc).copied().unwrap_or(0.);
                        }
                        fx.frame(&mut output[i * out_ch..(i + 1) * out_ch], effective);
                        frame += 1;
                    }
                    pos.store(frame, Ordering::Relaxed);
                    gain_state.store(fade.to_bits(), Ordering::Relaxed);
                },
                on_stream_error(&lost),
                None,
            )
            .map_err(|e| format!("build output stream: {e}"))?;
        stream.play().map_err(|e| format!("play stream: {e}"))?;
        Ok(Self {
            inner: PlayerInner::Full(FullInner {
                _stream: stream,
                _device: device,
                out_rate,
                src_frames,
                src_rate,
                position,
                playing,
                finished,
                volume,
                gain,
                eq,
            }),
            lost,
        })
    }

    /// Decode and resample on a worker, buffering at most `RESERVE_SECS` of output.
    pub fn play_stream(data: Arc<Vec<u8>>, duration_ms: u64) -> Result<Self, String> {
        Self::play_stream_on(data, duration_ms, None)
    }

    pub fn play_stream_on(
        data: Arc<Vec<u8>>,
        duration_ms: u64,
        id: Option<&str>,
    ) -> Result<Self, String> {
        Self::play_stream_with_eq(data, duration_ms, id, Arc::new(EqShared::new()))
    }

    pub fn play_stream_with_eq(
        data: Arc<Vec<u8>>,
        duration_ms: u64,
        id: Option<&str>,
        eq: Arc<EqShared>,
    ) -> Result<Self, String> {
        Self::play_decoder(StreamDecoder::audio(data)?, duration_ms, id, eq, 1.)
    }

    pub fn play_decoder(
        reader: StreamDecoder,
        duration_ms: u64,
        id: Option<&str>,
        eq: Arc<EqShared>,
        initial_volume: f32,
    ) -> Result<Self, String> {
        let duration_ms = if duration_ms == 0 {
            reader.duration_ms
        } else {
            duration_ms
        };
        let device = output(id)?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("default output config: {e}"))?;
        let config: cpal::StreamConfig = supported.config();
        let out_rate = config.sample_rate;
        let out_channels = config.channels;
        let shared = Arc::new(StreamShared {
            queue: Mutex::new(StreamQueue {
                samples: VecDeque::with_capacity(
                    (out_rate as usize * RESERVE_SECS).max(1) * out_channels as usize,
                ),
                ..Default::default()
            }),
            wake: Condvar::new(),
            position_out: AtomicU64::new(0),
            playing: AtomicBool::new(true),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(initial_volume.clamp(0., 1.5).to_bits()),
            gain: AtomicU32::new(0.0f32.to_bits()),
            eq,
        });
        let lost = Arc::new(AtomicBool::new(false));
        let sh = shared.clone();
        let out_ch = out_channels.max(1) as usize;
        let fade_step = 1.0 / (FADE_SECS * out_rate.max(1) as f32).max(1.0);
        let eq_rt = shared.eq.clone();
        let mut fx = EqRuntime::new(eq_rt, out_rate as f32, out_ch);
        let mut raised = false;
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], _| {
                    if !std::mem::replace(&mut raised, true) {
                        raise_output_thread();
                    }
                    fx.begin_buffer();
                    let frames = output.len() / out_ch;
                    let playing_now = sh.playing.load(Ordering::Relaxed);
                    let mut fade = f32::from_bits(sh.gain.load(Ordering::Relaxed));
                    if !playing_now && fade <= 0.0001 {
                        sh.gain.store(0f32.to_bits(), Ordering::Relaxed);
                        for x in output.iter_mut() {
                            *x = 0.0;
                        }
                        return;
                    }
                    let target = if playing_now { 1.0 } else { 0.0 };
                    let volume = loudness(f32::from_bits(sh.volume.load(Ordering::Relaxed)));
                    let wanted = if playing_now {
                        frames
                    } else {
                        frames.min((fade / fade_step).ceil() as usize)
                    };
                    let Ok(mut q) = sh.queue.lock() else {
                        output.fill(0.);
                        return;
                    };
                    let before = q.samples.len();
                    let count = before.min(wanted * out_ch);
                    let (a, b) = q.samples.as_slices();
                    let first = a.len().min(count);
                    output[..first].copy_from_slice(&a[..first]);
                    output[first..count].copy_from_slice(&b[..count - first]);
                    q.samples.drain(..count);
                    sh.position_out
                        .fetch_add((count / out_ch) as u64, Ordering::Relaxed);
                    if q.eof && q.samples.is_empty() && playing_now {
                        sh.finished.store(true, Ordering::Relaxed);
                    }
                    let low = (out_rate as usize * RESERVE_SECS * 3 / 4) * out_ch;
                    if before > low && q.samples.len() <= low {
                        sh.wake.notify_one();
                    }
                    drop(q);
                    output[count..].fill(0.);
                    for frame in output[..count].chunks_exact_mut(out_ch) {
                        fade = if playing_now {
                            (fade + fade_step).min(target)
                        } else {
                            (fade - fade_step).max(target)
                        };
                        fx.frame(frame, volume * fade);
                    }
                    if !playing_now && count < wanted * out_ch {
                        fade = 0.;
                    }
                    sh.gain.store(fade.to_bits(), Ordering::Relaxed);
                },
                on_stream_error(&lost),
                None,
            )
            .map_err(|e| format!("build output stream: {e}"))?;
        stream.play().map_err(|e| format!("play stream: {e}"))?;
        let producer_shared = shared.clone();
        thread::spawn(move || run_stream_producer(reader, producer_shared, out_rate, out_channels));
        Ok(Self {
            inner: PlayerInner::Stream(StreamInner {
                _stream: stream,
                _device: device,
                shared,
                out_rate,
                duration_ms,
            }),
            lost,
        })
    }

    pub fn set_volume(&self, value: f32) {
        let bits = value.clamp(0.0, 1.5).to_bits();
        match &self.inner {
            PlayerInner::Full(f) => f.volume.store(bits, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.volume.store(bits, Ordering::Relaxed),
        }
    }

    pub fn volume(&self) -> f32 {
        let bits = match &self.inner {
            PlayerInner::Full(f) => f.volume.load(Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.volume.load(Ordering::Relaxed),
        };
        f32::from_bits(bits)
    }

    /// Updates the six-band equalizer; changes are picked up smoothly by the
    /// realtime callback without restarting playback.
    pub fn set_equalizer(&self, enabled: bool, gains: &[f32; EQ_BANDS]) {
        match &self.inner {
            PlayerInner::Full(f) => f.eq.set(enabled, gains),
            PlayerInner::Stream(s) => s.shared.eq.set(enabled, gains),
        }
    }

    pub fn position_ms(&self) -> u64 {
        match &self.inner {
            PlayerInner::Full(f) => {
                f.position.load(Ordering::Relaxed) * 1000 / f.out_rate.max(1) as u64
            }
            PlayerInner::Stream(s) => {
                s.shared.position_out.load(Ordering::Relaxed) * 1000 / s.out_rate.max(1) as u64
            }
        }
    }

    pub fn total_ms(&self) -> u64 {
        match &self.inner {
            PlayerInner::Full(f) => f.src_frames * 1000 / f.src_rate.max(1) as u64,
            PlayerInner::Stream(s) => s.duration_ms,
        }
    }

    /// Whether the output is gone: unplugged, or no longer the system's. It
    /// stays silent; only a new player is heard.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        match &self.inner {
            PlayerInner::Full(f) => f.finished.load(Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.finished.load(Ordering::Relaxed),
        }
    }

    pub fn stream_error(&self) -> Option<String> {
        match &self.inner {
            PlayerInner::Stream(s) => s.shared.queue.lock().ok()?.error.clone(),
            PlayerInner::Full(_) => None,
        }
    }

    pub fn toggle_pause(&self) -> bool {
        match &self.inner {
            PlayerInner::Full(f) => {
                let now = !f.playing.load(Ordering::Relaxed);
                f.playing.store(now, Ordering::Relaxed);
                now
            }
            PlayerInner::Stream(s) => {
                let now = !s.shared.playing.load(Ordering::Relaxed);
                s.shared.playing.store(now, Ordering::Relaxed);
                now
            }
        }
    }

    pub fn pause(&self) {
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(false, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.playing.store(false, Ordering::Relaxed),
        }
    }

    pub fn resume(&self) {
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(true, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.playing.store(true, Ordering::Relaxed),
        }
    }

    /// Fades the current output to silence without cutting the waveform, then
    /// waits up to `wait` for the audio callback to reach zero gain.
    pub fn fade_out(&self, wait: Duration) {
        match &self.inner {
            PlayerInner::Full(f) => f.playing.store(false, Ordering::Relaxed),
            PlayerInner::Stream(s) => s.shared.playing.store(false, Ordering::Relaxed),
        }
        let start = Instant::now();
        while start.elapsed() < wait {
            let gain = match &self.inner {
                PlayerInner::Full(f) => f32::from_bits(f.gain.load(Ordering::Relaxed)),
                PlayerInner::Stream(s) => f32::from_bits(s.shared.gain.load(Ordering::Relaxed)),
            };
            if gain <= 0.001 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn seek_ms(&self, ms: u64) -> Result<(), String> {
        match &self.inner {
            PlayerInner::Full(f) => {
                let total_out = f.src_frames * f.out_rate as u64 / f.src_rate as u64;
                let frame = (ms * f.out_rate as u64 / 1000).min(total_out);
                f.position.store(frame, Ordering::Relaxed);
                f.finished.store(false, Ordering::Relaxed);
                Ok(())
            }
            PlayerInner::Stream(s) => {
                let target = ms * s.out_rate as u64 / 1000;
                let total = if s.duration_ms > 0 {
                    s.duration_ms * s.out_rate as u64 / 1000
                } else {
                    target
                };
                let target = target.min(total);
                let mut q = s
                    .shared
                    .queue
                    .lock()
                    .map_err(|_| "audio queue unavailable")?;
                q.samples.clear();
                s.shared.position_out.store(target, Ordering::Relaxed);
                q.target = target;
                q.eof = false;
                q.error = None;
                s.shared.finished.store(false, Ordering::Relaxed);
                q.generation = q.generation.wrapping_add(1);
                s.shared.wake.notify_one();
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_sound_waits_for_the_output() {
        // Three seconds of silence: 16 bits, mono, 8 kHz.
        let bytes = 3 * 8000 * 2u32;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(wav.len() + bytes as usize, 0);
        let reader = StreamDecoder::open(Box::new(std::io::Cursor::new(wav)), "wav").unwrap();
        let shared = Arc::new(StreamShared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            position_out: AtomicU64::new(0),
            playing: AtomicBool::new(true),
            finished: AtomicBool::new(false),
            volume: AtomicU32::new(0),
            gain: AtomicU32::new(0),
            eq: Arc::new(EqShared::new()),
        });
        let theirs = shared.clone();
        let decoder = thread::spawn(move || run_stream_producer(reader, theirs, 48_000, 2));
        let waiting = || shared.queue.lock().unwrap().samples.len();
        let start = Instant::now();
        while waiting() < 96_000 && start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(waiting(), 96_000, "and no more than that");
        shared.queue.lock().unwrap().stop = true;
        shared.wake.notify_one();
        decoder.join().unwrap();
    }

    #[test]
    fn only_errors_that_end_the_stream_count_as_a_lost_output() {
        for (kind, lost) in [
            (cpal::ErrorKind::DeviceNotAvailable, true),
            (cpal::ErrorKind::StreamInvalidated, true),
            (cpal::ErrorKind::HostUnavailable, true),
            (cpal::ErrorKind::DeviceChanged, false),
            (cpal::ErrorKind::RealtimeDenied, false),
            (cpal::ErrorKind::Xrun, false),
        ] {
            let flag = Arc::new(AtomicBool::new(false));
            on_stream_error(&flag)(cpal::Error::new(kind));
            assert_eq!(flag.load(Ordering::Relaxed), lost, "{kind:?}");
        }
    }
}
