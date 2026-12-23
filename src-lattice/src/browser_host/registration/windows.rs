use super::*;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
};

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

fn location(family: BrowserFamily) -> Vec<u16> {
    let browser = match family {
        BrowserFamily::Chrome => r"Google\Chrome",
        BrowserFamily::Edge => r"Microsoft\Edge",
        BrowserFamily::Firefox => r"Mozilla",
    };
    wide(OsStr::new(&format!(
        r"Software\{browser}\NativeMessagingHosts\{HOST_NAME}"
    )))
}

fn open(root: HKEY, path: &[u16], rights: u32) -> Result<Option<Key>, Failure> {
    let mut handle = null_mut();
    match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, rights, &mut handle) } {
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => Ok(Some(Key(handle))),
        _ => Err(Failure::Storage),
    }
}

fn owns(key: &Key, expected: &[u16]) -> bool {
    let mut kind = 0;
    let mut bytes = std::mem::size_of_val(expected) as u32;
    let mut data = vec![0u16; expected.len()];
    let result = unsafe {
        RegQueryValueExW(
            key.0,
            null(),
            null_mut(),
            &mut kind,
            data.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    result == ERROR_SUCCESS
        && kind == REG_SZ
        && bytes as usize == std::mem::size_of_val(expected)
        && data == expected
}

pub(super) fn status(manifest: &Manifest) -> Registration {
    let path = location(manifest.family);
    let expected = wide(manifest.path.as_os_str());
    match open(HKEY_CURRENT_USER, &path, KEY_QUERY_VALUE) {
        Ok(Some(key)) if owns(&key, &expected) => return Registration::Registered,
        Ok(None) => {}
        _ => return Registration::Occupied,
    }
    for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            if !matches!(open(root, &path, KEY_QUERY_VALUE | view), Ok(None)) {
                return Registration::Occupied;
            }
        }
    }
    Registration::Available
}

pub(super) fn update(manifest: &Manifest, enable: bool) -> Result<(), Failure> {
    let path = location(manifest.family);
    let expected = wide(manifest.path.as_os_str());
    let rights = KEY_QUERY_VALUE | KEY_SET_VALUE;
    if enable {
        let mut handle = null_mut();
        let mut disposition = 0;
        if unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null_mut(),
                REG_OPTION_NON_VOLATILE,
                rights,
                null(),
                &mut handle,
                &mut disposition,
            )
        } != ERROR_SUCCESS
        {
            return Err(Failure::Storage);
        }
        let key = Key(handle);
        if disposition != REG_CREATED_NEW_KEY {
            return Err(Failure::Conflict);
        }
        let bytes = std::mem::size_of_val(expected.as_slice()) as u32;
        if unsafe { RegSetValueExW(key.0, null(), 0, REG_SZ, expected.as_ptr().cast(), bytes) }
            != ERROR_SUCCESS
        {
            remove_empty(&key, &path);
            return Err(Failure::Storage);
        }
    } else {
        let key = open(HKEY_CURRENT_USER, &path, rights)?.ok_or(Failure::Conflict)?;
        if !owns(&key, &expected) {
            return Err(Failure::Conflict);
        }
        if unsafe { RegDeleteValueW(key.0, null()) } != ERROR_SUCCESS {
            return Err(Failure::Storage);
        }
        remove_empty(&key, &path);
    }
    Ok(())
}

fn remove_empty(key: &Key, path: &[u16]) {
    let mut values = 0;
    let mut children = 0;
    let code = unsafe {
        RegQueryInfoKeyW(
            key.0,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut children,
            null_mut(),
            null_mut(),
            &mut values,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    if code == ERROR_SUCCESS && values == 0 && children == 0 {
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr());
        }
    }
}
