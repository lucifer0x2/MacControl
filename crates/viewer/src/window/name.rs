//! The name macOS lists this process under. All remote windows are the same app
//! to it, so each has to say what it is called while it runs.

use objc2_core_foundation::{CFRetained, CFString, CFType};
use std::ffi::{c_int, c_void, CStr};
use std::ptr::{null_mut, NonNull};

const FRAMEWORK: &CStr =
    c"/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/LaunchServices";
const CURRENT_APPLICATION: &CStr = c"_LSGetCurrentApplicationASN";
const SET_INFORMATION: &CStr = c"_LSSetApplicationInformationItem";
const DISPLAY_NAME_KEY: &CStr = c"_kLSDisplayNameKey";
/// The session to look for the application in: the one it is in.
const THIS_SESSION: c_int = -2;

type CurrentApplication = unsafe extern "C" fn() -> *const CFType;
type SetInformation =
    unsafe extern "C" fn(c_int, *const CFType, *const CFString, *const CFString, *mut *const c_void) -> i32;

/// Renames this application for the Dock and the ⌘Tab switcher, as browsers do
/// with their helpers. There is no public way; where macOS lacks this one the
/// bundle's name stays, and `false` comes back. AppKit has to be running.
pub(super) fn set(name: &str) -> bool {
    let Some(services) = Services::find() else { return false };
    let name = CFString::from_str(name);
    // SAFETY: the types are those the functions are used with by others, as there
    // is no header; the arguments live through the call.
    unsafe {
        let application = (services.current_application)();
        !application.is_null()
            && (services.set_information)(THIS_SESSION, application, &*services.display_name, &*name, null_mut()) == 0
    }
}

struct Services {
    current_application: CurrentApplication,
    set_information: SetInformation,
    display_name: CFRetained<CFString>,
}

impl Services {
    fn find() -> Option<Services> {
        // SAFETY: the strings end in a null byte, and the library is never closed,
        // so what is found in it stays where it is. The key is a variable that
        // holds a string.
        unsafe {
            let library = NonNull::new(libc::dlopen(FRAMEWORK.as_ptr(), libc::RTLD_LAZY))?;
            let find = |name: &CStr| NonNull::new(libc::dlsym(library.as_ptr(), name.as_ptr()));
            let key = find(DISPLAY_NAME_KEY)?.cast::<*mut CFString>().read();
            Some(Services {
                current_application: std::mem::transmute::<NonNull<c_void>, CurrentApplication>(find(
                    CURRENT_APPLICATION,
                )?),
                set_information: std::mem::transmute::<NonNull<c_void>, SetInformation>(find(SET_INFORMATION)?),
                display_name: CFRetained::retain(NonNull::new(key)?),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only looks for it: a test has no application to rename.
    #[test]
    #[ignore = "depends on the macOS it runs on"]
    fn hw_this_macos_has_the_function_that_renames() {
        assert!(Services::find().is_some());
    }
}
