//! The KarUI host: GPUI windows and the SpiderMonkey runtime in one process.

pub mod commands;
pub mod headless;
pub mod launch;

pub use launch::{EXIT_NO_GPU, gpu_error_message};
