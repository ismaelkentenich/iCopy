//! Pieces of the tray app that do not depend on the event loop.
//! Models (state, panel, wizard, hover, icon, threads) are cross-platform; GDI drawing and
//! Win32 windows exist only on Windows (on macOS the UI uses the menu bar and webview).
#[cfg(windows)]
pub mod access;
pub mod autostart;
pub mod hover;
pub mod icon;
pub mod notifications;
pub mod panel;
#[cfg(windows)]
pub mod panel_gdi;
#[cfg(windows)]
pub mod panel_window;
#[cfg(windows)]
pub mod taskbar_progress;
#[cfg(windows)]
pub mod thumbs;
pub mod release_thread;
pub mod state;
pub mod engine_thread;
pub mod update_thread;
pub mod wizard;
#[cfg(windows)]
pub mod wizard_gdi;
#[cfg(windows)]
pub mod wizard_window;
#[cfg(windows)]
pub mod window_fit;
