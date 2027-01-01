//! Parses the "Extra options" box.
//!
//! Only options on a fixed list are accepted. yt-dlp can run programs (`--exec`), load plugins and
//! read or write arbitrary files, and requests reach the helper over HTTP, so anything unknown is
//! refused. Names must match exactly because yt-dlp also accepts abbreviations such as `--exe`.

/// Options that take no value.
const FLAGS: &[&str] = &[
    "-4", "-6", "-i", "-k", "-w",
    "--abort-on-error",
    "--audio-multistreams",
    "--break-on-existing",
    "--check-formats",
    "--force-ipv4",
    "--force-ipv6",
    "--force-keyframes-at-cuts",
    "--force-overwrites",
    "--hls-use-mpegts",
    "--ignore-errors",
    "--keep-fragments",
    "--keep-video",
    "--live-from-start",
    "--mtime",
    "--no-abort-on-error",
    "--no-check-formats",
    "--no-mtime",
    "--no-overwrites",
    "--no-part",
    "--no-restrict-filenames",
    "--playlist-random",
    "--prefer-free-formats",
    "--restrict-filenames",
    "--video-multistreams",
    "--windows-filenames",
    "--write-comments",
    "--write-description",
    "--write-info-json",
    "--write-thumbnail",
];

/// Options followed by exactly one value.
const WITH_VALUE: &[&str] = &[
    "-N", "-R", "-S", "-f", "-r",
    "--add-headers",
    "--age-limit",
    "--concurrent-fragments",
    "--convert-subs",
    "--convert-thumbnails",
    "--date",
    "--dateafter",
    "--datebefore",
    "--extractor-args",
    "--extractor-retries",
    "--file-access-retries",
    "--format",
    "--format-sort",
    "--fragment-retries",
    "--geo-verification-proxy",
    "--http-chunk-size",
    "--impersonate",
    "--limit-rate",
    "--match-filters",
    "--max-downloads",
    "--max-filesize",
    "--max-sleep-interval",
    "--min-filesize",
    "--proxy",
    "--recode-video",
    "--referer",
    "--retries",
    "--retry-sleep",
    "--sleep-interval",
    "--sleep-requests",
    "--sleep-subtitles",
    "--socket-timeout",
    "--sponsorblock-mark",
    "--sub-format",
    "--throttled-rate",
    "--trim-filenames",
    "--wait-for-video",
    "--xff",
];

/// Splits and checks the text, returning arguments ready to pass to yt-dlp.
pub fn parse(text: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut tokens = split(text)?.into_iter();
    while let Some(token) = tokens.next() {
        let (name, inline_value) = match token.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
            _ => (token.clone(), None),
        };
        if FLAGS.contains(&name.as_str()) {
            if inline_value.is_some() {
                return Err(format!("Extra options: {name} does not take a value."));
            }
            args.push(name);
        } else if WITH_VALUE.contains(&name.as_str()) {
            let value = inline_value
                .or_else(|| tokens.next())
                .ok_or_else(|| format!("Extra options: {name} needs a value."))?;
            args.push(name);
            args.push(value);
        } else if name.starts_with('-') {
            return Err(format!("Extra options: {name} is not supported here."));
        } else {
            return Err(format!("Extra options: \"{name}\" is not an option. Put quotes around values with spaces."));
        }
    }
    Ok(args)
}

/// Splits on whitespace, keeping text in single or double quotes together.
fn split(text: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current: Option<String> = None;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.get_or_insert_with(String::new).push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                current.get_or_insert_with(String::new);
            }
            None if c.is_whitespace() => tokens.extend(current.take()),
            None => current.get_or_insert_with(String::new).push(c),
        }
    }
    if quote.is_some() {
        return Err("Extra options: a quote is not closed.".to_string());
    }
    tokens.extend(current);
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_listed_options() {
        assert_eq!(parse("  ").unwrap(), Vec::<String>::new());
        assert_eq!(
            parse(r#"-N 4 --proxy=socks5://127.0.0.1:1080 --match-filters "duration > 60" --no-mtime"#).unwrap(),
            ["-N", "4", "--proxy", "socks5://127.0.0.1:1080", "--match-filters", "duration > 60", "--no-mtime"]
        );
    }

    #[test]
    fn refuses_options_that_run_programs_or_touch_other_files() {
        for text in [
            "--exec calc",
            "--exec=calc",
            "--exe calc",
            "--netrc-cmd calc",
            "--config-locations x",
            "--plugin-dirs x",
            "--downloader x",
            "--ppa x",
            "--print-to-file a b",
            "-o x",
            "-P x",
            "-a links.txt",
            "--enable-file-urls",
            "--cookies x",
            "-ix",
            "--",
        ] {
            assert!(parse(text).is_err(), "{text} should be refused");
        }
    }

    #[test]
    fn refuses_stray_text_and_missing_values() {
        assert!(parse("https://example.com/video").is_err());
        assert!(parse("--proxy").is_err());
        assert!(parse("--no-mtime=1").is_err());
        assert!(parse("--proxy \"abc").is_err());
    }
}
