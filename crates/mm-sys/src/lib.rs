//! mm-sys: the few system services whose API differs between macOS and Windows and that
//! several crates need. Everything else platform-specific lives next to its feature
//! (`mm-ax`, `mm-input`, `mm-capture`).
//!
//! * [`secrets`]: keys and tokens in the system store (Keychain on a Mac, Credential
//!   Manager on Windows).
//! * [`redact`]: hide key-like text before it is shown or stored.
//! * [`fsperm`]: the data folder and its database files are private to the signed-in user.
//! * [`launch`]: "open Spotify" to something the Windows shell opens (built-in apps, then the Start menu).
//! * [`startmenu`]: the Windows Start menu as an app list (plain file reading, tested everywhere).
//! * [`display`]: Windows only. Marsmelo's coordinates are "points" on every OS; on Windows a
//!   point is a physical pixel divided by the display scale, so one unit means the same
//!   thing to the window overlay, the screenshots and the pointer.
//! * [`com`]: Windows only. Per-thread COM start-up.
//! * [`proc`]: Windows only. Which processes and windows exist, by name and id (the Mac has
//!   `lsappinfo` and NSWorkspace for this).

pub mod data_reset;
pub mod fsperm;
pub mod launch;
pub mod redact;
pub mod secrets;
pub mod startmenu;

#[cfg(windows)]
pub mod com;
#[cfg(windows)]
pub mod display;
#[cfg(windows)]
pub mod proc;
