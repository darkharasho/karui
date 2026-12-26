mod dispatcher;
mod display;
mod platform;
mod window;

pub use dispatcher::*;
pub(crate) use display::*;
pub(crate) use platform::*;
pub(crate) use window::*;

#[cfg(any(test, feature = "test-support"))]
pub use platform::{TestScreenCaptureSource, TestScreenCaptureStream};

// KarUI: what `Window::karui_window_calls` returns.
#[cfg(any(test, feature = "test-support"))]
pub use window::KaruiWindowCalls;
