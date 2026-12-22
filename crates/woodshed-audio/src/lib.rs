//! Audio in and out: decode any common file (WAV, FLAC, MP3, AAC/M4A, ALAC, Ogg Vorbis) into
//! float channels with hard limits on size and length, pick or mix the channels the user asked
//! for, resample to the analysis rate, and write 16-bit WAV files.
//!
//! Every input file is untrusted: decoding is pure Rust (symphonia), the file size is checked
//! before anything is read, and decoding stops as soon as the duration cap is reached.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use woodshed_core::types::ChannelMode;

/// Upper bounds for one input file.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_seconds: f64,
}

impl Default for Limits {
    fn default() -> Self {
        // a long live recording in lossless stereo fits; a disk image does not
        Limits { max_bytes: 1 << 30, max_seconds: 30.0 * 60.0 }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("cannot open {0}: {1}")]
    Open(String, std::io::Error),
    #[error("the file is {0} MB; the limit is {1} MB")]
    TooBig(u64, u64),
    #[error("not a supported audio file ({0})")]
    Unsupported(String),
    #[error("the file has no audio track")]
    NoTrack,
    #[error("the audio could not be decoded ({0})")]
    Decode(String),
    #[error("the file contains no audio")]
    Empty,
    #[error("cannot write {0}: {1}")]
    Write(String, std::io::Error),
}

/// Decoded audio: one Vec per channel, all the same length.
#[derive(Debug, Clone)]
pub struct Audio {
    pub sr: u32,
    pub channels: Vec<Vec<f32>>,
    /// true when decoding stopped at the duration limit
    pub truncated: bool,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, |c| c.len())
    }
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / self.sr as f64
    }
    /// The channel(s) the user picked, as mono. "Side" (L-R) often isolates a hard-panned guitar.
    pub fn mono(&self, mode: ChannelMode) -> Vec<f32> {
        let n = self.frames();
        let l = &self.channels[0];
        let r = self.channels.get(1).unwrap_or(l);
        match mode {
            ChannelMode::Left => l.clone(),
            ChannelMode::Right => r.clone(),
            ChannelMode::Side => (0..n).map(|i| 0.5 * (l[i] - r[i])).collect(),
            ChannelMode::Mix => {
                let k = self.channels.len() as f32;
                (0..n).map(|i| self.channels.iter().map(|c| c[i]).sum::<f32>() / k).collect()
            }
        }
    }
}

/// Decodes a whole file within `limits`.
pub fn decode_file(path: &Path, limits: Limits) -> Result<Audio, AudioError> {
    let name = path.display().to_string();
    let meta = std::fs::metadata(path).map_err(|e| AudioError::Open(name.clone(), e))?;
    if meta.len() > limits.max_bytes {
        return Err(AudioError::TooBig(meta.len() >> 20, limits.max_bytes >> 20));
    }
    let file = File::open(path).map_err(|e| AudioError::Open(name, e))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| AudioError::Unsupported(e.to_string()))?;
    let track = format.default_track(TrackType::Audio).ok_or(AudioError::NoTrack)?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or(AudioError::NoTrack)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| AudioError::Unsupported(e.to_string()))?;
    let track_id = track.id;

    let mut sr = 0u32;
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();
    let mut truncated = false;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => continue, // one damaged frame: skip it, like players do
            Err(e) => return Err(AudioError::Decode(e.to_string())),
        };
        let spec = buf.spec();
        let nch = spec.channels().count().max(1);
        if channels.is_empty() {
            sr = spec.rate();
            if sr == 0 {
                return Err(AudioError::Decode("sample rate 0".into()));
            }
            channels = vec![Vec::new(); nch];
        }
        if nch != channels.len() {
            return Err(AudioError::Decode("the channel count changes mid-stream".into()));
        }
        interleaved.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut interleaved);
        for frame in interleaved.chunks_exact(nch) {
            for (c, &v) in channels.iter_mut().zip(frame) {
                c.push(if v.is_finite() { v } else { 0.0 });
            }
        }
        if channels[0].len() as f64 >= limits.max_seconds * sr as f64 {
            let keep = (limits.max_seconds * sr as f64) as usize;
            channels.iter_mut().for_each(|c| c.truncate(keep));
            truncated = true;
            break;
        }
    }
    if channels.is_empty() || channels[0].is_empty() {
        return Err(AudioError::Empty);
    }
    Ok(Audio { sr, channels, truncated })
}

/// Mono samples at `sr_out` for the chosen channel and section (`end` 0 = to the end).
pub fn analysis_samples(audio: &Audio, mode: ChannelMode, start: f64, end: f64, sr_out: f64) -> Vec<f32> {
    let mono = audio.mono(mode);
    let a = ((start.max(0.0) * audio.sr as f64) as usize).min(mono.len());
    let b = if end > start { ((end * audio.sr as f64) as usize).min(mono.len()) } else { mono.len() };
    woodshed_core::dsp::resample(&mono[a..b.max(a)], audio.sr as f64, sr_out)
}

/// Writes mono or stereo float audio as 16-bit PCM WAV (clipped, not normalised).
pub fn write_wav(path: &Path, sr: u32, channels: &[&[f32]]) -> Result<(), AudioError> {
    let name = path.display().to_string();
    let nch = channels.len().max(1) as u16;
    let n = channels.first().map_or(0, |c| c.len());
    let data_len = (n * nch as usize * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&nch.to_le_bytes());
    b.extend_from_slice(&sr.to_le_bytes());
    b.extend_from_slice(&(sr * nch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(nch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        for c in channels {
            let v = (c[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    let tmp = path.with_extension("wav.part");
    let mut f = File::create(&tmp).map_err(|e| AudioError::Write(name.clone(), e))?;
    f.write_all(&b).and_then(|_| f.sync_all()).map_err(|e| AudioError::Write(name.clone(), e))?;
    std::fs::rename(&tmp, path).map_err(|e| AudioError::Write(name, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip_and_mixdown() {
        let dir = std::env::temp_dir().join(format!("woodshed-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        let l: Vec<f32> = (0..44100).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let r: Vec<f32> = l.iter().map(|v| -v).collect();
        write_wav(&p, 44100, &[&l, &r]).unwrap();
        let a = decode_file(&p, Limits::default()).unwrap();
        assert_eq!((a.sr, a.channels.len(), a.frames()), (44100, 2, 44100));
        assert!((a.channels[0][100] - l[100]).abs() < 1e-4);
        // L and R cancel in the mix and add up in "side"
        assert!(a.mono(ChannelMode::Mix).iter().all(|v| v.abs() < 1e-4));
        assert!((a.mono(ChannelMode::Side)[100] - l[100]).abs() < 1e-4);
        let x = analysis_samples(&a, ChannelMode::Left, 0.25, 0.75, 22050.0);
        assert_eq!(x.len(), 11025);
        let short = decode_file(&p, Limits { max_seconds: 0.5, ..Limits::default() }).unwrap();
        assert!(short.truncated && short.frames() == 22050);
        assert!(matches!(decode_file(&p, Limits { max_bytes: 10, ..Limits::default() }), Err(AudioError::TooBig(..))));
        std::fs::write(dir.join("junk.wav"), b"definitely not audio").unwrap();
        assert!(decode_file(&dir.join("junk.wav"), Limits::default()).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
