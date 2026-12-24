//! Regression test for output backpressure (Tauri version #229: without backpressure a `yes` flood grew memory without bound and Ctrl-C queued for 2 minutes).
//!
//! The GPUI version's reader thread is alacritty's EventLoop: it parses whatever it reads (on the same thread, holding the Term lock) and stops reading
//! when parsing falls behind, so once the kernel PTY buffer fills `yes` blocks on write. So in theory backpressure comes for free -- this measures it
//! with a real PTY + real `yes` instead of reasoning: flood for 3 seconds, see how much process memory grew and how long the child takes to exit after Ctrl-C.
//! The UI thread is not involved (one thread drains the event channel as usual); what is measured is the "parse + buffer" chain itself.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as AlacEvent, Notify, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty;
use futures::channel::mpsc::unbounded;

use super::{Listener, TermSize};

fn rss_kb(pid: u32) -> u64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0)
}

#[test]
fn yes_flood_has_backpressure_and_ctrl_c_is_fast() {
    let (tx, mut rx) = unbounded();
    let term = Arc::new(FairMutex::new(Term::new(
        Config { scrolling_history: super::size::SCROLLBACK, ..Config::default() },
        &TermSize { cols: 120, rows: 40 },
        Listener(tx.clone()),
    )));
    // One thread drains the event channel (playing the UI thread's role); records when the child exits and the Wakeup count
    let exited_at: Arc<Mutex<Option<Instant>>> = Arc::default();
    let wakeups = Arc::new(Mutex::new(0u64));
    let (e2, w2) = (exited_at.clone(), wakeups.clone());
    let drain = std::thread::spawn(move || loop {
        match rx.try_recv() {
            Ok(AlacEvent::Wakeup) => *w2.lock().unwrap() += 1,
            Ok(AlacEvent::ChildExit(_) | AlacEvent::Exit) => {
                e2.lock().unwrap().get_or_insert(Instant::now());
            }
            Ok(_) => {}
            Err(e) if e.is_closed() => break,
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
        if e2.lock().unwrap().is_some() {
            break;
        }
    });
    // exec yes: yes itself is the session leader / foreground process group, so ^C becomes SIGINT via the line discipline and hits it directly
    let options = tty::Options {
        shell: Some(tty::Shell::new("/bin/sh".into(), vec!["-c".into(), "exec yes".into()])),
        working_directory: None,
        drain_on_exit: false,
        env: Default::default(),
    };
    let ws = WindowSize { num_lines: 40, num_cols: 120, cell_width: 8, cell_height: 16 };
    let pty = tty::new(&options, ws, 0).expect("PTY");
    let pid = pty.child().id();
    let el = EventLoop::new(term.clone(), Listener(tx), pty, false, false).expect("event loop");
    let notifier = Notifier(el.channel());
    let _io = el.spawn();

    let me = std::process::id();
    std::thread::sleep(Duration::from_millis(500));
    let rss0 = rss_kb(me);
    std::thread::sleep(Duration::from_secs(3));
    let rss1 = rss_kb(me);
    let sent = Instant::now();
    notifier.notify(&b"\x03"[..]);
    // When the child exits (parsing is slow in debug builds: the output left in the kernel buffer is parsed first, only then the exit event)
    let deadline = Instant::now() + Duration::from_secs(10);
    while exited_at.lock().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    let latency = exited_at.lock().unwrap().map(|t| t.duration_since(sent));
    let _ = notifier.0.send(Msg::Shutdown);
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    let _ = drain.join();
    let grew_mb = (rss1 as f64 - rss0 as f64) / 1024.0;
    eprintln!(
        "[背压] yes 刷 3 秒：进程 RSS {:.1}MB → {:.1}MB（涨 {grew_mb:.1}MB），Wakeup {} 次；Ctrl-C → 子进程退出 {:?}",
        rss0 as f64 / 1024.0,
        rss1 as f64 / 1024.0,
        wakeups.lock().unwrap(),
        latency
    );
    let latency = latency.expect("Ctrl-C 之后 10 秒内子进程没退出 —— 输入被输出饿死了（#229）");
    assert!(latency < Duration::from_secs(1), "Ctrl-C 到退出 {latency:?}，应远小于 1 秒");
    assert!(grew_mb < 64.0, "刷 3 秒内存涨了 {grew_mb:.1}MB —— 没有背压");
}
