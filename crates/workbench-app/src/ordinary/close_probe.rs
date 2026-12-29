//! Drives only the windows and /bin/cat surfaces created by the isolated fixture.
use super::*;
use ghostty_host::titles::{self, fixture_window_alert as click};
impl Workbench {
    pub(crate) fn probe_window_close(
        &mut self,
        step: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let host = w.window_handle().window_id();
        let peers = projects::all_windows(cx)
            .into_iter()
            .filter(|h| h.window_id() != host)
            .collect::<Vec<_>>();
        match step {
            0 => {
                if !self.shells[0].busy() {
                    return false;
                }
                self.act(Op::Close, w, cx);
                return true;
            }
            1 => return self.modal == Some(Modal::Close) && click(w, 1, 1),
            2 => {
                if self.modal.is_some() || titles::attached_sheet(w) {
                    return false;
                }
                self.new_window(false, w, cx);
                return true;
            }
            19 => {
                if !peers.is_empty() || !self.shells[0].busy() {
                    return false;
                }
                eprintln!(
                    "Window alerts project=true all=true background=true cancel=true review=true retained=true direct=true"
                );
                w.remove_window();
                return true;
            }
            _ => {}
        }
        let (count, index) = match step {
            3..=5 | 14..=16 => (1, 0),
            12 => (2, 1),
            13 if peers.len() == 1 => (1, 0),
            _ => (2, 2),
        };
        if peers.len() != count {
            return false;
        }
        peers.into_iter().any(|h|h.update(cx,|s,w,cx|{
            if s.mode!=Mode::Ordinary || titles::tab_index(w)!=index || !s.shells[0].busy() {return false;}
            let free=s.modal.is_none() && !titles::attached_sheet(w);
            match step {
                3 if free => {s.request_close(true,w,cx);true}
                4 => matches!(s.modal,Some(Modal::CloseGroup{all:true,..})) && click(w,3,1),
                5 if free => {
                    s.shells[0].set_tab_title("后台终端😀");
                    s.poll_titles(w,cx);
                    s.new_window(true,w,cx);
                    true
                }
                6 if free => titles::test_close_callbacks(w,false),
                7 => matches!(s.modal,Some(Modal::NativeTabs(page_close::Scope::Single,..))) && click(w,4,0),
                8 | 10 | 17 if free => titles::test_close_callbacks(w,true),
                9 | 11 | 18 => {
                    matches!(&s.modal,Some(Modal::CloseGroup{all:false,running,..}) if running.len()==2)
                        && click(w,2,match step {9=>2,11=>0,_=>1})
                }
                12 => matches!(&s.modal,Some(Modal::ReviewTab(q)) if q.len()==1) && click(w,1,0),
                13 if count==1 => matches!(&s.modal,Some(Modal::ReviewTab(q)) if q.is_empty()) && click(w,1,1),
                14 if free => s.shells[0].probe(c"保留输入😀",c"后台终端",true),
                15 if free => s.shells[0].probe(c"保留输入😀",c"后台终端",false),
                16 if free => {s.new_window(true,w,cx);true}
                _=>false,
            }
        }).unwrap_or(false))
    }
}
