//! Native Rust ports of Segra's `Backend/Core/Models` data contracts.
//!
//! JSON names and value formats mirror the C# models: types with explicit
//! `JsonPropertyName` attributes keep camelCase names, unannotated models keep the
//! PascalCase names System.Text.Json produces by default, and enums serialize as strings.

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::fmt;
use std::ops::Add;
use std::str::FromStr;

const TICKS_PER_SECOND: i64 = 10_000_000;
const TICKS_PER_MINUTE: i64 = TICKS_PER_SECOND * 60;
const TICKS_PER_HOUR: i64 = TICKS_PER_MINUTE * 60;
const TICKS_PER_DAY: i64 = TICKS_PER_HOUR * 24;

/// .NET `TimeSpan` as 100-nanosecond ticks, serialized as its constant ("c") string.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeSpan(i64);

impl TimeSpan {
    pub const ZERO: Self = Self(0);

    pub const fn from_ticks(ticks: i64) -> Self {
        Self(ticks)
    }

    pub const fn ticks(self) -> i64 {
        self.0
    }
}

impl Add for TimeSpan {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl fmt::Display for TimeSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let negative = self.0 < 0;
        let total = self.0.unsigned_abs();
        let days = total / TICKS_PER_DAY as u64;
        let rest = total % TICKS_PER_DAY as u64;
        let hours = rest / TICKS_PER_HOUR as u64;
        let minutes = rest % TICKS_PER_HOUR as u64 / TICKS_PER_MINUTE as u64;
        let seconds = rest % TICKS_PER_MINUTE as u64 / TICKS_PER_SECOND as u64;
        let fraction = rest % TICKS_PER_SECOND as u64;

        if negative {
            f.write_str("-")?;
        }
        if days > 0 {
            write!(f, "{days}.")?;
        }
        write!(f, "{hours:02}:{minutes:02}:{seconds:02}")?;
        if fraction > 0 {
            write!(f, ".{fraction:07}")?;
        }
        Ok(())
    }
}

fn split_clock(rest: &str) -> Option<(&str, &str, &str, &str)> {
    let parts: Vec<&str> = rest.split(':').collect();
    let &[first, minutes, seconds] = parts.as_slice() else {
        return None;
    };
    match first.split_once('.') {
        Some((days, hours)) => Some((days, hours, minutes, seconds)),
        None => Some(("0", first, minutes, seconds)),
    }
}

impl FromStr for TimeSpan {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("invalid TimeSpan '{input}'");
        let (negative, rest) = match input.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, input),
        };
        let (days, hours, minutes, seconds) = split_clock(rest).ok_or_else(invalid)?;
        let (whole_seconds, fraction) = match seconds.split_once('.') {
            Some((whole, fraction)) => (whole, fraction),
            None => (seconds, ""),
        };
        if fraction.len() > 7 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid());
        }
        let days: i64 = days.parse().map_err(|_| invalid())?;
        let hours: i64 = hours.parse().map_err(|_| invalid())?;
        let minutes: i64 = minutes.parse().map_err(|_| invalid())?;
        let whole_seconds: i64 = whole_seconds.parse().map_err(|_| invalid())?;
        if minutes > 59 || whole_seconds > 59 {
            return Err(invalid());
        }
        let fraction: i64 = if fraction.is_empty() {
            0
        } else {
            format!("{fraction:0<7}").parse().map_err(|_| invalid())?
        };
        let total = i128::from(days) * i128::from(TICKS_PER_DAY)
            + i128::from(hours) * i128::from(TICKS_PER_HOUR)
            + i128::from(minutes) * i128::from(TICKS_PER_MINUTE)
            + i128::from(whole_seconds) * i128::from(TICKS_PER_SECOND)
            + i128::from(fraction);
        let total = i64::try_from(total).map_err(|_| invalid())?;
        let ticks = if negative {
            total.checked_neg().ok_or_else(invalid)?
        } else {
            total
        };
        Ok(Self(ticks))
    }
}

impl Serialize for TimeSpan {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TimeSpan {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TimeSpanVisitor;

        impl Visitor<'_> for TimeSpanVisitor {
            type Value = TimeSpan;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a .NET TimeSpan constant string")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<TimeSpan, E> {
                TimeSpan::from_str(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(TimeSpanVisitor)
    }
}

/// `Backend/Core/Models/Codec.cs`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Codec {
    pub friendly_name: String,
    pub internal_encoder_id: String,
    pub is_hardware_encoder: bool,
}

/// `Backend/Core/Models/Webcam.cs`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Webcam {
    pub name: String,
    pub device_id: String,
}

/// `Backend/Core/Models/OBSVersion.cs`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ObsVersion {
    pub version: String,
    pub is_beta: bool,
    pub supports_from: Option<String>,
    pub supports_to: Option<String>,
    pub url: String,
}

/// `Backend/Core/Models/Display.cs`
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub device_name: String,
    pub device_id: String,
    pub is_primary: bool,
    #[serde(default)]
    pub is_hdr: bool,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
}

/// `Backend/Core/Models/WindowState.cs`
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

/// `Backend/Core/Models/HotkeyBrokerStatus.cs`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyBrokerStatus {
    pub installed: bool,
    pub up_to_date: bool,
    pub connected: bool,
    pub action_required: bool,
}

/// `Backend/Core/Models/HotkeySettings.cs`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hotkey {
    pub action: HotkeyAction,
    pub enabled: bool,
    pub keys: Vec<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyAction {
    CreateBookmark,
    SaveReplayBuffer,
    ToggleRecording,
    TogglePreview,
}

/// `Backend/Core/Models/Bookmark.cs`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Bookmark {
    pub id: i32,
    #[serde(rename = "Type")]
    pub kind: BookmarkType,
    pub subtype: Option<BookmarkSubtype>,
    pub time: TimeSpan,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BookmarkType {
    #[default]
    Manual,
    Kill,
    Goal,
    Assist,
    Death,
}

impl BookmarkType {
    /// `BookmarkTypeExtensions.IncludeInHighlight` from the C# model.
    pub fn include_in_highlight(self) -> bool {
        matches!(self, Self::Kill | Self::Goal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BookmarkSubtype {
    Headshot,
}

/// `Backend/Core/Models/GameMatch.cs`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GameMatch {
    pub start_time: TimeSpan,
    pub end_time: TimeSpan,
    pub result: Option<MatchResult>,
    pub score: Option<i32>,
    pub opponent_score: Option<i32>,
    pub map: Option<String>,
    pub mode: Option<String>,
    pub character: Option<String>,
    pub kills: Option<i32>,
    pub deaths: Option<i32>,
    pub assists: Option<i32>,
}

impl GameMatch {
    /// `GameMatch.Shifted`: move both timestamps by `offset`, leaving the rest intact.
    pub fn shifted(&self, offset: TimeSpan) -> Self {
        Self {
            start_time: self.start_time + offset,
            end_time: self.end_time + offset,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MatchResult {
    Win,
    Loss,
    Draw,
}

/// `Backend/Core/Models/Segment.cs`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Segment {
    pub id: i64,
    #[serde(rename = "Type")]
    pub kind: String,
    pub content_id: Option<String>,
    pub start_time: f64,
    pub end_time: f64,
    pub file_name: String,
    pub file_path: Option<String>,
    pub game: String,
    pub title: String,
    pub igdb_id: Option<i32>,
    pub muted_audio_tracks: Option<Vec<i32>>,
    pub audio_track_volumes: Option<HashMap<i32, f64>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn time_span_uses_the_dotnet_constant_format() {
        assert_eq!(TimeSpan::ZERO.to_string(), "00:00:00");
        assert_eq!(
            TimeSpan::from_ticks(15_000_000).to_string(),
            "00:00:01.5000000"
        );
        assert_eq!(
            TimeSpan::from_ticks(937_845_000_000).to_string(),
            "1.02:03:04.5000000"
        );
        assert_eq!(
            TimeSpan::from_ticks(-15_000_000).to_string(),
            "-00:00:01.5000000"
        );
    }

    #[test]
    fn time_span_round_trips_through_serde() {
        for ticks in [0, 1, 10_000_000, 15_000_000, 937_845_000_000, -15_000_000] {
            let span = TimeSpan::from_ticks(ticks);
            let encoded = serde_json::to_string(&span).expect("encode TimeSpan");
            let decoded: TimeSpan = serde_json::from_str(&encoded).expect("decode TimeSpan");
            assert_eq!(decoded, span, "round trip for {ticks} ticks");
        }
    }

    #[test]
    fn time_span_parses_short_fractions_and_days() {
        let parsed: TimeSpan = "1.02:03:04.5".parse().expect("parse TimeSpan");
        assert_eq!(parsed, TimeSpan::from_ticks(937_845_000_000));
        let negative: TimeSpan = "-00:00:01.5000000".parse().expect("parse negative");
        assert_eq!(negative, TimeSpan::from_ticks(-15_000_000));
        assert!("not a time span".parse::<TimeSpan>().is_err());
        assert!("00:60:00".parse::<TimeSpan>().is_err());
    }

    #[test]
    fn codec_uses_camel_case_json_names() {
        let codec = Codec {
            friendly_name: "H.264 (NVENC)".to_owned(),
            internal_encoder_id: "jim_nvenc".to_owned(),
            is_hardware_encoder: true,
        };
        let expected = json!({
            "friendlyName": "H.264 (NVENC)",
            "internalEncoderId": "jim_nvenc",
            "isHardwareEncoder": true,
        });
        let value = serde_json::to_value(&codec).expect("serialize Codec");
        assert_eq!(value, expected);
        let decoded: Codec = serde_json::from_value(value).expect("deserialize Codec");
        assert_eq!(decoded, codec);
    }

    #[test]
    fn bookmark_matches_the_csharp_json_contract() {
        let value = json!({
            "Id": 42,
            "Type": "Kill",
            "Subtype": "Headshot",
            "Time": "00:00:05.2500000",
        });
        let bookmark: Bookmark = serde_json::from_value(value).expect("deserialize Bookmark");
        assert_eq!(bookmark.id, 42);
        assert_eq!(bookmark.kind, BookmarkType::Kill);
        assert_eq!(bookmark.subtype, Some(BookmarkSubtype::Headshot));
        assert_eq!(bookmark.time, TimeSpan::from_ticks(52_500_000));
        let encoded = serde_json::to_value(&bookmark).expect("serialize Bookmark");
        assert_eq!(encoded["Type"], json!("Kill"));
        assert_eq!(encoded["Time"], json!("00:00:05.2500000"));
    }

    #[test]
    fn display_defaults_optional_fields_for_older_settings() {
        let value = json!({
            "deviceName": "\\\\.\\DISPLAY1",
            "deviceId": "display-1",
            "isPrimary": true,
        });
        let display: Display = serde_json::from_value(value).expect("deserialize Display");
        assert_eq!(display.device_name, "\\\\.\\DISPLAY1");
        assert!(display.is_primary);
        assert!(!display.is_hdr);
        assert_eq!((display.width, display.height), (0, 0));
    }

    #[test]
    fn segment_round_trips_with_audio_track_volumes() {
        let value = json!({
            "Id": 7,
            "Type": "clip",
            "ContentId": null,
            "StartTime": 12.5,
            "EndTime": 42.0,
            "FileName": "clip.mp4",
            "FilePath": "C:/Recordings/clip.mp4",
            "Game": "Counter-Strike 2",
            "Title": "Clutch",
            "IgdbId": 1234,
            "MutedAudioTracks": [1],
            "AudioTrackVolumes": { "0": 1.0, "2": 0.35 },
        });
        let segment: Segment = serde_json::from_value(value.clone()).expect("decode Segment");
        let volumes = segment.audio_track_volumes.clone().expect("audio volumes");
        assert_eq!(volumes.get(&2), Some(&0.35));
        let encoded = serde_json::to_value(&segment).expect("serialize Segment");
        assert_eq!(encoded, value);
    }

    #[test]
    fn game_match_shifted_moves_both_timestamps() {
        let game_match = GameMatch {
            start_time: TimeSpan::from_ticks(10_000_000),
            end_time: TimeSpan::from_ticks(20_000_000),
            result: Some(MatchResult::Win),
            score: Some(13),
            opponent_score: Some(9),
            map: Some("Mirage".to_owned()),
            mode: Some("Competitive".to_owned()),
            character: None,
            kills: Some(24),
            deaths: Some(12),
            assists: Some(5),
        };
        let shifted = game_match.shifted(TimeSpan::from_ticks(5_000_000));
        assert_eq!(shifted.start_time, TimeSpan::from_ticks(15_000_000));
        assert_eq!(shifted.end_time, TimeSpan::from_ticks(25_000_000));
        assert_eq!(shifted.score, Some(13));
        assert_eq!(game_match.start_time, TimeSpan::from_ticks(10_000_000));
    }

    #[test]
    fn hotkey_uses_camel_case_and_string_actions() {
        let hotkey = Hotkey {
            action: HotkeyAction::SaveReplayBuffer,
            enabled: true,
            keys: vec![112, 113],
        };
        let expected = json!({
            "action": "SaveReplayBuffer",
            "enabled": true,
            "keys": [112, 113],
        });
        let value = serde_json::to_value(&hotkey).expect("serialize Hotkey");
        assert_eq!(value, expected);
    }

    #[test]
    fn only_kill_and_goal_bookmarks_are_auto_highlighted() {
        assert!(BookmarkType::Kill.include_in_highlight());
        assert!(BookmarkType::Goal.include_in_highlight());
        assert!(!BookmarkType::Manual.include_in_highlight());
        assert!(!BookmarkType::Assist.include_in_highlight());
        assert!(!BookmarkType::Death.include_in_highlight());
    }

    #[test]
    fn broker_status_and_window_state_use_camel_case_json() {
        let status = HotkeyBrokerStatus {
            installed: true,
            up_to_date: false,
            connected: true,
            action_required: false,
        };
        let value = serde_json::to_value(&status).expect("serialize broker status");
        assert_eq!(value["upToDate"], json!(false));
        assert_eq!(value["actionRequired"], json!(false));
        let partial = json!({ "x": 10, "maximized": true });
        let window: WindowState = serde_json::from_value(partial).expect("decode WindowState");
        assert_eq!(window.x, 10);
        assert!(window.maximized);
        assert_eq!(window.width, 0);
    }
}
