//! Strings and lists of strings, as COM passes them.

use parking_lot::Mutex;
use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree, IEnumString, IEnumString_Impl};
use windows::core::{HRESULT, PCWSTR, PWSTR, Result, implement};

/// The text of a string argument, which must have some. A surrogate without
/// its pair becomes one other character, so positions stay as they were.
pub fn text(argument: &PCWSTR) -> Result<String> {
    if argument.is_null() {
        return Err(E_POINTER.into());
    }
    let text = String::from_utf16_lossy(unsafe { argument.as_wide() });
    if text.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    Ok(text)
}

/// `text` as a string that whoever receives it frees.
pub fn allocate(text: &str) -> Result<PWSTR> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let memory = unsafe { CoTaskMemAlloc(size_of_val(wide.as_slice())) }.cast::<u16>();
    if memory.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    unsafe { memory.copy_from_nonoverlapping(wide.as_ptr(), wide.len()) };
    Ok(PWSTR(memory))
}

/// Every string `list` has left.
pub fn read(list: &IEnumString) -> Vec<String> {
    let mut strings = Vec::new();
    loop {
        let mut some = [PWSTR::null(); 64];
        let mut fetched = 0;
        let status = unsafe { list.Next(&mut some, Some(&mut fetched)) };
        if status.is_err() {
            break;
        }
        for string in some.iter().take(fetched as usize) {
            if string.is_null() {
                continue;
            }
            unsafe {
                strings.push(String::from_utf16_lossy(string.as_wide()));
                CoTaskMemFree(Some(string.as_ptr().cast()));
            }
        }
        if status != S_OK {
            break;
        }
    }
    strings
}

#[implement(IEnumString)]
pub struct Strings {
    strings: Vec<String>,
    next: Mutex<usize>,
}

impl Strings {
    pub fn list(strings: Vec<String>) -> IEnumString {
        Strings {
            strings,
            next: Mutex::new(0),
        }
        .into()
    }

    /// Passes over `count` strings, and gives where it was and where it is.
    fn advance(&self, count: u32) -> (usize, usize) {
        let mut next = self.next.lock();
        let from = *next;
        *next = from.saturating_add(count as usize).min(self.strings.len());
        (from, *next)
    }
}

impl IEnumString_Impl for Strings_Impl {
    fn Next(&self, count: u32, strings: *mut PWSTR, fetched: *mut u32) -> HRESULT {
        if strings.is_null() || (fetched.is_null() && count > 1) {
            return E_POINTER;
        }
        let (from, to) = self.advance(count);
        for (i, string) in self.strings[from..to].iter().enumerate() {
            match allocate(string) {
                Ok(string) => unsafe { strings.add(i).write(string) },
                Err(e) => {
                    for i in 0..i {
                        unsafe { CoTaskMemFree(Some((*strings.add(i)).as_ptr().cast())) };
                    }
                    return e.code();
                }
            }
        }
        let given = (to - from) as u32;
        if !fetched.is_null() {
            unsafe { fetched.write(given) };
        }
        if given == count { S_OK } else { S_FALSE }
    }

    fn Skip(&self, count: u32) -> HRESULT {
        let (from, to) = self.advance(count);
        if to - from == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Reset(&self) -> Result<()> {
        *self.next.lock() = 0;
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumString> {
        Ok(Strings {
            strings: self.strings.clone(),
            next: Mutex::new(*self.next.lock()),
        }
        .into())
    }
}
