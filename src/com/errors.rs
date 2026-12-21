//! The spelling errors of a text.

use parking_lot::Mutex;
use windows::Win32::Foundation::{S_FALSE, S_OK};
use windows::Win32::Globalization::{
    CORRECTIVE_ACTION, CORRECTIVE_ACTION_GET_SUGGESTIONS, CORRECTIVE_ACTION_REPLACE,
    IEnumSpellingError, IEnumSpellingError_Impl, ISpellingError, ISpellingError_Impl,
};
use windows::core::{HRESULT, OutRef, PWSTR, Result, implement};

use super::{guarded, strings};
use crate::check::{Correction, Misspelling, Misspellings};

/// Finds each error when it is asked for, so that a program that wants only
/// the first few does not wait for the rest.
#[implement(IEnumSpellingError)]
pub struct Errors(Mutex<Misspellings>);

impl Errors {
    pub fn list(misspellings: Misspellings) -> IEnumSpellingError {
        Errors(Mutex::new(misspellings)).into()
    }
}

impl IEnumSpellingError_Impl for Errors_Impl {
    fn Next(&self, value: OutRef<ISpellingError>) -> HRESULT {
        let next = guarded(|| Ok(self.0.lock().next()));
        let error = match next {
            Ok(Some(misspelling)) => Some(ISpellingError::from(Error(misspelling))),
            Ok(None) => None,
            Err(e) => return e.code(),
        };
        let status = if error.is_some() { S_OK } else { S_FALSE };
        match value.write(error) {
            Ok(()) => status,
            Err(e) => e.code(),
        }
    }
}

#[implement(ISpellingError)]
struct Error(Misspelling);

impl ISpellingError_Impl for Error_Impl {
    fn StartIndex(&self) -> Result<u32> {
        Ok(self.0.start)
    }

    fn Length(&self) -> Result<u32> {
        Ok(self.0.length)
    }

    fn CorrectiveAction(&self) -> Result<CORRECTIVE_ACTION> {
        Ok(match self.0.correction {
            Correction::Suggest => CORRECTIVE_ACTION_GET_SUGGESTIONS,
            Correction::Replace(_) => CORRECTIVE_ACTION_REPLACE,
        })
    }

    fn Replacement(&self) -> Result<PWSTR> {
        strings::allocate(match &self.0.correction {
            Correction::Suggest => "",
            Correction::Replace(replacement) => replacement,
        })
    }
}
