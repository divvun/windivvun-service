//! `ISpellCheckProvider`, declared again.
//!
//! The windows crate's declaration has `Suggest` succeed with `S_OK` alone,
//! and it has to give `S_FALSE` with its list for a word that is correct.

#![allow(non_snake_case)]

use std::ffi::c_void;

use windows::Win32::Globalization::WORDLIST_TYPE;
use windows::core::{HRESULT, IUnknown, PCWSTR, PWSTR, interface};

/// The methods, in the order `spellcheckprovider.idl` has them.
#[interface("73e976e0-8ed4-4eb1-80d7-1be0a16b0c38")]
pub unsafe trait IProvider: IUnknown {
    pub fn LanguageTag(&self, value: *mut PWSTR) -> HRESULT;
    pub fn Check(&self, text: PCWSTR, value: *mut *mut c_void) -> HRESULT;
    pub fn Suggest(&self, word: PCWSTR, value: *mut *mut c_void) -> HRESULT;
    pub fn GetOptionValue(&self, option: PCWSTR, value: *mut u8) -> HRESULT;
    pub fn SetOptionValue(&self, option: PCWSTR, value: u8) -> HRESULT;
    pub fn OptionIds(&self, value: *mut *mut c_void) -> HRESULT;
    pub fn Id(&self, value: *mut PWSTR) -> HRESULT;
    pub fn LocalizedName(&self, value: *mut PWSTR) -> HRESULT;
    pub fn GetOptionDescription(&self, option: PCWSTR, value: *mut *mut c_void) -> HRESULT;
    pub fn InitializeWordlist(&self, kind: WORDLIST_TYPE, words: *mut c_void) -> HRESULT;
}
