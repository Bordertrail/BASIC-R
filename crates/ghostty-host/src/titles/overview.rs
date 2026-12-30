use super::*;
#[repr(C)]
struct Layer {
    view: *mut c_void,
    frame: [f32; 4],
    clip: [f32; 4],
}
pub fn leaving_document(w: &Window) {
    unsafe extern "C" {
        fn wb_leaving_document(ptr: *mut c_void);
    }
    if let Some(host) = host(w) {
        unsafe { wb_leaving_document(host) }
    }
}
unsafe extern "C" {
    fn wb_overview_start(ptr: *mut c_void) -> bool;
    fn wb_overview_preparing(ptr: *mut c_void) -> bool;
    fn wb_overview_page(
        ptr: *mut c_void,
        name: *const c_char,
        rgba: *const u8,
        width: u32,
        height: u32,
        original_width: u32,
        original_height: u32,
        header: f64,
        layers: *const Layer,
        count: usize,
    ) -> bool;
    fn wb_overview_show(ptr: *mut c_void, ready: bool);
    fn wb_overview_close(ptr: *mut c_void) -> bool;
    fn wb_overview_poll(ptr: *mut c_void, valid: bool) -> isize;
}
pub fn start(w: &Window) -> bool {
    host(w).is_some_and(|p| unsafe { wb_overview_start(p) })
}
pub fn preparing(w: &Window) -> bool {
    host(w).is_some_and(|p| unsafe { wb_overview_preparing(p) })
}
pub fn page(w: &Window, name: &str, active: bool, header: f32) -> bool {
    let (Some(host), Ok(name)) = (host(w), CString::new(name)) else {
        return false;
    };
    if active {
        return unsafe {
            wb_overview_page(
                host,
                name.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0.,
                std::ptr::null(),
                0,
            )
        };
    }
    let Ok((image, [width, height])) = w.render_thumbnail(1000) else {
        return false;
    };
    w.with_native_view_frames(|native| {
        let rect = |r: gpui::Bounds<gpui::ScaledPixels>| {
            [r.origin.x.0, r.origin.y.0, r.size.width.0, r.size.height.0]
        };
        let layers = native
            .iter()
            .map(|(view, p)| Layer {
                view: view.as_ptr(),
                frame: rect(p.bounds),
                clip: rect(p.content_mask.bounds),
            })
            .collect::<Vec<_>>();
        unsafe {
            wb_overview_page(
                host,
                name.as_ptr(),
                image.as_ptr(),
                image.width(),
                image.height(),
                width,
                height,
                header.into(),
                layers.as_ptr(),
                layers.len(),
            )
        }
    })
}
pub fn present(w: &Window, ready: bool) {
    if let Some(p) = host(w) {
        unsafe { wb_overview_show(p, ready) }
    }
}
pub fn close(w: &Window) -> bool {
    host(w).is_some_and(|p| unsafe { wb_overview_close(p) })
}
pub enum Choice {
    Cancel,
    New,
    Select(usize),
    Close(usize),
}
pub fn poll(w: &Window, valid: bool) -> Option<Choice> {
    let cmd = host(w).map_or(-2, |p| unsafe { wb_overview_poll(p, valid) });
    match cmd {
        -1 => None,
        -2 => Some(Choice::Cancel),
        -3 => Some(Choice::New),
        n if n <= -4 => Some(Choice::Close(n.abs_diff(-4))),
        n => Some(Choice::Select(n as usize)),
    }
}
