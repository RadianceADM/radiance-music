//! A song's part (FLAC, Ogg Vorbis, AAC in MP4) decoded to interleaved stereo f32 at 44 100 Hz.
//!
//! A part's bytes may arrive late. Before each packet the decoder checks the next `AHEAD` bytes are
//! in the reader's window; if the network is away it answers `Fill::Wait` without touching
//! symphonia, so the next call resumes from the same packet and the samples are the same as a
//! clean decode.

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

use crate::resample::Resampler;
use crate::source::{ByteSource, ReadError, SourceHandle, SourceReader};

pub const OUT_HZ: u32 = 44_100;

/// More than any one packet or Ogg page (64 KiB at most) needs beyond the cursor.
const AHEAD: usize = 80 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    /// This many frames were appended.
    Got(usize),
    /// The part is over.
    End,
    /// The network is away: call again later.
    Wait,
}

enum Step {
    Data,
    End,
    Wait,
}

pub struct PartDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    handle: SourceHandle<Box<dyn ByteSource>>,
    track_id: u32,
    in_hz: u32,
    resampler: Option<Resampler>,
    /// Decoded stereo at 44 100 Hz not yet handed out.
    pending: Vec<f32>,
    ended: bool,
    /// Frames (at the part's own rate) still to drop after a seek landed before the asked time.
    skip: u64,
    duration: Option<f64>,
}

impl PartDecoder {
    /// `hint` is the part's extension: "flac", "ogg" or "m4a". The probe reads the start of the
    /// part, so a source that is away at that moment makes `open` fail: open again later.
    pub fn open(src: Box<dyn ByteSource>, hint: &str) -> Result<PartDecoder, String> {
        let reader = SourceReader::new(src);
        let handle = reader.handle();
        let mss = MediaSourceStream::new(Box::new(reader), Default::default());
        let mut h = Hint::new();
        h.with_extension(hint);
        let probed = symphonia::default::get_probe()
            .format(&h, mss, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| format!("not a part I can read: {e}"))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or("no sound in this part")?;
        let params = track.codec_params.clone();
        let track_id = track.id;
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| format!("can't decode this part: {e}"))?;
        let in_hz = params.sample_rate.unwrap_or(OUT_HZ);
        let duration = match (params.time_base, params.n_frames) {
            (Some(tb), Some(n)) => {
                let t = tb.calc_time(n);
                Some(t.seconds as f64 + t.frac)
            }
            (None, Some(n)) if params.sample_rate.is_some() => Some(n as f64 / in_hz as f64),
            _ => None,
        };
        handle.clear_failure();
        Ok(PartDecoder {
            format,
            decoder,
            handle,
            track_id,
            in_hz,
            resampler: (in_hz != OUT_HZ).then(|| Resampler::new(in_hz, OUT_HZ)),
            pending: Vec::new(),
            ended: false,
            skip: 0,
            duration,
        })
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    /// Append up to `frames` interleaved stereo frames at 44 100 Hz to `out`.
    pub fn fill(&mut self, out: &mut Vec<f32>, frames: usize) -> Fill {
        let mut last = Step::Data;
        while self.pending.len() / 2 < frames {
            last = self.step();
            if !matches!(last, Step::Data) {
                break;
            }
        }
        let n = (self.pending.len() / 2).min(frames);
        if n == 0 {
            return match last {
                Step::Wait => Fill::Wait,
                _ => Fill::End,
            };
        }
        out.extend(self.pending.drain(..n * 2));
        Fill::Got(n)
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let secs = secs.max(0.0);
        self.pending.clear();
        if let Some(r) = &mut self.resampler {
            r.reset();
        }
        if self.duration.is_some_and(|d| secs >= d) {
            self.ended = true;
            return Ok(());
        }
        self.handle.clear_failure();
        let to = SeekTo::Time { time: Time::from(secs), track_id: Some(self.track_id) };
        match self.format.seek(SeekMode::Accurate, to) {
            Ok(at) => self.skip = at.required_ts.saturating_sub(at.actual_ts),
            // beyond the last packet (a part whose length isn't in its header)
            Err(Error::SeekError(_)) => {
                self.ended = true;
                return Ok(());
            }
            Err(e) => {
                return Err(match self.handle.failure() {
                    Some(ReadError::Retry) => "the network is away".to_string(),
                    Some(ReadError::Gone) => "the part is gone".to_string(),
                    None => format!("can't seek: {e}"),
                })
            }
        }
        self.decoder.reset();
        self.ended = false;
        Ok(())
    }

    /// Decode one packet into `pending`.
    fn step(&mut self) -> Step {
        if self.ended {
            return Step::End;
        }
        match self.handle.ensure_ahead(AHEAD) {
            Ok(()) => {}
            Err(ReadError::Retry) => return Step::Wait,
            Err(ReadError::Gone) => {
                self.ended = true;
                return Step::End;
            }
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(Error::IoError(_)) => {
                    // a read that failed inside a packet (past the checked window) or the end
                    return match self.handle.failure() {
                        Some(ReadError::Retry) => {
                            self.handle.clear_failure();
                            Step::Wait
                        }
                        _ => {
                            self.ended = true;
                            Step::End
                        }
                    };
                }
                Err(_) => {
                    self.ended = true;
                    return Step::End;
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let ch = spec.channels.count();
                    let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                    buf.copy_interleaved_ref(decoded);
                    let samples = buf.samples();
                    if samples.is_empty() || ch == 0 {
                        continue;
                    }
                    if spec.rate != self.in_hz {
                        self.in_hz = spec.rate;
                        self.resampler = (spec.rate != OUT_HZ).then(|| Resampler::new(spec.rate, OUT_HZ));
                    }
                    let mut stereo = Vec::with_capacity(samples.len() / ch * 2);
                    let drop = (self.skip as usize).min(samples.len() / ch);
                    self.skip -= drop as u64;
                    for frame in samples.chunks_exact(ch).skip(drop) {
                        stereo.push(frame[0]);
                        stereo.push(if ch > 1 { frame[1] } else { frame[0] });
                    }
                    if stereo.is_empty() {
                        continue;
                    }
                    match &mut self.resampler {
                        Some(r) => r.push(&stereo, &mut self.pending),
                        None => self.pending.extend_from_slice(&stereo),
                    }
                    return Step::Data;
                }
                // a damaged packet: skip it, as every player does
                Err(Error::DecodeError(_)) => continue,
                Err(_) => {
                    self.ended = true;
                    return Step::End;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::ReadError;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    struct Mem(Vec<u8>);
    impl ByteSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError> {
            let at = at as usize;
            let n = into.len().min(self.0.len().saturating_sub(at));
            into[..n].copy_from_slice(&self.0[at..at + n]);
            Ok(n)
        }
    }

    /// Fails with `Retry` on the `fail_on`-th read since `armed` was set, once.
    struct Flaky {
        data: Vec<u8>,
        reads: Arc<AtomicUsize>,
        armed: Arc<AtomicUsize>,
        fail_on: usize,
    }
    impl ByteSource for Flaky {
        fn len(&self) -> u64 {
            self.data.len() as u64
        }
        fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError> {
            if self.armed.load(Ordering::SeqCst) == 1 {
                let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
                if n == self.fail_on {
                    return Err(ReadError::Retry);
                }
            }
            let at = at as usize;
            let n = into.len().min(self.data.len().saturating_sub(at));
            into[..n].copy_from_slice(&self.data[at..at + n]);
            Ok(n)
        }
    }

    fn decode_all(dec: &mut PartDecoder) -> Vec<f32> {
        let mut out = Vec::new();
        loop {
            match dec.fill(&mut out, 4096) {
                Fill::Got(_) => {}
                Fill::End => return out,
                Fill::Wait => panic!("a clean source never waits"),
            }
        }
    }

    fn open(name: &str, hint: &str) -> PartDecoder {
        PartDecoder::open(Box::new(Mem(fixture(name))), hint).unwrap()
    }

    fn peak(pcm: &[f32]) -> f32 {
        pcm.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    #[test]
    fn decodes_flac_vorbis_and_aac() {
        for (name, hint) in [("tone.flac", "flac"), ("tone.ogg", "ogg"), ("tone.m4a", "m4a")] {
            let pcm = decode_all(&mut open(name, hint));
            let frames = pcm.len() / 2;
            assert!(frames.abs_diff(88_200) <= 2048, "{name}: {frames} frames");
            assert!((peak(&pcm) - 0.5).abs() <= 0.03, "{name}: peak {}", peak(&pcm));
        }
    }

    #[test]
    fn a_48_khz_part_comes_out_at_44_1() {
        let pcm = decode_all(&mut open("tone48.flac", "flac"));
        let frames = pcm.len() / 2;
        assert!(frames.abs_diff(88_200) <= 2048, "{frames} frames");
        let left: Vec<f32> = pcm.iter().step_by(2).copied().collect();
        let rising = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = rising as f64 / (frames as f64 / OUT_HZ as f64);
        assert!((hz - 440.0).abs() <= 5.0, "{hz} Hz");
    }

    #[test]
    fn seeking_past_the_end_ends_the_part() {
        let mut dec = open("tone.flac", "flac");
        dec.seek(5.0).unwrap();
        let mut out = Vec::new();
        assert_eq!(dec.fill(&mut out, 4096), Fill::End);
        assert!(out.is_empty());
    }

    #[test]
    fn seeking_back_into_a_part_plays_from_there() {
        let mut dec = open("tone.flac", "flac");
        dec.seek(1.0).unwrap();
        let frames = decode_all(&mut dec).len() / 2;
        assert!(frames.abs_diff(44_100) <= 2048, "{frames} frames");
        assert!((dec.duration().unwrap() - 2.0).abs() < 0.05);
    }

    #[test]
    fn a_read_that_fails_is_retried_not_garbled() {
        for (name, hint) in [("tone.flac", "flac"), ("tone.ogg", "ogg"), ("tone.m4a", "m4a")] {
            let clean = decode_all(&mut open(name, hint));

            let armed = Arc::new(AtomicUsize::new(0));
            let reads = Arc::new(AtomicUsize::new(0));
            let src = Flaky {
                data: fixture(name),
                reads: reads.clone(),
                armed: armed.clone(),
                fail_on: 3,
            };
            let mut dec = PartDecoder::open(Box::new(src), hint).unwrap();
            armed.store(1, Ordering::SeqCst);

            let mut got = Vec::new();
            let mut waited = false;
            loop {
                match dec.fill(&mut got, 1024) {
                    Fill::Got(_) => {}
                    Fill::Wait => waited = true,
                    Fill::End => break,
                }
            }
            // the small Ogg and M4A fixtures are mostly read while opening (the probe walks them):
            // nothing left to fail there, so only the FLAC one must hit the failure
            let hit = reads.load(Ordering::SeqCst) >= 3;
            assert_eq!(waited, hit, "{name}: the failed read must show as Wait");
            assert!(hit || name != "tone.flac", "{name}: no 3rd read to fail");
            assert_eq!(got.len(), clean.len(), "{name}");
            assert!(got.iter().zip(&clean).all(|(a, b)| a.to_bits() == b.to_bits()), "{name}: samples differ");
        }
    }
}
