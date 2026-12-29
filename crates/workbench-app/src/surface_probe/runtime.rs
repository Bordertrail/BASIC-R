use super::*;

impl Workbench {
    pub(crate) fn runtime_probe(&mut self, n: u32, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let dir = std::path::PathBuf::from(std::env::var_os("WB_RUNTIME_TEST").unwrap());
        let i = (n - 1) / 5;
        let step = (n - 1) % 5;
        let conf = dir.join(format!("{i}.conf"));
        if !conf.exists() {
            eprintln!("Runtime profiles complete count={i}");
            w.remove_window();
            return true;
        }
        if step == 0 {
            eprintln!("Runtime start i={i}");
            self.surface_config(&std::fs::read_to_string(conf).unwrap(), cx);
            self.open_page(false, w, cx);
            return true;
        }
        let Some(p) = self.pages.current() else {
            return false;
        };
        if (step == 1 && !p.ready()) || p.fixture_pid() == 0 || !p.probe(c"V7", c"IGNORE", false) {
            return false;
        }
        let action = std::fs::read_to_string(dir.join(format!("{i}.action"))).unwrap();
        if step == 1 && !action.is_empty() && !action.starts_with('@') {
            for name in action.lines() {
                let arg = std::ffi::CString::new(name).unwrap();
                assert!(p.fixture_binding(&arg));
            }
        }
        let Some(data) = p.fixture_sample(step, &action) else {
            return false;
        };
        eprintln!(
            "Runtime sample i={i} step={step} data={data:?} grid={:?}",
            p.metrics()
        );
        crate::request_fixture_frame(w, cx);
        true
    }
}
