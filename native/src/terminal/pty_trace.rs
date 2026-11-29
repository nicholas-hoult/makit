//! 取证用的 pty 原始输出追踪（只在设了 `MAKIT_PTY_TRACE=<文件>` 时写，默认关，正常运行零开销）。
//!
//! 为什么要它：右侧终端「整屏刷一下」有两种来源，makit 自己重建 / resize 触发（SIGWINCH 让 TUI 整屏重画），
//! 或者会话里的 Claude Code 主动输出了清屏序列。两者从屏幕上分不出来，要对着 pty 字节的时间戳看。
//! 这里的判定函数是纯函数，单独测；错了的后果是取证结论错，所以必须有测试。

/// 一段字节里出现过的整屏相关控制序列
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct ClearFlags {
    /// `ESC[2J`：清整屏
    pub clear_screen: bool,
    /// `ESC[3J`：清回滚
    pub clear_scrollback: bool,
    /// `ESC[?1049h` / `ESC[?1049l`：进出备用屏（全屏 TUI 常用）
    pub alt_screen: bool,
    /// `ESC[H` 或 `ESC[1;1H`：光标回左上角（整屏重写的常见前奏）
    pub cursor_home: bool,
}

/// 扫描一段 pty 输出，返回其中出现过的整屏相关序列
pub fn clear_flags(bytes: &[u8]) -> ClearFlags {
    let mut f = ClearFlags::default();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' {
            // CSI：参数字节 0x30..=0x3f，中间字节 0x20..=0x2f，终结字节 0x40..=0x7e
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

    /// 写进追踪文件时的简短标记，如 `2J,H`；没有则 `-`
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

/// 追踪文件（`MAKIT_PTY_TRACE`）。进程内只打开一次；没设环境变量时整体是空操作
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

/// 写一行：`<毫秒时间戳> <内容>`。时间用 unix 毫秒，和 perf.log 对得上（同一台机器）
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
        // 普通文字、颜色、光标移到别的位置、清一行（ESC[2K 不是整屏）都不算
        assert_eq!(clear_flags(b"hello \x1b[31mred\x1b[0m \x1b[5;10H \x1b[2K"), ClearFlags::default());
    }

    #[test]
    fn sequence_split_across_reads_is_not_seen_by_a_single_read_check() {
        // 设计上按单次读取判定：跨读取边界的序列会漏掉（取证时宁可漏、不编造），这条把行为钉住
        assert_eq!(clear_flags(b"\x1b[2").clear_screen, false);
    }
}
