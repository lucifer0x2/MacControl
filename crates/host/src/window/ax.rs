//! The few Accessibility calls the host makes, in safe types.
//!
//! Every read and action is a message to the app that owns the element, which
//! answers from its main thread. One that hangs would hold up the host, so all
//! of them have a time limit.

use super::geometry::{Point, Rect, Size};
use super::limit::Wanted;
use libc::{c_int, c_void, pid_t};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGSize, Type};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::OnceLock;
use std::time::Instant;

/// How long an app may take to answer one message. An app that is busy with
/// its own work answers late; one that takes longer than this would also leave
/// the user's keys waiting.
const ANSWER_WITHIN: f32 = 0.25;

const POINT: u32 = 1;
const SIZE: u32 = 2;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateApplication(pid: pid_t) -> Option<NonNull<CFType>>;
    fn AXUIElementCreateSystemWide() -> Option<NonNull<CFType>>;
    fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: *mut *mut CFType) -> c_int;
    fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> c_int;
    fn AXUIElementPerformAction(element: &CFType, name: &CFString) -> c_int;
    fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> c_int;
    fn AXUIElementCopyElementAtPosition(app: &CFType, x: f32, y: f32, element: *mut *mut CFType) -> c_int;
    fn AXUIElementGetPid(element: &CFType, pid: *mut pid_t) -> c_int;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, value: *const c_void) -> Option<NonNull<CFType>>;
    fn AXValueGetValue(value: &CFType, kind: u32, out: *mut c_void) -> u8;
    fn AXValueGetTypeID() -> usize;
    fn CFGetTypeID(value: &CFType) -> usize;
}

/// `_AXUIElementGetWindow`: the window server's number of an AX window. Not in
/// any header, so it is looked up and may be missing.
type GetWindow = unsafe extern "C" fn(&CFType, *mut u32) -> c_int;
const GET_WINDOW: &std::ffi::CStr = c"_AXUIElementGetWindow";

/// Why a message had no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// This process has no Accessibility grant.
    NoAccess,
    /// The app did not answer in time, or not at all.
    NoAnswer,
    /// The element is gone.
    Gone,
    /// The app has nothing under that name, or refused.
    Nothing,
    /// The answer would come too late for what it was asked for.
    Unwanted,
}

thread_local! {
    static LIMIT: RefCell<Option<(Wanted, Instant)>> = const { RefCell::new(None) };
}

/// While `ask` runs, no message is sent on this thread any more after `until` or
/// once it is not wanted. A question takes several, and each can take long.
pub fn within<T>(wanted: &Wanted, until: Instant, ask: impl FnOnce() -> T) -> T {
    LIMIT.set(Some((wanted.clone(), until)));
    let answer = ask();
    LIMIT.set(None);
    answer
}

/// Asked before every message.
fn may_ask() -> Result<(), Trouble> {
    LIMIT.with_borrow(|limit| match limit {
        Some((wanted, _)) if !wanted.still() => Err(Trouble::Unwanted),
        Some((_, until)) if Instant::now() >= *until => Err(Trouble::NoAnswer),
        _ => Ok(()),
    })
}

fn result(status: c_int) -> Result<(), Trouble> {
    match status {
        0 => Ok(()),
        -25211 => Err(Trouble::NoAccess),
        -25204 => Err(Trouble::NoAnswer),
        -25202 => Err(Trouble::Gone),
        _ => Err(Trouble::Nothing),
    }
}

/// Whether this process has the Accessibility grant. Never asks for it.
pub fn trusted() -> bool {
    // SAFETY: takes nothing and returns a boolean.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Whether this macOS can tell the window server's number of an AX window.
pub fn knows_window_numbers() -> bool {
    get_window().is_some()
}

fn get_window() -> Option<GetWindow> {
    static FOUND: OnceLock<Option<GetWindow>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        // SAFETY: the name ends in a null byte, and the library it is in is
        // linked and never unloaded. The type is the one it is used with by
        // others, as there is no header.
        unsafe {
            let function = libc::dlsym(libc::RTLD_DEFAULT, GET_WINDOW.as_ptr());
            (!function.is_null()).then(|| std::mem::transmute::<*mut c_void, GetWindow>(function))
        }
    })
}

/// An app, a window or a part of one, in another process.
#[derive(Clone)]
pub struct Element(CFRetained<CFType>);

impl PartialEq for Element {
    /// The same object in the app, not only the same reference.
    fn eq(&self, other: &Element) -> bool {
        *self.0 == *other.0
    }
}

impl Element {
    pub fn app(pid: i32) -> Option<Element> {
        limit_waiting();
        // SAFETY: the function returns a new reference or null.
        unsafe { AXUIElementCreateApplication(pid).map(|new| Element(CFRetained::from_raw(new))) }
    }

    /// Stands for whatever app has the keyboard.
    pub fn system() -> Option<Element> {
        limit_waiting();
        system_wide()
    }

    /// What this app has at a point of the screen.
    pub fn at(&self, at: Point) -> Result<Element, Trouble> {
        may_ask()?;
        let mut found = std::ptr::null_mut();
        // SAFETY: `self` is an AX element; a new reference is stored on success.
        unsafe {
            result(AXUIElementCopyElementAtPosition(&self.0, at.x as f32, at.y as f32, &mut found))?;
            NonNull::new(found).map(|found| Element(CFRetained::from_raw(found))).ok_or(Trouble::Nothing)
        }
    }

    pub fn pid(&self) -> Option<i32> {
        let mut pid = 0;
        // SAFETY: `self` is an AX element, and `pid` outlives the call.
        result(unsafe { AXUIElementGetPid(&self.0, &mut pid) }).ok().map(|_| pid)
    }

    /// The window server's number of this window.
    pub fn window_number(&self) -> Result<u32, Trouble> {
        may_ask()?;
        let (get_window, mut number) = (get_window().ok_or(Trouble::Nothing)?, 0);
        // SAFETY: `self` is an AX element, and `number` outlives the call.
        result(unsafe { get_window(&self.0, &mut number) })?;
        Some(number).filter(|number| *number != 0).ok_or(Trouble::Nothing)
    }

    pub fn element(&self, name: &'static str) -> Result<Element, Trouble> {
        element(self.read(name)?).ok_or(Trouble::Nothing)
    }

    pub fn elements(&self, name: &'static str) -> Result<Vec<Element>, Trouble> {
        let value = self.read(name)?;
        let array = value.downcast_ref::<CFArray>().ok_or(Trouble::Nothing)?;
        let items = (0..array.count()).filter_map(|index| {
            // SAFETY: arrays from Accessibility hold CoreFoundation objects.
            let item = unsafe { (array.value_at_index(index) as *const CFType).as_ref() }?;
            element(item.retain())
        });
        Ok(items.collect())
    }

    pub fn text(&self, name: &'static str) -> Result<String, Trouble> {
        self.read(name)?.downcast_ref::<CFString>().map(|text| text.to_string()).ok_or(Trouble::Nothing)
    }

    pub fn flag(&self, name: &'static str) -> Result<bool, Trouble> {
        self.read(name)?.downcast_ref::<CFBoolean>().map(|flag| flag.as_bool()).ok_or(Trouble::Nothing)
    }

    /// Where a window stands, in the window server's coordinates.
    pub fn frame(&self) -> Result<Rect, Trouble> {
        let at = self.position()?;
        let size = self.size()?;
        Ok(Rect::new(at.x, at.y, size.width, size.height))
    }

    pub fn size(&self) -> Result<Size, Trouble> {
        let mut size = CGSize::default();
        self.read_value("AXSize", SIZE, (&raw mut size).cast())?;
        Ok(Size { width: size.width, height: size.height })
    }

    fn position(&self) -> Result<Point, Trouble> {
        let mut point = CGPoint::default();
        self.read_value("AXPosition", POINT, (&raw mut point).cast())?;
        Ok(Point { x: point.x, y: point.y })
    }

    pub fn set_flag(&self, name: &'static str, on: bool) -> Result<(), Trouble> {
        self.write(name, CFBoolean::new(on))
    }

    pub fn set_size(&self, size: Size) -> Result<(), Trouble> {
        let size = CGSize { width: size.width, height: size.height };
        // SAFETY: the value is copied; a new reference or null comes back.
        let value = unsafe { AXValueCreate(SIZE, (&raw const size).cast()).map(|new| CFRetained::from_raw(new)) };
        let value = value.ok_or(Trouble::Nothing)?;
        self.write("AXSize", &value)
    }

    pub fn perform(&self, action: &'static str) -> Result<(), Trouble> {
        may_ask()?;
        // SAFETY: `self` is an AX element.
        result(unsafe { AXUIElementPerformAction(&self.0, &CFString::from_static_str(action)) })
    }

    fn read(&self, name: &'static str) -> Result<CFRetained<CFType>, Trouble> {
        may_ask()?;
        let mut value = std::ptr::null_mut();
        // SAFETY: `self` is an AX element; a new reference is stored on success.
        unsafe {
            result(AXUIElementCopyAttributeValue(&self.0, &CFString::from_static_str(name), &mut value))?;
            NonNull::new(value).map(|value| CFRetained::from_raw(value)).ok_or(Trouble::Nothing)
        }
    }

    /// `out` must have room for a value of that kind.
    fn read_value(&self, name: &'static str, kind: u32, out: *mut c_void) -> Result<(), Trouble> {
        let value = self.read(name)?;
        // SAFETY: the type is checked first, and the kind by the function.
        let read = unsafe { CFGetTypeID(&value) == AXValueGetTypeID() && AXValueGetValue(&value, kind, out) != 0 };
        read.then_some(()).ok_or(Trouble::Nothing)
    }

    fn write(&self, name: &'static str, value: &CFType) -> Result<(), Trouble> {
        may_ask()?;
        // SAFETY: `self` is an AX element.
        result(unsafe { AXUIElementSetAttributeValue(&self.0, &CFString::from_static_str(name), value) })
    }
}

/// `value` as an element, if it is one.
fn element(value: CFRetained<CFType>) -> Option<Element> {
    // SAFETY: both only look at types.
    (unsafe { CFGetTypeID(&value) == AXUIElementGetTypeID() }).then_some(Element(value))
}

fn system_wide() -> Option<Element> {
    // SAFETY: the function returns a new reference or null.
    unsafe { AXUIElementCreateSystemWide().map(|new| Element(CFRetained::from_raw(new))) }
}

/// Set on the system-wide element the limit holds for the whole process, so
/// also for elements that come out of others.
fn limit_waiting() {
    static SET: OnceLock<()> = OnceLock::new();
    SET.get_or_init(|| {
        if let Some(system) = system_wide() {
            // SAFETY: an AX element and a number.
            unsafe { AXUIElementSetMessagingTimeout(&system.0, ANSWER_WITHIN) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn what_goes_wrong_is_told_apart() {
        assert_eq!(result(0), Ok(()));
        assert_eq!(result(-25211), Err(Trouble::NoAccess));
        assert_eq!(result(-25204), Err(Trouble::NoAnswer));
        assert_eq!(result(-25202), Err(Trouble::Gone));
        for other in [-25200, -25205, -25212, 1] {
            assert_eq!(result(other), Err(Trouble::Nothing));
        }
    }

    #[test]
    fn nothing_is_asked_beyond_the_limit() {
        let (me, stretch) = (Element::app(std::process::id() as i32).unwrap(), Arc::new(AtomicU64::new(0)));
        let (wanted, later) = (Wanted::during(&stretch, 0), Instant::now() + Duration::from_secs(60));
        assert_eq!(within(&wanted, Instant::now(), || me.text("AXRole")), Err(Trouble::NoAnswer));
        assert_eq!(within(&wanted, later, may_ask), Ok(()));
        let goes = within(&wanted, later, || {
            stretch.store(1, SeqCst);
            (me.text("AXRole"), me.set_flag("AXFrontmost", true), me.perform("AXRaise"), me.window_number())
        });
        let unwanted = Trouble::Unwanted;
        assert_eq!(goes, (Err(unwanted), Err(unwanted), Err(unwanted), Err(unwanted)));
        assert_eq!(may_ask(), Ok(()), "it ends with what it was for");
    }

    #[test]
    fn elements_of_one_app_are_equal_and_of_two_are_not() {
        // Only references; nothing is asked of either process.
        let (me, parent) = (std::process::id() as i32, 1);
        assert!(Element::app(me) == Element::app(me));
        assert!(Element::app(me) != Element::app(parent));
        assert_eq!(Element::app(me).and_then(|app| app.pid()), Some(me));
    }

    #[test]
    #[ignore = "depends on the macOS it runs on"]
    fn hw_this_macos_tells_window_numbers() {
        assert!(knows_window_numbers());
    }
}
