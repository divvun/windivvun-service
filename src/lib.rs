//! Windows-wide spell checking for the languages Divvun makes proofing
//! bundles for: a provider for the [Windows Spell Checking API].
//!
//! Windows loads the DLL in `MsSpellCheckingHost.exe`, a sandboxed process of
//! its own, and in no other. Everything but [`com`] and [`log`] is plain Rust
//! that is built and tested on any system.
//!
//! [Windows Spell Checking API]: https://learn.microsoft.com/windows/win32/intl/about-the-spell-checker-api

pub mod bundle;
pub mod check;
pub mod engine;
pub mod library;
pub mod places;
pub mod speller;
pub mod tags;
pub mod wordlists;

#[cfg(windows)]
pub mod com;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod system;
