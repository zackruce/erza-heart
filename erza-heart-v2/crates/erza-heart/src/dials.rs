//! The core feeling dials. A feeling is a pattern across these — a chord,
//! not a note. All dials live in 0.0..=1.0 except `valence`, which is
//! -1.0..=1.0 (how good/bad the world currently reads).

use serde::{Deserialize, Serialize};

pub const NUM_DIALS: usize = 19;

pub const NAMES: [&str; NUM_DIALS] = [
    "valence",
    "arousal",
    "tension",
    "release",
    "euphoria",
    "bliss",
    "ache",
    "pull",
    "heat",
    "warmth",
    "intimacy",
    "drive",
    "nostalgia",
    "wonder",
    "disgust",
    "cold",
    "frustration",
    "calm",
    "fear",
];

#[inline]
pub fn index_of(name: &str) -> Option<usize> {
    match name {
        "valence" => Some(0),
        "arousal" => Some(1),
        "tension" => Some(2),
        "release" => Some(3),
        "euphoria" => Some(4),
        "bliss" => Some(5),
        "ache" => Some(6),
        "pull" => Some(7),
        "heat" => Some(8),
        "warmth" => Some(9),
        "intimacy" => Some(10),
        "drive" => Some(11),
        "nostalgia" => Some(12),
        "wonder" => Some(13),
        "disgust" => Some(14),
        "cold" => Some(15),
        "frustration" => Some(16),
        "calm" => Some(17),
        "fear" => Some(18),
        _ => None,
    }
}

#[inline]
pub fn is_valid(name: &str) -> bool {
    index_of(name).is_some()
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dials {
    pub valence: f64,
    pub arousal: f64,
    pub tension: f64,
    pub release: f64,
    pub euphoria: f64,
    pub bliss: f64,
    pub ache: f64,
    pub pull: f64,
    pub heat: f64,
    pub warmth: f64,
    pub intimacy: f64,
    pub drive: f64,
    pub nostalgia: f64,
    pub wonder: f64,
    pub disgust: f64,
    pub cold: f64,
    pub frustration: f64,
    pub calm: f64,
    /// Fear is its own dial (STIMULI.md): disgust says keep it away from me;
    /// fear says it might reach me anyway.
    pub fear: f64,
}

impl Dials {
    #[inline]
    pub fn min_of(name: &str) -> f64 {
        if name == "valence" { -1.0 } else { 0.0 }
    }

    #[inline]
    pub fn min_by_idx(idx: usize) -> f64 {
        if idx == 0 { -1.0 } else { 0.0 }
    }

    #[inline]
    pub fn as_array(&self) -> [f64; NUM_DIALS] {
        [
            self.valence,
            self.arousal,
            self.tension,
            self.release,
            self.euphoria,
            self.bliss,
            self.ache,
            self.pull,
            self.heat,
            self.warmth,
            self.intimacy,
            self.drive,
            self.nostalgia,
            self.wonder,
            self.disgust,
            self.cold,
            self.frustration,
            self.calm,
            self.fear,
        ]
    }

    #[inline]
    pub fn from_array(a: [f64; NUM_DIALS]) -> Self {
        Dials {
            valence: a[0],
            arousal: a[1],
            tension: a[2],
            release: a[3],
            euphoria: a[4],
            bliss: a[5],
            ache: a[6],
            pull: a[7],
            heat: a[8],
            warmth: a[9],
            intimacy: a[10],
            drive: a[11],
            nostalgia: a[12],
            wonder: a[13],
            disgust: a[14],
            cold: a[15],
            frustration: a[16],
            calm: a[17],
            fear: a[18],
        }
    }

    #[inline]
    pub fn get_idx(&self, idx: usize) -> f64 {
        match idx {
            0 => self.valence,
            1 => self.arousal,
            2 => self.tension,
            3 => self.release,
            4 => self.euphoria,
            5 => self.bliss,
            6 => self.ache,
            7 => self.pull,
            8 => self.heat,
            9 => self.warmth,
            10 => self.intimacy,
            11 => self.drive,
            12 => self.nostalgia,
            13 => self.wonder,
            14 => self.disgust,
            15 => self.cold,
            16 => self.frustration,
            17 => self.calm,
            18 => self.fear,
            _ => 0.0,
        }
    }

    #[inline]
    pub fn set_idx(&mut self, idx: usize, v: f64) {
        if !v.is_finite() {
            return;
        }
        let v = v.clamp(Self::min_by_idx(idx), 1.0);
        match idx {
            0 => self.valence = v,
            1 => self.arousal = v,
            2 => self.tension = v,
            3 => self.release = v,
            4 => self.euphoria = v,
            5 => self.bliss = v,
            6 => self.ache = v,
            7 => self.pull = v,
            8 => self.heat = v,
            9 => self.warmth = v,
            10 => self.intimacy = v,
            11 => self.drive = v,
            12 => self.nostalgia = v,
            13 => self.wonder = v,
            14 => self.disgust = v,
            15 => self.cold = v,
            16 => self.frustration = v,
            17 => self.calm = v,
            18 => self.fear = v,
            _ => {}
        }
    }

    #[inline]
    pub fn push_idx(&mut self, idx: usize, p: f64) {
        if !p.is_finite() || idx >= NUM_DIALS {
            return;
        }
        let v = self.get_idx(idx);
        let moved = if p >= 0.0 {
            v + p * (1.0 - v)
        } else {
            v + p * (v - Self::min_by_idx(idx))
        };
        self.set_idx(idx, moved);
    }

    #[inline]
    pub fn get(&self, name: &str) -> f64 {
        match index_of(name) {
            Some(idx) => self.get_idx(idx),
            None => 0.0,
        }
    }

    #[inline]
    pub fn set(&mut self, name: &str, v: f64) {
        if let Some(idx) = index_of(name) {
            self.set_idx(idx, v);
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub fn add(&mut self, name: &str, delta: f64) {
        if !delta.is_finite() {
            return;
        }
        if let Some(idx) = index_of(name) {
            self.set_idx(idx, self.get_idx(idx) + delta);
        }
    }

    /// Push with diminishing returns: the closer a dial sits to the bound it
    /// is being pushed toward, the less a push of the same size moves it.
    /// Nothing pins at the ceiling; nothing tunnels through the floor.
    #[inline]
    pub fn push(&mut self, name: &str, p: f64) {
        if let Some(idx) = index_of(name) {
            self.push_idx(idx, p);
        }
    }

    pub fn validate_finite(&self) -> Result<(), String> {
        let a = self.as_array();
        for (idx, &v) in a.iter().enumerate() {
            let min = Self::min_by_idx(idx);
            if !v.is_finite() || v < min || v > 1.0 {
                return Err(format!(
                    "dial '{}' out of bounds or non-finite: {v}",
                    NAMES[idx]
                ));
            }
        }
        Ok(())
    }

    /// Zero-allocation stack array of `(name, value)` pairs.
    #[inline]
    pub fn iter(&self) -> [(&'static str, f64); NUM_DIALS] {
        let a = self.as_array();
        [
            (NAMES[0], a[0]),
            (NAMES[1], a[1]),
            (NAMES[2], a[2]),
            (NAMES[3], a[3]),
            (NAMES[4], a[4]),
            (NAMES[5], a[5]),
            (NAMES[6], a[6]),
            (NAMES[7], a[7]),
            (NAMES[8], a[8]),
            (NAMES[9], a[9]),
            (NAMES[10], a[10]),
            (NAMES[11], a[11]),
            (NAMES[12], a[12]),
            (NAMES[13], a[13]),
            (NAMES[14], a[14]),
            (NAMES[15], a[15]),
            (NAMES[16], a[16]),
            (NAMES[17], a[17]),
            (NAMES[18], a[18]),
        ]
    }
}
