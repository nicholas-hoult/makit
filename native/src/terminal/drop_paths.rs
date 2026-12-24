//! Drag files from Finder into the terminal → insert their paths on the command line (TS version `src/dropPaths.ts`, test vectors copied from `test-drop-paths.ts`).
//!
//! GPUI's `ExternalPaths` hands us `PathBuf`s directly, so there's no need to decode `file://` from `text/uri-list` as in a WebView;
//! the parsing functions are ported anyway (for URLs from the pasteboard / other sources later); the quoting and joining rules are what's actually used.
//!
//! Why test it separately: two kinds of edge cases — percent-decoding and whether to quote. A bug isn't "ugly", it inserts something wrong into the user's command line.
//! Quoting **deliberately uses a blacklist**: non-ASCII is an ordinary character in the shell, and a whitelist would quote every Chinese file name.

/// One line → absolute path; returns None if it isn't a file (dragging in a web link also yields a uri-list, and http can't be inserted as a path)
pub fn file_url_to_path(raw: &str) -> Option<String> {
    // Per RFC 2483 a uri-list is CRLF-separated, so the trailing \r has to be stripped
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with('/') {
        return Some(s.to_string());
    }
    if s.len() < 7 || !s[..7].eq_ignore_ascii_case("file://") {
        return None;
    }
    let mut rest = &s[7..];
    // file:///path and file://localhost/path are both valid; the latter needs the host stripped
    if rest.len() >= 10 && rest[..10].eq_ignore_ascii_case("localhost/") {
        rest = &rest[9..];
    }
    if !rest.starts_with('/') {
        return None;
    }
    decode_uri_component(rest)
}

/// Same as JS `decodeURIComponent`: any bad percent-encoding (`%zz`, a truncated `%E6`, a result that isn't UTF-8) fails —
/// better to insert nothing than a half-decoded path
fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Quote a path by POSIX rules: if it contains shell metacharacters (whitespace, `|&;<>()$\`\\"'*?[]{}~!#`), wrap the whole thing in single quotes,
/// writing a single quote itself as `'\''`
pub fn quote_for_shell(path: &str) -> String {
    let special = |c: char| c.is_whitespace() || "|&;<>()$`\\\"'*?[]{}~!#".contains(c);
    if !path.chars().any(special) {
        return path.to_string();
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

/// Extract all file paths from drag data: `text/uri-list` first (skipping `#` comments, CRLF-tolerant),
/// falling back to `text/plain` only if that yields nothing; deduplicated by path
pub fn parse_dropped_paths(uri_list: &str, plain: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let collect = |blob: &str, out: &mut Vec<String>| {
        for line in blob.split('\n') {
            // RFC 2483: lines starting with # are comments
            if line.trim().starts_with('#') {
                continue;
            }
            if let Some(p) = file_url_to_path(line) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    };
    collect(uri_list, &mut out);
    // uri-list is preferred; text/plain is read only when it yields nothing, so the same files aren't parsed twice
    if out.is_empty() {
        collect(plain, &mut out);
    }
    out
}

/// Build the text to write to the PTY: quote each path as needed, join with spaces, one trailing space (Terminal.app / iTerm2 convention). Empty → empty string
pub fn format_paths_for_terminal(paths: &[String]) -> String {
    if paths.is_empty() {
        return String::new();
    }
    paths.iter().map(|p| quote_for_shell(p)).collect::<Vec<_>>().join(" ") + " "
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn file_urls() {
        assert_eq!(file_url_to_path("file:///Users/me/a.txt"), p("/Users/me/a.txt"));
        assert_eq!(file_url_to_path("file:///Users/me/My%20File.txt"), p("/Users/me/My File.txt"), "空格是 %20，必须解码");
        assert_eq!(file_url_to_path("file:///Users/me/%E6%96%87%E6%A1%A3.txt"), p("/Users/me/文档.txt"), "中文文件名");
        assert_eq!(file_url_to_path("file://localhost/Users/me/a.txt"), p("/Users/me/a.txt"), "file://localhost/… 也合法");
        assert_eq!(file_url_to_path("file:///a.txt\r"), p("/a.txt"), "行尾的 CRLF 要吃掉");
        assert_eq!(file_url_to_path("/Users/me/a.txt"), p("/Users/me/a.txt"), "有些来源直接给裸路径");
        assert_eq!(file_url_to_path("https://example.com/x"), None, "http 链接不是路径");
        assert_eq!(file_url_to_path("  "), None, "空串");
        assert_eq!(file_url_to_path("file://"), None, "file:// 后面没有路径");
        assert_eq!(file_url_to_path("file:///a%zz"), None, "坏的百分号编码返回 None");
    }

    #[test]
    fn quoting() {
        assert_eq!(quote_for_shell("/Users/me/a.txt"), "/Users/me/a.txt", "普通路径不加引号");
        assert_eq!(quote_for_shell("/Users/me/My File.txt"), "'/Users/me/My File.txt'", "带空格必须加引号");
        assert_eq!(quote_for_shell("/Users/me/文档.txt"), "/Users/me/文档.txt", "中文路径不加引号");
        assert_eq!(quote_for_shell("/Users/me/it's.txt"), "'/Users/me/it'\\''s.txt'", "单引号用 '\\'' 拼接");
        assert_eq!(quote_for_shell("/Users/me/a$b"), "'/Users/me/a$b'");
        assert_eq!(quote_for_shell("/Users/me/a&b"), "'/Users/me/a&b'");
        assert_eq!(quote_for_shell("/Users/me/a!b"), "'/Users/me/a!b'", "! 是交互式 shell 的历史展开");
        assert_eq!(quote_for_shell("/Users/me/a*b"), "'/Users/me/a*b'");
        assert_eq!(quote_for_shell("/Users/me/a\nb"), "'/Users/me/a\nb'", "换行也是空白");
        assert_eq!(quote_for_shell("/Users/me/a-b_c.1,2@3=4"), "/Users/me/a-b_c.1,2@3=4", "这些常见字符不必加引号");
    }

    #[test]
    fn parse_and_format() {
        let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_dropped_paths("file:///a.txt\r\nfile:///b.txt", ""), v(&["/a.txt", "/b.txt"]));
        assert_eq!(parse_dropped_paths("# comment\r\nfile:///a.txt", ""), v(&["/a.txt"]), "# 开头是注释");
        assert_eq!(parse_dropped_paths("", "/Users/me/a.txt"), v(&["/Users/me/a.txt"]), "uri-list 空时退回 text/plain");
        assert_eq!(parse_dropped_paths("file:///a.txt\nfile:///a.txt", ""), v(&["/a.txt"]), "去重");
        assert_eq!(parse_dropped_paths("", ""), Vec::<String>::new());
        assert_eq!(parse_dropped_paths("https://example.com/", ""), Vec::<String>::new(), "网页链接 → 空");
        assert_eq!(format_paths_for_terminal(&v(&["/a.txt"])), "/a.txt ");
        assert_eq!(format_paths_for_terminal(&v(&["/a.txt", "/b.txt"])), "/a.txt /b.txt ");
        assert_eq!(format_paths_for_terminal(&v(&["/a b.txt", "/c.txt"])), "'/a b.txt' /c.txt ");
        assert_eq!(format_paths_for_terminal(&[]), "");
    }
}
