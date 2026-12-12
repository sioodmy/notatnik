//! Audio devices and codecs stay on a dedicated thread, including on Windows.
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
    io::Cursor,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

pub enum Action {
    Play(String, Attachment),
    Toggle,
    Seek(f32),
    Speed,
    Record,
    PauseRecording,
    Finish,
    Stop,
}

#[derive(Default, Clone)]
pub struct Status {
    pub id: String,
    pub paused: bool,
    pub speed: f32,
    pub position: f32,
    pub duration: f32,
    pub recording: bool,
    pub peaks: Vec<f32>,
}

pub enum Event {
    Status(Status),
    Clip(Attachment, Vec<u8>),
    Error(String),
}

type Samples = Arc<Mutex<Vec<i16>>>;
const MAX_SAMPLES: usize = (24 * 1024 * 1024 - 64) / 2;

struct Recorder {
    stream: Stream,
    samples: Samples,
    rate: u32,
    failed: Arc<std::sync::atomic::AtomicBool>,
}

impl Recorder {
    fn new() -> Result<Self> {
        let device = cpal::default_host()
            .default_input_device()
            .context("Brak mikrofonu")?;
        let config = device.default_input_config()?;
        let samples = Samples::default();
        let buffer = samples.clone();
        let channels = config.channels() as usize;
        let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let error = failed.clone();
        macro_rules! record {
            ($ty:ty) => {
                device.build_input_stream(
                    &config.config(),
                    move |input: &[$ty], _| {
                        if let Ok(mut out) = buffer.lock() {
                            let left = MAX_SAMPLES.saturating_sub(out.len());
                            out.extend(
                                input
                                    .iter()
                                    .step_by(channels)
                                    .take(left)
                                    .map(|s| cpal::Sample::to_sample::<i16>(*s)),
                            );
                        }
                    },
                    move |_| error.store(true, std::sync::atomic::Ordering::Relaxed),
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
        stream.play()?;
        Ok(Self {
            stream,
            samples,
            rate: config.sample_rate().0,
            failed,
        })
    }

    fn finish(self) -> Result<(Attachment, Vec<u8>)> {
        drop(self.stream);
        let samples = self.samples.lock().unwrap();
        ensure!(!samples.is_empty(), "Puste nagranie. Sprawdź mikrofon.");
        let data = encode_voice(&samples, self.rate)?;
        let peaks = samples
            .chunks(samples.len().div_ceil(40))
            .map(|chunk| {
                let peak = chunk.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                (u32::from(peak) * 255 / 32768) as u8
            })
            .collect();
        Ok((Attachment::from_bytes("audio/mpeg", data), peaks))
    }
}

fn encode_voice(samples: &[i16], rate: u32) -> Result<Vec<u8>> {
    use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};
    ensure!(rate > 0 && !samples.is_empty(), "Empty recording");
    let output_rate = if shine_rs::SUPPORTED_SAMPLE_RATES.contains(&rate) {
        rate
    } else {
        32000
    };
    let config = Mp3EncoderConfig::new()
        .channels(1)
        .stereo_mode(StereoMode::Mono)
        .sample_rate(output_rate)
        .bitrate(48);
    let mut encoder = Mp3Encoder::new(config)?;
    let mut encoded = Vec::new();
    let mut block = Vec::with_capacity(4096);
    let count = (samples.len() as u64 * u64::from(output_rate)).div_ceil(u64::from(rate));
    for i in 0..count {
        let start = (i * u64::from(rate) / u64::from(output_rate)) as usize;
        block.push(samples[start]);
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

#[derive(Default)]
struct Audio {
    playback: Option<(Sink, OutputStream)>,
    recorder: Option<Recorder>,
    status: Status,
}

impl Audio {
    fn handle(&mut self, action: Action) -> Result<Event> {
        match action {
            Action::Stop => *self = Self::default(),
            Action::Record => {
                *self = Self::default();
                self.recorder = Some(Recorder::new()?);
                self.status.recording = true;
            }
            Action::Finish => {
                if let Some(rec) = self.recorder.take() {
                    self.status = Status::default();
                    let (file, peaks) = rec.finish()?;
                    return Ok(Event::Clip(file, peaks));
                }
            }
            Action::PauseRecording => {
                if let Some(rec) = &self.recorder {
                    if self.status.paused {
                        rec.stream.play()?;
                    } else {
                        rec.stream.pause()?;
                    }
                    self.status.paused = !self.status.paused;
                }
            }
            Action::Play(id, file) => {
                *self = Self::default();
                let bytes: Arc<[u8]> = STANDARD.decode(file.data.as_bytes())?.into();
                let source = Decoder::try_from(Cursor::new(bytes.clone()))?;
                let duration = source.total_duration().unwrap_or_default().as_secs_f32();
                let mut output = OutputStreamBuilder::open_default_stream()?;
                output.log_on_drop(false);
                let sink = Sink::connect_new(output.mixer());
                sink.append(source);
                self.playback = Some((sink, output));
                self.status = Status {
                    id,
                    speed: 1.,
                    duration,
                    ..Default::default()
                };
                // Bound the work before we can service another pause/stop command.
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
            }
            Action::Toggle | Action::Seek(_) | Action::Speed => {
                if let Some((sink, _)) = &self.playback {
                    match action {
                        Action::Toggle if sink.is_paused() => sink.play(),
                        Action::Toggle => sink.pause(),
                        Action::Seek(ratio) => sink
                            .try_seek(Duration::from_secs_f32(self.status.duration * ratio))
                            .map_err(|e| anyhow::anyhow!("{e}"))?,
                        Action::Speed => {
                            self.status.speed = if self.status.speed >= 2. {
                                1.
                            } else {
                                self.status.speed + 0.5
                            };
                            sink.set_speed(self.status.speed);
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
        self.tick()
    }

    fn tick(&mut self) -> Result<Event> {
        if let Some((sink, _)) = &self.playback {
            self.status.paused = sink.is_paused();
            self.status.position = sink.get_pos().as_secs_f32();
            if sink.empty() {
                *self = Self::default();
            }
        }
        if let Some(rec) = &self.recorder {
            ensure!(
                !rec.failed.load(std::sync::atomic::Ordering::Relaxed),
                "Utracono dostęp do mikrofonu"
            );
            let n = rec.samples.lock().unwrap().len();
            self.status.position = n as f32 / rec.rate as f32;
            if n >= MAX_SAMPLES {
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
            let result = match commands.recv_timeout(Duration::from_millis(180)) {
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
    fn mono_voice_is_compact_and_playable() -> Result<()> {
        let samples: Vec<_> = (0..48000)
            .map(|i| ((i as f32 * 0.06).sin() * 14000.0) as i16)
            .collect();
        let data = encode_voice(&samples, 48000)?;
        assert!(data.len() < 7500);
        let decoded = Decoder::try_from(Cursor::new(data))?;
        assert_eq!(decoded.channels(), 1);
        assert!(decoded.filter(|s| s.abs() > 0.01).count() > 24000);
        Ok(())
    }
}
