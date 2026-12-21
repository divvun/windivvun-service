//! Checks a text the way a program on Windows does, through the Windows Spell
//! Checking API, or with `--provider` through WinDivvun as it is registered,
//! in this process and not in the sandboxed host.
//!
//! ```text
//! spellcheck                              lists the languages
//! spellcheck [--provider] <tag> <text>
//! ```

#[cfg(not(windows))]
fn main() {
    eprintln!("The Windows Spell Checking API is only on Windows. See the check example.");
}

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    com::run()
}

#[cfg(windows)]
mod com {
    use windivvun::com::CLSID;
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Globalization::{
        IEnumSpellingError, ISpellCheckProviderFactory, ISpellCheckerFactory, SpellCheckerFactory,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        IEnumString,
    };
    use windows::core::{HSTRING, PWSTR, Result};

    pub fn run() -> Result<()> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["--provider", tag, text] => provider(tag, text),
            [tag, text] => api(tag, text),
            _ => {
                let factory: ISpellCheckerFactory =
                    unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL) }?;
                for language in strings(&unsafe { factory.SupportedLanguages() }?) {
                    println!("{language}");
                }
                Ok(())
            }
        }
    }

    fn api(tag: &str, text: &str) -> Result<()> {
        unsafe {
            let factory: ISpellCheckerFactory =
                CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_ALL)?;
            let checker = factory.CreateSpellChecker(&HSTRING::from(tag))?;
            println!("checked by {}", checker.Id()?.to_string()?);
            let errors = checker.Check(&HSTRING::from(text))?;
            print(&errors, text, |word| checker.Suggest(word))
        }
    }

    fn provider(tag: &str, text: &str) -> Result<()> {
        unsafe {
            let factory: ISpellCheckProviderFactory =
                CoCreateInstance(&CLSID, None, CLSCTX_INPROC_SERVER)?;
            println!("offers {:?}", strings(&factory.SupportedLanguages()?));
            let checker = factory.CreateSpellCheckProvider(&HSTRING::from(tag))?;
            println!("checked by {}", checker.Id()?.to_string()?);
            let errors = checker.Check(&HSTRING::from(text))?;
            print(&errors, text, |word| checker.Suggest(word))
        }
    }

    fn print(
        errors: &IEnumSpellingError,
        text: &str,
        suggest: impl Fn(&HSTRING) -> Result<IEnumString>,
    ) -> Result<()> {
        let units: Vec<u16> = text.encode_utf16().collect();
        loop {
            let mut error = None;
            let status = unsafe { errors.Next(&mut error) };
            let Some(error) = error.filter(|_| status == S_OK) else {
                return status.ok();
            };
            let from = unsafe { error.StartIndex() }? as usize;
            let length = unsafe { error.Length() }? as usize;
            let word = String::from_utf16_lossy(&units[from..from + length]);
            let suggestions = strings(&suggest(&HSTRING::from(&word))?);
            println!("{from}: {word} -> {suggestions:?}");
        }
    }

    fn strings(list: &IEnumString) -> Vec<String> {
        let mut strings = Vec::new();
        loop {
            let mut string = [PWSTR::null()];
            let mut fetched = 0;
            if unsafe { list.Next(&mut string, Some(&mut fetched)) } != S_OK || fetched == 0 {
                return strings;
            }
            strings.push(unsafe { string[0].to_string() }.unwrap_or_default());
        }
    }
}
