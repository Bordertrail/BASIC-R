//! Only the disposable workspace's cat and zsh sessions and IPv4 loopback.
use super::*;
use std::{
    fs,
    net::{SocketAddr, TcpListener},
};

struct Endpoint {
    address: SocketAddr,
    listener: Option<TcpListener>,
    original: u64,
}
impl Global for Endpoint {}
impl Workbench {
    pub(crate) fn service_port_probe(
        &mut self,
        n: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use Control::*;
        let t = &self.tools;
        let s = &t.services[0];
        let pane = t.tree.get(0);
        let pid = pane.map(Pane::fixture_pid).unwrap_or_default();
        let starts = self.session.root.join(".front-starts");
        match n {
            1 => {
                let addr = TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap();
                cx.set_global(Endpoint {
                    address: addr,
                    listener: None,
                    original: 0,
                });
                fs::write(
                    self.session.root.join("front.zsh"),
                    r#"trap 'exit 0' INT
print -r -- $$ >> .front-starts
print -r -- "FRONT-LIVE"
while [[ ! -e .fail-service ]]; do /bin/sleep 0.2; done
exit 23
"#,
                )
                .unwrap();
                fs::write(self.session.root.join("basic-workspace.json"),format!(r#"{{"frontend":"exec /bin/zsh -f ./front.zsh","serviceURLs":{{"frontend":"http://{addr}"}}}}"#)).unwrap();
                self.workspace_key(true, w, cx);
            }
            2 => {
                if !t.visible || !t.can_start(0) {
                    return false;
                }
                self.service_action(0, Shell, w, cx);
            }
            3 => {
                if pid == 0 || !pane.is_some_and(|p| p.ready() && p.busy()) {
                    return false;
                }
                cx.global_mut::<Endpoint>().original = pid;
                assert!(pane.unwrap().probe(c"端口测试", c"IGNORE", true));
            }
            4 | 6 | 8 => {
                if s.replace
                    || s.probe.is_some()
                    || !pane.is_some_and(|p| p.probe(c"端口测试", c"IGNORE", false))
                {
                    return false;
                }
                assert!(s.shell && !starts.exists() && s.started.is_none());
                let ep = cx.global_mut::<Endpoint>();
                assert_eq!(pid, ep.original);
                if n == 8 {
                    assert!(s.occupied && t.status_label(0) == tr("端口已被占用"));
                    ep.listener = None;
                }
                self.service_action(0, Start, w, cx);
            }
            5 | 7 | 9 => {
                if !s.replace {
                    return false;
                }
                assert_eq!(pid, cx.global::<Endpoint>().original);
                if n == 7 {
                    let ep = cx.global_mut::<Endpoint>();
                    if ep.listener.is_none() {
                        ep.listener = Some(TcpListener::bind(ep.address).unwrap());
                    }
                }
                let op = if n == 5 {
                    ServicePrompt::TestCancel
                } else {
                    ServicePrompt::TestStart
                };
                if pane.unwrap().service_prompt(w, op).is_some() {
                    return false;
                }
            }
            10 => {
                if s.started.is_none()
                    || !pane.is_some_and(|p| p.probe(c"FRONT-LIVE", c"IGNORE", false))
                {
                    return false;
                }
                assert!(!s.ready && t.status_label(0) == tr("正在启动…"));
                let ep = cx.global_mut::<Endpoint>();
                assert_ne!(pid, ep.original);
                ep.listener = Some(TcpListener::bind(ep.address).unwrap());
            }
            11 => {
                if !s.ready {
                    return false;
                }
                assert_eq!(t.status_label(0), tr("可以连接"));
                cx.global_mut::<Endpoint>().listener = None;
            }
            12 => {
                if s.ready || s.probe.is_some() {
                    return false;
                }
                assert_eq!(t.status_label(0), tr("正在启动…"));
                self.service_action(0, Stop, w, cx);
                assert!(self.tools.services[0].stopping.is_some());
            }
            13 => {
                if s.started.is_some() || s.probe.is_some() || !pane.is_some_and(Pane::exited) {
                    return false;
                }
                assert!(!s.ready && s.probe.is_none() && t.can_start(0));
                assert_eq!(fs::read_to_string(starts).unwrap().lines().count(), 1);
                eprintln!(
                    "Service endpoint cancel=true occupied_after_prompt=true retained=true ready=true lost=true stopped=true once=true"
                );
                self.service_action(0, Start, w, cx);
            }
            14 => {
                if s.started.is_none()
                    || !pane.is_some_and(|p| p.probe(c"FRONT-LIVE", c"IGNORE", false))
                {
                    return false;
                }
                let ep = cx.global_mut::<Endpoint>();
                ep.listener = Some(TcpListener::bind(ep.address).unwrap());
            }
            15 => {
                if !s.ready {
                    return false;
                }
                fs::write(self.session.root.join(".fail-service"), "").unwrap();
            }
            16 => {
                if s.started.is_some() || !s.occupied || !pane.is_some_and(Pane::exited) {
                    return false;
                }
                assert!(s.stopped && !s.ready && t.can_start(0));
                assert_eq!(t.status_label(0), tr("端口已被占用"));
                self.service_action(0, Start, w, cx);
            }
            17 => {
                if s.launch_pending() {
                    return false;
                }
                assert!(s.occupied && s.started.is_none());
                let ep = cx.global_mut::<Endpoint>();
                assert_eq!(
                    ep.listener.as_ref().unwrap().local_addr().unwrap(),
                    ep.address
                );
                ep.listener = None;
            }
            18 => {
                if s.occupied || s.probe.is_some() {
                    return false;
                }
                assert!(s.stopped && !s.ready && t.can_start(0));
                assert_eq!(t.status_label(0), tr("已停止"));
                // The second service exits before its pane is released, when
                // the terminal can no longer report a foreground process.
                let jobs = fs::read_to_string(starts).unwrap();
                let ids: Vec<_> = jobs.lines().map(|p| p.parse::<i32>().unwrap()).collect();
                assert_eq!(ids.len(), 2);
                assert_ne!(ids[0], ids[1]);
                for job in ids {
                    assert!(job > 1);
                    eprintln!("M0 pid={job}");
                }
                eprintln!(
                    "Service exit=23 residual=true restart_blocked=true released=true autostart=false"
                );
                w.remove_window();
            }
            _ => unreachable!(),
        }
        true
    }
}
