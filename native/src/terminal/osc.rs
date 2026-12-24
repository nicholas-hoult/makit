//! Streaming recognition of OSC 7 (the shell reporting its current directory) (parity checklist invariant 17).
//!
//! alacritty_terminal's parser doesn't handle OSC 7 (it just drops it), so the byte stream read from the PTY first goes through this scanner
//! (`ScanningPty` in `pty.rs` wraps alacritty's tty), which recognizes `ESC ] 7 ; file://host/path (BEL | ESC \)`,
//! decodes the path, and passes the original bytes on to alacritty unchanged. On the shell side core's `prepare_zsh_integration` (ZDOTDIR) emits it
//! in both chpwd and precmd.
//!
//! Why test it separately: how many bytes a PTY read returns is random, and an OSC 7 is often split between two reads; a bug shows up as
//! "after cd, ⌘-clicking a relative path opens the file under the old directory", which is hard to notice in the UI.

/// Maximum bytes collected for one OSC (keeps bad data from growing the buffer without bound)
const MAX_OSC: usize = 4096;

#[derive(Default)]
pub struct Osc7Scanner {
    state: State,
    buf: Vec<u8>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    #[default]
    Ground,
    Esc,
    /// Inside an OSC, collecting the body
    Osc,
    /// Hit ESC inside the OSC body (possibly the start of ST)
    OscEsc,
}

impl Osc7Scanner {
    /// Feed a chunk of bytes, returning the OSC 7 directories (decoded) completed within it
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in bytes {
            self.state = match (self.state, b) {
                (State::Ground, 0x1b) => State::Esc,
                (State::Ground, _) => State::Ground,
                (State::Esc, b']') => {
                    self.buf.clear();
                    State::Osc
                }
                (State::Esc, 0x1b) => State::Esc,
                (State::Esc, _) => State::Ground,
                (State::Osc, 0x07) => {
                    self.finish(&mut out);
                    State::Ground
                }
                (State::Osc, 0x1b) => State::OscEsc,
                (State::Osc, b) => {
                    if self.buf.len() < MAX_OSC {
                        self.buf.push(b);
                    }
                    State::Osc
                }
                // ESC \ = ST, normal end; ESC followed by anything else = the OSC was interrupted, treat it as the start of a new escape sequence
                (State::OscEsc, b'\\') => {
                    self.finish(&mut out);
                    State::Ground
                }
                (State::OscEsc, b']') => {
                    self.buf.clear();
                    State::Osc
                }
                (State::OscEsc, _) => State::Ground,
            };
        }
        out
    }

    fn finish(&mut self, out: &mut Vec<String>) {
        if self.buf.len() < MAX_OSC {
            if let Some(rest) = self.buf.strip_prefix(b"7;") {
                if let Some(p) = std::str::from_utf8(rest).ok().and_then(osc7_path) {
                    out.push(p);
                }
            }
        }
        self.buf.clear();
    }
}

/// OSC 7 body (after `7;`) → directory. Only the `file:` scheme is accepted, percent-decoded (same as the TS version's `decodeURIComponent(pathname)`)
pub fn osc7_path(payload: &str) -> Option<String> {
    let u = url::Url::parse(payload).ok()?;
    if u.scheme() != "file" {
        return None;
    }
    // `file://host` with no path after it: url fills in a "/", but that's not a directory the shell actually reported
    let after_host = payload.get("file://".len()..)?;
    if !after_host.contains('/') {
        return None;
    }
    let p = percent_encoding::percent_decode_str(u.path()).decode_utf8().ok()?.into_owned();
    (!p.is_empty()).then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bel_and_st_terminators() {
        let mut s = Osc7Scanner::default();
        assert_eq!(s.feed(b"abc\x1b]7;file://mac/Users/me/p\x07def"), vec!["/Users/me/p".to_string()]);
        assert_eq!(s.feed(b"\x1b]7;file://mac/tmp/a%20b\x1b\\"), vec!["/tmp/a b".to_string()], "ESC \\ 结束 + 百分号解码");
        assert_eq!(s.feed(b"\x1b]7;file://mac/Users/%E4%B8%AD\x07"), vec!["/Users/中".to_string()], "中文目录");
    }

    #[test]
    fn split_across_reads() {
        let mut s = Osc7Scanner::default();
        let all = b"\x1b]7;file://h/Users/me/proj\x1b\\";
        let mut got = Vec::new();
        for chunk in all.chunks(3) {
            got.extend(s.feed(chunk));
        }
        assert_eq!(got, vec!["/Users/me/proj".to_string()], "一条 OSC 7 被切成好几次读");
    }

    #[test]
    fn ignores_other_osc_and_junk() {
        let mut s = Osc7Scanner::default();
        assert!(s.feed(b"\x1b]0;title\x07\x1b]2;x\x1b\\\x1b[31mred\x1b[0m").is_empty(), "标题等别的 OSC 不管");
        assert!(s.feed(b"\x1b]7;http://x/y\x07").is_empty(), "不是 file: 不认");
        assert!(s.feed(b"\x1b]7;notaurl\x07").is_empty());
        // An overlong bad OSC doesn't grow the buffer without bound, and recognition still works afterwards
        let mut junk = b"\x1b]7;file://h/".to_vec();
        junk.extend(std::iter::repeat_n(b'a', 10_000));
        junk.push(0x07);
        assert!(s.feed(&junk).is_empty());
        assert_eq!(s.feed(b"\x1b]7;file://h/ok\x07"), vec!["/ok".to_string()]);
    }

    #[test]
    fn payload_parsing() {
        assert_eq!(osc7_path("file://host/Users/me"), Some("/Users/me".into()));
        assert_eq!(osc7_path("file:///Users/me"), Some("/Users/me".into()), "没有 host");
        assert_eq!(osc7_path("file://host"), None, "空路径不算");
    }
}
