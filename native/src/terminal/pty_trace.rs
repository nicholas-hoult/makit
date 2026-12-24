//! Forensic tracing of raw pty output (written only when `MAKIT_PTY_TRACE=<file>` is set; off by default, zero cost in normal runs).
//!
//! Why: a full-screen "flash" in the right-hand terminal has two possible sources — makit itself rebuilding / resizing (SIGWINCH makes the TUI redraw everything),
//! or the Claude Code session actively emitting a clear-screen sequence. The two look the same on screen; you have to check pty byte timestamps.
//! The detection function here is pure and tested separately; a bug would mean wrong forensic conclusions, so it must have tests.

/// Full-screen-related control sequences seen in a chunk of bytes
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct ClearFlags {
    /// `ESC[2J`: clear the whole screen
    pub clear_screen: bool,
    /// `ESC[3J`: clear scrollback
    pub clear_scrollback: bool,
    /// `ESC[?1049h` / `ESC[?1049l`: enter / leave the alternate screen (common in fullscreen TUIs)
    pub alt_screen: bool,
    /// `ESC[H` or `ESC[1;1H`: cursor to top-left (a common prelude to a full-screen rewrite)
    pub cursor_home: bool,
}

/// Scan a chunk of pty output and return the full-screen-related sequences seen in it
pub fn clear_flags(bytes: &[u8]) -> ClearFlags {
    let mut f = ClearFlags::default();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' {
            // CSI: parameter bytes 0x30..=0x3f, intermediate bytes 0x20..=0x2f, final byte 0x40..=0x7e
            let start = i + 2;
            let mut j = start;
            while j < bytes.len() && (0x30..=0x3f).contains(&bytes[j]) {
                j += 1;
            }
            let params = &bytes[start..j];
            while j < bytes.len() && (0x20..=0x2f).contains(&bytes[j]) {
                j += 1;
            }
            if j < bytes.len() && (0x40..=0x7e).contains(&bytes[j]) {
                match (bytes[j], params) {
                    (b'J', b"2") => f.clear_screen = true,
                    (b'J', b"3") => f.clear_scrollback = true,
                    (b'h' | b'l', b"?1049") => f.alt_screen = true,
                    (b'H', b"" | b"1;1") => f.cursor_home = true,
                    _ => {}
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    f
}

impl ClearFlags {
    pub fn any(&self) -> bool {
        self.clear_screen || self.clear_scrollback || self.alt_screen || self.cursor_home
    }

    /// Short tag written to the trace file, e.g. `2J,H`; `-` if none
    pub fn label(&self) -> String {
        let mut v = Vec::new();
        if self.clear_screen {
            v.push("2J");
        }
        if self.clear_scrollback {
            v.push("3J");
        }
        if self.alt_screen {
            v.push("alt");
        }
        if self.cursor_home {
            v.push("H");
        }
        if v.is_empty() { "-".to_string() } else { v.join(",") }
    }
}

/// The trace file (`MAKIT_PTY_TRACE`). Opened once per process; everything is a no-op when the env var isn't set
static TRACE_FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();

fn trace_file() -> Option<&'static std::sync::Mutex<std::fs::File>> {
    TRACE_FILE
        .get_or_init(|| {
            let path = std::env::var_os("MAKIT_PTY_TRACE")?;
            std::fs::OpenOptions::new().create(true).append(true).open(path).ok().map(std::sync::Mutex::new)
        })
        .as_ref()
}

pub fn enabled() -> bool {
    trace_file().is_some()
}

/// Write one line: `<ms timestamp> <content>`. Time is unix milliseconds, so it lines up with perf.log (same machine)
pub fn log(line: &str) {
    let Some(f) = trace_file() else { return };
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    if let Ok(mut f) = f.lock() {
        use std::io::Write;
        let _ = writeln!(f, "{ms} {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_clear_screen() {
        assert!(clear_flags(b"abc\x1b[2Jdef").clear_screen);
    }

    #[test]
    fn detects_clear_scrollback() {
        assert!(clear_flags(b"\x1b[3J").clear_scrollback);
    }

    #[test]
    fn detects_alt_screen_enter_and_leave() {
        assert!(clear_flags(b"\x1b[?1049h").alt_screen);
        assert!(clear_flags(b"\x1b[?1049l").alt_screen);
    }

    #[test]
    fn detects_cursor_home_forms() {
        assert!(clear_flags(b"\x1b[H").cursor_home);
        assert!(clear_flags(b"\x1b[1;1H").cursor_home);
    }

    #[test]
    fn plain_text_and_other_sequences_are_not_flagged() {
        // Plain text, colors, moving the cursor elsewhere, clearing a line (ESC[2K isn't full-screen) don't count
        assert_eq!(clear_flags(b"hello \x1b[31mred\x1b[0m \x1b[5;10H \x1b[2K"), ClearFlags::default());
    }

    #[test]
    fn sequence_split_across_reads_is_not_seen_by_a_single_read_check() {
        // By design detection is per read: a sequence split across reads is missed (for forensics, better to miss than invent); this pins the behavior
        assert_eq!(clear_flags(b"\x1b[2").clear_screen, false);
    }
}
