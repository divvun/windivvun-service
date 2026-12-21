//! Checking one language.

use std::ffi::c_void;
use std::sync::Arc;

use tracing::debug;
use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER, S_FALSE, S_OK};
use windows::Win32::Globalization::{
    WORDLIST_TYPE, WORDLIST_TYPE_ADD, WORDLIST_TYPE_AUTOCORRECT, WORDLIST_TYPE_EXCLUDE,
    WORDLIST_TYPE_IGNORE,
};
use windows::Win32::System::Com::IEnumString;
use windows::core::{HRESULT, Interface, PCWSTR, PWSTR, Result, implement};

use super::errors::Errors;
use super::guard;
use super::interface::{IProvider, IProvider_Impl};
use super::strings::{self, Strings};
use crate::check::{Misspellings, Suggestions, suggest};
use crate::library::Language;
use crate::wordlists::Wordlists;

/// How Windows and its users have known the provider since it was first
/// released.
const ID: &str = "windivvun";
const NAME: &str = "WinDivvun";

/// A provider for `language`.
pub fn provider(language: Language) -> IProvider {
    Provider {
        language: Arc::new(language),
        lists: Arc::default(),
    }
    .into()
}

#[implement(IProvider)]
struct Provider {
    language: Arc<Language>,
    lists: Arc<Wordlists>,
}

/// Gives the string `text` through `value`.
fn give_string(value: *mut PWSTR, text: &str) -> HRESULT {
    guard(|| {
        if value.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { value.write(strings::allocate(text)?) };
        Ok(())
    })
}

/// Gives the object `make` makes through `value`, and a null pointer if it
/// fails.
fn give<T: Interface>(value: *mut *mut c_void, make: impl FnOnce() -> Result<T>) -> HRESULT {
    guard(|| {
        if value.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { value.write(std::ptr::null_mut()) };
        unsafe { value.write(make()?.into_raw()) };
        Ok(())
    })
}

impl IProvider_Impl for Provider_Impl {
    unsafe fn LanguageTag(&self, value: *mut PWSTR) -> HRESULT {
        give_string(value, self.language.tag())
    }

    unsafe fn Check(&self, text: PCWSTR, value: *mut *mut c_void) -> HRESULT {
        give(value, || {
            let text = strings::text(&text)?;
            debug!("checking {} bytes", text.len());
            let (language, lists) = (Arc::clone(&self.language), Arc::clone(&self.lists));
            Ok(Errors::list(Misspellings::new(language, lists, text)))
        })
    }

    unsafe fn Suggest(&self, word: PCWSTR, value: *mut *mut c_void) -> HRESULT {
        let mut correct = false;
        let status = give(value, || {
            let word = strings::text(&word)?;
            Ok(Strings::list(
                match suggest(&self.language, &self.lists, &word) {
                    Suggestions::These(suggestions) => suggestions,
                    Suggestions::Correct => {
                        correct = true;
                        vec![word]
                    }
                },
            ))
        });
        if status == S_OK && correct {
            S_FALSE
        } else {
            status
        }
    }

    unsafe fn GetOptionValue(&self, _option: PCWSTR, _value: *mut u8) -> HRESULT {
        E_INVALIDARG
    }

    unsafe fn SetOptionValue(&self, _option: PCWSTR, _value: u8) -> HRESULT {
        E_INVALIDARG
    }

    unsafe fn OptionIds(&self, value: *mut *mut c_void) -> HRESULT {
        give(value, || Ok(Strings::list(Vec::new())))
    }

    unsafe fn Id(&self, value: *mut PWSTR) -> HRESULT {
        give_string(value, ID)
    }

    unsafe fn LocalizedName(&self, value: *mut PWSTR) -> HRESULT {
        give_string(value, NAME)
    }

    unsafe fn GetOptionDescription(&self, _option: PCWSTR, value: *mut *mut c_void) -> HRESULT {
        give(value, || Err::<IEnumString, _>(E_INVALIDARG.into()))
    }

    unsafe fn InitializeWordlist(&self, kind: WORDLIST_TYPE, words: *mut c_void) -> HRESULT {
        guard(|| {
            let words = unsafe { IEnumString::from_raw_borrowed(&words) }.ok_or(E_POINTER)?;
            let set = match kind {
                WORDLIST_TYPE_IGNORE => Wordlists::set_ignored,
                WORDLIST_TYPE_ADD => Wordlists::set_added,
                WORDLIST_TYPE_EXCLUDE => Wordlists::set_excluded,
                WORDLIST_TYPE_AUTOCORRECT => Wordlists::set_replaced,
                _ => return Err(E_INVALIDARG.into()),
            };
            let words = strings::read(words);
            debug!("list {} has {} words", kind.0, words.len());
            set(&self.lists, words);
            Ok(())
        })
    }
}
