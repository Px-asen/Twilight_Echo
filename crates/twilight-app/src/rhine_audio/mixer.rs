//! The source oscillator/noise program is rendered offline at 48 kHz. This mixer
//! preserves its pan, 4 ms scheduling, 10-voice limit, intervals and effects gain.
use super::{RATE, unit};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, OnceLock},
    time::Instant,
};
use twilight_pages::rhine::RhineSoundCue;

fn samples(cue: &RhineSoundCue) -> (usize, Arc<[f32]>, f32) {
    static SOUNDS: OnceLock<Vec<Arc<[f32]>>> = OnceLock::new();
    let sounds = SOUNDS.get_or_init(|| {
        [
            include_bytes!("assets/tick.f32").as_slice(),
            include_bytes!("assets/column.f32").as_slice(),
            include_bytes!("assets/open.f32").as_slice(),
            include_bytes!("assets/back.f32").as_slice(),
            include_bytes!("assets/ui-tick.f32").as_slice(),
            include_bytes!("assets/page-open.f32").as_slice(),
        ]
        .iter()
        .map(|bytes| {
            bytes
                .chunks_exact(4)
                .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
                .collect::<Vec<_>>()
                .into()
        })
        .collect()
    });
    let index = match cue {
        RhineSoundCue::Tick => 0,
        RhineSoundCue::Column => 1,
        RhineSoundCue::Open => 2,
        RhineSoundCue::Back => 3,
        RhineSoundCue::UiTick => 4,
        RhineSoundCue::PageOpen => 5,
    };
    (
        index,
        sounds[index].clone(),
        if index < 2 { 0.055 } else { 0.12 },
    )
}
struct Voice {
    data: Arc<[f32]>,
    position: f64,
    left: f32,
    right: f32,
    stop: Option<usize>,
}
pub(super) struct Mixer {
    voices: VecDeque<Voice>,
    last: HashMap<usize, Instant>,
    enabled: bool,
    volume: f32,
    target: f32,
    changed_at: Option<Instant>,
    compressor: f32,
}
impl Default for Mixer {
    fn default() -> Self {
        Self {
            voices: VecDeque::new(),
            last: HashMap::new(),
            enabled: false,
            volume: 0.,
            target: 0.,
            changed_at: None,
            compressor: 1.,
        }
    }
}
impl Mixer {
    pub fn configure(&mut self, enabled: bool, volume: f32) {
        let now = Instant::now();
        self.volume = self.level(now);
        self.enabled = enabled;
        self.target = if enabled { unit(volume) } else { 0. };
        if self.changed_at.is_none() {
            self.volume = self.target;
        }
        self.changed_at = Some(now);
        if !enabled {
            self.stop();
        }
    }
    pub fn stop(&mut self) {
        for voice in &mut self.voices {
            voice.stop = Some(864);
        }
        self.last.clear();
    }
    pub fn clear(&mut self) {
        self.voices.clear();
        self.last.clear();
    }
    pub fn active(&self) -> bool {
        !self.voices.is_empty()
    }
    pub fn voices(&self) -> usize {
        self.voices.iter().filter(|v| v.stop.is_none()).count()
    }
    pub fn play(&mut self, cue: RhineSoundCue, pan: f32, gain: f32, now: Instant) {
        if !self.enabled {
            return;
        }
        let (index, data, interval) = samples(&cue);
        if self
            .last
            .get(&index)
            .is_some_and(|t| now.saturating_duration_since(*t).as_secs_f32() < interval)
        {
            return;
        }
        self.last.insert(index, now);
        if self.voices() >= 10 {
            if let Some(voice) = self.voices.iter_mut().find(|v| v.stop.is_none()) {
                voice.stop = Some(864);
            }
        }
        let pan = if pan.is_finite() {
            pan.clamp(-0.65, 0.65)
        } else {
            0.
        };
        let angle = (pan + 1.) * std::f32::consts::FRAC_PI_4;
        self.voices.push_back(Voice {
            data,
            position: -(RATE as f64 * 0.004),
            left: angle.cos() * unit(gain),
            right: angle.sin() * unit(gain),
            stop: None,
        });
    }
    pub fn render(&mut self, output: &mut [f32], rate: usize) {
        let step = RATE as f64 / rate as f64;
        let now = Instant::now();
        for (frame_index, frame) in output.chunks_exact_mut(2).enumerate() {
            let mut left = 0.;
            let mut right = 0.;
            for voice in &mut self.voices {
                if voice.position >= 0. {
                    let i = voice.position as usize;
                    if let Some(&a) = voice.data.get(i) {
                        let b = voice.data.get(i + 1).copied().unwrap_or(0.);
                        let sample = a + (b - a) * voice.position.fract() as f32;
                        let fade = voice.stop.map_or(1., |v| v as f32 / 864.);
                        left += sample * voice.left * fade;
                        right += sample * voice.right * fade;
                    }
                }
                voice.position += step;
                if let Some(remaining) = &mut voice.stop {
                    *remaining = remaining.saturating_sub(step.ceil() as usize);
                }
            }
            self.voices
                .retain(|v| v.position < (v.data.len() + 1) as f64 && v.stop != Some(0));
            let volume = self
                .level(now + std::time::Duration::from_secs_f64(frame_index as f64 / rate as f64));
            left *= volume * 0.8;
            right *= volume * 0.8;
            // Original effects master compressor: -8 dB, knee 8 dB, ratio 6,
            // attack 3 ms / release 180 ms. Ambience bypasses this effects bus.
            let db = 20. * left.abs().max(right.abs()).max(1e-12).log10();
            let reduction = if db < -12. {
                0.
            } else if db > -4. {
                (-8. + (db + 8.) / 6.) - db
            } else {
                (1. / 6. - 1.) * (db + 12.).powi(2) / 16.
            };
            let wanted = 10f32.powf(reduction / 20.);
            let seconds = if wanted < self.compressor {
                0.003
            } else {
                0.18
            };
            let coefficient = (-1. / (seconds * rate as f32)).exp();
            self.compressor = wanted + (self.compressor - wanted) * coefficient;
            frame[0] += left * self.compressor;
            frame[1] += right * self.compressor;
        }
    }
    fn level(&self, now: Instant) -> f32 {
        let t = self
            .changed_at
            .map_or(1., |at| {
                now.saturating_duration_since(at).as_secs_f32() / 0.05
            })
            .clamp(0., 1.);
        self.volume + (self.target - self.volume) * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_pcm_gain_pan_schedule_and_resampling() {
        for cue in [
            RhineSoundCue::Tick,
            RhineSoundCue::Column,
            RhineSoundCue::Open,
            RhineSoundCue::Back,
            RhineSoundCue::UiTick,
            RhineSoundCue::PageOpen,
        ] {
            let (_, source, _) = samples(&cue);
            let mut mixer = Mixer::default();
            mixer.configure(true, 0.22);
            mixer.play(cue, 0.65, 1., Instant::now());
            let mut out = vec![0.; (source.len() + 200) * 2];
            mixer.render(&mut out, RATE);
            assert!(out[..192 * 2].iter().all(|v| *v == 0.));
            let angle = 1.65 * std::f32::consts::FRAC_PI_4;
            for (index, &sample) in source.iter().enumerate() {
                assert!((out[(index + 192) * 2] - sample * angle.cos() * 0.22 * 0.8).abs() < 1e-6);
                assert!(
                    (out[(index + 192) * 2 + 1] - sample * angle.sin() * 0.22 * 0.8).abs() < 1e-6
                );
            }
            assert!(!mixer.active());
        }
        let mut mixer = Mixer::default();
        mixer.configure(true, 0.22);
        mixer.play(RhineSoundCue::Open, 0., 1., Instant::now());
        let mut out = vec![0.; 44_100 * 2];
        mixer.render(&mut out, 44_100);
        assert!(!mixer.active());
        assert!(out.iter().any(|v| v.abs() > 0.001));
        assert!(out.iter().all(|v| v.is_finite()));
    }
    #[test]
    fn original_intervals_polyphony_and_disable() {
        let now = Instant::now();
        let mut mixer = Mixer::default();
        mixer.configure(true, 1.);
        mixer.play(RhineSoundCue::Tick, 0., 1., now);
        mixer.play(
            RhineSoundCue::Tick,
            0.,
            1.,
            now + std::time::Duration::from_millis(54),
        );
        assert_eq!(mixer.voices(), 1);
        mixer.play(
            RhineSoundCue::Tick,
            0.,
            1.,
            now + std::time::Duration::from_millis(56),
        );
        assert_eq!(mixer.voices(), 2);
        mixer.play(RhineSoundCue::Open, 0., 1., now);
        mixer.play(
            RhineSoundCue::Open,
            0.,
            1.,
            now + std::time::Duration::from_millis(119),
        );
        assert_eq!(mixer.voices(), 3);
        for i in 1..16 {
            mixer.play(
                RhineSoundCue::Open,
                0.,
                1.,
                now + std::time::Duration::from_millis(i * 121),
            );
        }
        assert_eq!(mixer.voices(), 10);
        mixer.configure(false, 1.);
        mixer.play(RhineSoundCue::Back, 0., 1., now);
        let mut out = vec![0.; RATE * 2 / 10];
        mixer.render(&mut out, RATE);
        assert!(!mixer.active());
    }
}
