//! Wiring only: real implementations of the seams, then `app::main`.

use std::io::IsTerminal;

use copilot_pace::app::{self, Io, Terminal};
use copilot_pace::args::Env;
use copilot_pace::system::{GhRunner, SystemClock, ThreadSleeper, resolve_width};

struct Tty {
    columns: Option<String>,
}

impl Terminal for Tty {
    fn width(&self) -> Option<usize> {
        // SAFETY: TIOCGWINSZ only writes into the provided winsize struct.
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
        resolve_width(
            ok.then_some(usize::from(ws.ws_col)),
            self.columns.as_deref(),
        )
    }
}

fn main() {
    let stdout = std::io::stdout();
    let env = Env::from_lookup(|k| std::env::var(k).ok(), stdout.is_terminal());
    let terminal = Tty {
        columns: std::env::var("COLUMNS").ok(),
    };
    let mut io = Io {
        runner: &GhRunner::default(),
        clock: &SystemClock,
        sleeper: &mut ThreadSleeper,
        terminal: &terminal,
        out: &mut stdout.lock(),
        err: &mut std::io::stderr(),
    };
    let code = app::main(std::env::args_os(), &env, &mut io, None);
    std::process::exit(code);
}
