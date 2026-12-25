//! Chinese word segmentation (double-click selects a Chinese word, #214): uses macOS's built-in `CFStringTokenizer` (word units, zh locale).
//!
//! Trade-off: the TS version used WebKit's `Intl.Segmenter("zh", { granularity: "word" })`, which sits on the system ICU dictionary segmenter.
//! Candidates on the Rust side:
//! - `jieba-rs`: the most mature Rust Chinese segmenter, but it would put a dictionary of several MB into the binary (the whole GPUI build is only 7MB now), and it cuts differently from today;
//! - `CFStringTokenizer`: a system framework, zero size, the same system dictionary as WebKit (`kCFStringTokenizerUnitWord`),
//!   and its cuts are closest to the current Tauri version. core-foundation-sys is already in the dependency tree (GPUI uses it).
//! The latter is chosen. Non-macOS platforms return empty (= fall back to selecting by delimiters); switch to ICU4X when the three platforms land (#184).
//!
//! Why test it separately: a wrong UTF-16 range ↔ char index conversion makes a double-click select one or two characters off; a real tokenizer's cuts aren't fixed,
//! so the tests only require "the selected range covers the clicked character" (same as the TS version's real-tokenizer cases).

/// Returns (start char index, word)
pub fn segment_words(text: &str) -> Vec<(usize, String)> {
    #[cfg(target_os = "macos")]
    {
        mac::segment(text)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = text;
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use core_foundation_sys::base::{kCFAllocatorDefault, CFIndex, CFRange, CFRelease};
    use core_foundation_sys::locale::CFLocaleCreate;
    use core_foundation_sys::string::{kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringRef};
    use core_foundation_sys::string_tokenizer::{
        kCFStringTokenizerTokenNone, kCFStringTokenizerUnitWord, CFStringTokenizerAdvanceToNextToken,
        CFStringTokenizerCreate, CFStringTokenizerGetCurrentTokenRange,
    };

    fn cfstr(s: &str) -> CFStringRef {
        unsafe { CFStringCreateWithBytes(kCFAllocatorDefault, s.as_ptr(), s.len() as CFIndex, kCFStringEncodingUTF8, 0) }
    }

    pub fn segment(text: &str) -> Vec<(usize, String)> {
        let chars: Vec<char> = text.chars().collect();
        // UTF-16 index → char index
        let mut char_of_u16 = Vec::with_capacity(text.len() + 1);
        for (i, c) in chars.iter().enumerate() {
            for _ in 0..c.len_utf16() {
                char_of_u16.push(i);
            }
        }
        char_of_u16.push(chars.len());
        let mut out = Vec::new();
        unsafe {
            let s = cfstr(text);
            if s.is_null() {
                return out;
            }
            let loc_id = cfstr("zh");
            let locale = CFLocaleCreate(kCFAllocatorDefault, loc_id);
            let range = CFRange { location: 0, length: (char_of_u16.len() - 1) as CFIndex };
            let tok = CFStringTokenizerCreate(kCFAllocatorDefault, s, range, kCFStringTokenizerUnitWord, locale);
            if !tok.is_null() {
                while CFStringTokenizerAdvanceToNextToken(tok) != kCFStringTokenizerTokenNone {
                    let r = CFStringTokenizerGetCurrentTokenRange(tok);
                    let (a, b) = (r.location as usize, (r.location + r.length) as usize);
                    if b > a && b < char_of_u16.len() + 1 {
                        let (ca, cb) = (char_of_u16[a], char_of_u16[b.min(char_of_u16.len() - 1)]);
                        if cb > ca {
                            out.push((ca, chars[ca..cb].iter().collect()));
                        }
                    }
                }
                CFRelease(tok as _);
            }
            if !locale.is_null() {
                CFRelease(locale as _);
            }
            CFRelease(loc_id as _);
            CFRelease(s as _);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::links::{cjk_word_range, Cell};

    fn zh(s: &str) -> Vec<Cell> {
        s.chars()
            .flat_map(|ch| if ch.is_ascii() { vec![Cell::new(ch.to_string(), 1)] } else { vec![Cell::new(ch.to_string(), 2), Cell::new("", 0)] })
            .collect()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn real_segmenter_covers_clicked_char() {
        let line = zh("打开滚动条拖不动 x");
        let r = cjk_word_range(&line, 6, &segment_words).expect("点「动」应该落在某个词里");
        assert!(r.0 <= 6 && r.0 + r.1 > 6, "选中范围 {r:?} 要包住第 6 格");
        assert!(r.1 >= 2 && r.1 % 2 == 0, "选中的是整字（宽字符按 2 格算）");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn indexes_are_chars_not_utf16() {
        // An emoji takes two UTF-16 units; the index of the Chinese word after it must be counted in chars
        let words = segment_words("😀 中文分词");
        let (i, w) = words.iter().find(|(_, w)| w.contains('中')).expect("中文要切出来");
        assert_eq!(*i, 2, "{words:?}");
        assert!(w.starts_with('中'));
    }
}
