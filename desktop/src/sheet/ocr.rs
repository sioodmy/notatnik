//! Headless GLM-OCR worker bridge + handwriting scale-preserving estimator.

use super::math_render::{MathEvalResult, python_executable, sheet_script_path};
use super::model::{RectF, SheetElement, element_bounds};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc as std_mpsc;

#[allow(dead_code)]
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrBackendState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub progress: u8,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub model_ready: bool,
    #[serde(default)]
    pub has_binary: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrItem {
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub formula: String,
    #[serde(default)]
    pub source_latex: String,
    #[serde(default)]
    pub computed: Option<MathEvalResult>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrResultPacket {
    pub job_id: String,
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub decision: String,
    #[serde(default)]
    pub items: Vec<OcrItem>,
    #[serde(default)]
    pub raw_text: String,
    #[serde(default)]
    pub error: String,
}

#[derive(Clone, Debug)]
pub enum OcrWorkerEvent {
    State(OcrBackendState),
    Result(OcrResultPacket),
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RawPacket {
    State { state: OcrBackendState },
    Result { result: OcrResultPacket },
}

pub struct OcrClient {
    cmd_tx: Option<std_mpsc::Sender<String>>,
    child: Option<Child>,
    pub rx: Option<async_channel::Receiver<OcrWorkerEvent>>,
}

impl Default for OcrClient {
    fn default() -> Self {
        Self::new()
    }
}

impl OcrClient {
    pub fn new() -> Self {
        Self {
            cmd_tx: None,
            child: None,
            rx: None,
        }
    }

    pub fn ensure_started(&mut self) -> Result<(), String> {
        if self.cmd_tx.is_some() {
            return Ok(());
        }
        let script = sheet_script_path("ocr_worker.py").map_err(|e| e.to_string())?;
        let mut cmd = Command::new(python_executable());
        cmd.arg(&script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Nie udało się uruchomić silnika OCR: {e}"))?;
        let mut stdin = child.stdin.take().ok_or("Brak potoku stdin OCR")?;
        let stdout = child.stdout.take().ok_or("Brak potoku stdout OCR")?;

        let (cmd_tx, cmd_rx) = std_mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("notatnik-ocr-writer".into())
            .spawn(move || {
                for line in cmd_rx {
                    if stdin.write_all(line.as_bytes()).is_err()
                        || stdin.write_all(b"\n").is_err()
                        || stdin.flush().is_err()
                    {
                        break;
                    }
                }
            })
            .ok();

        let (ev_tx, ev_rx) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("notatnik-ocr-reader".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    if let Ok(pkt) = serde_json::from_str::<RawPacket>(&line) {
                        let ev = match pkt {
                            RawPacket::State { state } => OcrWorkerEvent::State(state),
                            RawPacket::Result { result } => OcrWorkerEvent::Result(result),
                        };
                        if ev_tx.send_blocking(ev).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok();

        self.cmd_tx = Some(cmd_tx);
        self.child = Some(child);
        self.rx = Some(ev_rx);
        self.send(json!({"type": "query"}));
        Ok(())
    }

    fn send(&self, val: serde_json::Value) {
        if let Some(tx) = &self.cmd_tx
            && let Ok(line) = serde_json::to_string(&val)
        {
            let _ = tx.send(line);
        }
    }

    pub fn enable(&mut self) -> Result<(), String> {
        self.ensure_started()?;
        self.send(json!({"type": "enable"}));
        Ok(())
    }

    pub fn recognize(
        &mut self,
        job_id: &str,
        image_b64: &str,
        existing_formulas: &[String],
    ) -> Result<(), String> {
        self.ensure_started()?;
        self.send(json!({
            "type": "recognize",
            "jobId": job_id,
            "imageBase64": image_b64,
            "mode": "auto",
            "existingFormulas": existing_formulas,
        }));
        Ok(())
    }

    pub fn cancel(&self, job_id: &str) {
        self.send(json!({"type": "cancel", "jobId": job_id}));
    }

    pub fn shutdown(&mut self) {
        self.send(json!({"type": "shutdown"}));
        self.cmd_tx = None;
        if let Some(mut child) = self.child.take() {
            std::thread::spawn(move || {
                for _ in 0..15 {
                    if child.try_wait().ok().flatten().is_some() {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(80));
                }
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }
}

impl Drop for OcrClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Continuously estimate handwritten font size (in scene px) so OCR preserves the author's
/// visual hierarchy — small margin notes (~14-17px), regular lines (~20-26px), headings (~36-52px),
/// and large titles (~60-90px) render proportionally without coarse jumps.
pub fn estimate_handwritten_font_size(
    strokes: &[&SheetElement],
    cluster_bounds: RectF,
    line_count: usize,
) -> f32 {
    let mut char_heights: Vec<f32> = strokes
        .iter()
        .map(|s| element_bounds(s))
        .filter(|b| b.height() >= 6.0 && b.width() <= b.height() * 3.5)
        .map(|b| b.height())
        .collect();
    if char_heights.is_empty() {
        char_heights = strokes.iter().map(|s| element_bounds(s).height()).collect();
    }
    char_heights.sort_by(|a, b| a.total_cmp(b));
    let p75_h = if char_heights.is_empty() {
        24.0
    } else {
        let idx = ((char_heights.len() as f32 * 0.75) as usize).min(char_heights.len() - 1);
        char_heights[idx]
    };

    let raw = if line_count <= 1 {
        let bh = cluster_bounds.height().max(8.0);
        (bh * 0.78).max(p75_h * 0.92).min(bh * 1.02)
    } else {
        let avg_line_h = cluster_bounds.height().max(12.0) / line_count as f32;
        (avg_line_h * 0.74).clamp(p75_h * 0.72, p75_h * 1.65)
    };
    raw.clamp(13.0, 96.0).round()
}

pub fn dominant_stroke_color(strokes: &[&SheetElement]) -> String {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for s in strokes {
        let weight = s.points.len().max(1);
        *counts.entry(s.stroke_color.clone()).or_insert(0) += weight;
    }
    counts
        .into_iter()
        .max_by_key(|(_, w)| *w)
        .map_or_else(|| "#262423".into(), |(c, _)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke_box(x: f32, y: f32, w: f32, h: f32) -> SheetElement {
        let mut el = SheetElement::base("freedraw", x, y);
        el.points = vec![[0.0, 0.0], [w, h]];
        el
    }

    #[test]
    fn preserves_small_medium_heading_and_multiline_sizes() {
        let small = [
            stroke_box(10.0, 10.0, 10.0, 16.0),
            stroke_box(24.0, 11.0, 9.0, 15.0),
        ];
        let small_refs: Vec<&SheetElement> = small.iter().collect();
        let small_sz = estimate_handwritten_font_size(
            &small_refs,
            RectF::from_xywh(10.0, 10.0, 120.0, 18.0),
            1,
        );
        assert!((14.0..=18.0).contains(&small_sz), "small_sz={small_sz}");

        let med = [
            stroke_box(10.0, 10.0, 15.0, 26.0),
            stroke_box(30.0, 10.0, 14.0, 28.0),
        ];
        let med_refs: Vec<&SheetElement> = med.iter().collect();
        let med_sz =
            estimate_handwritten_font_size(&med_refs, RectF::from_xywh(10.0, 10.0, 200.0, 30.0), 1);
        assert!((22.0..=28.0).contains(&med_sz), "med_sz={med_sz}");

        let heading = [
            stroke_box(10.0, 10.0, 28.0, 56.0),
            stroke_box(42.0, 12.0, 26.0, 54.0),
        ];
        let head_refs: Vec<&SheetElement> = heading.iter().collect();
        let head_sz = estimate_handwritten_font_size(
            &head_refs,
            RectF::from_xywh(10.0, 10.0, 360.0, 62.0),
            1,
        );
        assert!(head_sz >= 46.0 && head_sz <= 60.0, "head_sz={head_sz}");

        let multi = [
            stroke_box(10.0, 10.0, 14.0, 24.0),
            stroke_box(10.0, 44.0, 14.0, 25.0),
            stroke_box(10.0, 78.0, 14.0, 23.0),
        ];
        let multi_refs: Vec<&SheetElement> = multi.iter().collect();
        let multi_sz = estimate_handwritten_font_size(
            &multi_refs,
            RectF::from_xywh(10.0, 10.0, 220.0, 96.0),
            3,
        );
        assert!((20.0..=30.0).contains(&multi_sz), "multi_sz={multi_sz}");
    }
}
