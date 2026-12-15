use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub struct AppVersionInfo;

impl AppVersionInfo {
    pub const VERSION: &'static str = "26.1214.2101";
    pub const DISPLAY_TITLE: &'static str = "RadioApp Studio — v26.1214.2101 (Rust)";
    pub const PRODUCT_NAME: &'static str = "RadioApp Studio";
    pub const MANUFACTURER: &'static str = "Glz Technical Services | Glz Tech";
    pub const DEFAULT_GITHUB_REPOSITORY: &'static str = "yadielglz/radioappwin";
    pub const CURRENT_ANALYSIS_VERSION: i32 = 1;
    pub const HEADLESS_CLOUD_CLOCK_DEVICE_NUMBER: i32 = -2;
}

/// Macro for C#-compatible integer enums that deserialize from either integer OR variant name
/// and serialize to their exact integer discriminant (matching System.Text.Json).
macro_rules! csharp_enum {
    ($name:ident { $($variant:ident = $val:expr),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(i32)]
        pub enum $name {
            $($variant = $val),+
        }

        impl $name {
            pub fn as_i32(self) -> i32 {
                self as i32
            }

            pub fn from_i32(v: i32) -> Option<Self> {
                match v {
                    $($val => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub fn from_str_insensitive(s: &str) -> Option<Self> {
                let lower = s.trim().to_ascii_lowercase();
                $(
                    if lower == stringify!($variant).to_ascii_lowercase() {
                        return Some(Self::$variant);
                    }
                )+
                None
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_i32(self.as_i32())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct VisitorImpl;
                impl<'de> serde::de::Visitor<'de> for VisitorImpl {
                    type Value = $name;

                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        write!(f, "integer or string variant for {}", stringify!($name))
                    }

                    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                        $name::from_i32(v as i32)
                            .ok_or_else(|| E::custom(format!("invalid {} value {}", stringify!($name), v)))
                    }

                    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                        $name::from_i32(v as i32)
                            .ok_or_else(|| E::custom(format!("invalid {} value {}", stringify!($name), v)))
                    }

                    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                        if let Ok(n) = v.trim().parse::<i32>() {
                            if let Some(e) = $name::from_i32(n) {
                                return Ok(e);
                            }
                        }
                        $name::from_str_insensitive(v)
                            .ok_or_else(|| E::custom(format!("invalid {} string '{}'", stringify!($name), v)))
                    }
                }
                deserializer.deserialize_any(VisitorImpl)
            }
        }
    };
}

csharp_enum!(DeckId { A = 0, B = 1 });
impl Default for DeckId {
    fn default() -> Self {
        Self::A
    }
}

csharp_enum!(DeckPlaybackState {
    Stopped = 0,
    Playing = 1,
    Paused = 2
});
impl Default for DeckPlaybackState {
    fn default() -> Self {
        Self::Stopped
    }
}

csharp_enum!(StreamServerType {
    Icecast = 0,
    Shoutcast = 1
});
impl Default for StreamServerType {
    fn default() -> Self {
        Self::Icecast
    }
}

csharp_enum!(ScheduleEventType {
    Sweep = 0,
    StationId = 1,
    Commercial = 2,
    Playlist = 3,
    VoiceTrack = 4,
    Playset = 5
});
impl Default for ScheduleEventType {
    fn default() -> Self {
        Self::Sweep
    }
}

csharp_enum!(ScheduleRepeatMode {
    None = 0,
    Interval = 1,
    Daily = 2,
    Weekly = 3
});
impl Default for ScheduleRepeatMode {
    fn default() -> Self {
        Self::None
    }
}

csharp_enum!(TransitionMode {
    AutoMix = 0,
    SmartSegue = 1,
    TrueGapless = 2,
    ClassicCrossfade = 3,
    RadioGapless = 4
});
impl Default for TransitionMode {
    fn default() -> Self {
        Self::RadioGapless
    }
}
impl TransitionMode {
    pub const ALL: [TransitionMode; 5] = [
        TransitionMode::RadioGapless,
        TransitionMode::SmartSegue,
        TransitionMode::AutoMix,
        TransitionMode::TrueGapless,
        TransitionMode::ClassicCrossfade,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            TransitionMode::RadioGapless => "Radio Gapless (FM Station Feel)",
            TransitionMode::SmartSegue => "Smart Segue (Tight Broadcast)",
            TransitionMode::AutoMix => "AutoMix (BPM Beat-Sync + Bass-Swap)",
            TransitionMode::TrueGapless => "True Gapless (0ms Sample-Accurate)",
            TransitionMode::ClassicCrossfade => "Classic Fixed Crossfade",
        }
    }
}

csharp_enum!(CrossfadeCurve {
    BassSwapEq = 0,
    EqualPower = 1,
    SCurve = 2,
    Linear = 3
});
impl Default for CrossfadeCurve {
    fn default() -> Self {
        Self::EqualPower
    }
}
impl CrossfadeCurve {
    pub const ALL: [CrossfadeCurve; 4] = [
        CrossfadeCurve::EqualPower,
        CrossfadeCurve::BassSwapEq,
        CrossfadeCurve::SCurve,
        CrossfadeCurve::Linear,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            CrossfadeCurve::BassSwapEq => "Bass-Swap EQ (LR24)",
            CrossfadeCurve::EqualPower => "Equal Power (Cosine)",
            CrossfadeCurve::SCurve => "Smooth S-Curve",
            CrossfadeCurve::Linear => "Linear",
        }
    }
}

csharp_enum!(TrackEdgeProfile {
    Unknown = 0,
    Cold = 1,
    Ramp = 2,
    Fade = 3,
    Rhythmic = 4
});
impl Default for TrackEdgeProfile {
    fn default() -> Self {
        Self::Unknown
    }
}

csharp_enum!(PlaysetKind {
    Manual = 0,
    SmartRule = 1
});
impl Default for PlaysetKind {
    fn default() -> Self {
        Self::Manual
    }
}

csharp_enum!(SweeperPlaybackMode {
    QueueBetweenTracks = 0,
    OverlayOverIntro = 1,
    SmartAuto = 2
});
impl Default for SweeperPlaybackMode {
    fn default() -> Self {
        Self::QueueBetweenTracks
    }
}
impl SweeperPlaybackMode {
    pub const ALL: [SweeperPlaybackMode; 3] = [
        SweeperPlaybackMode::QueueBetweenTracks,
        SweeperPlaybackMode::OverlayOverIntro,
        SweeperPlaybackMode::SmartAuto,
    ];
    pub fn display_name(self) -> &'static str {
        match self {
            SweeperPlaybackMode::QueueBetweenTracks => "Queue Between Tracks (FM Standard)",
            SweeperPlaybackMode::OverlayOverIntro => "Overlay Over Next Song Intro",
            SweeperPlaybackMode::SmartAuto => "Smart Auto (Overlay if Intro Fits)",
        }
    }
}

csharp_enum!(StationIdEnforcementMode {
    QueueInWindow = 0,
    HardInterruptAtDeadline = 1,
    OverlayAtTarget = 2
});
impl Default for StationIdEnforcementMode {
    fn default() -> Self {
        Self::HardInterruptAtDeadline
    }
}
impl StationIdEnforcementMode {
    pub const ALL: [StationIdEnforcementMode; 3] = [
        StationIdEnforcementMode::HardInterruptAtDeadline,
        StationIdEnforcementMode::QueueInWindow,
        StationIdEnforcementMode::OverlayAtTarget,
    ];
    pub fn display_name(self) -> &'static str {
        match self {
            StationIdEnforcementMode::QueueInWindow => "Queue in Window (Wait for Song End)",
            StationIdEnforcementMode::HardInterruptAtDeadline => "Hard Interrupt at Window Deadline",
            StationIdEnforcementMode::OverlayAtTarget => "Overlay Directly at Target Minute",
        }
    }
}

csharp_enum!(RotationSourceKind {
    AllMusic = 0,
    Tag = 1,
    Category = 2,
    Playset = 3
});
impl Default for RotationSourceKind {
    fn default() -> Self {
        Self::AllMusic
    }
}
impl RotationSourceKind {
    pub const ALL: [RotationSourceKind; 4] = [
        RotationSourceKind::AllMusic,
        RotationSourceKind::Tag,
        RotationSourceKind::Category,
        RotationSourceKind::Playset,
    ];
    pub fn display_name(self) -> &'static str {
        match self {
            RotationSourceKind::AllMusic => "All Music",
            RotationSourceKind::Tag => "Tag",
            RotationSourceKind::Category => "Category",
            RotationSourceKind::Playset => "Playset",
        }
    }
}

/// Bitflag day-of-week mask matching C# `[Flags] RotationDayMask` integer values exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RotationDayMask(pub u8);

impl RotationDayMask {
    pub const NONE: Self = Self(0);
    pub const SUNDAY: Self = Self(1 << 0);
    pub const MONDAY: Self = Self(1 << 1);
    pub const TUESDAY: Self = Self(1 << 2);
    pub const WEDNESDAY: Self = Self(1 << 3);
    pub const THURSDAY: Self = Self(1 << 4);
    pub const FRIDAY: Self = Self(1 << 5);
    pub const SATURDAY: Self = Self(1 << 6);
    pub const WEEKDAYS: Self = Self(
        Self::MONDAY.0 | Self::TUESDAY.0 | Self::WEDNESDAY.0 | Self::THURSDAY.0 | Self::FRIDAY.0,
    );
    pub const WEEKENDS: Self = Self(Self::SATURDAY.0 | Self::SUNDAY.0);
    pub const ALL: Self = Self(Self::WEEKDAYS.0 | Self::WEEKENDS.0);

    pub fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    pub fn set(&mut self, flag: Self, on: bool) {
        if on {
            self.0 |= flag.0;
        } else {
            self.0 &= !flag.0;
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn from_weekday(wd: chrono::Weekday) -> Self {
        match wd {
            chrono::Weekday::Sun => Self::SUNDAY,
            chrono::Weekday::Mon => Self::MONDAY,
            chrono::Weekday::Tue => Self::TUESDAY,
            chrono::Weekday::Wed => Self::WEDNESDAY,
            chrono::Weekday::Thu => Self::THURSDAY,
            chrono::Weekday::Fri => Self::FRIDAY,
            chrono::Weekday::Sat => Self::SATURDAY,
        }
    }
}

impl Default for RotationDayMask {
    fn default() -> Self {
        Self::ALL
    }
}
