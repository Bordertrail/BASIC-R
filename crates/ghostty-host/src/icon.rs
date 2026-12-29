//! File access for the native icon renderer. Never consult another app's preferences.
use std::{
    ffi::{CStr, c_char, c_void},
    fs::File,
    io::Read,
    path::PathBuf,
};

fn bytes(name: &str) -> Option<Vec<u8>> {
    let path = if name.is_empty() {
        std::env::home_dir()?.join("Library/Application Support/dev.rustworkbench.app/BASIC-R.icns")
    } else if let Some(path) = name.strip_prefix("~/") {
        std::env::home_dir()?.join(path)
    } else {
        PathBuf::from(name)
    };
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let mut data = Vec::new();
    data.try_reserve_exact(usize::try_from(meta.len()).ok()?)
        .ok()?;
    file.take(meta.len()).read_to_end(&mut data).ok()?;
    (data.len() as u64 == meta.len()).then_some(data)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wb_custom_icon(
    name: *const c_char,
    context: *mut c_void,
    copy: extern "C" fn(*mut c_void, *const u8, usize),
) {
    if name.is_null() {
        return;
    }
    // The bridge supplies a NUL-terminated UTF-8 path and copies bytes synchronously.
    if let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str()
        && let Some(data) = bytes(name)
    {
        copy(context, data.as_ptr(), data.len());
    }
}

#[test]
fn icon_path_and_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("图标 🌿.png");
    let name = file.to_str().unwrap();
    assert!(bytes("relative.png").is_none());
    assert!(bytes(tmp.path().to_str().unwrap()).is_none());
    assert!(bytes(name).is_none());
    std::fs::write(&file, b"first").unwrap();
    assert_eq!(bytes(name).unwrap(), b"first");
    std::fs::write(&file, b"second").unwrap();
    assert_eq!(bytes(name).unwrap(), b"second");
}
