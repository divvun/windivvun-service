//! The provider as COM objects, and the entry points Windows makes them
//! through.

mod errors;
mod factory;
mod interface;
mod provider;
mod strings;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, E_POINTER, E_UNEXPECTED, S_FALSE, S_OK,
};
use windows::Win32::System::Com::IClassFactory;
use windows::core::{Error, GUID, HRESULT, Interface, Result};

/// Windows finds the provider by this, and nothing may change it.
pub const CLSID: GUID = GUID::from_u128(0xe45885bf_50cb_4f8f_9b19_95767eaf0f5c);

/// Makes the class factory of the provider.
///
/// # Safety
///
/// As COM has it: `class` and `interface` point to GUIDs, and `object` to
/// where the factory goes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    interface: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        if class.is_null() || interface.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { object.write(std::ptr::null_mut()) };
        if unsafe { *class } != CLSID {
            return Err(CLASS_E_CLASSNOTAVAILABLE.into());
        }
        crate::log::start();
        let factory: IClassFactory = factory::ClassFactory.into();
        unsafe { factory.query(interface, object) }.ok()
    })
}

/// Never, since spellers have threads that run code of this DLL. The process
/// that loads it ends when nothing checks spelling any more.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// Runs a method, and has a panic fail that call alone. The process it is in
/// serves every program of the user, and other providers.
fn guarded<T>(method: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(method)).unwrap_or_else(|_| {
        tracing::error!("a call panicked");
        Err(Error::from(E_UNEXPECTED))
    })
}

fn guard(method: impl FnOnce() -> Result<()>) -> HRESULT {
    match guarded(method) {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}
