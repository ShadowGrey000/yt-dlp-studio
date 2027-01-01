//! Turns yt-dlp's output into a short reason and a suggested fix.

/// Why a download failed, in words the user can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub reason: String,
    pub hint: String,
    /// A later attempt has a fair chance of succeeding without any change.
    pub transient: bool,
}

struct Rule {
    needles: &'static [&'static str],
    reason: &'static str,
    hint: &'static str,
    transient: bool,
}

/// Checked in order, so specific causes come before general ones. Needles are lowercase.
const RULES: &[Rule] = &[
    Rule {
        needles: &["could not copy", "failed to decrypt", "could not find chrome cookies", "could not find edge cookies", "could not find brave cookies", "could not find firefox cookies", "permission denied: 'cookies"],
        reason: "Could not read the browser's cookies",
        hint: "Close that browser completely and retry, or start the download from the Chrome/Edge extension with \"Extension cookies\" selected.",
        transient: false,
    },
    Rule {
        needles: &["sign in to confirm you’re not a bot", "sign in to confirm you're not a bot"],
        reason: "The site wants proof that you are not a bot",
        hint: "Choose your browser under \"Read cookies from\", or start the download from the extension, then retry.",
        transient: false,
    },
    Rule {
        needles: &["confirm your age", "age-restricted", "inappropriate for some users"],
        reason: "Age-restricted: sign-in required",
        hint: "Choose a browser where you are signed in under \"Read cookies from\", then retry.",
        transient: false,
    },
    Rule {
        needles: &["members-only", "join this channel", "available to this channel's members", "premium members"],
        reason: "Only available to paying members",
        hint: "Use browser cookies from an account that has the membership.",
        transient: false,
    },
    Rule {
        needles: &["private video", "video is private"],
        reason: "This video is private",
        hint: "Use browser cookies from an account that was given access.",
        transient: false,
    },
    Rule {
        needles: &["login required", "log in", "logged-in", "registered users", "use --cookies", "sign in", "authentication"],
        reason: "Sign-in required",
        hint: "Choose a browser where you are signed in under \"Read cookies from\", then retry.",
        transient: false,
    },
    Rule {
        needles: &["not available in your country", "geo restriction", "geo-restricted", "blocked it in your country", "not made this video available in your country"],
        reason: "Blocked in your country",
        hint: "Add a proxy in Extra options, for example: --proxy socks5://127.0.0.1:1080",
        transient: false,
    },
    Rule {
        needles: &["no space left", "not enough space", "errno 28"],
        reason: "The disk is full",
        hint: "Free some space or choose another download folder, then retry.",
        transient: false,
    },
    Rule {
        needles: &["permission denied", "access is denied", "errno 13", "read-only file system"],
        reason: "Cannot write to the download folder",
        hint: "Choose a folder you can write to, and close any program that has the file open.",
        transient: false,
    },
    Rule {
        needles: &["file name too long", "errno 36", "filename too long"],
        reason: "The file name is too long",
        hint: "Use a shorter filename template, for example: %(title).80s [%(id)s].%(ext)s",
        transient: false,
    },
    Rule {
        needles: &["ffmpeg not found", "ffprobe and ffmpeg not found", "ffmpeg is not installed", "ffprobe not found"],
        reason: "FFmpeg is missing",
        hint: "Open Setup and download the tools.",
        transient: false,
    },
    Rule {
        needles: &["premieres in", "live event will begin", "will begin in", "waiting for stream"],
        reason: "This video has not started yet",
        hint: "Schedule the download for after it starts.",
        transient: false,
    },
    Rule {
        needles: &["drm protected", "drm-protected", "known to use drm"],
        reason: "This video is DRM-protected",
        hint: "yt-dlp cannot download DRM-protected videos.",
        transient: false,
    },
    Rule {
        needles: &["requested format is not available"],
        reason: "That quality or format is not available",
        hint: "Choose Best available, or click Preview to see what this video offers.",
        transient: false,
    },
    Rule {
        needles: &["http error 429", "too many requests", "rate-limited", "rate limited"],
        reason: "The site is limiting your requests",
        hint: "Wait a while, and download fewer items at once.",
        transient: true,
    },
    Rule {
        needles: &["http error 404", "http error 410", "video unavailable", "video is unavailable", "has been removed", "no longer available", "does not exist", "account associated with this video has been terminated"],
        reason: "This video is unavailable",
        hint: "It may have been removed. Check that the link opens in your browser.",
        transient: false,
    },
    Rule {
        needles: &["unsupported url"],
        reason: "This page is not supported",
        hint: "Link to the video's own page. An updated yt-dlp may support it: open Setup and click Update yt-dlp.",
        transient: false,
    },
    Rule {
        needles: &["failed to resolve", "getaddrinfo failed", "name resolution"],
        reason: "Could not find that website",
        hint: "Check your internet connection and the link.",
        transient: true,
    },
    Rule {
        needles: &["http error 403"],
        reason: "The site refused the download",
        hint: "Update yt-dlp in Setup. If that does not help, choose your browser under \"Read cookies from\".",
        transient: true,
    },
    Rule {
        needles: &["timed out", "timeout", "connection reset", "connection aborted", "connection refused", "actively refused", "failed to establish a new connection", "remote end closed", "incompleteread", "incomplete read", "bytes read", "http error 5", "ssl:", "giving up after", "network is unreachable", "temporary failure"],
        reason: "The connection was interrupted",
        hint: "Check your internet connection and retry. The download continues where it stopped.",
        transient: true,
    },
    Rule {
        needles: &["unable to extract", "nsig extraction failed", "signature extraction failed", "please report this issue", "confirm you are on the latest version"],
        reason: "yt-dlp could not read this site",
        hint: "The site probably changed. Open Setup and click Update yt-dlp, then retry.",
        transient: false,
    },
    Rule {
        needles: &["conversion failed", "postprocessing:", "error opening input", "error opening output"],
        reason: "FFmpeg could not process the file",
        hint: "Try another container or format. The activity log has the details.",
        transient: false,
    },
];

const MAX_REASON_CHARS: usize = 180;

/// Explains a failure from its log. Returns `None` when yt-dlp reported no error line.
pub fn diagnose<'a>(lines: impl DoubleEndedIterator<Item = &'a str>) -> Option<Diagnosis> {
    let message = lines
        .rev()
        .find_map(|line| line.trim().strip_prefix("ERROR:"))?
        .trim();
    Some(diagnose_message(message))
}

/// Explains one yt-dlp error message, given without its `ERROR:` prefix.
pub fn diagnose_message(message: &str) -> Diagnosis {
    let lower = message.to_lowercase();
    if let Some(rule) = RULES
        .iter()
        .find(|rule| rule.needles.iter().any(|needle| lower.contains(needle)))
    {
        return Diagnosis {
            reason: rule.reason.to_string(),
            hint: rule.hint.to_string(),
            transient: rule.transient,
        };
    }
    Diagnosis {
        reason: shorten(strip_source_tag(message)),
        hint: "Open the activity log for details. Updating yt-dlp in Setup often fixes site errors."
            .to_string(),
        transient: false,
    }
}

/// `[youtube] abc123: Something broke` becomes `Something broke`.
fn strip_source_tag(message: &str) -> &str {
    let Some(after_tag) = message.strip_prefix('[').and_then(|m| m.split_once("] ")) else {
        return message;
    };
    match after_tag.1.split_once(": ") {
        Some((id, rest)) if !id.contains(' ') && !rest.is_empty() => rest,
        _ => after_tag.1,
    }
}

fn shorten(text: &str) -> String {
    let text = text.split(" (caused by ").next().unwrap_or(text).trim();
    if text.is_empty() {
        return "yt-dlp reported an error".to_string();
    }
    if text.chars().count() <= MAX_REASON_CHARS {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX_REASON_CHARS).collect();
    format!("{}…", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(line: &str) -> String {
        diagnose([line].into_iter()).unwrap().reason
    }

    #[test]
    fn explains_real_yt_dlp_errors() {
        assert_eq!(
            reason("ERROR: [youtube] aaaaaaaaaaa: This video is unavailable"),
            "This video is unavailable"
        );
        assert_eq!(
            reason("ERROR: [vimeo] 99: Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)"),
            "This video is unavailable"
        );
        assert_eq!(
            reason("ERROR: [youtube] x: Sign in to confirm you’re not a bot. Use --cookies-from-browser or --cookies for the authentication."),
            "The site wants proof that you are not a bot"
        );
    }

    #[test]
    fn only_temporary_problems_are_worth_retrying() {
        let dns = diagnose_message("[generic] x: Unable to download webpage: HTTPSConnection(host='nope.invalid', port=443): Failed to resolve 'nope.invalid' ([Errno 11001] getaddrinfo failed)");
        assert!(dns.transient);
        assert!(diagnose_message("unable to download video data: HTTP Error 503: Service Unavailable").transient);
        assert!(diagnose_message("[generic] x: Unable to download webpage: HTTPConnection(host='127.0.0.1', port=1): Failed to establish a new connection: [WinError 10061] No connection could be made because the target machine actively refused it").transient);
        assert!(!diagnose_message("[youtube] x: Private video. Sign in if you've been granted access").transient);
    }

    #[test]
    fn unknown_errors_keep_their_own_words() {
        assert_eq!(reason("ERROR: [foo] id1: Something odd happened"), "Something odd happened");
        assert!(reason(&format!("ERROR: {}", "é".repeat(900))).chars().count() <= MAX_REASON_CHARS + 1);
        assert_eq!(diagnose(["[download] 100%"].into_iter()), None);
    }

    #[test]
    fn the_last_error_wins() {
        let logs = ["ERROR: [a] b: Private video", "[download] x", "ERROR: [a] c: Unsupported URL: y"];
        assert_eq!(diagnose(logs.into_iter()).unwrap().reason, "This page is not supported");
    }
}
