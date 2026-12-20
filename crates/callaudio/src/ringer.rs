//! Tones on the Mac's speaker, made from scratch rather than from audio
//! files: a marimba-like figure for an incoming call, and a soft double beep
//! for another call waiting during this one.

use std::f32::consts::TAU;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::sound;

/// A ring nobody answers stops by itself after this long.
const MAX_RINGING: Duration = Duration::from_secs(120);

const RING_PERIOD: f64 = 3.0;
const RING_LEVEL: f32 = 0.22;
/// When each note starts and its pitch in Hz: a rising four-note figure, twice.
const RING_NOTES: [(f64, f32); 8] = [
    (0.00, 659.25),
    (0.15, 783.99),
    (0.30, 1046.50),
    (0.45, 783.99),
    (0.75, 659.25),
    (0.90, 783.99),
    (1.05, 1046.50),
    (1.20, 783.99),
];
/// By then a note has faded below anything audible.
const NOTE_LENGTH: f64 = 1.2;

const WAITING_PERIOD: f64 = 4.0;
/// Soft enough to talk over.
const WAITING_LEVEL: f32 = 0.12;
const BEEP_LENGTH: f64 = 0.12;
const BEEP_GAP: f64 = 0.24;
const BEEP_PITCH: f32 = 440.0;
/// Fading each beep in and out keeps it from clicking.
const BEEP_FADE: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// An incoming call.
    Ring,
    /// Another call ringing during this one.
    Waiting,
}

impl Tone {
    /// The tone at `seconds` after it started; it repeats.
    fn sample(self, seconds: f64) -> f32 {
        match self {
            Self::Ring => ring(seconds % RING_PERIOD),
            Self::Waiting => waiting(seconds % WAITING_PERIOD),
        }
    }
}

/// Plays a tone until dropped.
pub struct Ringer {
    // Dropping the sender ends the thread, which owns the audio stream.
    _stop: mpsc::Sender<()>,
}

impl Ringer {
    /// Plays `tone` on `speaker` (a saved device id; `None` is the system
    /// default). `on_error` hears about a speaker that couldn't be opened.
    pub fn start(tone: Tone, speaker: Option<String>, on_error: impl FnOnce(String) + Send + 'static) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        let spawned = thread::Builder::new().name("ringer".into()).spawn(move || {
            let make_fill = move |rate: u32| {
                let mut pattern = Pattern::new(tone, rate);
                move |out: &mut [f32]| pattern.fill(out)
            };
            let opened = sound::open_output(speaker.as_deref(), make_fill, |error| {
                log::debug!("logName=ringerStreamError, error={error}");
            });
            match opened {
                Ok(_stream) => {
                    if let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(MAX_RINGING) {
                        log::debug!("logName=ringerStoppedAtLimit");
                    }
                }
                Err(message) => on_error(message),
            }
        });
        if let Err(error) = spawned {
            log::warn!("logName=ringerThreadFailed, error={error}");
        }
        Self { _stop: stop }
    }
}

/// Where a tone is, sample by sample, at the speaker's rate.
struct Pattern {
    tone: Tone,
    rate: f64,
    position: u64,
}

impl Pattern {
    fn new(tone: Tone, rate: u32) -> Self {
        Self { tone, rate: f64::from(rate.max(1)), position: 0 }
    }

    fn fill(&mut self, out: &mut [f32]) {
        for sample in out {
            *sample = self.tone.sample(self.position as f64 / self.rate);
            self.position += 1;
        }
    }
}

fn ring(t: f64) -> f32 {
    let notes: f32 = RING_NOTES
        .iter()
        .filter(|(start, _)| t >= *start && t - start < NOTE_LENGTH)
        .map(|(start, pitch)| mallet((t - start) as f32, *pitch))
        .sum();
    notes * RING_LEVEL
}

/// A struck bar: a quick attack, a fading body, and a bright overtone two
/// octaves up that fades first.
fn mallet(t: f32, pitch: f32) -> f32 {
    let attack = (t / 0.004).min(1.0);
    let body = (-t / 0.22).exp() * (TAU * pitch * t).sin();
    let overtone = 0.3 * (-t / 0.04).exp() * (TAU * 4.0 * pitch * t).sin();
    attack * (body + overtone)
}

fn waiting(t: f64) -> f32 {
    (beep(t) + beep(t - BEEP_GAP)) * WAITING_LEVEL
}

fn beep(t: f64) -> f32 {
    if !(0.0..BEEP_LENGTH).contains(&t) {
        return 0.0;
    }
    let fade = (t / BEEP_FADE).min((BEEP_LENGTH - t) / BEEP_FADE).min(1.0) as f32;
    fade * (TAU * BEEP_PITCH * t as f32).sin()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 8_000;

    /// The tone between two times, as the speaker would get it.
    fn render(tone: Tone, from: f64, to: f64) -> Vec<f32> {
        let rate = f64::from(RATE);
        ((from * rate) as u64..(to * rate) as u64)
            .map(|i| tone.sample(i as f64 / rate))
            .collect()
    }

    fn loudest(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |top, s| top.max(s.abs()))
    }

    #[test]
    fn the_ring_is_audible_then_quiet_and_never_clips() {
        assert!(loudest(&render(Tone::Ring, 0.0, 1.5)) > 0.1, "the notes sound");
        assert!(loudest(&render(Tone::Ring, 0.0, RING_PERIOD)) <= 0.6, "no clipping where notes overlap");
        assert_eq!(loudest(&render(Tone::Ring, 2.5, RING_PERIOD - 0.001)), 0.0, "a quiet gap before it repeats");
    }

    #[test]
    fn the_ring_repeats() {
        for t in [0.01, 0.2, 0.33, 1.1, 2.0] {
            let gap = (Tone::Ring.sample(t) - Tone::Ring.sample(t + RING_PERIOD * 7.0)).abs();
            assert!(gap < 1e-3, "at {t}s the repeat differs by {gap}");
        }
    }

    #[test]
    fn the_waiting_tone_is_two_soft_beeps() {
        let first = render(Tone::Waiting, 0.0, BEEP_LENGTH);
        let between = render(Tone::Waiting, BEEP_LENGTH + 0.001, BEEP_GAP - 0.001);
        let second = render(Tone::Waiting, BEEP_GAP, BEEP_GAP + BEEP_LENGTH);
        let after = render(Tone::Waiting, BEEP_GAP + BEEP_LENGTH + 0.001, WAITING_PERIOD - 0.001);
        assert!(loudest(&first) > 0.08 && loudest(&second) > 0.08);
        assert_eq!(loudest(&between), 0.0);
        assert_eq!(loudest(&after), 0.0);
        assert!(loudest(&render(Tone::Waiting, 0.0, WAITING_PERIOD)) <= WAITING_LEVEL, "quieter than the ring");
    }

    #[test]
    fn beeps_fade_in_and_out() {
        assert_eq!(beep(0.0), 0.0);
        assert!(beep(BEEP_LENGTH - 1e-6).abs() < 0.01);
    }

    #[test]
    fn filling_in_pieces_matches_filling_at_once() {
        let mut whole = Pattern::new(Tone::Ring, RATE);
        let mut all = vec![0.0; 400];
        whole.fill(&mut all);

        let mut pieces = Pattern::new(Tone::Ring, RATE);
        let mut first = vec![0.0; 150];
        let mut rest = vec![0.0; 250];
        pieces.fill(&mut first);
        pieces.fill(&mut rest);
        first.extend(rest);
        assert_eq!(all, first);
    }
}
