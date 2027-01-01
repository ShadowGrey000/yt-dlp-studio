//! Stands in for yt-dlp in the tests. The last path segment of the link chooses what it does.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let url = args.last().cloned().unwrap_or_default();
    let name = url.rsplit('/').next().unwrap_or_default().to_string();
    if args.iter().any(|a| a == "--flat-playlist") {
        // The test puts the listing next to the tools folder.
        let root = std::env::current_exe().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
        println!("{}", fs::read_to_string(root.join("listing.json")).unwrap());
        return;
    }
    let folder = PathBuf::from(value("-P").unwrap_or_else(|| ".".into()));
    fs::write(folder.join(format!("{name}.args")), args.join("\n")).unwrap();

    if name.starts_with("offline") {
        eprintln!("ERROR: [generic] x: Unable to download webpage: Failed to resolve 'x' ([Errno 11001] getaddrinfo failed)");
        std::process::exit(1);
    }
    if name.starts_with("private") {
        eprintln!("ERROR: [youtube] x: Private video. Sign in if you've been granted access to this video");
        std::process::exit(1);
    }
    let track = args.iter().position(|a| a == "--print-to-file").map(|i| (args[i + 1].clone(), PathBuf::from(&args[i + 2])));
    if let Some((_, file)) = track.as_ref().filter(|(stage, _)| stage.starts_with("pre_process:")) {
        fs::write(file, format!("{}\n", folder.join(format!("{name}.NA")).display())).unwrap();
    }
    if let Some(archive) = value("--download-archive") {
        let known = fs::read_to_string(&archive).unwrap_or_default();
        if known.lines().any(|l| l == name) {
            println!("[download] {name}: has already been recorded in the archive");
            return;
        }
        let mut file = fs::OpenOptions::new().create(true).append(true).open(&archive).unwrap();
        writeln!(file, "{name}").unwrap();
    }

    let output = folder.join(format!("{name}.mp4"));
    if let Some((_, track)) = &track {
        fs::write(track, format!("{}\n", output.display())).unwrap();
    }
    println!("[download] Destination: {}", output.display());
    fs::write(folder.join(format!("{name}.en.vtt")), "subtitles").unwrap();
    if name.starts_with("slow") {
        // Runs until the test creates this file, for at most ten seconds.
        for _ in 0..200 {
            if folder.join("finish").exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fs::write(&output, "video").unwrap();
}
