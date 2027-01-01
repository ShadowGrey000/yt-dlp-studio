use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use url::Url;

use crate::extra_args;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Mp4Compatible,
    Video4K,
    Mp3Cover,
    FullHdSubtitles,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DownloadSettings {
    #[serde(rename = "downloadMode")]
    pub download_mode: String,
    #[serde(rename = "playlistMode")]
    pub playlist_mode: String,
    #[serde(rename = "playlistItems")]
    pub playlist_items: String,
    pub resolution: String,
    #[serde(rename = "videoContainer")]
    pub video_container: String,
    pub compatible: bool,
    #[serde(rename = "audioFormat")]
    pub audio_format: String,
    #[serde(rename = "audioQuality")]
    pub audio_quality: String,
    pub directory: String,
    #[serde(rename = "outputTemplate")]
    pub output_template: String,
    pub thumbnail: bool,
    pub metadata: bool,
    pub chapters: bool,
    pub subtitles: bool,
    pub sponsorblock: bool,
    #[serde(rename = "subtitleLang")]
    pub subtitle_lang: String,
    #[serde(rename = "clipStart")]
    pub clip_start: String,
    #[serde(rename = "clipEnd")]
    pub clip_end: String,
    #[serde(rename = "cookiesBrowser")]
    pub cookies_browser: String,
    pub shell: String,
    #[serde(rename = "execMode")]
    pub exec_mode: String,
    #[serde(rename = "youtubeSupport")]
    pub youtube_support: bool,
    /// Comma-separated SponsorBlock categories to cut out.
    #[serde(rename = "sponsorCategories")]
    pub sponsor_categories: String,
    #[serde(rename = "splitChapters")]
    pub split_chapters: bool,
    #[serde(rename = "skipDownloaded")]
    pub skip_downloaded: bool,
    #[serde(rename = "extraArgs")]
    pub extra_args: String,
}

/// SponsorBlock categories that can be removed, with their labels.
pub const SPONSOR_CATEGORIES: &[(&str, &str)] = &[
    ("sponsor", "Sponsors"),
    ("selfpromo", "Self-promotion"),
    ("interaction", "Like & subscribe reminders"),
    ("intro", "Intros"),
    ("outro", "End cards & credits"),
    ("preview", "Previews & recaps"),
    ("hook", "Hooks & greetings"),
    ("filler", "Off-topic filler"),
    ("music_offtopic", "Non-music parts of music videos"),
];

const DEFAULT_SPONSOR_CATEGORIES: &str = "sponsor";

/// Checks the chosen categories and returns them in a fixed order without duplicates.
pub fn normalize_sponsor_categories(raw: &str) -> Result<String, String> {
    let chosen: HashSet<&str> = raw.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    if let Some(unknown) = chosen
        .iter()
        .find(|c| !SPONSOR_CATEGORIES.iter().any(|(id, _)| id == *c))
    {
        return Err(format!("Unknown SponsorBlock category: {unknown}."));
    }
    if chosen.is_empty() {
        return Err("Choose at least one kind of segment to remove.".to_string());
    }
    let ordered: Vec<&str> = SPONSOR_CATEGORIES
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| chosen.contains(id))
        .collect();
    Ok(ordered.join(","))
}

/// Where the IDs of finished downloads are kept. Audio and video are separate, so having the
/// video does not stop you from downloading its audio later.
pub fn archive_file(data_dir: &Path, audio: bool) -> PathBuf {
    data_dir.join(if audio { "downloaded-audio.txt" } else { "downloaded-video.txt" })
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            download_mode: "video-audio".to_string(),
            playlist_mode: "no-playlist".to_string(),
            playlist_items: String::new(),
            resolution: "best".to_string(),
            video_container: "default".to_string(),
            compatible: false,
            audio_format: "mp3".to_string(),
            audio_quality: "default".to_string(),
            directory: String::new(),
            output_template: String::new(),
            thumbnail: false,
            metadata: false,
            chapters: false,
            subtitles: false,
            sponsorblock: false,
            subtitle_lang: "en.*,en".to_string(),
            clip_start: String::new(),
            clip_end: String::new(),
            cookies_browser: "none".to_string(),
            shell: "powershell".to_string(),
            exec_mode: "yt-dlp".to_string(),
            youtube_support: true,
            sponsor_categories: DEFAULT_SPONSOR_CATEGORIES.to_string(),
            split_chapters: false,
            skip_downloaded: false,
            extra_args: String::new(),
        }
    }
}

impl DownloadSettings {
    pub fn apply_preset(&mut self, preset: Preset) {
        self.download_mode = "video-audio".to_string();
        self.resolution = "best".to_string();
        self.video_container = "default".to_string();
        self.compatible = false;
        self.audio_format = "mp3".to_string();
        self.audio_quality = "default".to_string();
        self.thumbnail = false;
        self.metadata = false;
        self.chapters = false;
        self.subtitles = false;
        self.sponsorblock = false;

        match preset {
            Preset::Mp4Compatible => {
                self.video_container = "mp4".to_string();
                self.compatible = true;
            }
            Preset::Video4K => {
                self.resolution = "2160".to_string();
                self.video_container = "mp4".to_string();
            }
            Preset::Mp3Cover => {
                self.download_mode = "audio-only".to_string();
                self.audio_quality = "0".to_string();
                self.thumbnail = true;
                self.metadata = true;
            }
            Preset::FullHdSubtitles => {
                self.resolution = "1080".to_string();
                self.video_container = "mp4".to_string();
                self.thumbnail = true;
                self.subtitles = true;
            }
        }
    }

    pub fn from_json_map(map: &Map<String, Value>) -> Self {
        let mut s = Self::default();
        if let Ok(parsed) = serde_json::from_value::<DownloadSettings>(Value::Object(map.clone())) {
            s = parsed;
        }
        s.sanitize();
        s
    }

    pub fn to_json_map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        }
    }

    pub fn sanitize(&mut self) {
        if !matches!(
            self.download_mode.as_str(),
            "video-audio" | "video-only" | "audio-only"
        ) {
            self.download_mode = "video-audio".to_string();
        }
        if !matches!(
            self.playlist_mode.as_str(),
            "no-playlist" | "yes-playlist" | "default"
        ) {
            self.playlist_mode = "no-playlist".to_string();
        }
        if !matches!(
            self.resolution.as_str(),
            "best" | "2160" | "1440" | "1080" | "720" | "480" | "360"
        ) {
            self.resolution = "best".to_string();
        }
        if !matches!(
            self.video_container.as_str(),
            "default" | "mp4" | "mkv" | "webm"
        ) {
            self.video_container = "default".to_string();
        }
        if !matches!(
            self.audio_format.as_str(),
            "mp3" | "m4a" | "opus" | "flac" | "wav" | "aac" | "vorbis" | "alac" | "best"
        ) {
            self.audio_format = "mp3".to_string();
        }
        if !matches!(
            self.audio_quality.as_str(),
            "default" | "0" | "320K" | "192K" | "128K"
        ) {
            self.audio_quality = "default".to_string();
        }
        if !matches!(
            self.cookies_browser.as_str(),
            "none" | "extension" | "chrome" | "edge" | "firefox" | "brave"
        ) {
            self.cookies_browser = "none".to_string();
        }
        if !matches!(self.shell.as_str(), "powershell" | "cmd") {
            self.shell = "powershell".to_string();
        }
        if !matches!(self.exec_mode.as_str(), "yt-dlp" | "python") {
            self.exec_mode = "yt-dlp".to_string();
        }
        self.sponsor_categories = normalize_sponsor_categories(&self.sponsor_categories)
            .unwrap_or_else(|_| DEFAULT_SPONSOR_CATEGORIES.to_string());
    }

    pub fn is_lossless_audio(&self) -> bool {
        matches!(
            self.audio_format.as_str(),
            "flac" | "wav" | "alac" | "best"
        )
    }
}

#[derive(Debug, Clone)]
pub struct FlagItem {
    pub flag: String,
    pub value: Option<String>,
    pub desc: String,
}

#[derive(Debug, Clone)]
pub struct CommandPreview {
    pub args: Vec<String>,
    pub breakdown: Vec<FlagItem>,
    pub errors: Vec<String>,
    pub invalid_fields: HashSet<String>,
    pub urls: Vec<String>,
    pub normalized_directory: String,
    pub normalized_template: String,
    pub command_text: String,
    pub shell_warning: Option<String>,
    pub bat_disabled_reason: Option<String>,
}

fn has_control_chars(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

pub fn strip_outer_quotes(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        if (bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'')
        {
            return trimmed[1..trimmed.len() - 1].to_string();
        }
    }
    trimmed.to_string()
}

pub fn normalize_directory(raw: &str) -> Result<String, String> {
    if raw.len() > 4096 || has_control_chars(raw) {
        return Err("Invalid download folder path.".to_string());
    }
    let mut value = strip_outer_quotes(raw);
    static DRIVE_ROOT_RE: OnceLock<Regex> = OnceLock::new();
    let drive_root = DRIVE_ROOT_RE.get_or_init(|| Regex::new(r"^[a-zA-Z]:[\\/]+$").unwrap());
    if drive_root.is_match(&value) {
        let letter = value.chars().next().unwrap().to_ascii_uppercase();
        return Ok(format!("{letter}:/"));
    }
    if value.len() > 1 {
        value = value.trim_end_matches(['/', '\\']).to_string();
    }
    static BAD_DRIVE_RE: OnceLock<Regex> = OnceLock::new();
    let bad_drive = BAD_DRIVE_RE.get_or_init(|| Regex::new(r"^[a-zA-Z]:$").unwrap());
    let bad_drive_rel = value.len() >= 2
        && value.as_bytes()[0].is_ascii_alphabetic()
        && value.as_bytes()[1] == b':'
        && !value.as_bytes().get(2).is_some_and(|&b| b == b'/' || b == b'\\');

    if value.contains('"') || bad_drive.is_match(&value) || bad_drive_rel {
        return Err(
            "Enter a valid folder path. Windows drive paths need a slash after the colon."
                .to_string(),
        );
    }
    Ok(value)
}

pub fn parse_seconds(raw: &str) -> Result<Option<f64>, String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    static TIME_RE: OnceLock<Regex> = OnceLock::new();
    let re = TIME_RE.get_or_init(|| {
        Regex::new(r"^(?:\d+(?:\.\d+)?|\d+:\d{2}(?::\d{2})?(?:\.\d+)?)$").unwrap()
    });
    if !re.is_match(value) {
        return Err("Clip times must be seconds, MM:SS or HH:MM:SS.".to_string());
    }
    let mut parts = Vec::new();
    for p in value.split(':') {
        let n: f64 = p
            .parse()
            .map_err(|_| "Clip times must be seconds, MM:SS or HH:MM:SS.".to_string())?;
        parts.push(n);
    }
    if parts.len() > 1 {
        if *parts.last().unwrap() >= 60.0 || (parts.len() == 3 && parts[1] >= 60.0) {
            return Err("Clip minutes and seconds must be below 60.".to_string());
        }
    }
    let mut result = 0.0f64;
    for p in parts {
        result = result * 60.0 + p;
    }
    if !result.is_finite() {
        return Err("Clip time is too large.".to_string());
    }
    Ok(Some(result))
}

pub fn extract_recognized_links(text: &str) -> Vec<String> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let re = URL_RE.get_or_init(|| Regex::new(r#"(?i)https?://[^\s<>"']+"#).unwrap());
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let cleaned = m.as_str().trim_end_matches(['.', ',', ';']);
        if let Ok(parsed) = Url::parse(cleaned) {
            if parsed.host_str().is_some()
                && parsed.username().is_empty()
                && parsed.password().is_none()
            {
                if seen.insert(cleaned.to_string()) {
                    out.push(cleaned.to_string());
                }
            }
        }
    }
    out
}

pub fn is_likely_playlist_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    let path = parsed.path().to_ascii_lowercase();
    if parsed
        .query_pairs()
        .any(|(k, v)| k.eq_ignore_ascii_case("list") && !v.trim().is_empty())
    {
        return true;
    }
    path.contains("/playlist")
        || path.contains("/sets/")
        || path.contains("/album/")
        || path.contains("/albums/")
        || path.contains("/showcase/")
}

pub fn recognize_source_label(raw_urls: &str) -> String {
    let links = extract_recognized_links(raw_urls);
    if links.is_empty() {
        return "Paste a link, or use Paste link to read your clipboard.".to_string();
    }
    if links.len() == 1 {
        if let Ok(parsed) = Url::parse(&links[0]) {
            let host = parsed
                .host_str()
                .unwrap_or_default()
                .trim_start_matches("www.");
            let site = match host {
                "youtu.be" | "youtube.com" => "YouTube",
                "music.youtube.com" => "YouTube Music",
                other => other,
            };
            if is_likely_playlist_url(&links[0]) {
                return format!("{site} · playlist link recognized — fetch items to list & download in parallel");
            }
            return format!("{site} · link recognized");
        }
    }
    format!("{} links recognized · ready to download", links.len())
}

pub fn is_valid_url(raw: &str) -> bool {
    if raw.len() > 8192 {
        return false;
    }
    if raw
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'"' | b'\'' | b'<' | b'>'))
    {
        return false;
    }
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
}

pub fn is_youtube_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == "youtu.be"
        || host == "youtube.com"
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube.com")
        || host.ends_with(".youtube-nocookie.com")
}

pub fn validate_playlist_items(raw: &str) -> Result<String, String> {
    let items: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if items.is_empty() {
        return Ok(String::new());
    }
    static ITEMS_RE: OnceLock<Regex> = OnceLock::new();
    let re = ITEMS_RE.get_or_init(|| Regex::new(r"^\d+(?:-\d+)?(?:,\d+(?:-\d+)?)*$").unwrap());
    if !re.is_match(&items) {
        return Err(
            "Playlist items must be positive numbers or ascending ranges, such as 1-5,8,12."
                .to_string(),
        );
    }
    for seg in items.split(',') {
        let nums: Result<Vec<u64>, _> = seg.split('-').map(|n| n.parse::<u64>()).collect();
        let Ok(nums) = nums else {
            return Err("Invalid playlist range.".to_string());
        };
        if nums.iter().any(|&n| n < 1) || (nums.len() == 2 && nums[0] > nums[1]) {
            return Err(
                "Playlist items must be positive numbers or ascending ranges, such as 1-5,8,12."
                    .to_string(),
            );
        }
    }
    Ok(items)
}

pub fn quote_powershell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub fn quote_cmd(s: &str) -> String {
    // Double any trailing backslashes before the closing quote.
    let trailing_bs = s.chars().rev().take_while(|&c| c == '\\').count();
    let mut out = String::with_capacity(s.len() + trailing_bs + 2);
    out.push('"');
    out.push_str(s);
    for _ in 0..trailing_bs {
        out.push('\\');
    }
    out.push('"');
    out
}

fn is_plain_flag(a: &str) -> bool {
    if a == "--" {
        return true;
    }
    let rest = if let Some(r) = a.strip_prefix("--") {
        r
    } else if let Some(r) = a.strip_prefix('-') {
        r
    } else {
        return false;
    };
    !rest.is_empty()
        && rest.bytes().next().unwrap().is_ascii_lowercase()
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-')
}

pub fn format_command(
    args: &[String],
    has_urls: bool,
    shell: &str,
    exec_mode: &str,
    include_placeholder: bool,
) -> String {
    let mut full = args.to_vec();
    if !has_urls && include_placeholder {
        full.push("VIDEO_URL".to_string());
    }
    let prefix = if exec_mode == "python" {
        "python -m yt_dlp"
    } else {
        "yt-dlp"
    };
    let quoted: Vec<String> = full
        .iter()
        .map(|a| {
            if is_plain_flag(a) {
                a.clone()
            } else if shell == "cmd" {
                quote_cmd(a)
            } else {
                quote_powershell(a)
            }
        })
        .collect();
    format!("{prefix} {}", quoted.join(" "))
}

pub fn build_preview(settings: &DownloadSettings, raw_urls: &str) -> CommandPreview {
    let mut args = vec!["--ignore-config".to_string()];
    let mut breakdown = vec![FlagItem {
        flag: "--ignore-config".to_string(),
        value: None,
        desc: "Use these settings without loading a separate yt-dlp config file.".to_string(),
    }];
    let mut errors = Vec::new();
    let mut invalid_fields = HashSet::new();

    let mut add = |flag: &str, value: Option<String>, desc: &str| {
        args.push(flag.to_string());
        if let Some(ref v) = value {
            args.push(v.clone());
        }
        breakdown.push(FlagItem {
            flag: flag.to_string(),
            value,
            desc: desc.to_string(),
        });
    };

    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    let mut url_bad = false;
    for token in raw_urls.split_whitespace() {
        let stripped = strip_outer_quotes(token);
        if stripped.is_empty() {
            continue;
        }
        if !is_valid_url(&stripped) {
            url_bad = true;
        }
        if seen.insert(stripped.clone()) {
            urls.push(stripped);
        }
    }
    if url_bad {
        errors.push("Use complete http:// or https:// links, one per line.".to_string());
        invalid_fields.insert("urls".to_string());
    }
    if urls.len() > 100 {
        errors.push("Use at most 100 links per download.".to_string());
        invalid_fields.insert("urls".to_string());
    }

    let playlist_enabled = settings.playlist_mode != "no-playlist";
    if settings.playlist_mode != "default" {
        add(
            &format!("--{}", settings.playlist_mode),
            None,
            if playlist_enabled {
                "Include the playlist."
            } else {
                "Download only the linked video."
            },
        );
    }
    if playlist_enabled && !settings.playlist_items.trim().is_empty() {
        match validate_playlist_items(&settings.playlist_items) {
            Ok(items) => {
                if !items.is_empty() {
                    add(
                        "--playlist-items",
                        Some(items),
                        "Download only these playlist entries.",
                    );
                }
            }
            Err(err) => {
                errors.push(err);
                invalid_fields.insert("playlistItems".to_string());
            }
        }
    }

    let audio = settings.download_mode == "audio-only";
    let video_only = settings.download_mode == "video-only";
    if audio {
        add("-x", None, "Extract audio.");
        add(
            "--audio-format",
            Some(settings.audio_format.clone()),
            "Choose the extracted audio format.",
        );
        if settings.audio_quality != "default" && !settings.is_lossless_audio() {
            add(
                "--audio-quality",
                Some(settings.audio_quality.clone()),
                "Set audio encoding quality.",
            );
        }
    } else {
        if video_only {
            add(
                "-f",
                Some("bestvideo".to_string()),
                "Download a video stream without audio.",
            );
        }
        if settings.compatible && settings.video_container == "mp4" {
            let sort = if settings.resolution == "best" {
                "vcodec:h264,acodec:aac".to_string()
            } else {
                format!("res:{},vcodec:h264,acodec:aac", settings.resolution)
            };
            add(
                "-S",
                Some(sort),
                "Prefer H.264 video and AAC audio.",
            );
        } else if settings.resolution != "best" {
            add(
                "-S",
                Some(format!("res:{}", settings.resolution)),
                "Prefer this resolution or lower when available.",
            );
        }
        if settings.video_container != "default" {
            if !video_only {
                add(
                    "--merge-output-format",
                    Some(settings.video_container.clone()),
                    "Use this container when merging.",
                );
            }
            add(
                "--remux-video",
                Some(settings.video_container.clone()),
                "Remux into the selected container when needed.",
            );
        }
    }

    let normalized_directory = match normalize_directory(&settings.directory) {
        Ok(dir) => {
            if !dir.is_empty() {
                add("-P", Some(dir.clone()), "Save media in this folder.");
            }
            dir
        }
        Err(err) => {
            errors.push(err);
            invalid_fields.insert("directory".to_string());
            strip_outer_quotes(&settings.directory)
        }
    };

    let normalized_template = strip_outer_quotes(&settings.output_template);
    if !normalized_template.is_empty() {
        if has_control_chars(&normalized_template) {
            errors.push(
                "Filename templates cannot contain line breaks or control characters.".to_string(),
            );
            invalid_fields.insert("outputTemplate".to_string());
        }
        add(
            "-o",
            Some(normalized_template.clone()),
            "Apply this filename template.",
        );
    }

    if settings.thumbnail {
        add(
            "--embed-thumbnail",
            None,
            "Embed the thumbnail as cover art.",
        );
    }
    if settings.metadata {
        add(
            "--embed-metadata",
            None,
            "Embed title, uploader and other metadata.",
        );
    }
    if settings.chapters {
        add(
            "--embed-chapters",
            None,
            "Embed available chapter markers.",
        );
    }
    if settings.subtitles && !audio {
        add("--write-subs", None, "Download available manual subtitles.");
        add(
            "--write-auto-subs",
            None,
            "Also request automatic subtitles.",
        );
        add("--embed-subs", None, "Embed subtitles in the video.");
        let langs = settings.subtitle_lang.trim();
        if langs.is_empty() {
            errors.push("Enter at least one subtitle language.".to_string());
            invalid_fields.insert("subtitleLang".to_string());
        } else {
            add(
                "--sub-langs",
                Some(langs.to_string()),
                "Select subtitle languages.",
            );
        }
    }
    if settings.sponsorblock {
        match normalize_sponsor_categories(&settings.sponsor_categories) {
            Ok(categories) => add(
                "--sponsorblock-remove",
                Some(categories),
                "Remove these kinds of segments, as marked by SponsorBlock users.",
            ),
            Err(err) => errors.push(err),
        }
    }
    if settings.split_chapters {
        add(
            "--split-chapters",
            None,
            "Also save every chapter as its own file.",
        );
    }

    let start = settings.clip_start.trim();
    let end = settings.clip_end.trim();
    let t1 = match parse_seconds(start) {
        Ok(v) => v,
        Err(err) => {
            errors.push(err);
            invalid_fields.insert("clipStart".to_string());
            None
        }
    };
    let t2 = match parse_seconds(end) {
        Ok(v) => v,
        Err(err) => {
            errors.push(err);
            invalid_fields.insert("clipEnd".to_string());
            None
        }
    };
    if let Some(end_sec) = t2 {
        if end_sec <= t1.unwrap_or(0.0) {
            errors.push("Clip end must come after the start.".to_string());
            invalid_fields.insert("clipEnd".to_string());
        }
    }
    if !start.is_empty() || !end.is_empty() {
        let s_str = if start.is_empty() { "0" } else { start };
        let e_str = if end.is_empty() { "inf" } else { end };
        add(
            "--download-sections",
            Some(format!("*{s_str}-{e_str}")),
            "Download this time range using FFmpeg.",
        );
    }

    if settings.cookies_browser == "extension" {
        add(
            "--cookies",
            Some("<extension-session-cookies.txt>".to_string()),
            "Forward active browser cookies from the Chrome/Edge extension (works while Chrome is open).",
        );
    } else if settings.cookies_browser != "none" {
        add(
            "--cookies-from-browser",
            Some(settings.cookies_browser.clone()),
            "Read the selected browser's local cookies.",
        );
    }

    let clipping = !start.is_empty() || !end.is_empty();
    if settings.skip_downloaded && !clipping {
        let file = archive_file(&crate::config::data_dir(), audio);
        add(
            "--download-archive",
            Some(file.to_string_lossy().into_owned()),
            "Skip anything you already downloaded, and remember what gets downloaded now.",
        );
    }

    let has_youtube = urls.iter().any(|u| is_youtube_url(u));
    if has_youtube && (!start.is_empty() || !end.is_empty()) {
        add(
            "--downloader-args",
            Some("ffmpeg_i:-seekable 1 -short_seek_size 1 -rw_timeout 20000000".to_string()),
            "Seek directly into long YouTube videos instead of reading through the whole file.",
        );
    }
    if settings.youtube_support && has_youtube {
        add(
            "--remote-components",
            Some("ejs:github".to_string()),
            "Allow yt-dlp to obtain the official YouTube challenge-solver scripts from GitHub.",
        );
    }

    match extra_args::parse(&settings.extra_args) {
        Ok(extra) => {
            if !extra.is_empty() {
                breakdown.push(FlagItem {
                    flag: extra.join(" "),
                    value: None,
                    desc: "Your extra options.".to_string(),
                });
                args.extend(extra);
            }
        }
        Err(err) => {
            errors.push(err);
            invalid_fields.insert("extraArgs".to_string());
        }
    }

    args.push("--".to_string());
    args.extend(urls.iter().cloned());

    let cmd_problem = args
        .iter()
        .any(|a| a.contains('"') || a.contains('\r') || a.contains('\n') || a.contains('\0'));
    let command_text = format_command(&args, !urls.is_empty(), &settings.shell, &settings.exec_mode, true);

    let mut shell_warning = None;
    if settings.shell == "cmd" {
        if cmd_problem {
            shell_warning = Some("CMD export cannot contain double quotes or line breaks inside arguments. Use PowerShell instead.".to_string());
        } else if args.iter().any(|a| a.contains('%') || a.contains('!')) {
            shell_warning = Some("This command contains % or !. Choose PowerShell for literal arguments, or save a .bat file.".to_string());
        } else if command_text.len() > 7900 {
            shell_warning = Some("This command exceeds the Windows CMD length limit. Use fewer links or PowerShell.".to_string());
        }
    }

    let bat_cmd = format_command(&args, !urls.is_empty(), "cmd", &settings.exec_mode, false);
    let bat_disabled_reason = if !errors.is_empty() || urls.is_empty() {
        Some("Add valid URLs first.".to_string())
    } else if cmd_problem {
        Some("CMD export cannot contain double quotes or line breaks.".to_string())
    } else if bat_cmd.len() > 7900 {
        Some("Command exceeds Windows CMD length limit.".to_string())
    } else {
        None
    };

    CommandPreview {
        args,
        breakdown,
        errors,
        invalid_fields,
        urls,
        normalized_directory,
        normalized_template,
        command_text,
        shell_warning,
        bat_disabled_reason,
    }
}

pub fn generate_bat_script(preview: &CommandPreview, exec_mode: &str) -> Result<String, String> {
    if let Some(ref reason) = preview.bat_disabled_reason {
        return Err(reason.clone());
    }
    let cmd = format_command(&preview.args, !preview.urls.is_empty(), "cmd", exec_mode, false)
        .replace('%', "%%");
    let lines = [
        "@echo off",
        "setlocal DisableDelayedExpansion",
        "chcp 65001 >nul",
        &cmd,
        "set \"YTDLP_EXIT=%ERRORLEVEL%\"",
        "if not \"%YTDLP_EXIT%\"==\"0\" (echo Download failed. See the output above.) else (echo Download complete.)",
        "pause",
        "exit /b %YTDLP_EXIT%",
        "",
    ];
    Ok(lines.join("\r\n"))
}

/// Strictly validates a JSON request body (from the HTTP API or GUI) and builds
/// the exact argv slice (excluding the executable name) plus clip metadata.
#[derive(Debug, Clone)]
pub struct ValidatedJobSpec {
    pub exec_mode: String,
    pub args: Vec<String>,
    pub clip_requested: bool,
    pub clip_duration_seconds: Option<f64>,
    pub cookies_txt: Option<String>,
    pub audio_only: bool,
    /// Skip items recorded in the download archive, and record new ones.
    pub skip_downloaded: bool,
}

fn json_text(data: &Map<String, Value>, name: &str, default: &str, limit: usize) -> Result<String, String> {
    let val = match data.get(name) {
        None | Some(Value::Null) => default,
        Some(Value::String(s)) => s.as_str(),
        _ => return Err(format!("Invalid {name}.")),
    };
    if val.len() > limit || has_control_chars(val) {
        return Err(format!("Invalid {name}."));
    }
    Ok(val.trim().to_string())
}

fn json_choice(data: &Map<String, Value>, name: &str, allowed: &[&str], default: &str) -> Result<String, String> {
    let val = json_text(data, name, default, 4096)?;
    if !allowed.contains(&val.as_str()) {
        return Err(format!("Unsupported {name}."));
    }
    Ok(val)
}

fn json_bool(data: &Map<String, Value>, name: &str, default: bool) -> Result<bool, String> {
    match data.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(format!("Invalid {name}.")),
    }
}

pub fn build_execution_spec(data: &Map<String, Value>) -> Result<ValidatedJobSpec, String> {
    let exec_mode = json_choice(data, "execMode", &["python", "yt-dlp"], "yt-dlp")?;

    let mut args: Vec<String> = vec![
        "--ignore-config".into(),
        "--newline".into(),
        "--no-colors".into(),
        "--progress".into(),
        "--progress-delta".into(),
        "0.3".into(),
        "--progress-template".into(),
        "download:__YTDLP_PROGRESS__%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.status)s|%(info.id)s|%(info.format_id)s".into(),
        "--progress-template".into(),
        "postprocess:__YTDLP_POSTPROCESS__%(progress.status)s".into(),
    ];

    let playlist = json_choice(
        data,
        "playlistMode",
        &["no-playlist", "yes-playlist", "default"],
        "no-playlist",
    )?;
    if playlist != "default" {
        args.push(format!("--{playlist}"));
    }
    let raw_items = json_text(data, "playlistItems", "", 4096)?;
    if playlist != "no-playlist" && !raw_items.is_empty() {
        let items = validate_playlist_items(&raw_items)?;
        if !items.is_empty() {
            args.push("--playlist-items".into());
            args.push(items);
        }
    }

    let mode = json_choice(
        data,
        "downloadMode",
        &["video-audio", "video-only", "audio-only"],
        "video-audio",
    )?;
    if mode == "audio-only" {
        let fmt = json_choice(
            data,
            "audioFormat",
            &["mp3", "m4a", "opus", "flac", "wav", "aac", "vorbis", "alac", "best"],
            "mp3",
        )?;
        let quality = json_choice(
            data,
            "audioQuality",
            &["default", "0", "320K", "192K", "128K"],
            "default",
        )?;
        args.push("-x".into());
        args.push("--audio-format".into());
        args.push(fmt.clone());
        if quality != "default" && !matches!(fmt.as_str(), "flac" | "wav" | "alac" | "best") {
            args.push("--audio-quality".into());
            args.push(quality);
        }
    } else {
        let res = json_choice(
            data,
            "resolution",
            &["best", "2160", "1440", "1080", "720", "480", "360"],
            "best",
        )?;
        let container = json_choice(
            data,
            "videoContainer",
            &["default", "mp4", "mkv", "webm"],
            "default",
        )?;
        if mode == "video-only" {
            args.push("-f".into());
            args.push("bestvideo".into());
        }
        if json_bool(data, "compatible", false)? && container == "mp4" {
            args.push("-S".into());
            let sort = if res == "best" {
                "vcodec:h264,acodec:aac".to_string()
            } else {
                format!("res:{res},vcodec:h264,acodec:aac")
            };
            args.push(sort);
        } else if res != "best" {
            args.push("-S".into());
            args.push(format!("res:{res}"));
        }
        if container != "default" {
            if mode != "video-only" {
                args.push("--merge-output-format".into());
                args.push(container.clone());
            }
            args.push("--remux-video".into());
            args.push(container);
        }
    }

    let folder = normalize_directory(&json_text(data, "directory", "", 4096)?)?;
    if !folder.is_empty() {
        args.push("-P".into());
        args.push(folder);
    }

    let template = strip_outer_quotes(&json_text(data, "outputTemplate", "", 4096)?);
    if !template.is_empty() {
        args.push("-o".into());
        args.push(template);
    }

    for (name, flag) in [
        ("thumbnail", "--embed-thumbnail"),
        ("metadata", "--embed-metadata"),
        ("chapters", "--embed-chapters"),
    ] {
        if json_bool(data, name, false)? {
            args.push(flag.into());
        }
    }

    if json_bool(data, "subtitles", false)? && mode != "audio-only" {
        let languages = json_text(data, "subtitleLang", "en.*,en", 4096)?;
        if languages.is_empty() {
            return Err("Enter at least one subtitle language.".to_string());
        }
        args.push("--write-subs".into());
        args.push("--write-auto-subs".into());
        args.push("--embed-subs".into());
        args.push("--sub-langs".into());
        args.push(languages);
    }

    if json_bool(data, "sponsorblock", false)? {
        let categories = json_text(data, "sponsorCategories", DEFAULT_SPONSOR_CATEGORIES, 256)?;
        args.push("--sponsorblock-remove".into());
        args.push(normalize_sponsor_categories(&categories)?);
    }
    if json_bool(data, "splitChapters", false)? {
        args.push("--split-chapters".into());
    }

    let start = json_text(data, "clipStart", "", 4096)?;
    let end = json_text(data, "clipEnd", "", 4096)?;
    let t1 = parse_seconds(&start)?;
    let t2 = parse_seconds(&end)?;
    if let Some(end_sec) = t2 {
        if end_sec <= t1.unwrap_or(0.0) {
            return Err("Clip end must come after the start.".to_string());
        }
    }
    let clip_requested = !start.is_empty() || !end.is_empty();
    let clip_duration_seconds = t2.map(|e| e - t1.unwrap_or(0.0));
    if clip_requested {
        let s_str = if start.is_empty() { "0" } else { start.as_str() };
        let e_str = if end.is_empty() { "inf" } else { end.as_str() };
        args.push("--download-sections".into());
        args.push(format!("*{s_str}-{e_str}"));
        args.push("--downloader-args".into());
        args.push("ffmpeg_o:-progress pipe:1 -nostats".into());
    }

    let cookies_txt: Option<String> = match data.get("cookiesTxt") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.len() > 393_216 {
                return Err("Cookie payload is too large.".to_string());
            }
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => return Err("Invalid cookiesTxt.".to_string()),
    };

    let browser = json_choice(
        data,
        "cookiesBrowser",
        &["none", "extension", "chrome", "edge", "firefox", "brave"],
        "none",
    )?;
    if cookies_txt.is_none() && browser != "none" && browser != "extension" {
        args.push("--cookies-from-browser".into());
        args.push(browser);
    }

    let Some(Value::Array(raw_urls)) = data.get("urls") else {
        return Err("Enter between 1 and 100 HTTP or HTTPS links.".to_string());
    };
    if raw_urls.is_empty() || raw_urls.len() > 100 {
        return Err("Enter between 1 and 100 HTTP or HTTPS links.".to_string());
    }
    let mut clean_urls = Vec::new();
    let mut seen = HashSet::new();
    for item in raw_urls {
        let Some(u) = item.as_str() else {
            return Err("Invalid URL.".to_string());
        };
        if !is_valid_url(u) {
            return Err("Use complete HTTP or HTTPS links.".to_string());
        }
        if seen.insert(u.to_string()) {
            clean_urls.push(u.to_string());
        }
    }

    let has_youtube = clean_urls.iter().any(|u| is_youtube_url(u));
    if has_youtube && clip_requested {
        args.push("--downloader-args".into());
        args.push("ffmpeg_i:-seekable 1 -short_seek_size 1 -rw_timeout 20000000".into());
    }
    if json_bool(data, "youtubeSupport", true)? && has_youtube {
        args.push("--remote-components".into());
        args.push("ejs:github".into());
    }

    args.extend(extra_args::parse(&json_text(data, "extraArgs", "", 2048)?)?);

    // A clip is only part of a video, so it must not count as having downloaded it.
    let skip_downloaded = json_bool(data, "skipDownloaded", false)?
        && !json_bool(data, "forceDownload", false)?
        && !clip_requested;

    args.push("--".into());
    args.extend(clean_urls);

    Ok(ValidatedJobSpec {
        exec_mode,
        args,
        clip_requested,
        clip_duration_seconds,
        cookies_txt,
        audio_only: mode == "audio-only",
        skip_downloaded,
    })
}

pub fn build_payload_from_gui(settings: &DownloadSettings, urls: &[String]) -> Map<String, Value> {
    let mut map = settings.to_json_map();
    map.insert(
        "urls".to_string(),
        Value::Array(urls.iter().cloned().map(Value::String).collect()),
    );
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_seconds_parsing() {
        assert_eq!(parse_seconds("").unwrap(), None);
        assert_eq!(parse_seconds("90").unwrap(), Some(90.0));
        assert_eq!(parse_seconds("01:30").unwrap(), Some(90.0));
        assert_eq!(parse_seconds("01:02:03.5").unwrap(), Some(3723.5));
        assert!(parse_seconds("01:60").is_err());
        assert!(parse_seconds("abc").is_err());
    }

    #[test]
    fn test_directory_normalization() {
        assert_eq!(normalize_directory(r#""C:\Videos\""#).unwrap(), r"C:\Videos");
        assert_eq!(normalize_directory(r"C:\").unwrap(), "C:/");
        assert!(normalize_directory("C:relative").is_err());
    }

    fn spec_for(settings: &DownloadSettings) -> Result<ValidatedJobSpec, String> {
        build_execution_spec(&build_payload_from_gui(settings, &["https://example.com/v".into()]))
    }

    #[test]
    fn sponsor_categories_are_checked_and_ordered() {
        assert_eq!(normalize_sponsor_categories(" outro,sponsor,outro ").unwrap(), "sponsor,outro");
        assert!(normalize_sponsor_categories("sponsor,--exec").is_err());
        assert!(normalize_sponsor_categories("").is_err());
        // Settings saved before this option existed keep removing sponsors only.
        let old = serde_json::from_str::<Map<String, Value>>(r#"{"sponsorblock":true}"#).unwrap();
        assert_eq!(DownloadSettings::from_json_map(&old).sponsor_categories, "sponsor");
    }

    #[test]
    fn extra_options_go_before_the_links() {
        let settings = DownloadSettings { extra_args: "-N 4".into(), split_chapters: true, ..Default::default() };
        let args = spec_for(&settings).unwrap().args;
        let at = |x: &str| args.iter().position(|a| a == x).unwrap();
        assert!(at("-N") < at("--") && at("--split-chapters") < at("--"));
        let preview = build_preview(&settings, "https://example.com/v");
        assert!(preview.errors.is_empty() && preview.command_text.contains("-N"));

        let bad = DownloadSettings { extra_args: "--exec calc".into(), ..Default::default() };
        assert!(spec_for(&bad).is_err());
        assert!(build_preview(&bad, "https://example.com/v").invalid_fields.contains("extraArgs"));
    }

    #[test]
    fn clips_never_count_as_downloaded() {
        let mut settings = DownloadSettings { skip_downloaded: true, ..Default::default() };
        assert!(spec_for(&settings).unwrap().skip_downloaded);
        settings.clip_end = "10".into();
        assert!(!spec_for(&settings).unwrap().skip_downloaded);
    }

    #[test]
    fn test_execution_spec_youtube_clip() {
        let mut settings = DownloadSettings::default();
        settings.clip_start = "00:01:00".into();
        settings.clip_end = "00:02:30".into();
        let payload = build_payload_from_gui(
            &settings,
            &["https://www.youtube.com/watch?v=aqz-KE-bpKQ".into()],
        );
        let spec = build_execution_spec(&payload).unwrap();
        assert!(spec.clip_requested);
        assert_eq!(spec.clip_duration_seconds, Some(90.0));
        assert!(spec.args.contains(&"--download-sections".to_string()));
        assert!(spec.args.contains(&"*00:01:00-00:02:30".to_string()));
        assert!(spec.args.contains(&"--remote-components".to_string()));
    }
}
