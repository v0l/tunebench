#![allow(unsafe_code)]

use android_activity::AndroidApp;
use winit::event_loop::{ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;

use crate::{logging, window};
use tunebench_core::paths::CONFIG_DIR_VAR;

pub fn files_dir_for(app: &AndroidApp) -> Option<std::path::PathBuf> {
    app.internal_data_path()
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("tunebench")
            .with_max_level(log::LevelFilter::Info),
    );
    let Some(files) = files_dir_for(&app) else {
        log::error!("android gave no files directory");
        return;
    };
    unsafe { std::env::set_var(CONFIG_DIR_VAR, &files) };
    log::info!("tunebench {} on android, data in {}", env!("CARGO_PKG_VERSION"), files.display());
    let result = tunebench_core::Store::open_default().and_then(|store| {
        let dir = tunebench_core::paths::config_dir();
        logging::start(&dir, None, None, flexi_logger::Duplicate::None)?;
        logging::startup_block(&dir, &store, "android window");
        drop(store);
        let el = EventLoop::builder()
            .with_android_app(app)
            .build()
            .map_err(|e| logging::error_chain(&e))?;
        el.set_control_flow(ControlFlow::Poll);
        window::run_on(el, Vec::new())
    });
    if let Err(e) = result {
        log::error!("tunebench stopped: {e}");
    }
    logging::flush();
}
