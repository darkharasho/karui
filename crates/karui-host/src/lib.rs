//! The KarUI host: GPUI windows and the SpiderMonkey runtime in one process.

pub mod animate;
pub mod bench;
pub mod bench_drive;
pub mod commands;
#[cfg(windows)]
pub mod console;
mod controls;
pub mod dialog;
mod disclosure;
mod drag;
mod edit;
mod focus_nav;
pub mod events;
pub mod frame_profile;
pub mod gradient;
pub mod gpu_pin;
#[cfg(target_os = "linux")]
pub mod handoff;
pub mod headless;
pub mod idle;
pub mod images;
mod in_flight;
mod interact;
pub mod launch;
pub mod layout_store;
pub mod markdown;
pub mod packaged;
pub mod prestart;
mod piece;
mod publish;
mod scroll_events;
mod scrollbar;
mod select;
mod selection;
mod stacking;
mod tags;
pub mod style_map;
pub mod svg;
pub mod text_flow;
pub mod text_input;
mod tooltip;
mod variants;
pub mod view;
mod window_events;

pub use launch::{EXIT_NO_GPU, gpu_error_message};
