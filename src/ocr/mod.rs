//! Text recognition with the engine built into the operating system. Nothing leaves the computer.
#[cfg(windows)] mod windows;
#[cfg(windows)] pub use windows::*;
#[cfg(target_os = "macos")] mod macos;
#[cfg(target_os = "macos")] pub use macos::*;
