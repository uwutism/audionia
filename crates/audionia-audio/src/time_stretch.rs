use std::f32::consts::PI;

use crate::{MAX_PLAYBACK_SPEED, MIN_PLAYBACK_SPEED};

const UNITY_SPEED_EPSILON: f32 = 1e-4;
const WINDOW_DURATION_SEC: f32 = 0.040;
const MIN_WINDOW_FRAMES: usize = 256;
const MAX_WINDOW_FRAMES: usize = 4096;

/// Pure-Rust WSOLA (Waveform Similarity Overlap-Add) pitch-preserving time-stretcher.
///
/// Supports speeds in `[MIN_PLAYBACK_SPEED, MAX_PLAYBACK_SPEED]` (`0.5x..=3.0x`) on
/// interleaved `f32` PCM buffers with any channel count >= 1. At `1.0x` it operates as
/// a zero-latency unity pass-through.
pub struct WsolaTimeStretcher {
    sample_rate_hz: u32,
    channels: usize,
    speed: f32,
    window_frames: usize,
    hop_syn_frames: usize,
    search_radius_frames: usize,
    hann: Vec<f32>,
    /// Unconsumed interleaved input frames.
    input_buf: Vec<f32>,
    /// Nominal floating-point frame index into `input_buf` for the next analysis window.
    nominal_pos: f64,
    /// Natural continuation frame index into `input_buf` (previous chosen start + hop_syn).
    natural_pos: Option<usize>,
    /// Overlap-add tail of length `hop_syn_frames * channels` from the previous frame.
    prev_tail: Vec<f32>,
    /// True once at least one synthesis frame has been emitted since creation/reset.
    started: bool,
}

impl WsolaTimeStretcher {
    pub fn new(sample_rate_hz: u32, channels: u16, speed: f32) -> Self {
        let ch = channels.max(1) as usize;
        let sr = sample_rate_hz.max(8_000);
        let raw_win = ((sr as f32 * WINDOW_DURATION_SEC).round() as usize)
            .clamp(MIN_WINDOW_FRAMES, MAX_WINDOW_FRAMES);
        // Ensure even window size so `hop_syn_frames = window_frames / 2` gives exact COLA = 1.0.
        let window_frames = raw_win & !1;
        let hop_syn_frames = window_frames / 2;
        let search_radius_frames = (window_frames / 3).max(32);

        let hann = (0..window_frames)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / window_frames as f32).cos()))
            .collect();

        Self {
            sample_rate_hz: sr,
            channels: ch,
            speed: sanitize_speed(speed),
            window_frames,
            hop_syn_frames,
            search_radius_frames,
            hann,
            input_buf: Vec::new(),
            nominal_pos: 0.0,
            natural_pos: None,
            prev_tail: vec![0.0; hop_syn_frames * ch],
            started: false,
        }
    }

    pub fn sample_rate_hz(&self) -> u32 {
        self.sample_rate_hz
    }

    pub fn channels(&self) -> u16 {
        self.channels as u16
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn is_unity(&self) -> bool {
        (self.speed - 1.0).abs() <= UNITY_SPEED_EPSILON
    }

    pub fn set_speed(&mut self, speed: f32) {
        let next = sanitize_speed(speed);
        let was_unity = self.is_unity();
        self.speed = next;
        // Clear stale overlap state when switching into or out of unity pass-through.
        if was_unity != self.is_unity() {
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        self.input_buf.clear();
        self.nominal_pos = 0.0;
        self.natural_pos = None;
        self.prev_tail.fill(0.0);
        self.started = false;
    }

    /// Processes a chunk of interleaved `f32` PCM samples and returns time-stretched
    /// interleaved `f32` PCM samples with pitch preserved.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() || self.channels == 0 {
            return Vec::new();
        }

        if self.is_unity() {
            return input.iter().copied().map(sanitize_sample).collect();
        }

        let ch = self.channels;
        let usable = (input.len() / ch) * ch;
        self.input_buf
            .extend(input[..usable].iter().copied().map(sanitize_sample));

        let mut output = Vec::new();
        self.drain_available(&mut output);
        output
    }

    /// Flushes any remaining buffered audio at end-of-stream and resets internal state.
    pub fn flush(&mut self) -> Vec<f32> {
        if self.is_unity() {
            self.reset();
            return Vec::new();
        }

        let mut output = Vec::new();
        let ch = self.channels;

        if self.started {
            output.extend(self.prev_tail.iter().copied().map(sanitize_sample));
        } else if !self.input_buf.is_empty() {
            // Input was shorter than a single analysis window; emit as-is.
            let frames = self.input_buf.len() / ch;
            output.extend(
                self.input_buf[..frames * ch]
                    .iter()
                    .copied()
                    .map(sanitize_sample),
            );
        }

        self.reset();
        output
    }

    fn drain_available(&mut self, output: &mut Vec<f32>) {
        let ch = self.channels;
        let win = self.window_frames;
        let hop_syn = self.hop_syn_frames;
        let radius = self.search_radius_frames;
        let hop_ana = hop_syn as f64 * self.speed as f64;

        loop {
            let total_frames = self.input_buf.len() / ch;
            let nom = self.nominal_pos.round().max(0.0) as usize;
            let required_end = nom.saturating_add(radius).saturating_add(win);

            if total_frames < required_end {
                break;
            }

            let chosen = if !self.started {
                // First frame: start right at the nominal position with no prior tail.
                nom.min(total_frames.saturating_sub(win))
            } else if let Some(nat) = self.natural_pos {
                if nat.saturating_add(hop_syn) <= total_frames {
                    self.find_best_match(nom, nat, total_frames)
                } else {
                    nom.min(total_frames.saturating_sub(win))
                }
            } else {
                nom.min(total_frames.saturating_sub(win))
            };

            // Emit `hop_syn` frames using overlap-add with `prev_tail`.
            if !self.started {
                // First half of the first frame is emitted directly (no fade-in loss).
                for i in 0..hop_syn {
                    let src = (chosen + i) * ch;
                    for c in 0..ch {
                        output.push(sanitize_sample(self.input_buf[src + c]));
                    }
                }
                self.started = true;
            } else {
                for i in 0..hop_syn {
                    let w_in = self.hann[i];
                    let w_out = self.hann[i + hop_syn];
                    let src = (chosen + i) * ch;
                    let tail = i * ch;
                    for c in 0..ch {
                        let mixed =
                            self.prev_tail[tail + c] * w_out + self.input_buf[src + c] * w_in;
                        output.push(sanitize_sample(mixed));
                    }
                }
            }

            // Save the second half of the chosen frame unwindowed; it will be multiplied by
            // `hann[hop_syn..win]` when overlapping with the next frame.
            for i in 0..hop_syn {
                let src = (chosen + hop_syn + i) * ch;
                let dst = i * ch;
                self.prev_tail[dst..dst + ch].copy_from_slice(&self.input_buf[src..src + ch]);
            }

            self.natural_pos = Some(chosen + hop_syn);
            self.nominal_pos += hop_ana;

            self.prune_consumed();
        }
    }

    fn find_best_match(&self, nom: usize, nat: usize, total_frames: usize) -> usize {
        let ch = self.channels;
        let win = self.window_frames;
        let compare_len = self.hop_syn_frames;
        let radius = self.search_radius_frames;

        let max_start = total_frames.saturating_sub(win);
        let search_start = nom.saturating_sub(radius);
        let search_end = nom.saturating_add(radius).min(max_start);

        if search_start >= search_end || nat.saturating_add(compare_len) > total_frames {
            return nom.min(max_start);
        }

        // Precompute reference energy on mono-summed natural continuation.
        let mut ref_energy = 0.0f32;
        for i in 0..compare_len {
            let s = self.mono_sample(nat + i);
            ref_energy += s * s;
        }
        if ref_energy <= 1e-12 {
            return nom.min(max_start);
        }

        let mut best_pos = nom.min(max_start);
        let mut best_score = f32::NEG_INFINITY;

        // Evaluate normalized cross-correlation across the search window.
        // Step by 1 frame for accurate phase alignment.
        for cand in search_start..=search_end {
            let mut dot = 0.0f32;
            let mut cand_energy = 0.0f32;
            for i in 0..compare_len {
                let r = self.mono_sample(nat + i);
                let c = self.mono_sample(cand + i);
                dot += r * c;
                cand_energy += c * c;
            }
            let denom = (ref_energy * cand_energy).sqrt();
            let score = if denom > 1e-12 {
                dot / denom
            } else {
                // Prefer candidates closer to nominal when region is silent.
                -0.001 * (cand.abs_diff(nom) as f32)
            };
            if score > best_score {
                best_score = score;
                best_pos = cand;
            }
        }

        let _ = ch;
        best_pos
    }

    #[inline]
    fn mono_sample(&self, frame_idx: usize) -> f32 {
        let ch = self.channels;
        let base = frame_idx * ch;
        if ch == 1 {
            return self.input_buf[base];
        }
        let mut sum = 0.0f32;
        for c in 0..ch {
            sum += self.input_buf[base + c];
        }
        sum / ch as f32
    }

    fn prune_consumed(&mut self) {
        let ch = self.channels;
        let nom_floor = self.nominal_pos.floor().max(0.0) as usize;
        let safe_nom = nom_floor.saturating_sub(self.search_radius_frames);
        let safe_nat = self.natural_pos.unwrap_or(safe_nom);
        let keep_from = safe_nom.min(safe_nat);

        // Only compact when we have accumulated enough dead frames to amortize the drain.
        if keep_from < self.window_frames * 2 {
            return;
        }

        let drop_samples = keep_from * ch;
        self.input_buf.drain(..drop_samples);
        self.nominal_pos = (self.nominal_pos - keep_from as f64).max(0.0);
        if let Some(nat) = self.natural_pos.as_mut() {
            *nat = nat.saturating_sub(keep_from);
        }
    }
}

#[inline]
fn sanitize_speed(speed: f32) -> f32 {
    if !speed.is_finite() {
        1.0
    } else {
        speed.clamp(MIN_PLAYBACK_SPEED, MAX_PLAYBACK_SPEED)
    }
}

#[inline]
fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generate_sine(sample_rate: u32, channels: u16, freq_hz: f32, duration_sec: f32) -> Vec<f32> {
        let frames = (sample_rate as f32 * duration_sec).round() as usize;
        let mut out = Vec::with_capacity(frames * channels as usize);
        for i in 0..frames {
            let t = i as f32 / sample_rate as f32;
            let s = (2.0 * PI * freq_hz * t).sin() * 0.5;
            for _ in 0..channels {
                out.push(s);
            }
        }
        out
    }

    fn run_stretch(input: &[f32], sample_rate: u32, channels: u16, speed: f32) -> Vec<f32> {
        let mut stretcher = WsolaTimeStretcher::new(sample_rate, channels, speed);
        let mut out = stretcher.process(input);
        out.extend(stretcher.flush());
        out
    }

    #[test]
    fn unity_speed_is_passthrough() {
        let sr = 44_100;
        let input = generate_sine(sr, 2, 440.0, 0.5);
        let output = run_stretch(&input, sr, 2, 1.0);
        assert_eq!(output.len(), input.len());
        for (a, b) in input.iter().zip(output.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn output_frame_scaling_ratios_match_expected_speeds() {
        let sr = 44_100;
        let channels = 2u16;
        let input = generate_sine(sr, channels, 440.0, 2.0);
        let input_frames = input.len() / channels as usize;

        for speed in [0.5f32, 1.0, 1.5, 2.0] {
            let output = run_stretch(&input, sr, channels, speed);
            let output_frames = output.len() / channels as usize;
            let actual_ratio = output_frames as f64 / input_frames as f64;
            let expected_ratio = 1.0 / speed as f64;

            assert!(
                output
                    .iter()
                    .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)),
                "output must be finite and bounded at speed {speed}"
            );
            assert!(
                (actual_ratio - expected_ratio).abs() < 0.08,
                "speed {speed}: expected ratio ~{expected_ratio:.3}, got {actual_ratio:.3} ({output_frames} / {input_frames})"
            );
        }
    }

    #[test]
    fn handles_extreme_speeds_and_non_finite_samples() {
        let sr = 48_000;
        let mut input = generate_sine(sr, 1, 220.0, 1.0);
        input[100] = f32::NAN;
        input[200] = f32::INFINITY;
        input[300] = f32::NEG_INFINITY;

        let out_slow = run_stretch(&input, sr, 1, 0.1); // clamps to 0.5
        let out_fast = run_stretch(&input, sr, 1, 5.0); // clamps to 3.0

        assert!(!out_slow.is_empty());
        assert!(!out_fast.is_empty());
        assert!(out_slow
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
        assert!(out_fast
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
    }
}
