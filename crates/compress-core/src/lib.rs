//! compress-core: image compression engine.
pub mod anim;
pub mod anim_webp;
pub mod avif_codec;
pub mod config;
pub mod color;
pub mod convert;
pub mod cost;
pub mod discover;
pub mod extras;
pub mod events;
pub mod gif_codec;
#[cfg(target_os = "macos")]
pub mod heic_codec;
// HEIC through libheif's command-line tools where ImageIO is missing; also compiled for macOS tests.
#[cfg(any(not(target_os = "macos"), test))]
pub mod heic_tools;
pub mod helper;
pub mod jpeg_codec;
pub mod jpeg_pipeline;
pub mod jxl_codec;
mod machine;
pub mod meta;
pub mod options;
pub mod outputs;
pub mod pipeline;
pub mod pixels;
pub mod png_codec;
pub mod presets;
pub mod quality_search;
mod queue;
pub mod resize;
pub mod svg_codec;
pub mod undo;
pub mod webp_codec;

pub use events::JobEvent;
pub use options::Options;
pub use pipeline::run;
