const frame = 320; // 20 ms of mono PCM at 16 kHz.
const lead = frame * 8;
const pause = frame * 15;
const minimum = frame * 50;
const maximum = frame * 160;
const enoughSpeech = frame * 4;

/** Splits at a short pause, or at 3.2 s during continuous speech. */
export class DictationChunks {
  private samples: number[] = [];
  private scanned = 0;
  private voiced = 0;
  private quiet = 0;

  push(pcm: Int16Array, finished = false): ArrayBuffer[] {
    for (const sample of pcm) this.samples.push(sample);
    const chunks: ArrayBuffer[] = [];
    const emit = () => {
      const samples = this.samples.splice(0, this.scanned);
      if (this.voiced >= enoughSpeech) chunks.push(Float32Array.from(samples, n => n / 32768).buffer);
      this.scanned = this.voiced = this.quiet = 0;
    };
    while (this.scanned < this.samples.length) {
      const from = this.scanned;
      const to = Math.min(from + frame, this.samples.length);
      const size = to - from;
      if (!finished && size < frame) break;
      let sum = 0;
      for (let i = from; i < to; i++) sum += Math.abs(this.samples[i]);
      this.scanned = to;
      if (sum / size > 150) {
        this.voiced += size;
        this.quiet = 0;
      } else {
        this.quiet += size;
      }
      if (!this.voiced && this.scanned > lead) {
        this.samples.splice(0, this.scanned - lead);
        this.scanned = this.quiet = lead;
      }
      if (this.scanned >= maximum || (this.scanned >= minimum && this.quiet >= pause)) emit();
    }
    if (finished) emit();
    return chunks;
  }
}
