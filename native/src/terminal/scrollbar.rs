//! Pure logic for the terminal scrollbar (#188 / #206 / #210 / #228, TS version `src/terminalScrollbar.ts`, `terminalJumpLatest.ts`).
//!
//! - Shows only while **a person is scrolling** (wheel over the terminal, viewport off the bottom, pointer within the right-edge 14px), fades out 900ms after they stop;
//!   "scrolling" from new output while pinned to the bottom doesn't count, otherwise the bar would flash constantly as Claude streams output.
//! - Show/hide only affects opacity, not hit-testing: with scrollable content it can always be grabbed; alternate buffer / no scrollback: not drawn, not hittable.
//! - Thumb length is computed like xterm (VS Code ScrollbarState), then capped to 1/4 of the track, min 20px; position remapped proportionally.
//! - Dragging the thumb uses the same geometry (#228), so the thumb stays under the pointer.
//!
//! Why test separately: a wrong `is_user_scroll` makes the bar flash; wrong `Activity` edges mean "flicker / never hides / hides and won't come back";
//! a wrong `cap_slider` means "scrolled to the bottom but the thumb isn't"; a wrong `drag_to_line` means the thumb drifts away from the pointer while dragging.

/// Scrollbar (and hit area) width: xterm 6.1 `DEFAULT_SCROLL_BAR_WIDTH`
pub const SCROLLBAR_W: f32 = 14.0;
/// A strip this wide at the right edge makes the scrollbar show (#206)
pub const GUTTER_PX: f32 = 14.0;
/// xterm's (VS Code ScrollbarState) own minimum thumb length; capping must not go below it
pub const MIN_SLIDER: f32 = 20.0;
/// Max fraction of the track the thumb may take (#188)
pub const MAX_SLIDER_RATIO: f32 = 0.25;
/// How long after the last activity the fade-out starts
pub const IDLE_MS: f64 = 900.0;
/// Fade-out transition duration (App.css `.xterm-scrollbar.xterm-visible { transition: opacity 300ms linear }`)
pub const FADE_MS: f64 = 300.0;

/// Viewport not at the bottom = someone is reading scrollback; scrolling while pinned is new output carrying the viewport down.
/// In alacritty `viewport_y < base_y` is equivalent to `display_offset > 0`
pub fn is_user_scroll(viewport_y: usize, base_y: usize) -> bool {
    viewport_y < base_y
}

/// The 「↓ 回到最新」 (jump to latest) button (#205): shown once the viewport leaves the bottom; hidden when pinned (incl. new output while pinned) or with no scrollback
pub fn should_show_jump_latest(viewport_y: usize, base_y: usize) -> bool {
    is_user_scroll(viewport_y, base_y)
}

/// Whether the pointer is in the scrollbar strip. `x` is the pointer's x coordinate, `right` the terminal's right edge
pub fn is_in_scrollbar_gutter(x: f32, right: f32) -> bool {
    x > right - GUTTER_PX && x <= right
}

/// The thumb xterm would draw (VS Code `ScrollbarState`): length = max(20, floor(visible/total × track)),
/// top = scrolled rows × (track - length) / (total - visible). `top_line` is the buffer row of the viewport's first row (0 = very top)
pub fn xterm_slider(track: f32, visible_rows: usize, total_rows: usize, top_line: usize) -> (f32, f32) {
    if track <= 0.0 || total_rows == 0 {
        return (track.max(0.0), 0.0);
    }
    if total_rows <= visible_rows {
        return (track, 0.0);
    }
    let size = (MIN_SLIDER.max((visible_rows as f32 * track / total_rows as f32).floor())).round().min(track);
    let ratio = (track - size) / (total_rows - visible_rows) as f32;
    let top = (top_line.min(total_rows - visible_rows) as f32 * ratio).round();
    (size, top)
}

/// Caps xterm's thumb (length size, top top) to max_ratio of the track and remaps the position proportionally:
/// xterm's top ∈ [0, track - size] maps to [0, track - capped] after shortening, top stays at top, bottom at bottom.
pub fn cap_slider(track: f32, size: f32, top: f32, max_ratio: f32) -> (f32, f32) {
    if track <= 0.0 {
        return (size, top);
    }
    let cap = MIN_SLIDER.max((track * max_ratio).floor());
    if size <= cap {
        return (size, top);
    }
    let range = track - size;
    let ratio = if range > 0.0 { top / range } else { 0.0 };
    // JS Math.round: .5 rounds toward positive infinity
    (cap, (ratio * (track - cap) + 0.5).floor())
}

/// While dragging the thumb, pointer position → which buffer row the viewport's first row should be (#228). The thumb top's range [0, track - thumb] maps linearly to
/// [0, base_y]. `grab_offset`: the pointer's position within the thumb at press time, constant during the drag, so the thumb stays under the pointer instead of its top jumping to it.
pub fn drag_to_line(track_top: f32, track_h: f32, slider: f32, grab_offset: f32, pointer_y: f32, base_y: usize) -> usize {
    let range = track_h - slider;
    if range <= 0.0 || base_y == 0 {
        return 0;
    }
    let pos = (pointer_y - track_top - grab_offset).clamp(0.0, range);
    ((pos / range) * base_y as f32 + 0.5).floor() as usize
}

/// Edge-triggered activity timer: ping → show; fade out IDLE_MS after the last ping (linear over FADE_MS). The caller passes the time (ms)
#[derive(Default, Clone, Copy, Debug)]
pub struct Activity {
    last_ping: Option<f64>,
}

impl Activity {
    /// Returns true = this ping turned it from hidden to shown (an edge)
    pub fn ping(&mut self, now: f64) -> bool {
        let edge = !self.active(now);
        self.last_ping = Some(now);
        edge
    }
    /// Still in the "shown" phase (excluding the fade-out)
    pub fn active(&self, now: f64) -> bool {
        self.last_ping.map(|t| now - t < IDLE_MS).unwrap_or(false)
    }
    /// Current opacity: 1 while shown, falling linearly to 0 during the fade-out
    pub fn opacity(&self, now: f64) -> f32 {
        let Some(t) = self.last_ping else { return 0.0 };
        let since = now - t - IDLE_MS;
        if since <= 0.0 {
            1.0
        } else if since >= FADE_MS {
            0.0
        } else {
            (1.0 - since / FADE_MS) as f32
        }
    }
    /// Whether another frame is needed (keep drawing until the fade-out finishes)
    pub fn animating(&self, now: f64) -> bool {
        self.last_ping.map(|t| now - t < IDLE_MS + FADE_MS).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_scroll_and_jump_latest() {
        assert!(!is_user_scroll(120, 120), "贴底（输出跟随）不算");
        assert!(is_user_scroll(80, 120), "离开底部算");
        assert!(!is_user_scroll(0, 0), "没有回滚历史不算");
        assert!(is_user_scroll(0, 500), "翻到最顶算");
        // scripts/test-jump-latest.ts
        assert!(!should_show_jump_latest(120, 120), "贴底：不显示");
        assert!(should_show_jump_latest(119, 120), "往回翻了一行：显示");
        assert!(should_show_jump_latest(0, 500), "翻到最顶：显示");
        assert!(!should_show_jump_latest(0, 0), "没有回滚历史：不显示");
        assert!(!should_show_jump_latest(200, 200), "贴底时来了新输出（两者一起涨）：不显示");
    }

    #[test]
    fn activity_edges() {
        let mut a = Activity::default();
        assert!(!a.active(0.0));
        assert!(a.ping(0.0), "第一次 ping 立刻 show");
        assert!(!a.ping(100.0), "连续 ping 不重复 show");
        assert!(!a.ping(200.0));
        assert!(a.active(1099.0), "最后一次 ping 后不到 900ms 不 hide");
        assert!(!a.active(1100.0), "满 900ms 后 hide");
        assert!((a.opacity(1100.0) - 1.0).abs() < 1e-3, "刚开始淡出时还是不透明");
        assert!((a.opacity(1250.0) - 0.5).abs() < 1e-3, "淡出一半");
        assert!(a.animating(1250.0));
        assert_eq!(a.opacity(1400.0), 0.0, "淡出完");
        assert!(!a.animating(5000.0));
        assert!(a.ping(6000.0), "hide 之后再 ping 能重新 show");
        assert_eq!(a.opacity(6000.0), 1.0);
    }

    #[test]
    fn cap_slider_vectors() {
        // Track 400, cap 1/4 = 100, min 20 (vectors copied from scripts/test-terminal-scrollbar.ts)
        let q = MAX_SLIDER_RATIO;
        assert_eq!(cap_slider(400.0, 60.0, 170.0, q), (60.0, 170.0), "本来就短于上限：原样");
        assert_eq!(cap_slider(400.0, 100.0, 150.0, q), (100.0, 150.0), "等于上限：原样");
        assert_eq!(cap_slider(400.0, 320.0, 0.0, q), (100.0, 0.0), "超上限、在顶：截到 100 贴顶");
        assert_eq!(cap_slider(400.0, 320.0, 80.0, q), (100.0, 300.0), "超上限、在底：截到 100 贴底");
        assert_eq!(cap_slider(400.0, 320.0, 40.0, q), (100.0, 150.0), "超上限、居中：按比例居中");
        assert_eq!(cap_slider(400.0, 400.0, 0.0, q), (100.0, 0.0), "整条轨道（不可滚）：截短但贴顶，不除零");
        assert_eq!(cap_slider(60.0, 50.0, 5.0, q), (20.0, 20.0), "轨道很短：上限低于最小值时取最小值 20");
        assert_eq!(cap_slider(0.0, 0.0, 0.0, q), (0.0, 0.0), "轨道为 0（未布局）：原样");
        assert_eq!(cap_slider(400.0, 320.0, 80.0, 0.5), (200.0, 200.0), "自定义上限 1/2");
    }

    #[test]
    fn xterm_slider_geometry() {
        // 40 visible rows, 4040 total, track 400: length floor(40/4040×400)=3 → clamped to min 20
        assert_eq!(xterm_slider(400.0, 40, 4040, 0), (20.0, 0.0), "在最顶");
        assert_eq!(xterm_slider(400.0, 40, 4040, 4000), (20.0, 380.0), "在最底");
        assert_eq!(xterm_slider(400.0, 40, 80, 20), (200.0, 100.0), "一半历史、居中");
        assert_eq!(xterm_slider(400.0, 40, 40, 0), (400.0, 0.0), "没有历史：整条");
    }

    #[test]
    fn gutter() {
        assert!(is_in_scrollbar_gutter(800.0, 800.0), "正好在右边缘：在");
        assert!(is_in_scrollbar_gutter(800.0 - 13.0, 800.0), "离右边缘 13px：在");
        assert!(!is_in_scrollbar_gutter(800.0 - 14.0, 800.0), "离右边缘 14px：不在（刚好在界外）");
        assert!(!is_in_scrollbar_gutter(400.0, 800.0), "终端中间：不在");
        assert!(!is_in_scrollbar_gutter(820.0, 800.0), "指针跑到终端右侧之外：不在");
    }

    #[test]
    fn drag_follows_pointer() {
        // Track top 100, height 400, thumb 100 high after capping, 300 of travel; base_y 3000
        let d = |grab: f32, y: f32| drag_to_line(100.0, 400.0, 100.0, grab, y, 3000);
        assert_eq!(d(50.0, 100.0 + 150.0 + 50.0), 1500, "按下不动：还在原来那行");
        assert_eq!(d(50.0, 900.0), 3000, "拖到轨道最下面之外：夹到最后一行");
        assert_eq!(d(50.0, 0.0), 0, "拖到轨道上面之外：夹到第 0 行");
        assert_eq!(drag_to_line(100.0, 400.0, 100.0, 10.0, 300.0, 0), 0, "没有可滚内容：恒为 0");
        assert_eq!(drag_to_line(100.0, 400.0, 400.0, 10.0, 300.0, 3000), 0, "滑块和轨道一样长：0，不除以零");
        // Thumb stays under the pointer: after dragging anywhere, the (capped) thumb top recomputed from this row = pointer - offset, within 1px
        let grab = 30.0;
        for top in (100..=400).step_by(7) {
            let line = drag_to_line(100.0, 400.0, 100.0, grab, top as f32 + grab, 3000);
            let (size, t) = cap_slider(400.0, 160.0, line as f32 / 3000.0 * (400.0 - 160.0), MAX_SLIDER_RATIO);
            assert_eq!(size, 100.0);
            assert!((100.0 + t - top as f32).abs() <= 1.0, "滑块顶 {} 应贴着 {}", 100.0 + t, top);
        }
    }
}
