//! Source format and device format are different. Only the currently bound
//! decoder may supplement the selected recording's cached metadata.
#[derive(Default, Clone, PartialEq)]
pub struct Technical {
    pub format: String,
    pub rate: u32,
    pub depth: u32,
    pub channels: u32,
    pub bitrate: u64,
    pub bytes: u64,
    pub source: String,
    pub metadata_bpm: Option<f64>,
}
impl Technical {
    pub fn kbps(&self) -> Option<u64> {
        match self.bitrate {
            0 => None,
            b if b >= 10000 => Some((b as f64 / 1000.).round() as u64),
            b => Some(b),
        }
    }
    pub fn quality(&self) -> String {
        let mut s = vec![];
        if !self.format.is_empty() {
            s.push(self.format.to_uppercase())
        }
        if self.depth > 0 {
            s.push(format!("{}-bit", self.depth))
        }
        if self.rate > 0 {
            s.push(format!("{:.1}kHz", self.rate as f64 / 1000.))
        }
        if let Some(b) = self.kbps() {
            s.push(format!("{b}kbps"))
        }
        if s.is_empty() {
            "--".into()
        } else {
            s.join(" / ")
        }
    }
    pub fn fields(&self) -> [(&'static str, String); 6] {
        let absent = "--";
        [
            (
                "SAMPLE RATE",
                if self.rate > 0 {
                    format!("{:.1} kHz", self.rate as f64 / 1000.)
                } else {
                    absent.into()
                },
            ),
            (
                "BIT DEPTH",
                if self.depth > 0 {
                    format!("{}-bit", self.depth)
                } else {
                    absent.into()
                },
            ),
            (
                "CHANNELS",
                match self.channels {
                    0 => absent.into(),
                    1 => "Mono".into(),
                    2 => "Stereo".into(),
                    n => format!("{n} channels"),
                },
            ),
            (
                "BITRATE",
                self.kbps()
                    .map_or_else(|| absent.into(), |v| format!("{v} kbps")),
            ),
            (
                "FILE SIZE",
                if self.bytes > 0 {
                    format!("{:.1} MB", self.bytes as f64 / 1048576.)
                } else {
                    absent.into()
                },
            ),
            (
                "FORMAT",
                if self.format.is_empty() {
                    absent.into()
                } else {
                    self.format.to_uppercase()
                },
            ),
        ]
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_values_support_both_bitrate_units_without_inventing_a_device() {
        let mut m = Technical {
            rate: 96000,
            format: "WAVE".into(),
            depth: 24,
            bitrate: 2304000,
            bytes: 11520104,
            ..Default::default()
        };
        assert_eq!(m.quality(), "WAVE / 24-bit / 96.0kHz / 2304kbps");
        assert_eq!(m.fields()[2].1, "--");
        assert_eq!(m.fields()[4].1, "11.0 MB");
        m.bitrate = 2304;
        assert_eq!(m.kbps(), Some(2304))
    }
}
