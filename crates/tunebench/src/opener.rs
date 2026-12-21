pub fn open_url(url: &str) -> Result<(), String> {
    let url = url.to_string();
    std::thread::Builder::new()
        .name("open-url".into())
        .spawn(move || match webbrowser::open(&url) {
            Ok(()) => log::info!("opened {url} in the system browser"),
            Err(e) => log::warn!("could not open {url}: {e}"),
        })
        .map(|_| ())
        .map_err(|e| format!("cannot start the browser opener: {e}"))
}
