use super::*;
use std::sync::{Arc, Mutex, TryLockError};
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
extern "C" fn wb_project_events(
    buffer: *const Buffer,
    root: *const c_char,
    names: *const *const c_char,
    count: usize,
) {
    // The stream context retains WBEvents, which retains this buffer.
    let mut changes = unsafe { &*buffer }
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if root.is_null() || names.is_null() || count > 16_384 {
        changes.rescan();
        return;
    }
    // FSEvents lends exactly count pointers and their strings for this
    // synchronous callback. Only relative owned paths enter the buffer.
    let root = OsStr::from_bytes(unsafe { CStr::from_ptr(root) }.to_bytes());
    for &name in unsafe { std::slice::from_raw_parts(names, count) } {
        if changes.needs_full_scan() {
            break;
        }
        if name.is_null() {
            changes.rescan();
            break;
        }
        let name = OsStr::from_bytes(unsafe { CStr::from_ptr(name) }.to_bytes());
        if let Ok(path) = Path::new(name).strip_prefix(root) {
            changes.record(path);
        }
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
        // Never block the UI behind a large checkout or package install.
        // The stream owns the pending changes until a subsequent poll.
        let mut changes = match self.1.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => return Some(Changes::default()),
        };
        Some(std::mem::take(&mut *changes))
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

    fn batch(paths: impl IntoIterator<Item = String>) -> Changes {
        let owned: Vec<_> = paths
            .into_iter()
            .map(|s| CString::new(s).unwrap())
            .collect();
        let names: Vec<_> = owned.iter().map(|s| s.as_ptr()).collect();
        let changes = Buffer::default();
        wb_project_events(&changes, c"/root".as_ptr(), names.as_ptr(), names.len());
        changes.into_inner().unwrap()
    }

    #[test]
    fn large_installs_preserve_only_relevant_events_including_the_final_source_edit() {
        let changes = batch(
            (0..2048)
                .map(|i| format!("/root/lib/node_modules/dep/{i}"))
                .chain([
                    "/root/.git/objects/ee/abc".into(),
                    "/root-neighbor/file".into(),
                    "/root/中文/源码.rs".into(),
                ]),
        );
        assert!(changes.affects(Path::new("中文/源码.rs")));
        assert!(!changes.affects(Path::new("other.rs")));
        assert_eq!(changes.names().paths().unwrap().len(), 1);
        let generated = batch((0..700).map(|i| format!("/root/target/{i}")));
        assert!(generated.names().paths().is_none());
        assert!(generated.is_empty());
        assert!(!generated.needs_full_scan());
        assert!(batch((0..700).map(|i| format!("/root/{i}.rs"))).needs_full_scan());
    }

    #[test]
    fn invalid_batch_is_rescanned_and_never_dereferenced() {
        for n in [0, 1, 16_385] {
            let changes = Buffer::default();
            let bad = std::ptr::null();
            let names = if n == 0 { std::ptr::null() } else { &bad };
            wb_project_events(&changes, c"/root".as_ptr(), names, n);
            assert!(changes.into_inner().unwrap().needs_full_scan());
        }
    }

    #[test]
    fn busy_stream_defers_invalidation_and_shutdown_releases_the_callback_buffer() {
        let temp = tempfile::tempdir().unwrap();
        let events = Events::new(&temp.path().canonicalize().unwrap()).unwrap();
        let weak = Arc::downgrade(&events.1);
        let mut held = events.1.lock().unwrap();
        held.record(Path::new("queued"));
        assert!(events.take_change().unwrap().is_empty());
        drop(held);
        assert!(events.take_change().unwrap().affects(Path::new("queued")));
        drop(events);
        for _ in 0..100 {
            if weak.upgrade().is_none() {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("FSEvents retained a closed project");
    }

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
