//! Background transcription for voice notes.

mod parakeet;

use anyhow::{Result, anyhow, ensure};
use rodio::{Decoder, Source};
use std::{
    collections::{HashSet, VecDeque},
    fs::File,
    io::{Cursor, Write},
    path::Path,
    sync::{Arc, Condvar, Mutex},
    thread,
};

#[derive(Clone, Debug, PartialEq)]
pub enum SpeechState {
    Idle,
    Downloading { progress: u8, detail: String },
    Transcribing { label: String, progress: Option<u8> },
    Error(String),
}

#[derive(Clone, Debug)]
pub enum SpeechEvent {
    State(SpeechState),
    NoteProgress {
        note_id: String,
        media_id: String,
        progress: u8,
        partial_transcript: String,
    },
    NoteTranscript {
        note_id: String,
        media_id: String,
        transcript: String,
        duration_secs: u32,
    },
    NoteError {
        note_id: String,
        media_id: String,
        error: String,
    },
}

pub struct SpeechRequest {
    pub note_id: String,
    pub media_id: String,
    pub audio_bytes: Vec<u8>,
    pub urgent: bool,
}

pub use parakeet::model_installed;

/// Convert any rodio-supported audio container (MP3, WAV, M4A, AAC, Ogg, WebM) to 16 kHz mono PCM16
/// using streaming online resampling (avoids allocating a giant intermediate f32 buffer on long lectures).
pub fn decode_audio_to_16k_mono(bytes: Vec<u8>) -> Result<Vec<i16>> {
    let decoder = Decoder::try_from(Cursor::new(bytes))
        .map_err(|e| anyhow!("Nie udało się zdekodować dźwięku: {e}"))?;
    let channels = decoder.channels().max(1) as usize;
    let src_rate = decoder.sample_rate().max(8000);
    let dst_rate = 16_000u32;

    let mut out = Vec::new();
    let mut acc = 0.0f32;
    let mut ch = 0usize;

    if src_rate == dst_rate {
        for sample in decoder {
            acc += sample;
            ch += 1;
            if ch == channels {
                let v = (acc / channels as f32).clamp(-1.0, 1.0);
                out.push((v * 32767.0) as i16);
                acc = 0.0;
                ch = 0;
            }
        }
        ensure!(!out.is_empty(), "Nagranie nie zawiera dźwięku.");
        return Ok(out);
    }

    let step = src_rate as f64 / dst_rate as f64;
    let mut next_pos = 0.0f64;
    let mut frame_idx = 0u64;
    let mut prev = 0.0f32;
    let mut has_prev = false;

    for sample in decoder {
        acc += sample;
        ch += 1;
        if ch < channels {
            continue;
        }
        let cur = acc / channels as f32;
        acc = 0.0;
        ch = 0;

        if !has_prev {
            prev = cur;
            has_prev = true;
            if next_pos == 0.0 {
                out.push((cur.clamp(-1.0, 1.0) * 32767.0) as i16);
                next_pos += step;
            }
            frame_idx = 1;
            continue;
        }
        let cur_pos = frame_idx as f64;
        while next_pos <= cur_pos {
            let frac = (next_pos - (cur_pos - 1.0)) as f32;
            let v = (prev + (cur - prev) * frac).clamp(-1.0, 1.0);
            out.push((v * 32767.0) as i16);
            next_pos += step;
        }
        prev = cur;
        frame_idx += 1;
    }
    ensure!(!out.is_empty(), "Nagranie nie zawiera dźwięku.");
    Ok(out)
}

#[cfg_attr(not(test), allow(dead_code))]
fn resample_to_16k_i16(mono: &[f32], src_rate: u32) -> Vec<i16> {
    if mono.is_empty() {
        return Vec::new();
    }
    let dst_rate = 16000u32;
    if src_rate == dst_rate {
        return mono
            .iter()
            .map(|&v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((mono.len() as f64) / ratio).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = (pos as usize).min(mono.len() - 1);
        let next = (idx + 1).min(mono.len() - 1);
        let frac = (pos - idx as f64) as f32;
        let sample = mono[idx] + (mono[next] - mono[idx]) * frac;
        out.push((sample.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

/// Split long 16 kHz PCM into ~60-second chunks, cutting at the quietest 250ms RMS valley
/// within ±6 seconds of each boundary to avoid cutting through speech.
pub fn split_speech_chunks(pcm: &[i16]) -> Vec<(usize, usize)> {
    const RATE: usize = 16_000;
    const SHORT_LIMIT: usize = 45 * RATE;
    const TARGET_CHUNK: usize = 60 * RATE;
    const SEARCH_RADIUS: usize = 6 * RATE;
    const WIN: usize = RATE / 4; // 250ms RMS window

    if pcm.is_empty() {
        return Vec::new();
    }
    if pcm.len() <= SHORT_LIMIT {
        return vec![(0, pcm.len())];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < pcm.len() {
        let remaining = pcm.len() - start;
        if remaining <= TARGET_CHUNK + SEARCH_RADIUS {
            chunks.push((start, pcm.len()));
            break;
        }
        let target = start + TARGET_CHUNK;
        let lo = target.saturating_sub(SEARCH_RADIUS).max(start + 15 * RATE);
        let hi = (target + SEARCH_RADIUS).min(pcm.len().saturating_sub(WIN));
        let mut best_pos = target;
        let mut best_energy = f64::INFINITY;
        let mut probe = lo;
        while probe + WIN <= hi {
            let energy: f64 = pcm[probe..probe + WIN]
                .iter()
                .map(|&s| {
                    let v = f64::from(s);
                    v * v
                })
                .sum();
            if energy < best_energy {
                best_energy = energy;
                best_pos = probe + WIN / 2;
            }
            probe += WIN / 2;
        }
        chunks.push((start, best_pos));
        start = best_pos;
    }
    chunks
}

fn write_wav_16k_mono(path: &Path, samples: &[i16]) -> Result<()> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&1u16.to_le_bytes())?; // Mono
    f.write_all(&16000u32.to_le_bytes())?; // 16 kHz
    f.write_all(&(16000u32 * 2).to_le_bytes())?; // Byte rate
    f.write_all(&2u16.to_le_bytes())?; // Block align
    f.write_all(&16u16.to_le_bytes())?; // Bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    f.write_all(&bytes)?;
    f.flush()?;
    Ok(())
}

#[derive(Default)]
struct QueueState {
    urgent: VecDeque<SpeechRequest>,
    lazy: VecDeque<SpeechRequest>,
    queued_notes: HashSet<(String, String)>,
}

#[derive(Clone)]
pub struct SpeechHandle {
    state: Arc<(Mutex<QueueState>, Condvar)>,
}

impl SpeechHandle {
    pub fn enqueue(&self, req: SpeechRequest) {
        let (lock, cv) = &*self.state;
        let mut q = lock.lock().unwrap();
        let key = (req.note_id.clone(), req.media_id.clone());
        let is_new = q.queued_notes.insert(key);
        if req.urgent {
            let lazy = q
                .lazy
                .iter()
                .position(|job| job.note_id == req.note_id && job.media_id == req.media_id);
            if let Some(idx) = lazy {
                q.lazy.remove(idx);
            }
            if is_new || lazy.is_some() {
                q.urgent.push_back(req);
            }
        } else if is_new {
            q.lazy.push_back(req);
        }
        cv.notify_one();
    }
}

fn transcribe_long_pcm16(
    pcm: &[i16],
    urgent: bool,
    emit: &impl Fn(SpeechState),
    mut on_chunk_progress: impl FnMut(u8, &str),
) -> Result<String> {
    let chunks = split_speech_chunks(pcm);
    let total = chunks.len();
    let use_hours = pcm.len() / 16_000 >= 3600;
    let mut backend = parakeet::Parakeet::new(urgent);
    let mut lines = Vec::with_capacity(total);
    for (idx, (start, end)) in chunks.into_iter().enumerate() {
        let text = backend.transcribe(&pcm[start..end], idx, total, emit)?;
        if total == 1 {
            return Ok(text);
        }
        if !text.is_empty() {
            let tag = crate::transcript::format_timestamp_tag((start / 16_000) as u32, use_hours);
            lines.push(format!("{tag} {text}"));
        }
        let progress = (((idx + 1) * 100) / total).min(99) as u8;
        on_chunk_progress(progress, &lines.join("\n"));
    }
    Ok(lines.join("\n"))
}

pub fn start() -> (SpeechHandle, async_channel::Receiver<SpeechEvent>) {
    let state = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
    let (tx, rx) = async_channel::unbounded();
    let worker_state = state.clone();
    thread::Builder::new()
        .name("notatnik-speech".into())
        .spawn(move || {
            let emit = |state| {
                let _ = tx.send_blocking(SpeechEvent::State(state));
            };
            let (lock, cv) = &*worker_state;
            loop {
                let SpeechRequest {
                    note_id,
                    media_id,
                    audio_bytes,
                    urgent,
                } = {
                    let mut q = lock.lock().unwrap();
                    loop {
                        if let Some(job) = q.urgent.pop_front().or_else(|| q.lazy.pop_front()) {
                            break job;
                        }
                        q = cv.wait(q).unwrap();
                    }
                };

                let result = decode_audio_to_16k_mono(audio_bytes).and_then(|pcm| {
                    let duration_secs = ((pcm.len() as f64 / 16_000.0).round() as u32).max(1);
                    transcribe_long_pcm16(&pcm, urgent, &emit, |progress, partial| {
                        let _ = tx.send_blocking(SpeechEvent::NoteProgress {
                            note_id: note_id.clone(),
                            media_id: media_id.clone(),
                            progress,
                            partial_transcript: partial.to_owned(),
                        });
                    })
                    .map(|transcript| (transcript, duration_secs))
                });
                lock.lock()
                    .unwrap()
                    .queued_notes
                    .remove(&(note_id.clone(), media_id.clone()));
                let event = match result {
                    Ok((transcript, duration_secs)) => {
                        emit(SpeechState::Idle);
                        SpeechEvent::NoteTranscript {
                            note_id,
                            media_id,
                            transcript,
                            duration_secs,
                        }
                    }
                    Err(err) => {
                        let error = format!("{err:#}");
                        emit(if urgent {
                            SpeechState::Error(error.clone())
                        } else {
                            SpeechState::Idle
                        });
                        SpeechEvent::NoteError {
                            note_id,
                            media_id,
                            error,
                        }
                    }
                };
                let _ = tx.send_blocking(event);
            }
        })
        .expect("spawn speech worker");
    (SpeechHandle { state }, rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_to_16k_cleanly() {
        let input: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.6).collect();
        let out = resample_to_16k_i16(&input, 48000);
        assert_eq!(out.len(), 1600);
    }

    #[test]
    fn splits_long_audio_at_silence_valleys() {
        // 130 seconds of loud tone with a deliberate 1-second silence at 58s.
        let mut pcm = vec![9000i16; 130 * 16_000];
        for s in &mut pcm[58 * 16_000..59 * 16_000] {
            *s = 0;
        }
        let chunks = split_speech_chunks(&pcm);
        assert!(chunks.len() >= 2);
        // First boundary should land inside the quiet 58..59s window.
        let boundary = chunks[0].1;
        assert!(
            (58 * 16_000..=59 * 16_000).contains(&boundary),
            "expected cut in silence window, got sample {boundary} ({:.2}s)",
            boundary as f64 / 16_000.0
        );
    }
}
