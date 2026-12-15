//! Audio devices and codecs stay on a dedicated thread, including on Windows.
//! Supports multi-hour lecture recordings via disk-backed 16 kHz PCM staging,
//! adaptive aggressive speech compression, real-time level metering, and zero-encode dictation.
use crate::store::Attachment;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rodio::{
    Decoder, OutputStream, OutputStreamBuilder, Sink, Source,
    cpal::{
        self, SampleFormat, Stream,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

pub const RECORD_SAMPLE_RATE: u32 = 16_000;
/// Cap at 4 hours of 16 kHz mono audio (fits well inside 24 MiB when compressed at 8-16 kbps).
const MAX_RECORD_SAMPLES: u64 = 4 * 3600 * RECORD_SAMPLE_RATE as u64;
const LIVE_BAR_COUNT: usize = 24;

pub enum Action {
    Play {
        id: String,
        file: Attachment,
        start: PlaybackStart,
        speed: f32,
    },
    Toggle,
    Seek(f32),
    SeekSeconds(f32),
    Speed {
        id: String,
        speed: f32,
    },
    Record,
    PauseRecording,
    Finish,
    RecordDictation(u64),
    FinishDictation(u64),
    Stop,
}

pub enum PlaybackStart {
    Beginning,
    Seconds(f32),
    Fraction(f32),
}

#[derive(Default, Clone)]
pub struct Status {
    pub id: String,
    pub paused: bool,
    pub position: f32,
    pub duration: f32,
    pub recording: bool,
    pub peaks: Vec<f32>,
    pub live_level: f32,
    pub live_bars: Vec<f32>,
}

pub enum Event {
    Status(Status),
    Clip {
        file: Attachment,
        peaks: Vec<u8>,
        duration_secs: u32,
    },
    DictationChunk {
        id: u64,
        pcm: Vec<Vec<i16>>,
        finished: bool,
    },
    Error(String),
}

struct CaptureBuffer {
    pending: Vec<i16>,
    frac_pos: f64,
    prev: f32,
    has_prev: bool,
}

struct Recorder {
    stream: Option<Stream>,
    capture: Arc<Mutex<CaptureBuffer>>,
    file: Option<BufWriter<File>>,
    total_samples: u64,
    peak_bits: Arc<AtomicU32>,
    failed: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
}

impl Recorder {
    fn new(save_audio: bool) -> Result<Self> {
        let device = cpal::default_host()
            .default_input_device()
            .context("Brak mikrofonu")?;
        let config = device.default_input_config()?;
        let src_rate = config.sample_rate().0.max(8000);
        let channels = config.channels().max(1) as usize;
        let step = src_rate as f64 / RECORD_SAMPLE_RATE as f64;

        let capture = Arc::new(Mutex::new(CaptureBuffer {
            pending: Vec::with_capacity(4096),
            frac_pos: 0.0,
            prev: 0.0,
            has_prev: false,
        }));
        let peak_bits = Arc::new(AtomicU32::new(0));
        let failed = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));

        let cap_cb = capture.clone();
        let peak_cb = peak_bits.clone();
        let err_cb = failed.clone();
        let pause_cb = paused.clone();

        macro_rules! record {
            ($ty:ty) => {
                device.build_input_stream(
                    &config.config(),
                    move |input: &[$ty], _| {
                        if pause_cb.load(Ordering::Relaxed) {
                            return;
                        }
                        if let Ok(mut buf) = cap_cb.lock() {
                            let frames = input.len() / channels;
                            if frames == 0 {
                                return;
                            }
                            let mut chunk_peak = 0.0f32;
                            // Convert interleaved channels to mono f32 and online-resample to 16 kHz.
                            let mut mono = Vec::with_capacity(frames);
                            for frame in input.chunks_exact(channels) {
                                let mut acc = 0.0f32;
                                for &s in frame {
                                    acc += cpal::Sample::to_sample::<f32>(s);
                                }
                                let v = acc / channels as f32;
                                chunk_peak = chunk_peak.max(v.abs());
                                mono.push(v);
                            }
                            let prev_peak = f32::from_bits(peak_cb.load(Ordering::Relaxed));
                            if chunk_peak > prev_peak {
                                peak_cb.store(chunk_peak.to_bits(), Ordering::Relaxed);
                            }

                            if src_rate == RECORD_SAMPLE_RATE {
                                buf.pending.extend(
                                    mono.iter()
                                        .map(|&v| (v.clamp(-1.0, 1.0) * 32767.0) as i16),
                                );
                            } else {
                                let first = mono[0];
                                if !buf.has_prev {
                                    buf.prev = first;
                                    buf.has_prev = true;
                                }
                                // Virtual buffer: index -1 is `buf.prev`, indices 0..frames are `mono`.
                                let mut pos = buf.frac_pos;
                                let limit = frames as f64;
                                while pos < limit {
                                    let idx = pos.floor() as isize;
                                    let frac = (pos - idx as f64) as f32;
                                    let s0 = if idx < 0 {
                                        buf.prev
                                    } else {
                                        mono[idx as usize]
                                    };
                                    let next_idx = (idx + 1) as usize;
                                    let s1 = if next_idx < frames {
                                        mono[next_idx]
                                    } else {
                                        mono[frames - 1]
                                    };
                                    let val = s0 + (s1 - s0) * frac;
                                    buf.pending
                                        .push((val.clamp(-1.0, 1.0) * 32767.0) as i16);
                                    pos += step;
                                }
                                buf.frac_pos = pos - limit;
                                buf.prev = mono[frames - 1];
                            }
                        }
                    },
                    move |_| err_cb.store(true, Ordering::Relaxed),
                    None,
                )?
            };
        }
        let stream = match config.sample_format() {
            SampleFormat::F32 => record!(f32),
            SampleFormat::I16 => record!(i16),
            SampleFormat::U16 => record!(u16),
            SampleFormat::I32 => record!(i32),
            _ => bail!("Nieobsługiwany format mikrofonu"),
        };
        let file = if save_audio {
            Some(BufWriter::new(
                tempfile::tempfile().context("Nie można utworzyć bufora audio")?,
            ))
        } else {
            None
        };
        stream.play()?;
        Ok(Self {
            stream: Some(stream),
            capture,
            file,
            total_samples: 0,
            peak_bits,
            failed,
            paused,
        })
    }

    fn take_samples(&self) -> Vec<i16> {
        self.capture
            .lock()
            .map(|mut buffer| std::mem::take(&mut buffer.pending))
            .unwrap_or_default()
    }

    fn drain_to_disk(&mut self) -> Result<f32> {
        let level = f32::from_bits(self.peak_bits.swap(0, Ordering::Relaxed));
        let batch = self.take_samples();
        if let Some(file) = &mut self.file {
            let room = MAX_RECORD_SAMPLES.saturating_sub(self.total_samples) as usize;
            let take = batch.len().min(room);
            if take > 0 {
                let mut bytes = Vec::with_capacity(take * 2);
                for &s in &batch[..take] {
                    bytes.extend_from_slice(&s.to_le_bytes());
                }
                file.write_all(&bytes)?;
                self.total_samples += take as u64;
            }
        }
        Ok(level)
    }

    fn finalize_file(mut self) -> Result<(File, u64)> {
        drop(self.stream.take());
        self.drain_to_disk()?;
        let mut buffer = self.file.take().context("Brak bufora nagrania")?;
        buffer.flush()?;
        let mut file = buffer.into_inner().map_err(|e| e.into_error())?;
        file.seek(SeekFrom::Start(0))?;
        ensure!(self.total_samples > 0, "Puste nagranie. Sprawdź mikrofon.");
        Ok((file, self.total_samples))
    }

    fn finish_voice(self) -> Result<(Attachment, Vec<u8>, u32)> {
        let (mut file, total) = self.finalize_file()?;
        let duration_secs = ((total as f64 / RECORD_SAMPLE_RATE as f64).round() as u32).max(1);
        let peaks = compute_peaks_from_pcm_file(&mut file, total, 48)?;
        file.seek(SeekFrom::Start(0))?;
        let data = encode_voice_adaptive_from_file(&mut file, total, RECORD_SAMPLE_RATE)?;
        Ok((
            Attachment::from_bytes("audio/mpeg", data),
            peaks,
            duration_secs,
        ))
    }
}

#[derive(Default)]
struct DictationAudio {
    samples: Vec<i16>,
    scanned: usize,
    voiced: usize,
    quiet: usize,
}

impl DictationAudio {
    fn push(&mut self, pcm: Vec<i16>, finished: bool) -> Vec<Vec<i16>> {
        const FRAME: usize = RECORD_SAMPLE_RATE as usize / 50;
        const LEAD: usize = FRAME * 8;
        const PAUSE: usize = FRAME * 15;
        const MIN: usize = FRAME * 50;
        const MAX: usize = FRAME * 160;
        const SPEECH: usize = FRAME * 4;
        self.samples.extend(pcm);
        let mut chunks = Vec::new();
        while self.scanned < self.samples.len() {
            let from = self.scanned;
            let to = (from + FRAME).min(self.samples.len());
            if !finished && to - from < FRAME {
                break;
            }
            let level = self.samples[from..to]
                .iter()
                .map(|sample| u32::from(sample.unsigned_abs()))
                .sum::<u32>()
                / (to - from) as u32;
            self.scanned = to;
            if level > 150 {
                self.voiced += to - from;
                self.quiet = 0;
            } else {
                self.quiet += to - from;
            }
            if self.voiced == 0 && self.scanned > LEAD {
                let drop = self.scanned - LEAD;
                self.samples.drain(..drop);
                self.scanned -= drop;
                self.quiet = self.scanned;
            }
            if self.scanned >= MAX || (self.scanned >= MIN && self.quiet >= PAUSE) {
                let chunk: Vec<_> = self.samples.drain(..self.scanned).collect();
                if self.voiced >= SPEECH {
                    chunks.push(chunk);
                }
                (self.scanned, self.voiced, self.quiet) = (0, 0, 0);
            }
        }
        if finished && self.voiced >= SPEECH {
            chunks.push(std::mem::take(&mut self.samples));
        }
        chunks
    }
}

fn compute_peaks_from_pcm_file(
    file: &mut File,
    total_samples: u64,
    bars: usize,
) -> Result<Vec<u8>> {
    if total_samples == 0 || bars == 0 {
        return Ok(Vec::new());
    }
    let bar_count = bars.min(total_samples as usize);
    let mut peaks = vec![0u8; bar_count];
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut buf = [0u8; 8192];
    let mut sample_idx = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for pair in buf[..n].chunks_exact(2) {
            let s = i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs();
            let scaled = (u32::from(s) * 255 / 32768).min(255) as u8;
            let bucket = ((sample_idx * bar_count as u64) / total_samples)
                .min((bar_count - 1) as u64) as usize;
            if scaled > peaks[bucket] {
                peaks[bucket] = scaled;
            }
            sample_idx += 1;
        }
    }
    Ok(peaks)
}

/// Choose aggressive mono speech encoding parameters based on duration:
/// - < 3 min:   16 kHz @ 32 kbps (~240 KB/min)
/// - 3..15 min: 24 kHz @ 24 kbps (~180 KB/min)
/// - 15m..2h:   16 kHz @ 16 kbps (~120 KB/min; 1h = 7.2 MB, 2h = 14.4 MB)
/// - >= 2h:     16 kHz @  8 kbps (~60 KB/min; 3h = 10.8 MB, 4h = 14.4 MB)
pub fn speech_profile_for_duration(duration_secs: u64) -> (u32, u32) {
    if duration_secs >= 7200 {
        (16_000, 8)
    } else if duration_secs >= 900 {
        (16_000, 16)
    } else if duration_secs >= 180 {
        (24_000, 24)
    } else {
        (16_000, 32)
    }
}

pub fn encode_voice(samples: &[i16], rate: u32) -> Result<Vec<u8>> {
    ensure!(rate > 0 && !samples.is_empty(), "Empty recording");
    let duration_secs = samples.len() as u64 / u64::from(rate);
    let (target_rate, bitrate) = speech_profile_for_duration(duration_secs);
    encode_voice_with_profile(samples, rate, target_rate, bitrate)
}

pub fn encode_voice_with_profile(
    samples: &[i16],
    rate: u32,
    output_rate: u32,
    bitrate: u32,
) -> Result<Vec<u8>> {
    use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};
    ensure!(rate > 0 && !samples.is_empty(), "Empty recording");
    let config = Mp3EncoderConfig::new()
        .channels(1)
        .stereo_mode(StereoMode::Mono)
        .sample_rate(output_rate)
        .bitrate(bitrate);
    let mut encoder = Mp3Encoder::new(config)?;
    let mut encoded = Vec::new();
    let mut block = Vec::with_capacity(4096);
    let count = (samples.len() as u64 * u64::from(output_rate)).div_ceil(u64::from(rate));
    for i in 0..count {
        let start = (i * u64::from(rate) / u64::from(output_rate)) as usize;
        block.push(samples[start.min(samples.len() - 1)]);
        if block.len() == 4096 || i + 1 == count {
            for frame in encoder.encode_interleaved(&block)? {
                encoded.extend(frame);
            }
            block.clear();
        }
    }
    encoded.extend(encoder.finish()?);
    Ok(encoded)
}

fn encode_voice_adaptive_from_file(
    file: &mut File,
    total_samples: u64,
    src_rate: u32,
) -> Result<Vec<u8>> {
    use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};
    ensure!(total_samples > 0 && src_rate > 0, "Empty recording");
    let duration_secs = total_samples / u64::from(src_rate);
    let (output_rate, bitrate) = speech_profile_for_duration(duration_secs);
    let config = Mp3EncoderConfig::new()
        .channels(1)
        .stereo_mode(StereoMode::Mono)
        .sample_rate(output_rate)
        .bitrate(bitrate);
    let mut encoder = Mp3Encoder::new(config)?;
    let mut encoded =
        Vec::with_capacity(((duration_secs.max(1) * u64::from(bitrate) * 1000) / 8) as usize);

    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut raw_buf = [0u8; 8192];
    let mut block = Vec::with_capacity(4096);
    let step = src_rate as f64 / output_rate as f64;
    let mut frac_pos = 0.0f64;
    let mut prev = 0i16;
    let mut has_prev = false;

    loop {
        let n = reader.read(&mut raw_buf)?;
        if n == 0 {
            break;
        }
        let samples: Vec<i16> = raw_buf[..n]
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        if samples.is_empty() {
            continue;
        }
        if output_rate == src_rate {
            for s in samples {
                block.push(s);
                if block.len() == 4096 {
                    for frame in encoder.encode_interleaved(&block)? {
                        encoded.extend(frame);
                    }
                    block.clear();
                }
            }
        } else {
            if !has_prev {
                prev = samples[0];
                has_prev = true;
            }
            let limit = samples.len() as f64;
            while frac_pos < limit {
                let idx = frac_pos.floor() as isize;
                let frac = frac_pos - idx as f64;
                let s0 = if idx < 0 { prev } else { samples[idx as usize] } as f64;
                let next_idx = (idx + 1) as usize;
                let s1 = if next_idx < samples.len() {
                    samples[next_idx]
                } else {
                    samples[samples.len() - 1]
                } as f64;
                block.push((s0 + (s1 - s0) * frac).round().clamp(-32768.0, 32767.0) as i16);
                if block.len() == 4096 {
                    for frame in encoder.encode_interleaved(&block)? {
                        encoded.extend(frame);
                    }
                    block.clear();
                }
                frac_pos += step;
            }
            frac_pos -= limit;
            prev = samples[samples.len() - 1];
        }
    }
    if !block.is_empty() {
        for frame in encoder.encode_interleaved(&block)? {
            encoded.extend(frame);
        }
    }
    encoded.extend(encoder.finish()?);
    Ok(encoded)
}

/// Aggressively compress large imported audio files (> 2.5 MiB or WAV) down to compact mono speech MP3.
pub fn compress_imported_audio(
    mime: &str,
    bytes: Vec<u8>,
) -> Result<(String, Vec<u8>, Vec<u8>, Option<u32>)> {
    let should_compress = bytes.len() > 2_500_000 || mime.contains("wav");
    let Ok(pcm16) = crate::whisper::decode_audio_to_16k_mono(bytes.clone()) else {
        return Ok((mime.to_owned(), bytes, Vec::new(), None));
    };
    let duration_secs = ((pcm16.len() as f64 / RECORD_SAMPLE_RATE as f64).round() as u32).max(1);
    let peaks: Vec<u8> = if pcm16.is_empty() {
        Vec::new()
    } else {
        pcm16
            .chunks(pcm16.len().div_ceil(48))
            .map(|chunk| {
                let peak = chunk.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                (u32::from(peak) * 255 / 32768).min(255) as u8
            })
            .collect()
    };
    if should_compress
        && let Ok(compressed) = encode_voice(&pcm16, RECORD_SAMPLE_RATE)
        && compressed.len() < bytes.len()
    {
        return Ok(("audio/mpeg".into(), compressed, peaks, Some(duration_secs)));
    }
    Ok((mime.to_owned(), bytes, peaks, Some(duration_secs)))
}

#[derive(Default)]
struct Audio {
    playback: Option<Playback>,
    recorder: Option<Recorder>,
    dictation: Option<(u64, DictationAudio)>,
    status: Status,
}

struct Playback {
    sink: Sink,
    _output: OutputStream,
    position_bits: Arc<AtomicU32>,
}

fn clamp_seek(seconds: f32, duration: f32) -> f32 {
    if duration > 0. {
        seconds.clamp(0., (duration - 0.1).max(0.))
    } else {
        seconds.max(0.)
    }
}

impl Playback {
    fn seek(&self, seconds: f32) -> Result<()> {
        // Rodio's sink accepts positions on its speed-adjusted timeline.
        self.sink
            .try_seek(Duration::from_secs_f32(seconds / self.sink.speed()))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        self.position_bits
            .store(seconds.to_bits(), Ordering::Relaxed);
        Ok(())
    }
}

impl Audio {
    fn start_playback(
        &mut self,
        id: String,
        file: Attachment,
        start: PlaybackStart,
        speed: f32,
    ) -> Result<()> {
        *self = Self::default();
        let bytes: Arc<[u8]> = STANDARD.decode(file.data.as_bytes())?.into();
        let source = Decoder::try_from(Cursor::new(bytes.clone()))?;
        let duration = source.total_duration().unwrap_or_default().as_secs_f32();
        let mut output = OutputStreamBuilder::open_default_stream()?;
        output.log_on_drop(false);
        let position_bits = Arc::new(AtomicU32::new(0));
        let sink = Sink::connect_new(output.mixer());
        sink.set_speed(speed);
        // Keep progress in source seconds even when the playback rate changes.
        sink.append(
            source
                .track_position()
                .periodic_access(Duration::from_millis(15), {
                    let position_bits = position_bits.clone();
                    move |source| {
                        position_bits
                            .store(source.get_pos().as_secs_f32().to_bits(), Ordering::Relaxed);
                    }
                }),
        );
        let playback = Playback {
            sink,
            _output: output,
            position_bits,
        };
        let start = match start {
            PlaybackStart::Beginning => 0.,
            PlaybackStart::Seconds(secs) => secs,
            PlaybackStart::Fraction(ratio) => duration * ratio,
        };
        if start > 0. {
            let _ = playback.seek(clamp_seek(start, duration));
        }
        self.playback = Some(playback);
        self.status = Status {
            id,
            duration,
            ..Default::default()
        };
        if duration > 0.
            && let Ok(mut decoder) = Decoder::try_from(Cursor::new(bytes))
        {
            for i in 0..40 {
                let offset = Duration::from_secs_f32(duration * (i as f32 / 40.));
                if decoder.try_seek(offset).is_err() {
                    break;
                }
                let peak = decoder
                    .by_ref()
                    .take(1024)
                    .fold(0_f32, |p, v| p.max(v.abs()));
                self.status.peaks.push(peak);
            }
        }
        Ok(())
    }

    fn handle(&mut self, action: Action) -> Result<Event> {
        match action {
            Action::Stop => *self = Self::default(),
            Action::Record => {
                *self = Self::default();
                self.recorder = Some(Recorder::new(true)?);
                self.status.recording = true;
                self.status.live_bars = vec![0.0; LIVE_BAR_COUNT];
            }
            Action::Finish => {
                if let Some(rec) = self.recorder.take() {
                    self.status = Status::default();
                    let (file, peaks, duration_secs) = rec.finish_voice()?;
                    return Ok(Event::Clip {
                        file,
                        peaks,
                        duration_secs,
                    });
                }
            }
            Action::RecordDictation(id) => {
                *self = Self::default();
                self.recorder = Some(Recorder::new(false)?);
                self.dictation = Some((id, DictationAudio::default()));
            }
            Action::FinishDictation(id) => {
                if self
                    .dictation
                    .as_ref()
                    .is_some_and(|(active, _)| *active == id)
                    && let Some(mut rec) = self.recorder.take()
                    && let Some((_, mut dictation)) = self.dictation.take()
                {
                    drop(rec.stream.take());
                    let pcm = dictation.push(rec.take_samples(), true);
                    return Ok(Event::DictationChunk {
                        id,
                        pcm,
                        finished: true,
                    });
                }
            }
            Action::PauseRecording => {
                if let Some(rec) = &self.recorder
                    && let Some(stream) = &rec.stream
                {
                    if self.status.paused {
                        rec.paused.store(false, Ordering::Relaxed);
                        stream.play()?;
                    } else {
                        rec.paused.store(true, Ordering::Relaxed);
                        stream.pause()?;
                    }
                    self.status.paused = !self.status.paused;
                }
            }
            Action::Play {
                id,
                file,
                start,
                speed,
            } => {
                self.start_playback(id, file, start, speed)?;
            }
            Action::Toggle | Action::Seek(_) | Action::SeekSeconds(_) | Action::Speed { .. } => {
                if let Some(playback) = &self.playback {
                    let sink = &playback.sink;
                    match action {
                        Action::Toggle if sink.is_paused() => sink.play(),
                        Action::Toggle => sink.pause(),
                        Action::Seek(ratio) => {
                            playback.seek(clamp_seek(
                                self.status.duration * ratio,
                                self.status.duration,
                            ))?;
                        }
                        Action::SeekSeconds(secs) => {
                            playback.seek(clamp_seek(secs, self.status.duration))?;
                            if sink.is_paused() {
                                sink.play();
                            }
                        }
                        Action::Speed { id, speed } => {
                            if self.status.id == id {
                                sink.set_speed(speed);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        self.tick()
    }

    fn tick(&mut self) -> Result<Event> {
        if let Some(playback) = &self.playback {
            self.status.paused = playback.sink.is_paused();
            self.status.position = f32::from_bits(playback.position_bits.load(Ordering::Relaxed));
            if playback.sink.empty() {
                self.playback = None;
                self.status.id.clear();
                self.status.paused = false;
                self.status.position = 0.0;
                self.status.duration = 0.0;
            }
        }
        if let Some(rec) = self.recorder.as_mut() {
            ensure!(
                !rec.failed.load(Ordering::Relaxed),
                "Utracono dostęp do mikrofonu"
            );
            if let Some((id, dictation)) = &mut self.dictation {
                let pcm = dictation.push(rec.take_samples(), false);
                if !pcm.is_empty() {
                    return Ok(Event::DictationChunk {
                        id: *id,
                        pcm,
                        finished: false,
                    });
                }
                return Ok(Event::Status(self.status.clone()));
            }
            let raw_level = rec.drain_to_disk()?;
            let boosted = if self.status.paused {
                0.0
            } else {
                // Perceptual curve so quiet voice clearly animates bars without clipping.
                (raw_level * 2.8).sqrt().clamp(0.0, 1.0)
            };
            self.status.live_level = self.status.live_level * 0.45 + boosted * 0.55;
            if !self.status.paused {
                if self.status.live_bars.len() >= LIVE_BAR_COUNT {
                    self.status.live_bars.remove(0);
                }
                self.status.live_bars.push(self.status.live_level);
            }
            let n = rec.total_samples;
            self.status.position = n as f32 / RECORD_SAMPLE_RATE as f32;
            if n >= MAX_RECORD_SAMPLES {
                return self.handle(Action::Finish);
            }
        }
        Ok(Event::Status(self.status.clone()))
    }
}

type Events = async_channel::Receiver<(u64, Event)>;

pub fn start() -> (mpsc::Sender<(u64, Action)>, Events) {
    let (tx, commands) = mpsc::channel();
    let (events, rx) = async_channel::unbounded();
    thread::spawn(move || {
        let mut state = Audio::default();
        let mut epoch = 0;
        loop {
            let timeout =
                Duration::from_millis(if state.playback.is_some() || state.recorder.is_some() {
                    45
                } else {
                    180
                });
            let result = match commands.recv_timeout(timeout) {
                Ok((generation, action)) => {
                    epoch = generation;
                    state.handle(action)
                }
                Err(mpsc::RecvTimeoutError::Timeout)
                    if state.playback.is_some() || state.recorder.is_some() =>
                {
                    state.tick()
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            let event = result.unwrap_or_else(|e| {
                state = Audio::default();
                Event::Error(e.to_string())
            });
            if state.dictation.is_some() && matches!(event, Event::Status(_)) {
                continue;
            }
            if events.send_blocking((epoch, event)).is_err() {
                return;
            }
        }
    });
    (tx, rx)
}

#[cfg(test)]
mod recording_tests {
    use super::*;

    #[test]
    fn dictation_emits_during_capture_and_flushes_only_the_remaining_speech() {
        let mut audio = DictationAudio::default();
        assert!(audio.push(vec![0; 32000], false).is_empty());
        assert!(audio.push(vec![2000; 12800], false).is_empty());
        let first = audio.push(vec![0; 4800], false);
        assert_eq!(first.len(), 1);
        assert_eq!(
            first[0].iter().filter(|&&sample| sample == 2000).count(),
            12800
        );
        let tail = audio.push(vec![1000; 3213], true);
        assert_eq!(tail, [vec![1000; 3213]]);
    }

    #[test]
    fn mono_voice_is_compact_and_playable() -> Result<()> {
        let samples: Vec<_> = (0..48000)
            .map(|i| ((i as f32 * 0.06).sin() * 14000.0) as i16)
            .collect();
        let data = encode_voice(&samples, 48000)?;
        assert!(data.len() < 5500, "encoded size was {}", data.len());
        let decoded = Decoder::try_from(Cursor::new(data))?;
        assert_eq!(decoded.channels(), 1);
        assert!(decoded.filter(|s| s.abs() > 0.01).count() > 8000);
        Ok(())
    }

    #[test]
    fn aggressive_lecture_tiers_all_encode_and_decode_cleanly() -> Result<()> {
        let samples: Vec<i16> = (0..64_000)
            .map(|i| ((i as f32 * 0.12).sin() * 12000.0) as i16)
            .collect();
        for (duration_secs, max_bytes) in [
            (30u64, 18_000usize),
            (300, 13_500),
            (1800, 9_000),
            (9000, 5_000),
        ] {
            let (rate, bitrate) = speech_profile_for_duration(duration_secs);
            let encoded = encode_voice_with_profile(&samples, 16_000, rate, bitrate)
                .with_context(|| format!("encode {rate}Hz@{bitrate}k"))?;
            assert!(
                !encoded.is_empty() && encoded.len() <= max_bytes,
                "tier {rate}Hz@{bitrate}k produced {} bytes (limit {max_bytes})",
                encoded.len()
            );
            let decoded = Decoder::try_from(Cursor::new(encoded))
                .with_context(|| format!("decode {rate}Hz@{bitrate}k"))?;
            assert_eq!(decoded.channels(), 1);
            assert!(decoded.take(4000).any(|s| s.abs() > 0.01));
        }
        Ok(())
    }
}
