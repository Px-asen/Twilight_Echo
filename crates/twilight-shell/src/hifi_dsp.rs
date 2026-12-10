//! HiFi drawer: compact projection of the editable native rack. It is never used as a replacement graph.
mod view;
use serde::{Deserialize, Serialize};
use twilight_core::tae::{DspNode, DspNodeType as Kind, ReplayGainMode as Mode, dsp::RackState};
pub(crate) use view::Panel;

pub const MODES: &[(Mode, &str, &str)] = &[
    (Mode::Off, "off", "Off"),
    (Mode::Track, "track", "Track / R128"),
    (Mode::Album, "album", "Album / R128"),
    (Mode::Loudnorm, "loudnorm", "Loudnorm (EBU R128)"),
];
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Master(bool),
    Equalizer(bool),
    Crossfeed(bool),
    Strength(f64),
    Convolver(bool),
    ChooseIr,
    SetIr(String),
    Mode(Mode),
    Clip(bool),
    Preamp(f64),
    Balance(f64),
    Width(f64),
    InvertLeft(bool),
    InvertRight(bool),
    Reset,
}
impl Action {
    pub fn replaces(&self, prior: &Self) -> bool {
        matches!(
            (self, prior),
            (Self::Strength(_), Self::Strength(_))
                | (Self::Preamp(_), Self::Preamp(_))
                | (Self::Balance(_), Self::Balance(_))
                | (Self::Width(_), Self::Width(_))
        )
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Deck {
    pub loaded: bool,
    pub pending: bool,
    pub error: String,
    pub master: bool,
    pub eq: bool,
    pub eq_mode: String,
    pub eq_preamp: f64,
    pub crossfeed: bool,
    pub strength: f64,
    pub convolver: bool,
    pub ir: String,
    pub mode: Mode,
    pub clip: bool,
    pub preamp: f64,
    pub balance: f64,
    pub width: f64,
    pub left: bool,
    pub right: bool,
    pub mid: f64,
    pub side: f64,
    pub swap: bool,
    pub mono: bool,
    pub loudnorm: String,
}
fn num(n: Option<&DspNode>, k: &str, f: f64) -> f64 {
    n.and_then(|n| n.params.get(k)?.as_f64()).unwrap_or(f)
}
impl Deck {
    pub fn project(r: &RackState) -> Self {
        let p = &r.processing;
        let find = |k| r.graph.nodes.iter().find(|n| n.node_type == k);
        let (eq, cf, cv, rg, st) = (
            find(Kind::Equalizer),
            find(Kind::Crossfeed),
            find(Kind::Convolver),
            find(Kind::ReplayGain),
            find(Kind::StereoField),
        );
        let s = |k: &str| st.and_then(|n| n.params.get(k)?.as_bool()).unwrap_or(false);
        let channels = find(Kind::ChannelStrip).and_then(|n| n.params.get("channels")?.as_array());
        let inv = |i: usize| {
            channels
                .and_then(|a| a.get(i))
                .is_some_and(|v| v["polarityInverted"] == true || v["polarity"] == true)
        };
        let flag = |n: Option<&DspNode>, fallback: bool| {
            if !p.dsp_enabled {
                fallback
            } else {
                n.map_or(fallback, |n| n.enabled && !n.bypassed)
            }
        };
        Self {
            loaded: true,
            master: p.dsp_enabled,
            eq: flag(eq, p.eq_enabled),
            eq_mode: eq
                .and_then(|n| n.params.get("mode")?.as_str())
                .unwrap_or(&p.eq_mode)
                .into(),
            eq_preamp: num(eq, "preampDb", p.eq_preamp),
            crossfeed: flag(cf, p.crossfeed_enabled),
            strength: num(cf, "strength", p.crossfeed_strength),
            convolver: flag(cv, p.convolver_enabled),
            ir: cv
                .and_then(|n| n.params.get("impulseResponsePath")?.as_str())
                .unwrap_or(&p.convolver_ir_path)
                .into(),
            mode: rg
                .and_then(|n| {
                    MODES.iter().find(|(_, key, _)| {
                        n.params.get("mode").and_then(|s| s.as_str()) == Some(*key)
                    })
                })
                .map_or(p.volume_normalization, |(m, _, _)| *m),
            clip: p.clip_guard,
            preamp: num(rg, "preampDb", p.replay_gain_preamp),
            balance: num(st, "balance", 0.),
            width: num(st, "width", 1.),
            mid: num(st, "midGainDb", 0.),
            side: num(st, "sideGainDb", 0.),
            left: s("invertLeft") || inv(0),
            right: s("invertRight") || inv(1),
            swap: s("swap"),
            mono: s("mono"),
            ..Default::default()
        }
    }
    pub fn stereo_active(&self) -> bool {
        self.balance.abs() > 1e-6
            || (self.width - 1.).abs() > 1e-6
            || self.mid.abs() > 1e-6
            || self.side.abs() > 1e-6
            || self.left
            || self.right
            || self.swap
            || self.mono
    }
    pub fn preview(&mut self, a: &Action) {
        match a {
            Action::Master(x) => self.master = *x,
            Action::Equalizer(x) => self.eq = *x,
            Action::Crossfeed(x) => self.crossfeed = *x,
            Action::Strength(x) => self.strength = *x,
            Action::Convolver(x) => {
                self.convolver = *x;
                self.master = true
            }
            Action::SetIr(x) => {
                self.ir = x.clone();
                self.convolver = !x.is_empty()
            }
            Action::Mode(x) => self.mode = *x,
            Action::Clip(x) => self.clip = *x,
            Action::Preamp(x) => {
                self.preamp = *x;
                self.master = true
            }
            Action::Balance(x) => self.balance = *x,
            Action::Width(x) => self.width = *x,
            Action::InvertLeft(x) => self.left = *x,
            Action::InvertRight(x) => self.right = *x,
            Action::Reset => {
                self.left = false;
                self.right = false;
                self.balance = 0.;
                self.width = 1.;
                self.mid = 0.;
                self.side = 0.;
                self.swap = false;
                self.mono = false
            }
            Action::ChooseIr => {}
        }
    }
}
