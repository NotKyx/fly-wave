//! Decodes sound held in memory: the clips of the DJ's voice, which are MP3.

use std::io::{Cursor, ErrorKind};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved f32 PCM samples in [-1, 1].
    pub samples: Vec<f32>,
}

/// `ext` hints at the format, such as `mp3`.
pub fn decode(data: Vec<u8>, ext: &str) -> Result<DecodedAudio, String> {
    let mut hint = Hint::new();
    hint.with_extension(ext);
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let source = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&hint, source, &options, &MetadataOptions::default())
        .map_err(|e| format!("probe: {e}"))?
        .format;
    let track = format.default_track().ok_or("no audio track")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("codec: {e}"))?;
    let (mut rate, mut channels, mut samples) = (0, 0, Vec::new());
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let ended = |e: &std::io::Error| e.kind() == ErrorKind::UnexpectedEof;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(e)) if ended(&e) => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("packet: {e}")),
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_)) => continue,
            Err(Error::IoError(e)) if ended(&e) => break,
            Err(e) => return Err(format!("decode: {e}")),
        };
        let spec = *decoded.spec();
        let count = spec.channels.count();
        if spec.rate == 0 || count == 0 || rate != 0 && (spec.rate, count) != (rate, channels) {
            return Err("invalid or changing audio format".into());
        }
        (rate, channels) = (spec.rate, count);
        if decoded.frames() == 0 {
            continue;
        }
        if buffer.as_ref().is_none_or(|b| b.capacity() < decoded.frames() * count) {
            buffer = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
        }
        if let Some(buffer) = &mut buffer {
            buffer.copy_interleaved_ref(decoded);
            samples.extend_from_slice(buffer.samples());
        }
    }
    if samples.is_empty() {
        return Err("decoded zero audio samples".into());
    }
    Ok(DecodedAudio { sample_rate: rate, channels: channels as u16, samples })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 bits, mono, 8 kHz.
    fn wav(samples: std::ops::Range<i16>) -> Vec<u8> {
        let bytes = samples.len() as u32 * 2;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + bytes).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend(b"\x02\0\x10\0data");
        wav.extend(bytes.to_le_bytes());
        wav.extend(samples.flat_map(i16::to_le_bytes));
        wav
    }

    #[test]
    fn every_packet_is_there_and_in_order() {
        let audio = decode(wav(0..16000), "wav").unwrap();
        assert_eq!((audio.sample_rate, audio.channels, audio.samples.len()), (8000, 1, 16000));
        for (i, sample) in audio.samples.iter().enumerate() {
            assert_eq!(*sample, i as f32 / 32768.);
        }
    }

    /// The DJ speaks in MP3. Close to half a second of 440 Hz at 12000 of 32768.
    #[test]
    fn an_mp3_sounds_as_it_was_made() {
        let audio = decode(include_bytes!("../tests/fixtures/tone.mp3").to_vec(), "mp3").unwrap();
        let channels = audio.channels as usize;
        let sound: Vec<f32> = audio.samples.iter().step_by(channels).copied().collect();
        let seconds = sound.len() as f32 / audio.sample_rate as f32;
        assert!((0.4..0.55).contains(&seconds), "{seconds} s");
        let middle = &sound[sound.len() / 4..sound.len() * 3 / 4];
        let top = middle.iter().fold(0f32, |top, x| top.max(x.abs()));
        assert!((0.33..0.40).contains(&top), "{top}");
        let waves = middle.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count() as f32;
        let pitch = waves * audio.sample_rate as f32 / middle.len() as f32;
        assert!((430. ..450.).contains(&pitch), "{pitch} Hz");
    }

    #[test]
    fn what_is_not_sound_is_an_error() {
        assert!(decode(Vec::new(), "mp3").is_err());
        assert!(decode(vec![7; 4000], "mp3").is_err());
        assert!(decode(wav(0..0), "wav").is_err());
    }
}
