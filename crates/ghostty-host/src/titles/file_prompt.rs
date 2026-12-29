use super::*;

unsafe extern "C" {
    fn wb_file_prompt(
        host: *mut c_void,
        title: *const c_char,
        initial: *const c_char,
        placeholder: *const c_char,
        ok: *const c_char,
        cancel: *const c_char,
    ) -> *mut c_void;
    fn wb_file_prompt_poll(
        ptr: *mut c_void,
        out: *mut c_void,
        receive: extern "C" fn(*mut c_void, *const u8, usize),
    ) -> bool;
    fn wb_file_prompt_end(ptr: *mut c_void);
    #[cfg(debug_assertions)]
    fn wb_fixture_file_answer(
        ptr: *mut c_void,
        answer: *const c_char,
        label: *const c_char,
    ) -> bool;
}

/// The native alert owns text editing and modal focus. Its response is
/// consumed by the originating workbench after control returns to GPUI.
pub struct FilePrompt(OwnedView);
impl FilePrompt {
    pub fn show(w: &Window, labels: [&str; 4], initial: Option<&str>) -> Option<Self> {
        let [title, placeholder, accept, cancel] = labels.map(CString::new);
        let initial = initial.map(CString::new).transpose().ok()?;
        let (title, placeholder, accept, cancel) =
            (title.ok()?, placeholder.ok()?, accept.ok()?, cancel.ok()?);
        let raw = unsafe {
            wb_file_prompt(
                host(w)?,
                title.as_ptr(),
                initial.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                placeholder.as_ptr(),
                accept.as_ptr(),
                cancel.as_ptr(),
            )
        };
        NonNull::new(raw).map(|p| Self(OwnedView(p)))
    }

    /// None while open, Some(None) on cancellation, including a lost parent.
    pub fn poll(&self) -> Option<Option<String>> {
        let mut text: Option<String> = None;
        unsafe { wb_file_prompt_poll(self.0.0.as_ptr(), utf8_output(&mut text), receive_utf8) }
            .then_some(text)
    }

    #[cfg(debug_assertions)]
    pub fn answer(&self, answer: Option<&str>, label: Option<&CStr>) -> bool {
        let answer = answer.map(|s| CString::new(s).unwrap());
        unsafe {
            wb_fixture_file_answer(
                self.0.0.as_ptr(),
                answer.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                label.map_or(std::ptr::null(), |v| v.as_ptr()),
            )
        }
    }
}
impl Drop for FilePrompt {
    fn drop(&mut self) {
        unsafe { wb_file_prompt_end(self.0.0.as_ptr()) }
    }
}

impl FilePrompt {
    pub fn references(w: &Window, labels: [&str; 5]) -> Option<Self> {
        unsafe extern "C" {
            fn wb_reference_prompt(
                host: *mut c_void,
                title: *const c_char,
                body: *const c_char,
                paths: *const c_char,
                confirm: *const c_char,
                cancel: *const c_char,
            ) -> *mut c_void;
        }
        let [title, body, paths, accept, cancel] = labels.map(CString::new);
        let (title, body, paths, accept, cancel) = (
            title.ok()?,
            body.ok()?,
            paths.ok()?,
            accept.ok()?,
            cancel.ok()?,
        );
        let raw = unsafe {
            wb_reference_prompt(
                host(w)?,
                title.as_ptr(),
                body.as_ptr(),
                paths.as_ptr(),
                accept.as_ptr(),
                cancel.as_ptr(),
            )
        };
        NonNull::new(raw).map(|p| Self(OwnedView(p)))
    }
    #[cfg(debug_assertions)]
    pub fn fixture_references(&self, expected: &str, label: Option<&CStr>, action: i32) -> bool {
        unsafe extern "C" {
            fn wb_fixture_reference_prompt(
                ptr: *mut c_void,
                expected: *const c_char,
                label: *const c_char,
                op: i32,
            ) -> i32;
        }
        let expected = CString::new(expected).unwrap();
        let result = unsafe {
            wb_fixture_reference_prompt(
                self.0.0.as_ptr(),
                expected.as_ptr(),
                label.map_or(std::ptr::null(), |v| v.as_ptr()),
                action,
            )
        };
        assert!(result >= 0, "reference sheet content mismatch");
        result == 1
    }
}
