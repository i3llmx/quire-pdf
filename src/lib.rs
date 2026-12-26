#![allow(clippy::too_many_arguments, clippy::type_complexity)]
// The engine: no window system, runs everywhere.
pub mod edit; pub mod engine; pub mod export; pub mod ffi; pub mod fonts; pub mod geom; pub mod select; pub mod structure; pub mod textedit;
// The desktop app (Windows and macOS).
#[cfg(feature = "desktop")] pub mod app; #[cfg(feature = "desktop")] pub mod dialogs; #[cfg(feature = "desktop")] pub mod files; #[cfg(feature = "desktop")] pub mod icons; #[cfg(feature = "desktop")] pub mod ocr;
#[cfg(feature = "desktop")] pub mod panels; #[cfg(feature = "desktop")] pub mod print; #[cfg(feature = "desktop")] pub mod settings; #[cfg(feature = "desktop")] pub mod shell;
#[cfg(feature = "desktop")] pub mod tab; #[cfg(feature = "desktop")] pub mod theme; #[cfg(feature = "desktop")] pub mod view;
