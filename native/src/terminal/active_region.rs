//! Active-region detection (#231 step 3.0): in the terminal picture of claude (inline mode), find the "active region" — the input box,
//! spinner status, permission prompt / slash menu block. The hybrid layout draws only these rows; history above is drawn by the reader view from the session file (#231 TRD §15).
//!
//! Why look at the **picture** instead of parsing escape sequences: claude uses Ink for diff redraws (only changed cells, the cursor parks back
//! in the input box every frame), so the sequences don't tell how many rows the dynamic region has; the drawn layout is stable — measured on claude 2.1.285:
//! - Idle / spinning: the input box sits between two full-width `─` rules, the middle row starts with `❯`, one or two status rows below (`⏸ manual mode on …`);
//!   while spinning there is a `· Musing…` / `✽ Misting… (3s · ↓ 214 tokens)` row above the rule, and `✻ Worked for 1s` when done
//! - Permission prompt: the input box is gone, the menu runs from below a full-width rule to the bottom (`❯ 1. Yes` / `2. …` / `3. No`)
//! - Slash menu: the input box stays, the menu is drawn **below the input box**
//!
//! Samples live in `tests/fixtures/active-region/` (real claude screens, paths / session ids scrubbed).
//! Why test separately: a wrong detection shows in the UI as "menu options cut off", "the spinner row flickers between history and active region", "the input box is gone".

/// Row range of the active region in the picture: `start..=end` (0-based, inclusive)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub start: usize,
    pub end: usize,
}

impl Region {
    pub fn rows(&self) -> usize {
        self.end + 1 - self.start
    }
}

/// Full-width rule: at least this many consecutive `─` (claude draws it to terminal width, far more than this even at 30 columns)
const RULE_MIN: usize = 20;

/// Finds the active region in the picture (one string per row, trailing whitespace stripped). Not recognized → None, the caller falls back to the plain terminal
pub fn find(lines: &[&str]) -> Option<Region> {
    if let Some(r) = find_codex(lines) {
        return Some(r);
    }
    let end = lines.iter().rposition(|l| !l.trim().is_empty())?;
    let is_rule = |i: usize| is_rule_line(lines[i]);
    // 1. Input box: "rule / ❯ row / rule", take the last such group (the slash menu below it also counts as active region)
    let prompt_top = (1..end).rev().find(|&i| lines[i].trim_start().starts_with('❯') && is_rule(i - 1) && i + 1 <= end && is_rule(i + 1)).map(|i| i - 1);
    // 2. No input box: a menu such as the permission prompt replaced it; start from the last full-width rule
    let top = match prompt_top {
        Some(t) => t,
        None => {
            let t = (0..=end).rev().find(|&i| is_rule(i))?;
            // Below the rule there must be menu-like content (a ❯ selected item or numbered options), otherwise it's just a separator in the output
            let menu_like = lines[t + 1..=end].iter().any(|l| {
                let l = l.trim_start();
                l.starts_with('❯') || l.starts_with("1.") || l.contains("Esc to cancel")
            });
            if !menu_like {
                return None;
            }
            t
        }
    };
    // 3. Extend up to include the adjacent status row (spinner / Worked for), at most one blank row in between; otherwise it flickers between history and active region
    let mut start = top;
    let mut i = top;
    let mut blanks = 0;
    while i > 0 {
        i -= 1;
        let l = lines[i].trim();
        if l.is_empty() {
            blanks += 1;
            if blanks > 1 {
                break;
            }
            continue;
        }
        if is_status_line(l) {
            start = i;
        }
        break;
    }
    Some(Region { start, end })
}

/// codex 0.40: the input box is a row starting with `▌`, one blank row below is the hint `⏎ send   ⌃J newline …`; while working there is also
/// `  Working (1s • Esc to interrupt)` above. User messages in history **also** start with `▌`, so search upward anchored on the hint row
fn find_codex(lines: &[&str]) -> Option<Region> {
    let Some(hint) = lines.iter().rposition(|l| l.trim_start().starts_with("⏎ send")) else {
        return find_codex_menu(lines);
    };
    let prompt = (hint.saturating_sub(3)..hint).rev().find(|&i| lines[i].starts_with('▌'))?;
    let mut start = prompt;
    // Extend up to include the Working status row (at most one blank row in between)
    for i in (prompt.saturating_sub(2)..prompt).rev() {
        let l = lines[i].trim();
        if l.starts_with("Working (") {
            start = i;
            break;
        }
        if !l.is_empty() {
            break;
        }
    }
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).filter(|&e| e >= hint).unwrap_or(hint);
    Some(Region { start, end })
}

/// codex approval menu: the input box and the `⏎ send` hint are gone, the bottom of the screen is a run of consecutive `▌` rows
/// （`▌Allow command?` / `▌ Yes   Always   No, provide feedback` / `▌ Approve and run the command`）。
/// The `• Proposed Command` above belongs to history (codex writes the function call into the session file)
fn find_codex_menu(lines: &[&str]) -> Option<Region> {
    let end = lines.iter().rposition(|l| !l.trim().is_empty())?;
    if !lines[end].starts_with('▌') {
        return None;
    }
    let mut start = end;
    while start > 0 && lines[start - 1].starts_with('▌') {
        start -= 1;
    }
    // At least two rows, and option-like: a single ▌ row may just be a user message in history
    let body = &lines[start..=end];
    let looks_like_menu = body.len() >= 2 && body.iter().any(|l| l.contains("Yes") || l.contains("Allow") || l.contains("Approve"));
    looks_like_menu.then_some(Region { start, end })
}

fn is_rule_line(l: &str) -> bool {
    let t = l.trim();
    t.chars().count() >= RULE_MIN && t.chars().all(|c| c == '─')
}

/// claude's status row: starts with a spinner glyph (· ✢ ✳ ✶ ✻ ✽ ∗ etc., changing per frame), followed by a verb / "Worked for"
fn is_status_line(l: &str) -> bool {
    let mut cs = l.chars();
    let (Some(first), Some(second)) = (cs.next(), cs.next()) else { return false };
    matches!(first, '·' | '✢' | '✳' | '✶' | '✻' | '✽' | '∗' | '*' | '⏺') && second == ' ' && first != '⏺'
}

/// How to draw this frame: only the active-region rows, or the whole terminal grid
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Region(Region),
    Whole,
}

/// How long detection must fail before drawing the whole grid (#231 TRD §16: a clear / bottom-erase redraw is unrecognizable for a fraction of a second, switching at once flickers)
pub const HOLD_MS: u64 = 500;

/// Holder: use the new result when recognized; otherwise keep the last one, and only draw the whole grid after `HOLD_MS` of continuous failure
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    last: Option<Region>,
    missing_since: Option<u64>,
}

impl Tracker {
    /// `found` = this frame's detection result; `rows` = current grid row count (after shrinking the window the last result may be out of range)
    pub fn update(&mut self, found: Option<Region>, rows: usize, now_ms: u64) -> Show {
        if let Some(r) = found {
            self.last = Some(r);
            self.missing_since = None;
            return Show::Region(r);
        }
        let since = *self.missing_since.get_or_insert(now_ms);
        match self.last {
            Some(r) if r.end < rows && now_ms.saturating_sub(since) < HOLD_MS => Show::Region(r),
            _ => {
                self.last = None;
                Show::Whole
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/tests/fixtures/active-region/{name}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    fn region(name: &str) -> (Option<Region>, Vec<String>) {
        let text = fixture(name);
        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
        (find(&refs), lines)
    }

    #[test]
    fn idle_prompt_includes_the_done_status_line_and_the_mode_line() {
        let (r, lines) = region("idle-prompt");
        let r = r.expect("空闲时有输入框");
        assert!(lines[r.start].starts_with("✻ Worked for"), "从「Worked for」那行开始：{:?}", lines[r.start]);
        assert!(lines[r.end].contains("manual mode on"), "到模式提示那行结束：{:?}", lines[r.end]);
        assert!(lines[r.start..=r.end].iter().any(|l| l.starts_with('❯')), "输入框在里面");
        assert!(!lines[r.start..=r.end].iter().any(|l| l.starts_with("⏺ ok")), "回答本身属于历史，不在活动区");
    }

    #[test]
    fn thinking_includes_the_spinner_line_so_it_does_not_flicker_between_history_and_active() {
        let (r, lines) = region("thinking");
        let r = r.expect("转圈时有输入框");
        assert!(lines[r.start].contains("Musing"), "转圈那行在活动区里：{:?}", lines[r.start]);
        assert!(!lines[r.start..=r.end].iter().any(|l| l.contains("请用 Write")), "用户刚发的消息属于历史");
    }

    #[test]
    fn permission_menu_keeps_every_option() {
        let (r, lines) = region("perm-menu");
        let r = r.expect("权限菜单");
        let body = lines[r.start..=r.end].join("\n");
        for want in ["Do you want to create a.txt?", "1. Yes", "2. Yes, and switch", "3. No", "Esc to cancel"] {
            assert!(body.contains(want), "少了「{want}」——菜单选项被截掉，用户就选不了：\n{body}");
        }
        assert!(body.contains("Create file"), "菜单连同文件预览一起在活动区");
        assert!(!body.contains("⏺ Write(a.txt)"), "工具调用那行属于历史");
    }

    #[test]
    fn slash_menu_below_the_prompt_is_part_of_the_active_region() {
        let (r, lines) = region("slash-menu");
        let r = r.expect("斜杠菜单");
        let body = lines[r.start..=r.end].join("\n");
        // claude puts a no-break space U+00A0 after ❯, not a regular space
        assert!(lines[r.start..=r.end].iter().any(|l| l.starts_with("❯\u{a0}/")), "输入框在里面");
        assert!(body.contains("/loop") && body.contains("/btw"), "菜单全部在活动区");
        assert!(!body.contains("Claude Code v"), "欢迎横幅不在活动区");
    }

    #[test]
    fn long_output_pushes_the_prompt_to_the_bottom_and_history_stays_out() {
        let (r, lines) = region("long-scrolled");
        let r = r.expect("长输出后仍有输入框");
        assert_eq!(r.end, lines.len() - 1, "贴着屏底");
        assert!(lines[r.start].contains("Misting"), "从转圈那行开始");
        assert!(r.rows() <= 8, "活动区只有几行，历史（1..60）不能被当成活动区：{} 行", r.rows());
    }

    #[test]
    fn the_prompt_uses_a_no_break_space_after_the_chevron() {
        // A fact from real samples: when later matching on "what follows ❯", don't match with a regular space
        let text = fixture("slash-menu");
        assert!(text.contains("❯\u{a0}/"), "claude 2.1.285 的输入框是 ❯ + U+00A0");
        assert!(!text.contains("❯ /"));
    }


    // ---- codex 0.40 (screen layout differs from claude: input box starts with `▌`, one row below is the `⏎ send …` hint) ----

    #[test]
    fn codex_idle_prompt_and_its_hint_line() {
        let (r, lines) = region("codex-idle");
        let r = r.expect("codex 空闲时有输入框");
        assert!(lines[r.start].starts_with('▌'), "从输入框开始：{:?}", lines[r.start]);
        assert!(lines[r.end].contains("⏎ send"), "到提示行结束：{:?}", lines[r.end]);
        assert!(!lines[r.start..=r.end].iter().any(|l| l.contains("OpenAI Codex")), "欢迎框不在活动区");
    }

    #[test]
    fn codex_working_includes_the_status_but_not_the_users_message_above() {
        let (r, lines) = region("codex-working");
        let r = r.expect("codex 工作中");
        let body = lines[r.start..=r.end].join("\n");
        assert!(lines[r.start].contains("Working ("), "带上 Working 状态行：{:?}", lines[r.start]);
        assert!(body.contains("⏎ send"));
        // User messages in history also start with ▌ and must not be taken for the input box
        assert!(!body.contains("只回复两个字母"), "用户消息属于历史：\n{body}");
    }


    #[test]
    fn codex_after_an_answer_the_answer_is_history() {
        let (r, lines) = region("codex-done");
        let r = r.expect("回答后回到输入框");
        let body = lines[r.start..=r.end].join("\n");
        assert!(!body.contains("> ok"), "codex 的回答属于历史：\n{body}");
        assert!(body.contains("⏎ send"));
    }

    #[test]
    fn codex_long_output_keeps_the_region_small() {
        let (r, lines) = region("codex-long");
        let r = r.expect("长输出后仍有输入框");
        assert_eq!(r.end, lines.len() - 1, "贴着屏底");
        assert!(r.rows() <= 5, "历史（1..60）不能被当成活动区：{} 行", r.rows());
    }

    #[test]
    fn codex_approval_menu_replaces_the_prompt_and_keeps_every_choice() {
        let (r, lines) = region("codex-perm-menu");
        let r = r.expect("codex 审批菜单");
        let body = lines[r.start..=r.end].join("\n");
        for want in ["Allow command?", "Yes", "Always", "No, provide feedback", "Approve and run"] {
            assert!(body.contains(want), "少了「{want}」：\n{body}");
        }
        assert!(!body.contains("请运行 shell 命令"), "用户消息属于历史");
        assert!(!body.contains("我将运行"), "codex 的说明属于历史");
    }


    #[test]
    fn a_custom_statusline_below_the_prompt_stays_in_the_active_region() {
        // The user's real setup: statusLine = ccstatusline-zh, two colored status rows drawn below the input box, above the mode row
        let (r, lines) = region("statusline");
        let r = r.expect("带自定义状态栏的空闲画面");
        let body = lines[r.start..=r.end].join("\n");
        // ccstatusline also uses a non-regular space after the colon, so match on keywords only
        for want in ["模型", "Opus", "上下文", "会话", "周用量", "manual mode on", "session limit"] {
            assert!(body.contains(want), "少了「{want}」——状态栏由真终端画，必须整块在活动区里：\n{body}");
        }
        assert!(lines[r.start].starts_with("✻ Baked"), "从状态行开始");
        assert!(!body.contains("⏺ ok"), "回答属于历史");
    }

    #[test]
    fn nothing_recognisable_means_unknown() {
        assert_eq!(find(&["$ ls", "a.txt  b.txt", "$"]), None, "普通 shell：不认识，退回纯终端");
        assert_eq!(find(&[]), None);
        assert_eq!(find(&["", "", ""]), None);
    }

    #[test]
    fn a_short_dash_run_is_not_a_rule() {
        // A `---` or a few `─` in the output are not the input box rules
        assert_eq!(find(&["表头", "─────", "❯", "─────"]), None);
    }

    // ---- Holder ----

    fn rg(start: usize, end: usize) -> Region {
        Region { start, end }
    }

    #[test]
    fn a_found_region_is_shown_right_away() {
        let mut t = Tracker::default();
        assert_eq!(t.update(Some(rg(30, 35)), 40, 0), Show::Region(rg(30, 35)));
        assert_eq!(t.update(Some(rg(28, 35)), 40, 16), Show::Region(rg(28, 35)), "变了就跟着变");
    }

    #[test]
    fn a_brief_miss_keeps_the_last_region_so_it_does_not_flicker() {
        let mut t = Tracker::default();
        t.update(Some(rg(30, 35)), 40, 0);
        assert_eq!(t.update(None, 40, 100), Show::Region(rg(30, 35)), "擦底重画的瞬间：沿用上一次");
        assert_eq!(t.update(None, 40, 100 + HOLD_MS - 1), Show::Region(rg(30, 35)), "还没到 500ms");
        assert_eq!(t.update(Some(rg(30, 35)), 40, 700), Show::Region(rg(30, 35)), "又认出来了");
        assert_eq!(t.update(None, 40, 800), Show::Region(rg(30, 35)), "计时从新的一次认不出重新算");
        assert_eq!(t.update(None, 40, 800 + HOLD_MS - 1), Show::Region(rg(30, 35)));
    }

    #[test]
    fn a_sustained_miss_falls_back_to_the_whole_grid() {
        let mut t = Tracker::default();
        t.update(Some(rg(30, 35)), 40, 0);
        t.update(None, 40, 100);
        assert_eq!(t.update(None, 40, 100 + HOLD_MS), Show::Whole, "连续 500ms 认不出：整块画（比如 claude 退出回到 shell）");
        assert_eq!(t.update(None, 40, 5000), Show::Whole);
        assert_eq!(t.update(Some(rg(10, 13)), 40, 5016), Show::Region(rg(10, 13)), "再认出来立刻恢复");
    }

    #[test]
    fn never_recognised_means_whole_from_the_start() {
        let mut t = Tracker::default();
        assert_eq!(t.update(None, 40, 0), Show::Whole, "一开始就认不出（普通 shell）：没有上一次可沿用");
    }

    #[test]
    fn a_held_region_that_no_longer_fits_the_grid_is_not_used() {
        let mut t = Tracker::default();
        t.update(Some(rg(30, 35)), 40, 0);
        assert_eq!(t.update(None, 20, 50), Show::Whole, "窗口缩小到 20 行：上次的 30..35 越界了，不能拿它画");
    }
}
