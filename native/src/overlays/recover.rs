//! 「启动目录已不存在」 (launch directory no longer exists) recovery picker (#239). It used to be a centered modal dialog (per App.tsx:1564-1660), too heavy:
//! now it's a dropdown list attached to **the bottom of that pane**, modeled on Claude Code's list picker — ↑↓ to move, Enter to confirm, Esc to skip for now,
//! or click directly. Options: the session's most recent directory / parent directory / home directory / recreate the original / choose another directory… (candidates in `recover_logic::choices`).
//! Each pane carries its own; no more "only one at a time".
//!
//! Entry point `cwd_missing(tab_id, cwd, window, cx)`: called by the terminal (package A) when the launch directory is gone and this tab may not fall back
//! (a resume tab). It silently tries last_cwd first; only if that fails does the picker appear.
//!
//! After a successful recovery: update the tab's cwd (replacing the dead path in the persisted layout too) + shut down this tab's terminal,
//! and the workspace restarts it with the new cwd on the next frame (= the Tauri version's retrySpawn).

use crate::ts;
use gpui::{div, prelude::*, App, AsyncApp, Context, Entity, EventEmitter, FocusHandle, FontWeight, PathPromptOptions, Window};
// #277: no real coordinates in this file; every design size follows the whole-interface scale.
use crate::ui_scale::px;

use super::recover_logic::{check_relink_target, choices, friendly_error, remembered_dir, step, Choice, RelinkCheck};
use super::style::*;
use super::{host, show_toast, toast};
use crate::actions::overlays as act;
use crate::state::AppState;
use crate::theme::ActiveTheme;

pub enum RecoverEvent {
    Close,
}

pub struct RecoverPicker {
    state: Entity<AppState>,
    tab_id: String,
    cwd: String,
    session_id: Option<String>,
    choices: Vec<Choice>,
    sel: usize,
    busy: bool,
    error: Option<String>,
    focus: FocusHandle,
}

impl EventEmitter<RecoverEvent> for RecoverPicker {}

/// Recovery done: replace the tab's cwd and shut down the old terminal so the workspace restarts it with the new cwd
fn apply_recovered(tab_id: &str, new_cwd: &str, cx: &mut App) {
    let state = AppState::global(cx);
    state.update(cx, |s, cx| {
        s.workspace.update_tab_cwd(tab_id, new_cwd);
        s.workspace_changed(cx);
    });
    if let Some(h) = host(cx) {
        let ws = h.read(cx).workspace.clone();
        let id = tab_id.to_string();
        ws.update(cx, |w, cx| {
            w.shutdown_tabs(&[id], cx);
            cx.notify();
        });
    }
}

fn remember_chosen(session_id: String, dir: String, cx: &mut App) {
    AppState::global(cx).update(cx, |s, cx| s.update_prefs(cx, |p| {
        p.session_cwd_overrides.insert(session_id, dir);
    }));
}

/// Called when the terminal finds the launch directory missing (package A). See the file header
pub fn cwd_missing(tab_id: &str, cwd: &str, window: &mut Window, cx: &mut App) {
    let state = AppState::global(cx);
    let (session_id, meta, remembered) = {
        let s = state.read(cx);
        let sid = s.workspace.locate_tab(tab_id).and_then(|(_, t)| t.session_id.clone());
        let meta = sid.as_deref().and_then(|id| s.session(id).cloned());
        let chosen = sid.as_deref().and_then(|id| s.prefs.session_cwd_overrides.get(id)).map(String::as_str);
        let remembered = remembered_dir(chosen, meta.as_ref().map_or("", |m| m.last_cwd.as_str())).to_string();
        (sid, meta, remembered)
    };
    // The place the session remembers still exists → quietly use it (this is the path taken after picking the parent directory / a new location once)
    if let Some(m) = meta.filter(|_| !remembered.is_empty() && remembered != cwd) {
        let (tab, orig, handle) = (tab_id.to_string(), cwd.to_string(), window.window_handle());
        let last = remembered;
        cx.spawn(async move |cx: &mut AsyncApp| {
            let dir = last.clone();
            let orig2 = orig.clone();
            let ok = cx
                .background_executor()
                .spawn(async move {
                    makit_core::recovery::dir_exists(dir.clone())
                        && makit_core::recovery::recover_session_cwd("relink".into(), m.session_id, orig2, dir, m.storage_folder).is_ok()
                })
                .await;
            let _ = cx.update_window(handle, |_, window, cx| {
                if ok {
                    apply_recovered(&tab, &last, cx);
                } else {
                    open_dialog(tab.clone(), orig.clone(), session_id.clone(), window, cx);
                }
            });
        })
        .detach();
        return;
    }
    open_dialog(tab_id.to_string(), cwd.to_string(), session_id, window, cx);
}

fn open_dialog(tab_id: String, cwd: String, session_id: Option<String>, window: &mut Window, cx: &mut App) {
    // Defer until this update cycle ends: on the real path `cwd_missing` is called **inside the workspace's own event callback** (the terminal emits
    // CwdMissing → the workspace subscribes), when WorkspaceView is being updated; reading / writing it below would be a double lease, GPUI panics and the app crashes
    window.defer(cx, move |window, cx| open_dialog_now(tab_id, cwd, session_id, window, cx));
}

fn open_dialog_now(tab_id: String, cwd: String, session_id: Option<String>, window: &mut Window, cx: &mut App) {
    let Some(h) = host(cx) else { return };
    // The pane first gets a line of explanation (same as Tauri): after the picker is dismissed with Esc, the pane must not be a dead screen with no clue
    let ws = h.read(cx).workspace.clone();
    if let Some(t) = ws.read(cx).terminal_for_tab(&tab_id) {
        t.update(cx, |t, cx| t.notice(&crate::terminal::pty::cwd_missing_notice(&cwd), cx));
    }
    ws.update(cx, |w, cx| w.show_recover(tab_id, cwd, session_id, window, cx));
}

impl RecoverPicker {
    pub fn new(state: Entity<AppState>, tab_id: String, cwd: String, session_id: Option<String>, focus_now: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let meta = session_id.as_deref().and_then(|id| state.read(cx).session(id).cloned());
        let last = meta.as_ref().map(|m| m.last_cwd.clone());
        let home = dirs::home_dir().map(|h| h.display().to_string());
        let choices = choices(&cwd, last.as_deref(), home.as_deref(), &|p| std::path::Path::new(p).is_dir());
        let focus = cx.focus_handle();
        if focus_now {
            window.focus(&focus);
        }
        Self { state, tab_id, cwd, session_id, choices, sel: 0, busy: false, error: None, focus }
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// For self-test: (choice count, selected index, busy)
    pub fn debug_state(&self) -> (usize, usize, bool) {
        (self.choices.len(), self.sel, self.busy)
    }

    fn move_sel(&mut self, delta: i32, cx: &mut Context<Self>) {
        if !self.busy {
            self.sel = step(self.sel, self.choices.len(), delta);
            cx.notify();
        }
    }

    fn confirm(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match self.choices.get(ix).cloned() {
            Some(Choice::Relink { path, .. }) => self.apply(true, path, window, cx),
            Some(Choice::Recreate) => self.apply(false, String::new(), window, cx),
            Some(Choice::Pick) => self.pick_dir(window, cx),
            None => {}
        }
    }

    fn apply(&mut self, relink: bool, target: String, window: &mut Window, cx: &mut Context<Self>) {
        // Look up the session info only at click time: the list may not have finished scanning when the picker appeared
        let meta = self.session_id.as_deref().and_then(|id| self.state.read(cx).session(id).cloned());
        if relink && meta.is_none() {
            self.error = Some(ts!("recover.err.not_loaded").into());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let mode = if relink { "relink" } else { "recreate" };
        let remember = relink.then(|| self.session_id.clone().unwrap_or_default()).filter(|s| !s.is_empty());
        let (sid, orig, storage) = (self.session_id.clone().unwrap_or_default(), self.cwd.clone(), meta.map(|m| m.storage_folder).unwrap_or_default());
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { makit_core::recovery::recover_session_cwd(mode.into(), sid, orig, target, storage) })
                .await;
            let _ = cx.update_window(handle, |_, _, cx| {
                let _ = this.update(cx, |d, cx| {
                    d.busy = false;
                    match r {
                        Ok(r) => {
                            if let Some(id) = remember.clone() {
                                remember_chosen(id, r.cwd.clone(), cx);
                            }
                            cx.emit(RecoverEvent::Close);
                            show_toast(r.detail, toast::RECOVERED, cx);
                            apply_recovered(&d.tab_id, &r.cwd, cx);
                        }
                        Err(e) => d.error = Some(friendly_error(&e)),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn pick_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(ts!("recover.pick_prompt").into()) });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            let _ = cx.update_window(handle, |_, window, cx| {
                let _ = this.update(cx, |d, cx| match check_relink_target(&p.display().to_string(), None) {
                    RelinkCheck::Ok(path) => d.apply(true, path, window, cx),
                    RelinkCheck::Invalid(m) => {
                        d.error = Some(m);
                        cx.notify();
                    }
                    RelinkCheck::Empty => {}
                });
            });
        })
        .detach();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(RecoverEvent::Close);
        }
    }
}

impl Render for RecoverPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let accent = theme.var("--accent-text");
        let busy = self.busy;
        let rows: Vec<gpui::AnyElement> = self
            .choices
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                let selected = ix == self.sel;
                let (main, note): (String, String) = match c {
                    Choice::Relink { path, why } => (path.clone(), ts!(*why)),
                    Choice::Recreate => (ts!("recover.choice.recreate").into(), ts!("recover.choice.recreate_desc").into()),
                    Choice::Pick => (ts!("recover.choice.pick").into(), ts!("recover.choice.pick_desc").into()),
                };
                div()
                    .id(gpui::SharedString::from(format!("recover-choice-{ix}")))
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS))
                    .when(selected, |d| d.bg(theme.bg_active))
                    .when(!busy, |d| d.cursor_pointer().on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.sel != ix {
                            this.sel = ix;
                            cx.notify();
                        }
                    })))
                    .on_click(cx.listener(move |this, _, window, cx| this.confirm(ix, window, cx)))
                    .child(div().flex_none().w(px(12.0)).text_color(accent).child(if selected { "❯" } else { "" }))
                    .child(div().min_w_0().font(mono_font()).text_size(px(12.0)).text_color(theme.fg).child(main))
                    .child(div().flex_none().text_size(px(11.0)).text_color(theme.fg_muted).child(note))
                    .into_any_element()
            })
            .collect();

        div()
            .id("recover-picker")
            .key_context("Overlay Recover")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &act::Dismiss, _, cx| this.close(cx)))
            .on_action(cx.listener(|this, _: &act::Confirm, window, cx| {
                let ix = this.sel;
                this.confirm(ix, window, cx)
            }))
            .on_action(cx.listener(|this, _: &act::SelectNext, _, cx| this.move_sel(1, cx)))
            .on_action(cx.listener(|this, _: &act::SelectPrev, _, cx| this.move_sel(-1, cx)))
            .occlude()
            .absolute()
            .left(px(12.0))
            .right(px(12.0))
            .bottom(px(12.0))
            .max_w(px(640.0))
            .bg(theme.bg_soft)
            .border_1()
            .border_color(theme.border_strong)
            .rounded(px(RADIUS_LG))
            .shadow(vec![shadow(8.0, 24.0, theme.var("--shadow-strong"))])
            .px(px(6.0))
            .py(px(8.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .px(px(10.0))
                    .pb(px(4.0))
                    .text_size(px(12.0))
                    .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.warning).child(ts!("recover.title")))
                    .child(div().font(mono_font()).text_size(px(11.0)).text_color(theme.fg_muted).child(self.cwd.clone()))
                    .child(div().text_size(px(11.0)).text_color(theme.fg_subtle).child(ts!("recover.hint"))),
            )
            .children(rows)
            .children(if busy { Some(div().px(px(10.0)).pt(px(4.0)).text_size(px(11.0)).text_color(theme.fg_muted).child(ts!("recover.busy"))) } else { None })
            .children(self.error.clone().map(|e| div().px(px(10.0)).pt(px(4.0)).text_size(px(11.0)).text_color(theme.danger).child(e)))
    }
}
