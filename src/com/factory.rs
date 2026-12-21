//! Making providers.

use std::ffi::c_void;
use std::sync::{Arc, LazyLock};

use tracing::info;
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG};
use windows::Win32::Globalization::{
    ISpellCheckProvider, ISpellCheckProviderFactory, ISpellCheckProviderFactory_Impl,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl, IEnumString};
use windows::core::{BOOL, GUID, IUnknown, Interface, PCWSTR, Ref, Result, implement};

use super::provider::provider;
use super::{guarded, strings};
use crate::library::{Language, Library};
use crate::system;

/// The spellers of this machine, which every provider in the process shares.
static LIBRARY: LazyLock<Arc<Library>> = LazyLock::new(|| {
    let places = system::places();
    info!("reading spellers from {places:?}");
    Arc::new(Library::new(places, system::resolve_locale))
});

#[implement(IClassFactory)]
pub struct ClassFactory;

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        interface: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        guarded(|| {
            if outer.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let factory: ISpellCheckProviderFactory = ProviderFactory(Arc::clone(&LIBRARY)).into();
            unsafe { factory.query(interface, object) }.ok()
        })
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[implement(ISpellCheckProviderFactory)]
struct ProviderFactory(Arc<Library>);

impl ISpellCheckProviderFactory_Impl for ProviderFactory_Impl {
    fn SupportedLanguages(&self) -> Result<IEnumString> {
        guarded(|| {
            let languages = self.0.languages();
            info!("offering {languages:?}");
            Ok(strings::Strings::list(languages))
        })
    }

    fn IsSupported(&self, tag: &PCWSTR) -> Result<BOOL> {
        guarded(|| Ok(self.0.has(&strings::text(tag)?).into()))
    }

    fn CreateSpellCheckProvider(&self, tag: &PCWSTR) -> Result<ISpellCheckProvider> {
        guarded(|| {
            let tag = strings::text(tag)?;
            let language = Language::open(Arc::clone(&self.0), &tag);
            info!("asked for {tag}, which is there: {}", language.is_some());
            provider(language.ok_or(E_INVALIDARG)?).cast()
        })
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, S_FALSE, S_OK};
    use windows::Win32::Globalization::{
        CORRECTIVE_ACTION_GET_SUGGESTIONS, CORRECTIVE_ACTION_REPLACE, ISpellingError,
        WORDLIST_TYPE, WORDLIST_TYPE_AUTOCORRECT, WORDLIST_TYPE_IGNORE,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::core::{HRESULT, PWSTR, w};

    use super::*;
    use crate::bundle::tests::bundle;
    use crate::com::{CLSID, DllCanUnloadNow, DllGetClassObject};
    use crate::library::tests::Machine;

    /// A string the provider gave, which is then freed as Windows frees it.
    fn take(string: PWSTR) -> String {
        unsafe {
            let text = string.to_string().unwrap();
            CoTaskMemFree(Some(string.as_ptr().cast()));
            text
        }
    }

    fn get(class: &GUID, interface: &GUID) -> (HRESULT, Option<IUnknown>) {
        let mut object = std::ptr::null_mut();
        let status = unsafe { DllGetClassObject(class, interface, &mut object) };
        let object = (!object.is_null()).then(|| unsafe { IUnknown::from_raw(object) });
        (status, object)
    }

    /// The class Windows has known the provider by since the first release.
    #[test]
    fn the_dll_makes_the_provider_factory_of_its_class_alone() {
        assert_eq!(format!("{CLSID:?}"), "E45885BF-50CB-4F8F-9B19-95767EAF0F5C");

        let (status, factory) = get(&CLSID, &IClassFactory::IID);
        assert_eq!(status, S_OK);
        let factory: IClassFactory = factory.unwrap().cast().unwrap();
        let provider_factory: ISpellCheckProviderFactory =
            unsafe { factory.CreateInstance(None) }.unwrap();
        unsafe { provider_factory.SupportedLanguages() }.unwrap();
        drop(unsafe { factory.CreateInstance::<_, IUnknown>(None) }.unwrap());

        let other = GUID::from_u128(1);
        assert_eq!(
            get(&other, &IClassFactory::IID).0,
            CLASS_E_CLASSNOTAVAILABLE
        );
        assert!(get(&CLSID, &other).0.is_err());
        let null = std::ptr::null_mut();
        let status = unsafe { DllGetClassObject(&CLSID, &IClassFactory::IID, null) };
        assert_eq!(status, E_POINTER);
        assert_eq!(DllCanUnloadNow(), S_FALSE);
    }

    /// Everything the host does, through the interfaces Windows declares.
    #[test]
    fn a_language_is_offered_and_checked() -> Result<()> {
        let machine = Machine::new();
        machine.install("ProgramData/Divvun/Proofing/kl.drb", bundle("cat", None));
        let factory: ISpellCheckProviderFactory =
            ProviderFactory(Arc::clone(&machine.library)).into();
        let offered = strings::read(&unsafe { factory.SupportedLanguages() }?);
        assert_eq!(offered, ["kl-GL"]);
        unsafe {
            assert!(factory.IsSupported(w!("kl-GL"))?.as_bool());
            assert!(!factory.IsSupported(w!("se-NO"))?.as_bool());
            let error = factory.IsSupported(w!("")).unwrap_err();
            assert_eq!(error.code(), E_INVALIDARG);
            let error = factory.CreateSpellCheckProvider(w!("se-NO")).unwrap_err();
            assert_eq!(error.code(), E_INVALIDARG);
        }

        let provider = unsafe { factory.CreateSpellCheckProvider(w!("kl-GL")) }?;
        unsafe {
            assert_eq!(take(provider.LanguageTag()?), "kl-GL");
            assert_eq!(take(provider.Id()?), "windivvun");
            assert_eq!(take(provider.LocalizedName()?), "WinDivvun");
            assert_eq!(strings::read(&provider.OptionIds()?), [""; 0]);
            assert!(provider.GetOptionDescription(w!("none")).is_err());
            assert!(provider.GetOptionValue(w!("none")).is_err());
        }

        let errors = errors(&provider, w!("cat \u{1F600} kat, cat"))?;
        let [error] = errors.as_slice() else {
            panic!("{} errors", errors.len());
        };
        unsafe {
            assert_eq!((error.StartIndex()?, error.Length()?), (7, 3));
            assert_eq!(error.CorrectiveAction()?, CORRECTIVE_ACTION_GET_SUGGESTIONS);
            assert_eq!(take(error.Replacement()?), "");
        }

        assert_eq!(suggest(&provider, w!("kat")), (S_OK, vec!["cat".into()]));
        assert_eq!(suggest(&provider, w!("cat")), (S_FALSE, vec!["cat".into()]));
        assert_eq!(suggest(&provider, w!("")), (E_INVALIDARG, vec![]));
        assert_eq!(suggest(&provider, PCWSTR::null()), (E_POINTER, vec![]));
        Ok(())
    }

    #[test]
    fn the_users_words_are_taken_from_windows() -> Result<()> {
        let machine = Machine::new();
        machine.install("ProgramData/Divvun/Proofing/kl.drb", bundle("cat", None));
        let factory: ISpellCheckProviderFactory =
            ProviderFactory(Arc::clone(&machine.library)).into();
        let provider = unsafe { factory.CreateSpellCheckProvider(w!("kl-GL")) }?;
        // More than are read at a time.
        let mut ignored: Vec<String> = (0..200).map(|i| format!("ignored{i}")).collect();
        ignored.push("tak".into());
        let set = |kind: WORDLIST_TYPE, words: Vec<String>| unsafe {
            provider.InitializeWordlist(kind, &strings::Strings::list(words))
        };
        set(WORDLIST_TYPE_IGNORE, ignored)?;
        set(WORDLIST_TYPE_AUTOCORRECT, vec!["kat\tcat".into()])?;
        assert!(set(WORDLIST_TYPE(9), Vec::new()).is_err());

        let errors = errors(&provider, w!("tak ignored7 kat"))?;
        let [error] = errors.as_slice() else {
            panic!("{} errors", errors.len());
        };
        unsafe {
            assert_eq!(error.CorrectiveAction()?, CORRECTIVE_ACTION_REPLACE);
            assert_eq!(take(error.Replacement()?), "cat");
        }
        assert_eq!(suggest(&provider, w!("tak")), (S_FALSE, vec!["tak".into()]));
        Ok(())
    }

    #[test]
    fn a_list_of_strings_is_read_in_parts() -> Result<()> {
        let list = strings::Strings::list(["a", "b", "c"].map(String::from).into());
        unsafe {
            assert_eq!(list.Skip(1), S_OK);
            let copy = IEnumString::Clone(&list)?;
            assert_eq!(strings::read(&copy), ["b", "c"]);
            assert_eq!(strings::read(&copy), [""; 0]);
            copy.Reset()?;
            assert_eq!(strings::read(&copy), ["a", "b", "c"]);
            assert_eq!(list.Skip(3), S_FALSE);
        }
        Ok(())
    }

    fn errors(provider: &ISpellCheckProvider, text: PCWSTR) -> Result<Vec<ISpellingError>> {
        let list = unsafe { provider.Check(text) }?;
        let mut errors = Vec::new();
        loop {
            let mut error = None;
            match unsafe { list.Next(&mut error) } {
                S_OK => errors.push(error.expect("an error")),
                S_FALSE => return Ok(errors),
                status => return Err(status.into()),
            }
        }
    }

    /// The status and the list, which the windows crate gives only one of.
    fn suggest(provider: &ISpellCheckProvider, word: PCWSTR) -> (HRESULT, Vec<String>) {
        let mut list = std::ptr::null_mut();
        let status = unsafe { (provider.vtable().Suggest)(provider.as_raw(), word, &mut list) };
        let list = (!list.is_null()).then(|| unsafe { IEnumString::from_raw(list) });
        (status, list.as_ref().map(strings::read).unwrap_or_default())
    }
}
