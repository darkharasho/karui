//! A stand-in for a host: answers `UiCommand`s the way a real UI would, without a window or an
//! engine, so the whole Electron layer can be tested without building Servo.

mod renderer;
mod ui;

pub use ui::FakeUi;
