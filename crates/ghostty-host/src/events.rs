use super::*;
use std::sync::{Arc, Mutex};
use workbench_services::watch::Changes;
type Buffer = Mutex<Changes>;
use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

unsafe extern "C" {
    fn wb_events_start(path: *const c_char, buffer: *const c_void) -> *mut c_void;
    fn wb_events_status(handle: *mut c_void) -> i32;
    fn wb_events_stop(handle: *mut c_void);
}

#[unsafe(no_mangle)]
extern "C" fn wb_events_release(buffer: *const Buffer) {
    // Native dealloc returns exactly the strong reference handed to start.
    drop(unsafe { Arc::from_raw(buffer) });
}

#[unsafe(no_mangle)]
extern "C" fn wb_project_event(buffer: *const Buffer, root: *const c_char, name: *const c_char) {
    // The stream context retains WBEvents, which retains this buffer.
    let mut changes = unsafe { &*buffer }
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if root.is_null() || name.is_null() {
        changes.rescan();
        return;
    }
    // FSEvents and the native root string live for the entire callback.
    let root = OsStr::from_bytes(unsafe { CStr::from_ptr(root) }.to_bytes());
    let name = OsStr::from_bytes(unsafe { CStr::from_ptr(name) }.to_bytes());
    if let Ok(path) = Path::new(name).strip_prefix(root) {
        changes.record(path);
    }
}

pub struct Events(NonNull<c_void>, Arc<Buffer>);

impl Events {
    pub fn new(root: &Path) -> Option<Self> {
        let path = CString::new(root.as_os_str().as_bytes()).ok()?;
        let buffer = Arc::new(Buffer::default());
        // The adapter copies the path and consumes one reference even on failure.
        NonNull::new(unsafe {
            wb_events_start(path.as_ptr(), Arc::into_raw(buffer.clone()).cast())
        })
        .map(|handle| Self(handle, buffer))
    }

    pub fn take_change(&self) -> Option<Changes> {
        // This handle stays retained until Drop.
        if unsafe { wb_events_status(self.0.as_ptr()) } < 0 {
            return None;
        }
        Some(std::mem::take(
            &mut *self.1.lock().unwrap_or_else(|e| e.into_inner()),
        ))
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        // Transfer our sole retained handle to the serial shutdown queue.
        unsafe { wb_events_stop(self.0.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread, time::Duration};
    #[test]
    fn detects_deep_write_and_handles_immediate_close() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let dir = root.join("一级/二级/三级");
        fs::create_dir_all(&dir).unwrap();
        for _ in 0..8 {
            drop(Events::new(&root).unwrap());
        }
        let events = Events::new(&root).unwrap();
        let wait = |target: &str| {
            (0..80).any(|_| {
                thread::sleep(Duration::from_millis(50));
                events
                    .take_change()
                    .expect("stream unavailable")
                    .affects(Path::new(target))
            })
        };
        assert!(wait(""), "stream startup");
        thread::sleep(Duration::from_millis(400));
        events.take_change();
        fs::write(dir.join("数据"), "内容").unwrap();
        assert!(wait("一级/二级/三级/数据"), "nested change");
        fs::write(root.join("staged"), "# updated\n").unwrap();
        fs::rename(root.join("staged"), root.join("updated.md")).unwrap();
        assert!(wait("updated.md"), "atomic write");
    }
}
