//! Entry point of `makit-statusline` (#340). See the crate docs for what it does.
//!
//! Whatever happens, this exits 0: Claude Code shows a status line's output only when the command exits 0, so a bug in the
//! helper must not blank the user's status line.

use std::io::{Read, Write};

fn main() {
    let mut input = Vec::new();
    let _ = std::io::stdin().take(makit_statusline::MAX_STDIN).read_to_end(&mut input);
    let env = makit_statusline::Env::from_process();
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| makit_statusline::run(&input, &env))).unwrap_or_default();
    let stdout = std::io::stdout();
    let mut stdout = stdout.lock();
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
}
