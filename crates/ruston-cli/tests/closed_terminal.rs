//! Close the terminal the interface is open in, as closing its window does.
#![cfg(unix)]

use rustix::io::{FdFlags, fcntl_setfd};
use rustix::process::{Pid, Signal, kill_process};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// The demo's interface in a terminal of its own, once it has drawn, and the
/// terminal's other end.
fn open_interface() -> (Child, File) {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    // An interface that held this end too would keep its terminal open.
    fcntl_setfd(&master, FdFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let terminal = File::options()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let size = Winsize {
        ws_row: 30,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&terminal, size).unwrap();
    let interface = Command::new(env!("CARGO_BIN_EXE_ruston-cli"))
        .arg("--demo")
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    let mut master = File::from(master);
    let (mut drawn, mut read) = (Vec::new(), [0; 4096]);
    while !String::from_utf8_lossy(&drawn).contains("Inbox") {
        let count = master.read(&mut read).unwrap();
        assert!(count > 0, "the interface ended before it drew");
        drawn.extend_from_slice(&read[..count]);
    }
    (interface, master)
}

#[test]
fn closing_the_terminal_ends_the_interface_as_quitting_does() {
    // Whether the interface is reading the terminal as it closes is a matter
    // of chance, so many close, each after a few keys.
    let mut open: Vec<_> = (0..24)
        .map(|_| {
            let (interface, mut master) = open_interface();
            master.write_all(b"jjj").unwrap();
            drop(master);
            // The system sends it to what runs in a terminal that closes,
            // which here is no terminal of the interface's session.
            kill_process(Pid::from_child(&interface), Signal::HUP).unwrap();
            interface
        })
        .collect();
    let limit = Instant::now() + Duration::from_secs(20);
    let ended: Vec<_> = open
        .iter_mut()
        .map(|interface| {
            loop {
                if let Some(status) = interface.try_wait().unwrap() {
                    break Some(status);
                }
                if Instant::now() > limit {
                    interface.kill().unwrap();
                    interface.wait().unwrap();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
        .collect();
    let stuck = ended.iter().filter(|status| status.is_none()).count();
    let killed = ended
        .iter()
        .flatten()
        .filter(|status| status.signal().is_some())
        .count();
    assert_eq!((stuck, killed), (0, 0), "still open, and ended by a signal");
}
