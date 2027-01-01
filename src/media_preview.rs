//! What a link contains, shown before downloading it.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Resolutions the app offers, highest first.
const HEIGHTS: &[u64] = &[2160, 1440, 1080, 720, 480, 360];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QualityOption {
    /// Value for the resolution setting.
    pub resolution: String,
    /// Estimated size including audio. `None` when the site does not say.
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaPreview {
    pub title: String,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    pub live: bool,
    pub qualities: Vec<QualityOption>,
    pub audio_bytes: Option<u64>,
    /// JPEG picture, encoded as base64.
    pub thumbnail: Option<String>,
}

impl MediaPreview {
    /// Reads `yt-dlp --dump-single-json` output. For a playlist, describes its first item.
    pub fn from_json(root: &Value, thumbnail_jpeg: Option<&[u8]>) -> Result<Self, String> {
        let info = match root.get("entries").and_then(Value::as_array) {
            Some(entries) => entries
                .iter()
                .find(|e| !e.is_null())
                .ok_or("No video was found at this link.")?,
            None => root,
        };
        let text = |name: &str| {
            info.get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let duration = info.get("duration").and_then(Value::as_f64);
        let formats: Vec<Format> = info
            .get("formats")
            .and_then(Value::as_array)
            .map(|list| list.iter().map(|f| Format::read(f, duration)).collect())
            .unwrap_or_default();

        let audio_bytes = formats
            .iter()
            .filter(|f| f.audio && f.height.is_none())
            .max_by(|a, b| a.bitrate.total_cmp(&b.bitrate))
            .and_then(|f| f.bytes);

        let mut qualities = Vec::new();
        for (i, &height) in HEIGHTS.iter().enumerate() {
            // A 2160p entry covers everything from there up, and the rest up to the next one.
            let above = if i == 0 { u64::MAX } else { HEIGHTS[i - 1] };
            let best = formats
                .iter()
                .filter(|f| f.height.is_some_and(|h| h >= height && h < above))
                // Prefer a format with a known size, then the one with the best quality.
                .max_by(|a, b| {
                    (a.bytes.is_some(), a.bitrate).partial_cmp(&(b.bytes.is_some(), b.bitrate)).unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some(format) = best {
                let audio = if format.audio { 0 } else { audio_bytes.unwrap_or(0) };
                qualities.push(QualityOption {
                    resolution: height.to_string(),
                    bytes: format.bytes.map(|b| b + audio),
                });
            }
        }

        Ok(Self {
            title: text("title").unwrap_or_else(|| "Untitled".to_string()),
            uploader: text("uploader").or_else(|| text("channel")),
            duration,
            live: info.get("live_status").and_then(Value::as_str) == Some("is_live"),
            qualities,
            audio_bytes,
            thumbnail: thumbnail_jpeg.map(|b| base64::engine::general_purpose::STANDARD.encode(b)),
        })
    }

    pub fn thumbnail_bytes(&self) -> Option<Vec<u8>> {
        base64::engine::general_purpose::STANDARD
            .decode(self.thumbnail.as_deref()?)
            .ok()
    }
}

struct Format {
    /// The shorter side, so that vertical videos are named like horizontal ones.
    height: Option<u64>,
    audio: bool,
    bitrate: f64,
    bytes: Option<u64>,
}

impl Format {
    fn read(format: &Value, duration: Option<f64>) -> Self {
        let has = |name: &str| {
            format
                .get(name)
                .and_then(Value::as_str)
                .is_some_and(|codec| codec != "none")
        };
        let number = |name: &str| format.get(name).and_then(Value::as_f64).filter(|n| *n > 0.0);
        let height = match (number("width"), number("height")) {
            (Some(w), Some(h)) => Some(w.min(h) as u64),
            (_, h) => h.map(|h| h as u64),
        };
        let bitrate = number("tbr").unwrap_or(0.0);
        let from_bitrate = duration
            .filter(|_| bitrate > 0.0)
            .map(|seconds| bitrate * 1000.0 / 8.0 * seconds);
        Self {
            height: height.filter(|_| format.get("vcodec").and_then(Value::as_str) != Some("none")),
            audio: has("acodec"),
            bitrate,
            bytes: number("filesize")
                .or_else(|| number("filesize_approx"))
                .or(from_bitrate)
                .map(|b| b as u64),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "title": "Clip", "channel": "Someone", "duration": 10.0, "live_status": "not_live",
            "formats": [
                {"format_id": "sb", "vcodec": "none", "acodec": "none", "width": 48, "height": 27},
                {"format_id": "a", "vcodec": "none", "acodec": "opus", "tbr": 128.0, "filesize": 1000},
                {"format_id": "v1", "vcodec": "vp9", "acodec": "none", "width": 1920, "height": 1080, "tbr": 900.0, "filesize": 5000},
                {"format_id": "v2", "vcodec": "vp9", "acodec": "none", "width": 1080, "height": 1920, "tbr": 500.0, "filesize": 4000},
                {"format_id": "m", "vcodec": "h264", "acodec": "aac", "width": 640, "height": 360, "tbr": 8.0}
            ]
        })
    }

    #[test]
    fn lists_qualities_with_sizes() {
        let preview = MediaPreview::from_json(&sample(), Some(b"jpg")).unwrap();
        assert_eq!(preview.uploader.as_deref(), Some("Someone"));
        assert_eq!(preview.audio_bytes, Some(1000));
        assert_eq!(
            preview.qualities,
            [
                QualityOption { resolution: "1080".into(), bytes: Some(6000) },
                // No size given: 8 kbit/s for 10 seconds. It already has audio.
                QualityOption { resolution: "360".into(), bytes: Some(10_000) },
            ]
        );
        assert_eq!(preview.thumbnail_bytes().as_deref(), Some(&b"jpg"[..]));
    }

    #[test]
    fn a_playlist_shows_its_first_item() {
        let list = json!({"title": "List", "entries": [null, sample()]});
        assert_eq!(MediaPreview::from_json(&list, None).unwrap().title, "Clip");
        assert!(MediaPreview::from_json(&json!({"entries": []}), None).is_err());
    }
}
