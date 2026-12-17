#[cfg(not(target_os = "android"))]
pub use lumina_video_core::audio_output::{
    OutputDevice, null_output, output_devices, preferred_output, set_preferred_output,
};

#[cfg(target_os = "android")]
mod off {
    #[derive(Debug, Clone, PartialEq)]
    pub struct OutputDevice {
        pub id: String,
        pub name: String,
    }

    pub fn output_devices() -> Vec<OutputDevice> {
        Vec::new()
    }

    pub fn preferred_output() -> Option<String> {
        None
    }

    pub fn set_preferred_output(_id: Option<String>) {}

    pub fn null_output() -> bool {
        false
    }
}

#[cfg(target_os = "android")]
pub use off::*;
