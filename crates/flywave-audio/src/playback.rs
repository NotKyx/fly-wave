use crate::eq::{EqRuntime, EqShared};
use crate::resample::Resampler;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const FADE_SECS: f32 = 0.12;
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

/// A piece of sound that plays, whole in memory.
pub struct Player {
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
    lost: Arc<AtomicBool>,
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
        let fade_step = 1.0 / (FADE_SECS * out_rate.max(1) as f32).max(1.0);
        let mut fx = EqRuntime::new(eq, out_rate as f32, out_channels as usize);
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
            lost,
        })
    }

    pub fn set_volume(&self, value: f32) {
        self.volume.store(value.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed)
    }

    pub fn position_ms(&self) -> u64 {
        self.position.load(Ordering::Relaxed) * 1000 / self.out_rate.max(1) as u64
    }

    pub fn total_ms(&self) -> u64 {
        self.src_frames * 1000 / self.src_rate.max(1) as u64
    }

    /// Whether the output is gone: unplugged, or no longer the system's. It
    /// stays silent; only a new player is heard.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.playing.store(!paused, Ordering::Relaxed)
    }

    /// Fades the current output to silence without cutting the waveform, then
    /// waits up to `wait` for the audio callback to reach zero gain.
    pub fn fade_out(&self, wait: Duration) {
        self.set_paused(true);
        let start = Instant::now();
        while start.elapsed() < wait && f32::from_bits(self.gain.load(Ordering::Relaxed)) > 0.001 {
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn seek_ms(&self, ms: u64) {
        let total = self.src_frames * self.out_rate as u64 / self.src_rate as u64;
        let frame = (ms * self.out_rate as u64 / 1000).min(total);
        self.position.store(frame, Ordering::Relaxed);
        self.finished.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
