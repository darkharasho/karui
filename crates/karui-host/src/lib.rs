//! The KarUI host: GPUI windows and the SpiderMonkey runtime in one process.

pub mod commands;
pub mod events;
pub mod headless;
mod interact;
pub mod launch;
pub mod style_map;
pub mod text_input;
pub mod view;

pub use launch::{EXIT_NO_GPU, gpu_error_message};
