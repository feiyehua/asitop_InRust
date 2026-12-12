use core_foundation_sys::{
    base::{Boolean, CFAllocatorRef, CFRelease, CFTypeRef},
    dictionary::{CFDictionaryRef, CFMutableDictionaryRef},
    number::{CFNumberRef, CFNumberType, kCFNumberSInt64Type},
    string::{CFStringEncoding, CFStringRef, kCFStringEncodingUTF8},
};
use libc::{KERN_SUCCESS, c_char, c_void, mach_port_t};
use std::{ffi::CString, ptr};

/// Safe wrapper for IOKit iterator
struct IOIterator {
    handle: io_iterator_t,
}

impl IOIterator {
    /// Create an iterator over the currently registered block devices.
    fn for_block_storage() -> Option<Self> {
        // SAFETY: IOServiceMatching is called with a valid C string
        let matching = unsafe { IOServiceMatching(c"IOBlockStorageDriver".as_ptr()) };
        if matching.is_null() {
            return None;
        }

        let mut handle: io_iterator_t = 0;
        // SAFETY: IOServiceGetMatchingServices is called with valid parameters
        let result = unsafe { IOServiceGetMatchingServices(0, matching, &mut handle) };

        if result != KERN_SUCCESS {
            if handle != 0 {
                // SAFETY: handle is valid from IOServiceGetMatchingServices
                unsafe { IOObjectRelease(handle) };
            }
            return None;
        }

        Some(Self { handle })
    }
}

impl Iterator for IOIterator {
    type Item = IOObject;

    /// Advance the registry iterator and take ownership of the next service.
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: handle is guaranteed to be valid from constructor
        let entry = unsafe { IOIteratorNext(self.handle) };
        if entry == 0 {
            None
        } else {
            Some(IOObject { handle: entry })
        }
    }
}

impl Drop for IOIterator {
    /// Release the owned system reference once.
    fn drop(&mut self) {
        if self.handle != 0 {
            // SAFETY: handle is guaranteed to be valid from constructor
            unsafe { IOObjectRelease(self.handle) };
        }
    }
}

/// Safe wrapper for IOKit object
struct IOObject {
    handle: io_object_t,
}

impl Drop for IOObject {
    /// Release the owned system reference once.
    fn drop(&mut self) {
        if self.handle != 0 {
            // SAFETY: handle is guaranteed to be valid from IOIteratorNext
            unsafe { IOObjectRelease(self.handle) };
        }
    }
}

/// Read aggregate byte counts, ignoring unavailable devices.
pub(super) fn read_disk_counters() -> Option<(u64, u64)> {
    let iterator = IOIterator::for_block_storage()?;

    let mut total_read = 0u64;
    let mut total_write = 0u64;

    let mut found = false;
    for entry in iterator {
        if let Some((read, write)) = read_entry_bytes(entry.handle) {
            found = true;
            total_read = total_read.saturating_add(read);
            total_write = total_write.saturating_add(write);
        }
    }

    found.then_some((total_read, total_write))
}

/// Safe wrapper for CoreFoundation types
struct CFRef {
    ptr: CFTypeRef,
}

impl CFRef {
    /// Copy the property dictionary of the supplied registry entry.
    fn from_registry_entry(entry: io_registry_entry_t) -> Option<Self> {
        let mut properties: CFMutableDictionaryRef = ptr::null_mut();
        // SAFETY: IORegistryEntryCreateCFProperties is called with valid parameters
        let result =
            unsafe { IORegistryEntryCreateCFProperties(entry, &mut properties, ptr::null(), 0) };

        if result != KERN_SUCCESS || properties.is_null() {
            None
        } else {
            Some(Self {
                ptr: properties as CFTypeRef,
            })
        }
    }

    /// Borrow the registry properties while their owner is alive.
    fn as_dict(&self) -> CFDictionaryRef {
        self.ptr as CFDictionaryRef
    }
}

impl Drop for CFRef {
    /// Release the owned system reference once.
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: ptr is guaranteed to be valid from constructor
            unsafe { CFRelease(self.ptr) };
        }
    }
}

/// Read total bytes transferred by this storage service.
fn read_entry_bytes(entry: io_registry_entry_t) -> Option<(u64, u64)> {
    let properties = CFRef::from_registry_entry(entry)?;

    let stats_dict = get_dict_value(properties.as_dict(), "Statistics")?;
    let bytes_read = get_number(stats_dict, "Bytes (Read)")?;
    let bytes_write = get_number(stats_dict, "Bytes (Write)")?;

    Some((bytes_read, bytes_write))
}

/// Borrow the nested statistics dictionary for the specified key.
fn get_dict_value(dict: CFDictionaryRef, key: &str) -> Option<CFDictionaryRef> {
    let cf_key = CFString::new(key)?;
    let mut value: *const c_void = ptr::null();

    // SAFETY: CFDictionaryGetValueIfPresent is called with valid dictionary and key
    let success = unsafe { CFDictionaryGetValueIfPresent(dict, cf_key.as_ptr(), &mut value) };

    if success == 0 || value.is_null() {
        None
    } else {
        Some(value as CFDictionaryRef)
    }
}

/// Convert the numeric property for this key to a nonnegative byte count.
fn get_number(dict: CFDictionaryRef, key: &str) -> Option<u64> {
    let cf_key = CFString::new(key)?;
    let mut value: *const c_void = ptr::null();

    // SAFETY: CFDictionaryGetValueIfPresent is called with valid dictionary and key
    let success = unsafe { CFDictionaryGetValueIfPresent(dict, cf_key.as_ptr(), &mut value) };

    if success == 0 || value.is_null() {
        return None;
    }

    let mut raw: i64 = 0;
    // SAFETY: CFNumberGetValue is called with valid number reference and buffer
    let ok = unsafe {
        CFNumberGetValue(
            value as CFNumberRef,
            kCFNumberSInt64Type as CFNumberType,
            &mut raw as *mut _ as *mut c_void,
        )
    };

    if ok == 0 {
        None
    } else {
        Some(raw.max(0) as u64)
    }
}

/// Safe wrapper for CFString
struct CFString {
    ptr: CFStringRef,
}

impl CFString {
    /// Create an owned UTF-8 Core Foundation key from the input string.
    fn new(value: &str) -> Option<Self> {
        let cstring = CString::new(value).ok()?;
        // SAFETY: CFStringCreateWithCString is called with valid C string and encoding
        let ptr = unsafe {
            CFStringCreateWithCString(
                ptr::null(),
                cstring.as_ptr(),
                kCFStringEncodingUTF8 as CFStringEncoding,
            )
        };

        if ptr.is_null() {
            None
        } else {
            Some(Self { ptr })
        }
    }

    /// Borrow a pointer to this key for dictionary lookup.
    fn as_ptr(&self) -> *const c_void {
        self.ptr as *const c_void
    }
}

impl Drop for CFString {
    /// Release the owned system reference once.
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: ptr is guaranteed to be valid from constructor
            unsafe { CFRelease(self.ptr as CFTypeRef) };
        }
    }
}

#[allow(non_camel_case_types)]
type io_object_t = mach_port_t;
#[allow(non_camel_case_types)]
type io_iterator_t = io_object_t;
#[allow(non_camel_case_types)]
type io_registry_entry_t = io_object_t;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    unsafe fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    unsafe fn IOServiceGetMatchingServices(
        master_port: mach_port_t,
        matching: CFMutableDictionaryRef,
        existing: *mut io_iterator_t,
    ) -> libc::kern_return_t;
    unsafe fn IOIteratorNext(iterator: io_iterator_t) -> io_object_t;
    unsafe fn IOObjectRelease(object: io_object_t) -> libc::kern_return_t;
    unsafe fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        properties: *mut CFMutableDictionaryRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> libc::kern_return_t;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    unsafe fn CFStringCreateWithCString(
        alloc: CFAllocatorRef,
        c_str: *const c_char,
        encoding: CFStringEncoding,
    ) -> CFStringRef;
    unsafe fn CFDictionaryGetValueIfPresent(
        dict: CFDictionaryRef,
        key: *const c_void,
        value: *mut *const c_void,
    ) -> Boolean;
    unsafe fn CFNumberGetValue(
        number: CFNumberRef,
        the_type: CFNumberType,
        value_ptr: *mut c_void,
    ) -> Boolean;
}
