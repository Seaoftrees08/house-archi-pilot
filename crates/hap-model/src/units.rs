use std::ops::{Add, Neg, Sub};

use serde::{Deserialize, Serialize};

/// 計量法基準の 1 坪あたり平方メートル数（400 / 121 m²）。
pub const SQM_PER_TSUBO: f64 = 400.0 / 121.0;

/// 長さ・座標の基本単位（ミリメートル、符号付き 64bit 整数）。
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Mm(pub i64);

impl Mm {
    pub const ZERO: Self = Self(0);

    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    pub const fn as_i64(self) -> i64 {
        self.0
    }

    pub const fn as_i128(self) -> i128 {
        self.0 as i128
    }

    pub const fn checked_add(self, rhs: Self) -> Option<Self> {
        match self.0.checked_add(rhs.0) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }

    pub const fn checked_sub(self, rhs: Self) -> Option<Self> {
        match self.0.checked_sub(rhs.0) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }

    pub const fn checked_mul(self, rhs: i64) -> Option<Self> {
        match self.0.checked_mul(rhs) {
            Some(v) => Some(Self(v)),
            None => None,
        }
    }

    pub fn to_meters(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    /// 符号なし面積（mm²）を m² に変換する。
    pub fn area_mm2_to_m2(area_mm2: i128) -> f64 {
        area_mm2 as f64 / 1_000_000.0
    }

    /// 面積（m²）を坪数に換算する。
    pub fn area_m2_to_tsubo(area_m2: f64) -> f64 {
        area_m2 / SQM_PER_TSUBO
    }
}

impl Add for Mm {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Mm {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0 - rhs.0)
    }
}

impl Neg for Mm {
    type Output = Self;

    fn neg(self) -> Self::Output {
        Self(-self.0)
    }
}

/// 平面座標（+X: 東, +Y: 北）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point2 {
    pub x: Mm,
    pub y: Mm,
}

impl Point2 {
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x: Mm(x), y: Mm(y) }
    }
}

/// 3D 空間座標（+X: 東, +Y: 北, +Z: 鉛直上）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point3 {
    pub x: Mm,
    pub y: Mm,
    pub z: Mm,
}

impl Point3 {
    pub const fn new(x: i64, y: i64, z: i64) -> Self {
        Self {
            x: Mm(x),
            y: Mm(y),
            z: Mm(z),
        }
    }
}

/// 建築モジュールのグリッド基準。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ModuleGrid {
    Shaku910 {},
    Meter1000 {},
    Custom { pitch: Mm },
}

impl ModuleGrid {
    pub const fn pitch_mm(self) -> Mm {
        match self {
            Self::Shaku910 {} => Mm(910),
            Self::Meter1000 {} => Mm(1000),
            Self::Custom { pitch } => pitch,
        }
    }
}
