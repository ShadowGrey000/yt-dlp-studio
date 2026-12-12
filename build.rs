fn main() {
    #[cfg(windows)]
    {
        if std::path::Path::new("studio.ico").exists() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("studio.ico");
            res.set("ProductName", "yt-dlp Studio");
            res.set("FileDescription", "yt-dlp Studio — Native Rust Desktop App");
            if let Err(err) = res.compile() {
                println!("cargo:warning=Could not embed Windows icon resource: {err}");
            }
        }
    }
}
