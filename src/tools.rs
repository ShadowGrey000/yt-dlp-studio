use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct YtDlpCommand {
    pub program: PathBuf,
    pub prefix_args: Vec<String>,
    pub display_label: String,
}

#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub ytdlp: Option<YtDlpCommand>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
    pub deno: Option<PathBuf>,
}

impl ToolStatus {
    pub fn has_ytdlp(&self) -> bool {
        self.ytdlp.is_some()
    }
    pub fn has_ffmpeg(&self) -> bool {
        self.ffmpeg.is_some()
    }
    pub fn has_deno(&self) -> bool {
        self.deno.is_some()
    }
}

pub fn tools_dir(root: &Path) -> PathBuf {
    root.join("tools")
}

/// Build an updated PATH string with `<root>/tools` prepended so yt-dlp finds bundled ffmpeg/ffprobe/deno.
pub fn augmented_path(root: &Path) -> String {
    let mut paths: Vec<PathBuf> = Vec::new();
    let bundled = tools_dir(root);
    if bundled.is_dir() {
        paths.push(bundled);
    }
    let runtime_bin = root.join("runtime").join("Lib").join("site-packages").join("bin");
    if runtime_bin.is_dir() {
        paths.push(runtime_bin);
    }
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|_| std::env::var("PATH").unwrap_or_default())
}

fn find_bundled_or_path(root: &Path, exe_name: &str) -> Option<PathBuf> {
    let in_tools = tools_dir(root).join(exe_name);
    if in_tools.is_file() {
        return Some(in_tools);
    }
    let in_root = root.join(exe_name);
    if in_root.is_file() {
        return Some(in_root);
    }
    which::which(exe_name).ok()
}

pub fn resolve_ytdlp(root: &Path, exec_mode: &str) -> Result<YtDlpCommand, String> {
    let bundled_exe = tools_dir(root).join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let root_exe = root.join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let runtime_python = root.join("runtime").join("python.exe");
    let runtime_ytdlp_pkg = root.join("runtime").join("Lib").join("site-packages").join("yt_dlp");

    if exec_mode == "python" {
        if runtime_python.is_file() && runtime_ytdlp_pkg.is_dir() {
            return Ok(YtDlpCommand {
                program: runtime_python.clone(),
                prefix_args: vec!["-m".into(), "yt_dlp".into()],
                display_label: format!("{} -m yt_dlp", runtime_python.display()),
            });
        }
        if let Ok(py) = which::which("python").or_else(|_| which::which("python3")) {
            return Ok(YtDlpCommand {
                program: py.clone(),
                prefix_args: vec!["-m".into(), "yt_dlp".into()],
                display_label: format!("{} -m yt_dlp", py.display()),
            });
        }
    }

    // Native standalone yt-dlp binary in tools/ or project root (preferred — zero Python!)
    if bundled_exe.is_file() {
        return Ok(YtDlpCommand {
            display_label: bundled_exe.display().to_string(),
            program: bundled_exe,
            prefix_args: Vec::new(),
        });
    }
    if root_exe.is_file() {
        return Ok(YtDlpCommand {
            display_label: root_exe.display().to_string(),
            program: root_exe,
            prefix_args: Vec::new(),
        });
    }

    // Legacy bundled Python runtime (if present from portable package)
    if runtime_python.is_file() && runtime_ytdlp_pkg.is_dir() {
        return Ok(YtDlpCommand {
            program: runtime_python.clone(),
            prefix_args: vec!["-m".into(), "yt_dlp".into()],
            display_label: format!("{} -m yt_dlp", runtime_python.display()),
        });
    }

    // System PATH yt-dlp
    if let Ok(found) = which::which("yt-dlp") {
        return Ok(YtDlpCommand {
            display_label: found.display().to_string(),
            program: found,
            prefix_args: Vec::new(),
        });
    }

    Err("yt-dlp was not found. Run tools\\download-tools.cmd to download standalone yt-dlp.exe, or install yt-dlp on PATH.".to_string())
}

pub fn detect_tools(root: &Path) -> ToolStatus {
    let ytdlp = resolve_ytdlp(root, "yt-dlp").ok();
    let ffmpeg = find_bundled_or_path(root, if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
    let ffprobe = find_bundled_or_path(root, if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    let deno = find_bundled_or_path(root, if cfg!(windows) { "deno.exe" } else { "deno" });
    ToolStatus {
        ytdlp,
        ffmpeg,
        ffprobe,
        deno,
    }
}
