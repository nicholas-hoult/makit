//! Link detection in the terminal (#214): local paths, URLs, OSC 8 hyperlinks, and double-click word selection. Ported from the TS `src/terminalLinks.ts`.
//!
//! Why it is tested separately (test vectors copied from `scripts/test-terminal-links.ts`):
//! - URLs used to be not recognized at all, and the path regex cut off part of them (`github.com/a/b` taken as a relative path), so clicking did nothing;
//! - OSC 8 links must decode `file://` into a local path and reject schemes like `javascript:`; getting this wrong is a security issue;
//! - link positions must be computed in terminal cells, and a CJK character takes two cells, so with CJK text before it the underline shifts left;
//! - double-clicking CJK text selects by word, which converts back and forth between terminal cells and string indices; a wrong wide-character count selects the wrong span.
//! In the UI all of these only show up by staring at the terminal.
//!
//! Two convention differences from the TS version (language differences, same behavior):
//! - string indices are **char indices** (TS uses UTF-16 units): an emoji takes two indices in TS and one here;
//! - `RowLink` rows and columns start at 0 (TS keeps the xterm link API's "1-based, end inclusive"); end is still inclusive.
//! - JS `\w` `\d` `\b` are ASCII-only while Rust regex defaults to Unicode, so the regexes always spell out explicit ASCII sets.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

/// Separators for double-click word selection, following the reference terminal's default `selection-word-chars` (the reference product's core, #214).
/// Double-clicking `foo.ts:12` selects only `foo.ts`; `/` and `.` are deliberately excluded so double-clicking a path selects all of it.
pub const WORD_SEPARATORS: &str = " \t'\"│`|:;,()[]{}<>$";

/// Path characters (the JS version's `[\w一-龥.\-]`), plus the full-width brackets 【】（）《》 that show up in file
/// names such as `88-【status】title.md`. They make a sentence that wraps a path (`（see ~/a/b）`) swallow one closing
/// bracket too; `trim_unpaired_closers` takes it off again
const W: &str = r"[A-Za-z0-9_\x{4e00}-\x{9fa5}\x{3010}\x{3011}\x{ff08}\x{ff09}\x{300a}\x{300b}.\-]";
const LC: &str = r"(?::[0-9]+(?::[0-9]+)?)?";

/// Matches local paths (CJK file names + directories supported):
/// 1. Files with an extension: foo.md, 设计稿_TRD.md, src/bar.ts:12:34
/// 2. Absolute or ~ paths (including directories): /Users/me, ~/Pictures
/// 3. Explicit relative paths: ./foo, ../bar
/// 4. ls -F style directories (trailing /): Pictures/. The JS version uses the lookahead `(?=\s|$)`; Rust regex has no lookahead,
///    so the whitespace is consumed with the match and removed afterwards (`trim_lookahead`)
static PATH_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    let wc = r"[A-Za-z0-9_\x{4e00}-\x{9fa5}\x{3010}\x{3011}\x{ff08}\x{ff09}\x{300a}\x{300b}.\-/]";
    Regex::new(&format!(
        r"(?:\.{{0,2}}/|~/)?(?:{W}+/)*{W}+\.[A-Za-z0-9_]+{LC}|(?:/|~/){wc}*{W}{LC}|\.{{1,2}}/{wc}*{W}{LC}|{W}+/(?:\s|$)"
    ))
    .unwrap()
});
/// Paths used to be matched starting mid-token: `private/docs/issue` was cut to `/docs/issue` and even taken as an absolute path
static MID_TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_\x{4e00}-\x{9fa5}.\-/~]$").unwrap());
/// Candidate tokens: split on whitespace and common wrapping symbols
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[^\s'"`()\[\]{}<>,;|]+"#).unwrap());
/// Relative path (at least one slash); segments may contain CJK
static REL_WITH_SLASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^{W}+(?:/{W}+)+/?$")).unwrap());
/// Bare names: ASCII only, at least one letter (excludes 42, &&); CJK words are too common, so they are not accepted
static BARE_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.\-]*[A-Za-z][A-Za-z0-9_.\-]*$").unwrap());
/// URL: up to whitespace, quotes, angle brackets, or CJK (including full-width punctuation). CJK text right next to a URL is common (「打开https://…看看」).
/// `\b` must be ASCII-only: with Unicode semantics there is no word boundary between 「开h」, so URLs adjacent to CJK would not be recognized
static URL_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?-u:\b)https?://[^\s<>"'`\x{3000}-\x{9fff}\x{ff00}-\x{ffef}]+"#).unwrap());
static URL_HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https?://.").unwrap());
static CJK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}]").unwrap());
static LINE_COL_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?::[0-9]+){1,2}$").unwrap());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Url,
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundLink {
    pub kind: LinkKind,
    /// char indices, `end` exclusive
    pub start: usize,
    pub end: usize,
    pub text: String,
    /// Only a candidate that counts once checked on disk (#214): relative directories without a trailing slash (`src/components`), bare names (`docs` in `ls` output).
    /// These look the same as ordinary words or `and/or` and cannot be told apart textually; they are links only if they exist.
    pub verify: bool,
}

/// Excludes obvious fake paths (version numbers, slash commands, pure numbers, etc.)
pub fn is_likely_path(text: &str) -> bool {
    // All digits + dots (version 1.14.1 / IP address)
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return false;
    }
    // Too short (<3 characters)
    if text.chars().count() < 3 {
        return false;
    }
    // /xxx form where xxx has no slash and no extension (slash commands like /reload-plugins)
    if let Some(rest) = text.strip_prefix('/') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return false;
        }
    }
    true
}

/// Parse path text: strip line / column numbers → (path, line, column)
pub fn parse_path_text(text: &str) -> (String, Option<u32>, Option<u32>) {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)(?::([0-9]+)(?::([0-9]+))?)?$").unwrap());
    match RE.captures(text) {
        Some(c) => (
            c[1].to_string(),
            c.get(2).and_then(|m| m.as_str().parse().ok()),
            c.get(3).and_then(|m| m.as_str().parse().ok()),
        ),
        None => (text.to_string(), None, None),
    }
}

/// Resolve a relative path against cwd into an absolute path. `~` is left as is for core's paths_exist / open_path to expand
pub fn resolve_path(text: &str, cwd: &str) -> String {
    if text.starts_with('/') || text.starts_with("~/") || text == "~" {
        return text.to_string();
    }
    let base = cwd.trim_end_matches('/');
    if let Some(rest) = text.strip_prefix("./") {
        return format!("{base}/{rest}");
    }
    if text.starts_with("../") {
        let mut parts: Vec<&str> = base.split('/').collect();
        let mut rest = text;
        while let Some(r) = rest.strip_prefix("../") {
            parts.pop();
            rest = r;
        }
        return format!("{}/{rest}", parts.join("/"));
    }
    format!("{base}/{text}")
}

/// Resolves `text` against the first base directory in which it exists (#300). The agent writes relative paths against
/// its own working directory, which can differ from the one the shell reported (the agent changes directory internally),
/// so one base is not enough. When it exists nowhere, the answer is the first base's, as before.
pub fn resolve_with_bases(text: &str, bases: &[&str], mut exists: impl FnMut(&str) -> bool) -> String {
    let mut first: Option<String> = None;
    for base in bases {
        let abs = resolve_path(text, base);
        if exists(&abs) {
            return abs;
        }
        first.get_or_insert(abs);
    }
    first.unwrap_or_else(|| resolve_path(text, ""))
}

/// Strip trailing punctuation and unpaired closing brackets from a URL: the `).` in 「(见 https://x.com/a).」 is not part of the URL, while Wikipedia-style paired brackets stay
fn trim_url(u: &str) -> &str {
    let mut s = u;
    while let Some(last) = s.chars().last() {
        if ".,;:!?'\"".contains(last) {
            s = &s[..s.len() - last.len_utf8()];
            continue;
        }
        let open = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        if let Some(open) = open {
            if s.matches(last).count() > s.matches(open).count() {
                s = &s[..s.len() - 1];
                continue;
            }
        }
        break;
    }
    s
}

/// Drops full-width closing brackets at the end of a path that have no opener inside it: the `）` in `（see ~/a/b）`
/// belongs to the sentence, while the pair in `~/a/【draft】` stays
fn trim_unpaired_closers(s: &str) -> &str {
    let mut s = s;
    while let Some(last) = s.chars().last() {
        let open = match last {
            '】' => '【',
            '）' => '（',
            '》' => '《',
            _ => break,
        };
        if s.matches(last).count() > s.matches(open).count() {
            s = &s[..s.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    s
}

/// Find URLs and local paths in a line of text, returning char indices (`end` exclusive).
/// URLs take priority: path matches overlapping a URL are dropped. Without URL detection, `github.com/a/b` used to be taken as a relative path and clicking did nothing.
pub fn find_links(text: &str) -> Vec<FoundLink> {
    // byte index → char index
    let mut char_at: Vec<usize> = vec![0; text.len() + 1];
    let mut ci = 0;
    for (bi, ch) in text.char_indices() {
        for k in 0..ch.len_utf8() {
            char_at[bi + k] = ci;
        }
        ci += 1;
    }
    char_at[text.len()] = ci;

    let mut out: Vec<FoundLink> = Vec::new();
    for m in URL_REGEX.find_iter(text) {
        let t = trim_url(m.as_str());
        if URL_HEAD.is_match(t) {
            out.push(FoundLink {
                kind: LinkKind::Url,
                start: char_at[m.start()],
                end: char_at[m.start() + t.len()],
                text: t.to_string(),
                verify: false,
            });
        }
    }
    let overlaps = |out: &[FoundLink], s: usize, e: usize| out.iter().any(|l| s < l.end && e > l.start);

    // Definite paths: with an extension, starting with absolute / ~ / ./, or directories with a trailing slash
    for m in PATH_REGEX.find_iter(text) {
        let raw = trim_unpaired_closers(m.as_str().trim_end_matches(|c: char| c.is_whitespace()));
        let (bs, be) = (m.start(), m.start() + raw.len());
        if !is_likely_path(raw) {
            continue;
        }
        // Matches starting mid-token do not count
        if let Some(prev) = text[..bs].chars().last() {
            if MID_TOKEN.is_match(prev.encode_utf8(&mut [0u8; 4])) {
                continue;
            }
        }
        let (s, e) = (char_at[bs], char_at[be]);
        if overlaps(&out, s, e) {
            continue;
        }
        out.push(FoundLink { kind: LinkKind::Path, start: s, end: e, text: raw.to_string(), verify: false });
    }

    // Candidates: relative directories, bare names; need a disk check
    for t in TOKEN.find_iter(text) {
        let raw = t.as_str().trim_end_matches(['.', ':']);
        if raw.chars().count() < 2 || raw.chars().all(|c| c.is_ascii_digit() || "/.:-".contains(c)) {
            continue;
        }
        if !REL_WITH_SLASH.is_match(raw) && !BARE_NAME.is_match(raw) {
            continue;
        }
        let (s, e) = (char_at[t.start()], char_at[t.start() + raw.len()]);
        if overlaps(&out, s, e) {
            continue;
        }
        out.push(FoundLink { kind: LinkKind::Path, start: s, end: e, text: raw.to_string(), verify: true });
    }
    out.sort_by_key(|l| l.start);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Osc8Target {
    Url(String),
    File(String),
}

/// Where an OSC 8 hyperlink (a link a program embeds in its output) points. Only http / https and `file://` are allowed;
/// everything else (`javascript:` and the like) is rejected, since the address comes from program output and must not be opened blindly.
pub fn osc8_target(uri: &str) -> Option<Osc8Target> {
    let u = url::Url::parse(uri).ok()?;
    match u.scheme() {
        "http" | "https" => Some(Osc8Target::Url(uri.to_string())),
        "file" => {
            let path = percent_encoding::percent_decode_str(u.path()).decode_utf8().ok()?.into_owned();
            (!path.is_empty()).then_some(Osc8Target::File(path))
        }
        _ => None,
    }
}

/// One cell in a terminal row: wide characters (CJK, emoji) take two cells, the second has `width == 0` and no character
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub chars: String,
    pub width: u8,
}

impl Cell {
    pub fn new(chars: impl Into<String>, width: u8) -> Self {
        Self { chars: chars.into(), width }
    }
}

/// Join a row of cells into a string, also giving "which cell the i-th char of the string is in".
/// Link positions used to take the string index as the column; a CJK character takes two cells, so with CJK text before it the underline shifted left.
pub fn cells_to_text(cells: &[Cell]) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut col_of = Vec::new();
    for (col, c) in cells.iter().enumerate() {
        if c.width == 0 {
            continue;
        }
        let ch = if c.chars.is_empty() { " " } else { c.chars.as_str() };
        for k in ch.chars() {
            text.push(k);
            col_of.push(col);
        }
    }
    (text, col_of)
}

/// Does `next` continue `prev` because the *program* wrapped a long token (a real newline plus an indent, no wrap flag
/// on the terminal row)? Returns how many leading cells of `next` are that indent.
///
/// Claude Code does this to its reply text: a long path is cut at the right edge and the rest goes on the next row
/// after a two-space indent. The test is deliberately narrow, because a wrong join glues unrelated rows into one link:
/// the last word of `prev` must be at least `MIN_TAIL` cells long and reach the right edge (one empty column is
/// allowed only when the first character of `next` is a wide one that did not fit), and `next` must start with
/// 1..=`MAX_INDENT` spaces followed by something. No indent means no join, so `ls` columns that happen to fill the
/// row stay apart.
pub fn hard_wrap_indent(prev: &[Cell], next: &[Cell]) -> Option<usize> {
    const MIN_TAIL: usize = 8;
    const MAX_INDENT: usize = 8;
    let blank = |c: &Cell| c.width > 0 && c.chars.trim().is_empty();
    let last = prev.iter().rposition(|c| c.width > 0 && !c.chars.trim().is_empty())?;
    let end = last + prev[last].width.max(1) as usize - 1;
    let gap = prev.len() - 1 - end;
    // the word that touches the edge, in cells (a wide character's second cell counts too)
    let tail = prev[..=last].iter().rev().take_while(|c| !blank(c)).count();
    if tail < MIN_TAIL {
        return None;
    }
    let indent = next.iter().take_while(|c| blank(c)).count();
    if !(1..=MAX_INDENT).contains(&indent) {
        return None;
    }
    let first = next.get(indent).filter(|c| c.width > 0 && !c.chars.trim().is_empty())?;
    match gap {
        0 => Some(indent),
        1 if first.width == 2 => Some(indent),
        _ => None,
    }
}

/// Turns the first `n` cells of a continuation row into cells without a character, so the text of the joined rows
/// reads straight through (`cells_to_text` skips them) while every cell keeps its place for the underline
pub fn blank_indent(cells: &mut [Cell], n: usize) {
    for c in cells.iter_mut().take(n) {
        *c = Cell::new("", 0);
    }
}

/// Segmenter: takes text and returns a list of (start char index, word). The real implementation is in `segment.rs` (macOS system segmentation)
pub type Segmenter<'a> = &'a dyn Fn(&str) -> Vec<(usize, String)>;

/// Word selection when double-clicking CJK text (#214): if the clicked cell is CJK, use the segmenter to find its word and return (start cell, cell count) to select;
/// for anything else return None and fall back to the default separator rule. The segmenter is injected; tests use a fixed segmentation.
pub fn cjk_word_range(cells: &[Cell], col: usize, segment: Segmenter) -> Option<(usize, usize)> {
    let mut base = col;
    if base > 0 && cells.get(base).map(|c| c.width == 0).unwrap_or(false) {
        base -= 1; // clicked the right half of a wide character
    }
    let cell = cells.get(base)?;
    if !CJK.is_match(&cell.chars) {
        return None;
    }
    let (text, col_of) = cells_to_text(cells);
    let i = col_of.iter().position(|&c| c == base)?;
    let (idx, seg) = segment(&text).into_iter().find(|(idx, seg)| i >= *idx && i < idx + seg.chars().count())?;
    let start_col = col_of[idx];
    let last_col = col_of[idx + seg.chars().count() - 1];
    let w = cells.get(last_col).map(|c| c.width).filter(|&w| w > 0).unwrap_or(1) as usize;
    Some((start_col, last_col + w - start_col))
}

/// The cells of one terminal row; `y` is the row number in the buffer
#[derive(Clone, Debug)]
pub struct Row {
    pub y: i32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLink {
    pub kind: LinkKind,
    pub text: String,
    pub verify: bool,
    /// (column, row), 0-based; end inclusive
    pub start: (usize, i32),
    pub end: (usize, i32),
    /// Start cell and cell count in the joined cell sequence (used for double-click selection)
    pub start_cell: usize,
    pub cells: usize,
}

/// Find links in one whole logical line (a line displayed wrapped over several rows, passed in order), converting positions via cells back to rows and columns.
/// Detection used to be per row, so a URL wrapped onto the next row was split in two and neither part was recognized (user feedback 2026-09-25).
pub fn row_links(rows: &[Row]) -> Vec<RowLink> {
    let mut cells: Vec<Cell> = Vec::new();
    let mut pos: Vec<(usize, i32)> = Vec::new();
    for r in rows {
        for (x, c) in r.cells.iter().enumerate() {
            cells.push(c.clone());
            pos.push((x, r.y));
        }
    }
    let (text, col_of) = cells_to_text(&cells);
    find_links(&text)
        .into_iter()
        .filter(|l| l.end > l.start)
        .map(|l| {
            let start_cell = col_of[l.start];
            let last_cell = col_of[l.end - 1];
            let w = cells.get(last_cell).map(|c| c.width).filter(|&w| w > 0).unwrap_or(1) as usize;
            let end_cell = last_cell + w - 1;
            RowLink {
                kind: l.kind,
                text: l.text,
                verify: l.verify,
                start: pos[start_cell],
                end: pos[end_cell.min(pos.len() - 1)],
                start_cell,
                cells: end_cell - start_cell + 1,
            }
        })
        .collect()
}

/// When a double-click lands on a link (URL or path), select the whole link, across any number of rows (user feedback 2026-09-25: double-clicking a wrapped URL did not select it).
/// `col`, `row` are the clicked cell (row is the buffer row number); returns (start column, start row, cell count).
/// Returns None when not on a link, falling back to the other rules (CJK by word, the rest by separators).
pub fn link_selection_at(rows: &[Row], col: usize, row: i32) -> Option<(usize, i32, usize)> {
    let mut offset = 0;
    let mut hit: Option<usize> = None;
    for r in rows {
        if r.y == row {
            let mut h = offset + col;
            if col > 0 && r.cells.get(col).map(|c| c.width == 0).unwrap_or(false) {
                h -= 1;
            }
            hit = Some(h);
            break;
        }
        offset += r.cells.len();
    }
    let hit = hit?;
    // Only definite links count: candidates (bare names, relative directories) cannot be told to be paths without a disk check, so double-clicking them uses separator selection
    // (`/` is not a separator, so `src/components` is still selected as a whole)
    let link = row_links(rows).into_iter().find(|l| !l.verify && hit >= l.start_cell && hit < l.start_cell + l.cells)?;
    // A path is selected up to the file name, without the trailing `:line:col`: double-clicking is for getting a usable path, and `foo.ts:12` pasted into cd / open does not work.
    // Line and column numbers are ASCII, one cell per character, so subtract by character count
    let suffix = match link.kind {
        LinkKind::Path => LINE_COL_SUFFIX.find(&link.text).map(|m| m.as_str().len()).unwrap_or(0),
        LinkKind::Url => 0,
    };
    Some((link.start.0, link.start.1, link.cells - suffix))
}

/// Cache of whether candidate paths exist: hovering a row checks a batch, so the disk is not rescanned within 5 seconds; a directory just created / deleted shows up at most 5 seconds late.
/// Cleared entirely past 2000 entries (same as the TS terminalLinkInstall.ts). The caller passes the time (milliseconds), which keeps tests easy
#[derive(Default)]
pub struct ExistCache {
    map: HashMap<String, (bool, f64)>,
}

pub const EXIST_TTL_MS: f64 = 5000.0;
pub const EXIST_CACHE_MAX: usize = 2000;

impl ExistCache {
    /// Returns which of these paths exist. `check` is the real disk check (at most 200 at a time, see core `paths_exist`)
    pub fn existing(&mut self, paths: &[String], now_ms: f64, check: impl FnOnce(Vec<String>) -> Vec<bool>) -> Vec<bool> {
        if self.map.len() > EXIST_CACHE_MAX {
            self.map.clear();
        }
        let mut need: Vec<String> = Vec::new();
        for p in paths {
            let fresh = self.map.get(p).map(|(_, at)| now_ms - at <= EXIST_TTL_MS).unwrap_or(false);
            if !fresh && !need.contains(p) {
                need.push(p.clone());
            }
        }
        if !need.is_empty() {
            let res = check(need.clone());
            for (i, p) in need.into_iter().enumerate() {
                self.map.insert(p, (res.get(i).copied().unwrap_or(false), now_ms));
            }
        }
        paths.iter().map(|p| self.map.get(p).map(|(ok, _)| *ok).unwrap_or(false)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists only **definite** links; candidates needing a disk check (verify) are not links and are tested separately with cand() in the "directory" group below
    fn texts(s: &str) -> Vec<String> {
        find_links(s)
            .into_iter()
            .filter(|l| !l.verify)
            .map(|l| format!("{}:{}", if l.kind == LinkKind::Url { "url" } else { "path" }, l.text))
            .collect()
    }
    fn cand(s: &str) -> Vec<String> {
        find_links(s).into_iter().map(|l| format!("{}{}", l.text, if l.kind == LinkKind::Path && l.verify { "?" } else { "" })).collect()
    }
    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn urls() {
        assert_eq!(texts("see https://github.com/a/b and src/foo.ts:12"), v(&["url:https://github.com/a/b", "path:src/foo.ts:12"]), "网址和路径各认各的");
        assert_eq!(texts("https://example.com/docs/x.md"), v(&["url:https://example.com/docs/x.md"]), "网址不会再被路径正则切走一截");
        assert_eq!(texts("(见 https://x.com/a)."), v(&["url:https://x.com/a"]), "句尾标点和外层括号不算进网址");
        assert_eq!(texts("https://en.wikipedia.org/wiki/A_(b)"), v(&["url:https://en.wikipedia.org/wiki/A_(b)"]), "网址里配对的括号保留");
        assert_eq!(texts("打开https://x.com/a看看"), v(&["url:https://x.com/a"]), "紧挨着中文也能切干净");
        let pos: Vec<(usize, usize)> = find_links("x https://a.io y").iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(pos, vec![(2, 14)], "位置是字符串下标（https://a.io 共 12 个字符）");
    }

    /// Full-width brackets in file names (`88-【方案中】标题.md`, `说明（草稿）.md`, `《指南》.md`): the path character
    /// set used to reject them, so the path was cut at `88-`; on screen the underline covered only the first half
    /// and a click opened a path that does not exist
    #[test]
    fn full_width_brackets_in_file_names() {
        assert_eq!(
            texts("Update(~/p/private/docs/issue/88-【方案中】存储模式与多端同步.md)"),
            v(&["path:~/p/private/docs/issue/88-【方案中】存储模式与多端同步.md"]),
            "a 【status】 inside the file name"
        );
        assert_eq!(texts("看 说明（草稿）.md 吧"), v(&["path:说明（草稿）.md"]), "full-width parentheses");
        assert_eq!(texts("《指南》v2.md"), v(&["path:《指南》v2.md"]), "title marks");
        // A full-width bracket that wraps the path in a sentence is not part of it
        assert_eq!(texts("（见 ~/a/b）"), v(&["path:~/a/b"]), "an outer closing parenthesis is not part of the path");
        assert_eq!(texts("【~/docs/x】"), v(&["path:~/docs/x"]), "an outer closing bracket is not part of the path");
        assert_eq!(texts("~/a/【草稿】"), v(&["path:~/a/【草稿】"]), "a matched pair stays");
    }

    #[test]
    fn local_paths() {
        assert_eq!(texts("cd /Users/me/proj"), v(&["path:/Users/me/proj"]), "绝对路径");
        assert_eq!(texts("open ~/Pictures"), v(&["path:~/Pictures"]), "~ 路径");
        assert_eq!(texts("./a/b"), v(&["path:./a/b"]), "显式相对路径");
        assert_eq!(texts("Pictures/"), v(&["path:Pictures/"]), "ls -F 风格目录");
        assert_eq!(texts("看 设计稿_v2.md"), v(&["path:设计稿_v2.md"]), "中文文件名");
        assert_eq!(texts("v 1.14.1"), Vec::<String>::new(), "版本号不是路径");
        assert_eq!(texts("/reload-plugins"), Vec::<String>::new(), "slash 命令不是路径");
    }

    #[test]
    fn osc8() {
        assert_eq!(osc8_target("https://a.com/x"), Some(Osc8Target::Url("https://a.com/x".into())));
        assert_eq!(osc8_target("file:///Users/me/a%20b.ts"), Some(Osc8Target::File("/Users/me/a b.ts".into())), "file:// 解成本地路径（含转义）");
        assert_eq!(osc8_target("file://myhost/Users/me/x"), Some(Osc8Target::File("/Users/me/x".into())), "file:// 带主机名");
        assert_eq!(osc8_target("javascript:alert(1)"), None, "拒绝 javascript: 协议");
        assert_eq!(osc8_target("not a uri"), None, "拒绝乱写的");
    }

    fn c(s: &str, w: u8) -> Cell {
        Cell::new(s, w)
    }
    /// A CJK character takes two cells (the second is a width-0 placeholder)
    fn zh(s: &str) -> Vec<Cell> {
        s.chars()
            .flat_map(|ch| {
                let wide = ('\u{3000}'..='\u{9fff}').contains(&ch) || ('\u{ff00}'..='\u{ffef}').contains(&ch);
                if wide { vec![c(&ch.to_string(), 2), c("", 0)] } else { vec![c(&ch.to_string(), 1)] }
            })
            .collect()
    }

    #[test]
    fn cells_and_text() {
        assert_eq!(cells_to_text(&zh("打开 a")), ("打开 a".to_string(), vec![0, 2, 4, 5]));
        // In the TS version this is [0, 0, 2] (an emoji takes two UTF-16 units); in Rust it is one char index
        assert_eq!(cells_to_text(&[c("😀", 2), c("", 0), c("a", 1)]), ("😀a".to_string(), vec![0, 2]));
    }

    fn fake_seg(s: &str) -> Vec<(usize, String)> {
        let words = ["打开", "滚动条", "拖不动", " ", "x"];
        let chars: Vec<char> = s.chars().collect();
        let mut out = Vec::new();
        let mut i = 0;
        for w in words {
            let wc: Vec<char> = w.chars().collect();
            let found = (i..=chars.len().saturating_sub(wc.len())).find(|&j| chars[j..].starts_with(&wc));
            if let Some(j) = found {
                out.push((j, w.to_string()));
                i = j + wc.len();
            }
        }
        out
    }

    #[test]
    fn cjk_double_click() {
        let line = zh("打开滚动条拖不动 x");
        // 「滚动条」 starts at cell 4 (「打开」 takes 0~3), 3 characters = 6 cells; click 「动」 (cell 6)
        assert_eq!(cjk_word_range(&line, 6, &fake_seg), Some((4, 6)), "点中文词里任意一格，选中整个词");
        assert_eq!(cjk_word_range(&line, 7, &fake_seg), Some((4, 6)), "点在汉字的右半格（占位格）也一样");
        assert_eq!(cjk_word_range(&line, 17, &fake_seg), None, "点英文不管，交给默认规则");
    }

    #[test]
    fn separators_are_reference() {
        assert_eq!(WORD_SEPARATORS, " \t'\"│`|:;,()[]{}<>$");
    }

    fn row(y: i32, s: &str) -> Row {
        Row { y, cells: format!("{s:<10}").chars().map(|ch| c(&ch.to_string(), 1)).collect() }
    }

    #[test]
    fn a_relative_path_resolves_against_the_first_base_where_it_exists() {
        // #300: the shell says /p, the agent works in /p/habit; the file is only under the second one
        let there = |p: &str| p == "/p/habit/supabase/schema.sql";
        assert_eq!(resolve_with_bases("supabase/schema.sql", &["/p", "/p/habit"], there), "/p/habit/supabase/schema.sql");
        // both exist: the shell's directory wins, so nothing changes for people who never hit this
        assert_eq!(resolve_with_bases("a.rs", &["/p", "/q"], |_| true), "/p/a.rs");
        // exists nowhere: the first base, the behaviour before this change
        assert_eq!(resolve_with_bases("a.rs", &["/p", "/q"], |_| false), "/p/a.rs");
        // absolute and ~ paths do not depend on the base
        assert_eq!(resolve_with_bases("~/x/a.rs", &["/p", "/q"], |_| false), "~/x/a.rs");
        assert_eq!(resolve_with_bases("/x/a.rs", &["/p"], |_| true), "/x/a.rs");
        assert_eq!(resolve_with_bases("a.rs", &[], |_| true), "/a.rs");
    }

    #[test]
    fn wrapped_url_is_one_link() {
        // Terminal 10 columns wide; "see https://a.io/abcdef x" wraps into three rows
        let wrapped = vec![row(5, "see https:"), row(6, "//a.io/abc"), row(7, "def x")];
        let links = row_links(&wrapped);
        let urls: Vec<&RowLink> = links.iter().filter(|l| !l.verify).collect();
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].text, "https://a.io/abcdef", "折行的网址认成一整个");
        // Starts at row 5 cell 4, ends at row 7 cell 2 (0-based; 1-based in the TS version: (5,6)~(3,8))
        assert_eq!((urls[0].start, urls[0].end), ((4, 5), (2, 7)));
        assert_eq!(link_selection_at(&wrapped, 3, 6), Some((4, 5, 19)), "双击第二行那截");
        assert_eq!(link_selection_at(&wrapped, 6, 5), Some((4, 5, 19)), "双击第一行那截（https: 的冒号以前是分隔符，只能选一半）");
        assert_eq!(link_selection_at(&wrapped, 1, 5), None, "双击非链接处不管");
    }

    #[test]
    fn path_double_click_drops_line_col() {
        let path_row = vec![row(3, "foo.ts:12 ")];
        assert_eq!(link_selection_at(&path_row, 1, 3), Some((0, 3, 6)), "双击 foo.ts:12 的 foo 只选 foo.ts");
        assert_eq!(link_selection_at(&[row(0, "a/b.ts:3:4")], 2, 0), Some((0, 0, 6)), "双击带行列号的深路径，选到文件名为止");
        assert_eq!(link_selection_at(&path_row, 7, 3), Some((0, 3, 6)), "点在 :12 上也按路径算，同样不带行号");
    }

    #[test]
    fn directory_candidates() {
        assert_eq!(cand("cd src/components && ls"), v(&["cd?", "src/components?", "ls?"]), "相对目录（不带斜杠结尾）是候选");
        assert_eq!(cand("private/docs/issue"), v(&["private/docs/issue?"]), "多级相对目录不再从中间切");
        assert_eq!(cand("docs  scripts  src"), v(&["docs?", "scripts?", "src?"]), "ls 输出的裸目录名是候选");
        assert_eq!(cand("修改了 src/components 下的文件"), v(&["src/components?"]), "中文句子里的相对目录");
        assert_eq!(cand("1/2 2026/09/25 42"), Vec::<String>::new(), "纯数字和分数、日期不当候选");
        assert_eq!(cand("/Users/me/proj ~/a ./b c.ts lib/"), v(&["/Users/me/proj", "~/a", "./b", "c.ts", "lib/"]), "确定的路径不用查磁盘");
        assert_eq!(cand("https://a.com/src/x"), v(&["https://a.com/src/x"]), "网址里的片段不当候选");
    }

    #[test]
    fn resolve_and_parse() {
        assert_eq!(resolve_path("./a", "/x/y/"), "/x/y/a");
        assert_eq!(resolve_path("../../a", "/x/y/z"), "/x/a");
        assert_eq!(resolve_path("src/a", "/x"), "/x/src/a");
        assert_eq!(resolve_path("~/a", "/x"), "~/a");
        assert_eq!(resolve_path("/abs", "/x"), "/abs");
        assert_eq!(parse_path_text("a/b.ts:3:4"), ("a/b.ts".into(), Some(3), Some(4)));
        assert_eq!(parse_path_text("a.ts"), ("a.ts".into(), None, None));
    }

    #[test]
    fn exist_cache_ttl_and_cap() {
        let mut cache = ExistCache::default();
        let calls = std::cell::Cell::new(0);
        let check = |ps: Vec<String>| {
            calls.set(calls.get() + ps.len());
            ps.iter().map(|p| p == "/a").collect::<Vec<_>>()
        };
        assert_eq!(cache.existing(&v(&["/a", "/b", "/a"]), 0.0, check), vec![true, false, true]);
        assert_eq!(cache.existing(&v(&["/a", "/b"]), 4999.0, check), vec![true, false], "5 秒内走缓存");
        assert_eq!(calls.get(), 2, "同一批里重复的只查一次，5 秒内不再查");
        cache.existing(&v(&["/a"]), 5001.0, check);
        assert_eq!(calls.get(), 3, "过期重查");
    }

    // ---- hard wrap: the program broke the line itself (real newline + indent), not the terminal ----

    fn line(s: &str, cols: usize) -> Vec<Cell> {
        format!("{s:<cols$}").chars().map(|ch| c(&ch.to_string(), 1)).collect()
    }

    /// Claude Code wraps its reply text itself: a long path is cut at the right edge and the rest goes on the next
    /// row after a two-space indent, with no wrap flag. Without joining, each half is a separate "link" and the
    /// second one points at a file that does not exist
    #[test]
    fn hard_wrapped_rows_are_joined_when_the_first_one_is_flush_with_the_edge() {
        let prev = line("  see ~/docs/issue/88-abc", 25);
        assert_eq!(hard_wrap_indent(&prev, &line("  def-ghi.md ok", 25)), Some(2));
        // one empty column is a wide character that did not fit; anything else must touch the edge
        let wide = |s: &str| -> Vec<Cell> {
            let mut v: Vec<Cell> = "  ".chars().map(|ch| c(&ch.to_string(), 1)).collect();
            for ch in s.chars() {
                v.extend([c(&ch.to_string(), 2), c("", 0)]);
            }
            v.resize(25, c(" ", 1));
            v
        };
        let one_short = line("  see ~/docs/issue/88-ab", 25);
        assert_eq!(hard_wrap_indent(&one_short, &wide("【方案】")), Some(2), "a wide character left one column empty");
        assert_eq!(hard_wrap_indent(&one_short, &line("  bc.md", 25)), None, "a narrow character would have fit: the word had ended");
        assert_eq!(hard_wrap_indent(&line("  see ~/docs/issue/88-a", 25), &wide("【方案】")), None, "two empty columns");
        // the indent has to be there: `ls` columns that happen to fill the row must not be glued together
        assert_eq!(hard_wrap_indent(&prev, &line("def-ghi.md", 25)), None);
        assert_eq!(hard_wrap_indent(&prev, &line("                  x", 25)), None, "too deep to be an indent");
        assert_eq!(hard_wrap_indent(&prev, &line("   ", 25)), None, "an indent with nothing after it");
        // a short word at the edge is just a word
        assert_eq!(hard_wrap_indent(&line("  the cat sat on the mat", 25), &line("  and so on", 25)), None);
        assert_eq!(hard_wrap_indent(&line("  see ~/docs/issue/88-abc ", 26), &line("  x.md", 26)), None, "a space at the edge: the token ended");
    }

    #[test]
    fn a_hard_wrapped_path_is_one_link_once_the_indent_is_blanked() {
        let mut next = line("  def-ghi.md ok", 25);
        let prev = line("  see ~/docs/issue/88-abc", 25);
        let n = hard_wrap_indent(&prev, &next).unwrap();
        blank_indent(&mut next, n);
        let rows = vec![Row { y: 0, cells: prev }, Row { y: 1, cells: next }];
        let l = row_links(&rows).into_iter().find(|l| !l.verify).expect("a link");
        assert_eq!(l.text, "~/docs/issue/88-abcdef-ghi.md");
        assert_eq!((l.start, l.end), ((6, 0), (11, 1)), "starts on row 0 and ends on the last letter of row 1");
    }
}
