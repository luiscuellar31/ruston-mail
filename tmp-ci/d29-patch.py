"""Temporary probe: lets the demo refresh on its own, minimizes the window two
seconds in, and logs each automatic refresh and that `logic` still runs."""
import pathlib
import sys

p = pathlib.Path(sys.argv[1])
s = p.read_text()


def rep(old, new):
    global s
    assert s.count(old) == 1, old
    s = s.replace(old, new)


rep("""            && self.app.mailbox().is_some()
            && !self.app.is_demo();""", """            && self.app.mailbox().is_some();""")
rep("""            self.dispatch(Message::AutoRefreshMailbox, context);""",
    """            eprintln!(
                "D29 auto refresh at {now:.1}s, minimized: {:?}, focused: {focused}",
                context.input(|input| input.viewport().minimized)
            );
            self.dispatch(Message::AutoRefreshMailbox, context);""")
rep("""        let now = self.clock();
        self.refresh_automatically(now, context);""", """        let now = self.clock();
        {
            use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
            static MINIMIZED: AtomicBool = AtomicBool::new(false);
            static LAST_LOG: AtomicU64 = AtomicU64::new(0);
            if now < 2.0 {
                context.request_repaint_after(std::time::Duration::from_secs(3));
            } else if !MINIMIZED.swap(true, Ordering::Relaxed) {
                eprintln!("D29 minimizing at {now:.1}s");
                context.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            let tens = (now / 30.0) as u64;
            if tens > LAST_LOG.swap(tens, Ordering::Relaxed) {
                eprintln!(
                    "D29 logic at {now:.1}s, minimized: {:?}",
                    context.input(|input| input.viewport().minimized)
                );
            }
        }
        self.refresh_automatically(now, context);""")
p.write_text(s)
print("patched")
