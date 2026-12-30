#![allow(unsafe_code)]

use android_activity::AndroidApp;
use jni::objects::JObject;
use winit::event_loop::{ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;

use crate::{logging, window};
use tunebench_core::paths::CONFIG_DIR_VAR;

pub const BACKEND_FILE: &str = "wgpu_backend";

static APP: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

pub fn insets_px(w: f32, h: f32) -> [f32; 4] {
    APP.get().map_or([0.0; 4], |app| {
        let r = app.content_rect();
        [
            r.left.max(0) as f32,
            r.top.max(0) as f32,
            (w - r.right as f32).max(0.0),
            (h - r.bottom as f32).max(0.0),
        ]
    })
}

pub fn files_dir_for(app: &AndroidApp) -> Option<std::path::PathBuf> {
    app.internal_data_path()
}

fn init_certificate_verifier(app: &AndroidApp) -> jni::errors::Result<()> {
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| {
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let context = env
            .call_method(
                &activity,
                jni::jni_str!("getApplicationContext"),
                jni::jni_sig!(() -> android.content.Context),
                &[],
            )?
            .l()?;
        rustls_platform_verifier::android::init_with_env(env, context)
    })
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let Some(files) = files_dir_for(&app) else {
        eprintln!("tunebench: android gave no files directory");
        return;
    };
    let _ = APP.set(app.clone());
    unsafe { std::env::set_var(CONFIG_DIR_VAR, &files) };
    tunebench_core::config::register_volume_range(crate::player::volume_range());
    if let Ok(backend) = std::fs::read_to_string(files.join(BACKEND_FILE)) {
        unsafe { std::env::set_var("WGPU_BACKEND", backend.trim()) };
    }
    let result = tunebench_core::Store::open_default().and_then(|store| {
        let dir = tunebench_core::paths::config_dir();
        logging::start(&dir, None, None, flexi_logger::Duplicate::Info)?;
        logging::startup_block(&dir, &store, "android window");
        drop(store);
        match init_certificate_verifier(&app) {
            Ok(()) => log::info!("certificate verifier: initialised"),
            Err(e) => log::error!("certificate verifier: {}", logging::error_chain(&e)),
        }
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
