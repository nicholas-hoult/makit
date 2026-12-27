//! Session operations (UI checklist section M): pin, archive / unarchive (running sessions get a system confirm dialog first), copy, reveal in Finder, open session.
//! Shared by the sidebar context menu, ⌘K and the detail panel; other packages call these directly.

use crate::ts;
use gpui::{App, AsyncApp, ClipboardItem, PromptButton, PromptLevel, Window};
use makit_core::SessionMeta;

use super::{host, show_toast, toast};
use crate::state::binding::{decide_link_resume, decide_open, LinkResumeDecision, OpenDecision};
use crate::state::AppState;
use crate::workspace::model::{collect_containers, resume_cmd, resume_init_command, Dir, Opened, Side, TabKind, TabSpec};

fn tool_of(s: &SessionMeta) -> Option<&str> {
    makit_core::ai_provider::tool_arg(&s.tool)
}

/// The resume command to copy: `cd <cwd> && claude -r <id>` (for codex, `codex resume <id>`)
pub fn resume_command(s: &SessionMeta) -> String {
    format!("cd {} && {}", s.cwd, resume_cmd(&s.session_id, tool_of(s), None))
}

pub fn toggle_pin(session_id: &str, cx: &mut App) {
    let state = AppState::global(cx);
    state.update(cx, |s, cx| s.toggle_pin(session_id, cx));
}

/// Copy to the clipboard + toast (「已复制 / 已复制路径 / 已复制命令」 (Copied / Path copied / Command copied), 1.4s).
/// GPUI's clipboard write returns no failure, so there is no 「复制失败」 (Copy failed) branch
pub fn copy_text(text: impl Into<String>, ok_msg: &str, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    show_toast(ok_msg.to_string(), toast::COPY_OK, cx);
}

/// Silent copy (copies from the sidebar menu show no toast, checklist section M)
pub fn copy_silent(text: impl Into<String>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

/// Reveal in Finder (`open_path reveal`). The caller passes the path: for sessions prefer last_cwd
pub fn reveal_in_finder(path: String, cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let r = cx.background_executor().spawn(async move { makit_core::paths::open_path(path, true) }).await;
        if let Err(e) = r {
            let _ = cx.update(|cx| show_toast(ts!("session.toast.open_failed", error = e), toast::REVEAL_FAIL, cx));
        }
    })
    .detach();
}

/// The session's most recent directory (for reveal in Finder): last_cwd first
pub fn best_cwd(s: &SessionMeta) -> String {
    if s.last_cwd.is_empty() { s.cwd.clone() } else { s.last_cwd.clone() }
}

fn update_session(session_id: &str, cx: &mut App, f: impl FnOnce(&mut SessionMeta)) {
    let state = AppState::global(cx);
    state.update(cx, |s, cx| {
        if let Some(m) = s.sessions.iter_mut().find(|m| m.session_id == session_id) {
            f(m);
            s.sessions_changed(cx);
        }
    });
}

/// Archive / unarchive. Archiving a running session first shows a **system** confirm dialog (NSAlert, not custom-drawn):
/// archiving closes all of this session's tabs (killing child processes too). On success, optimistically set running to false and status to idle.
pub fn toggle_archive(session_id: &str, window: &mut Window, cx: &mut App) {
    let state = AppState::global(cx);
    let Some(s) = state.read(cx).session(session_id).cloned() else { return };
    if s.archived {
        let id = s.session_id.clone();
        cx.spawn(async move |cx: &mut AsyncApp| {
            let sid = id.clone();
            let r = cx.background_executor().spawn(async move { makit_core::archive::unarchive_session(sid) }).await;
            let _ = cx.update(|cx| match r {
                Ok(()) => update_session(&id, cx, |m| m.archived = false),
                Err(e) => show_toast(ts!("sidebar.toast.archive_failed", error = e), toast::ARCHIVE_FAIL, cx),
            });
        })
        .detach();
        return;
    }
    let confirm = s.running.then(|| {
        window.prompt(
            PromptLevel::Warning,
            &ts!("sidebar.archive.confirm_title"),
            Some(&ts!("sidebar.archive.confirm_detail", pid = s.pid)),
            &[PromptButton::ok(ts!("sidebar.menu.archive")), PromptButton::cancel(ts!("common.cancel"))],
            cx,
        )
    });
    let id = s.session_id.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Some(rx) = confirm {
            if rx.await.ok() != Some(0) {
                return;
            }
        }
        // Mark first: stops the background running-state merge from overwriting the archive state while writing to disk (same as archivingRef in TS)
        let _ = cx.update(|cx| AppState::global(cx).update(cx, |st, _| st.archiving.insert(id.clone())));
        let sid = id.clone();
        let r = cx.background_executor().spawn(async move { makit_core::archive::archive_session(sid) }).await;
        let _ = cx.update(|cx| {
            AppState::global(cx).update(cx, |st, _| st.archiving.remove(&id));
            match r {
                Ok(()) => {
                    close_session_tabs(&id, cx);
                    update_session(&id, cx, |m| {
                        m.archived = true;
                        m.running = false;
                        m.status = "idle".into();
                    });
                }
                Err(e) => show_toast(ts!("sidebar.toast.archive_failed", error = e), toast::ARCHIVE_FAIL, cx),
            }
        });
    })
    .detach();
}

/// Batch archive (#294): one confirm when any of them is running or open in a tab, one write of archived.json,
/// then each one's tabs are closed and its child processes killed (same as the single archive). The caller has
/// already left out pinned / archived ones (`sidebar::multi_select::plan_archive`); `pinned_skipped` only goes
/// into the toast.
pub fn archive_sessions(ids: Vec<String>, active: usize, pinned_skipped: usize, window: &mut Window, cx: &mut App) {
    if ids.is_empty() {
        return;
    }
    let n = ids.len();
    let confirm = (active > 0).then(|| {
        window.prompt(
            PromptLevel::Warning,
            &ts!("sidebar.archive.batch_confirm_title", n = n),
            Some(&ts!("sidebar.archive.batch_confirm_detail", m = active)),
            &[PromptButton::ok(ts!("sidebar.menu.archive")), PromptButton::cancel(ts!("common.cancel"))],
            cx,
        )
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Some(rx) = confirm {
            if rx.await.ok() != Some(0) {
                return;
            }
        }
        // mark first, as the single archive does: keeps the background running-state merge off them during the write
        let _ = cx.update(|cx| AppState::global(cx).update(cx, |st, _| st.archiving.extend(ids.iter().cloned())));
        let batch = ids.clone();
        let r = cx.background_executor().spawn(async move { makit_core::archive::archive_sessions(&batch) }).await;
        let _ = cx.update(|cx| {
            AppState::global(cx).update(cx, |st, _| ids.iter().for_each(|id| { st.archiving.remove(id); }));
            match r {
                Ok(_) => {
                    for id in &ids {
                        close_session_tabs(id, cx);
                    }
                    update_sessions(&ids, cx, |m| {
                        m.archived = true;
                        m.running = false;
                        m.status = "idle".into();
                    });
                    let msg = if pinned_skipped > 0 {
                        ts!("sidebar.toast.archived_n_pinned_skipped", n = n, k = pinned_skipped)
                    } else {
                        ts!("sidebar.toast.archived_n", n = n)
                    };
                    show_toast(msg, toast::BATCH_ARCHIVED, cx);
                }
                Err(e) => show_toast(ts!("sidebar.toast.archive_failed", error = e), toast::ARCHIVE_FAIL, cx),
            }
        });
    })
    .detach();
}

/// Batch unarchive (#294): one write, no confirm (nothing is closed)
pub fn unarchive_sessions(ids: Vec<String>, cx: &mut App) {
    if ids.is_empty() {
        return;
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        let batch = ids.clone();
        let r = cx.background_executor().spawn(async move { makit_core::archive::unarchive_sessions(&batch) }).await;
        let _ = cx.update(|cx| match r {
            Ok(_) => {
                update_sessions(&ids, cx, |m| m.archived = false);
                show_toast(ts!("sidebar.toast.unarchived_n", n = ids.len()), toast::BATCH_ARCHIVED, cx);
            }
            Err(e) => show_toast(ts!("sidebar.toast.archive_failed", error = e), toast::ARCHIVE_FAIL, cx),
        });
    })
    .detach();
}

/// `update_session` for many, with one `sessions_changed`
fn update_sessions(ids: &[String], cx: &mut App, f: impl Fn(&mut SessionMeta)) {
    let state = AppState::global(cx);
    state.update(cx, |s, cx| {
        let mut changed = false;
        for m in s.sessions.iter_mut().filter(|m| ids.contains(&m.session_id)) {
            f(m);
            changed = true;
        }
        if changed {
            s.sessions_changed(cx);
        }
    });
}

/// Close all of this session's tabs (WorkspaceView::close_tab also kills the terminal and its recorded child processes).
/// Not open in any tab: still kill its recorded child processes (the ones that escaped the process group), as the
/// sidebar's own archive used to — otherwise they would outlive the archived session.
fn close_session_tabs(session_id: &str, cx: &mut App) {
    let st = AppState::global(cx);
    let targets: Vec<(String, String)> = {
        let s = st.read(cx);
        collect_containers(&s.workspace.state.root)
            .into_iter()
            .flat_map(|c| c.tabs.iter().filter(|t| t.session_id.as_deref() == Some(session_id)).map(move |t| (c.id.clone(), t.id.clone())))
            .collect()
    };
    if targets.is_empty() {
        let pids: Vec<u32> = st.read(cx).session(session_id).map(|m| m.child_processes.iter().map(|p| p.pid).collect()).unwrap_or_default();
        if !pids.is_empty() {
            makit_core::process::kill_pids(&pids);
        }
        return;
    }
    let Some(h) = host(cx) else { return };
    let ws = h.read(cx).workspace.clone();
    for (cid, tid) in targets.into_iter().rev() {
        ws.update(cx, |w, cx| w.close_tab(&cid, &tid, cx));
    }
}

/// Before resuming, make sure the storage path symlink exists (`ensureSessionPath`). Failure doesn't block the user (resume still opens), but leaves a log trace
fn ensure_symlink(s: &SessionMeta) {
    if s.cwd.is_empty() || s.storage_folder.is_empty() {
        return;
    }
    if let Err(e) = makit_core::recovery::ensure_session_symlink(s.session_id.clone(), s.cwd.clone(), s.storage_folder.clone()) {
        log::warn!(target: "session", "session {}: creating the storage symlink before resuming failed: {e}", s.short_id);
    }
}

/// What the "already running elsewhere" dialog copies for the button the user pressed: 0 = the PID, 1 = the resume command, anything else
/// (Close, Escape, a dismissed dialog) copies nothing (#1).
fn blocked_copy_text(choice: Option<usize>, pid: u32, command: String) -> Option<String> {
    match choice {
        Some(0) => Some(pid.to_string()),
        Some(1) => Some(command),
        _ => None,
    }
}

/// Open a session (`openResumeTab`): if it is already in one of this app's tabs (a resume tab, a bound shell tab, or the process's `MAKIT_PTY_ID`
/// points at a tab), switch to it; a process in another terminal gets a dialog with its PID and resume command (#357); otherwise check the capacity cap
/// (`capacity_decision`), ensure the symlink, open a resume tab. Decision logic in `state::binding::decide_open` (#253). `window` is for those two dialogs: the
/// blocked-session one and the capacity cap's 「每次问」 (Ask each time) confirm (#D-2090)
pub fn open_session(session_id: &str, window: &mut Window, cx: &mut App) {
    let state = AppState::global(cx);
    let Some(s) = state.read(cx).session(session_id).cloned() else { return };
    let decision = decide_open(&state.read(cx).workspace.state.root, &s);
    log::info!(target: "session", "open session {}: {}", s.short_id, match &decision {
        OpenDecision::Switch { .. } => ts!("session.decision.switch").to_string(),
        OpenDecision::BlockedExternal { pid, cwd } => ts!("session.decision.external", pid = pid, cwd = cwd),
        OpenDecision::OpenNew => ts!("session.decision.open_new").to_string(),
    });
    match decision {
        OpenDecision::Switch { container_id, tab_id } => switch_to_open_tab(&container_id, &tab_id, cx),
        OpenDecision::BlockedExternal { pid, cwd } => show_blocked_external(&s, pid, &cwd, window, cx),
        OpenDecision::OpenNew => open_new_session(s, window, cx),
    }
}

/// Opening a session on purpose brings its stopped tab back (#287)
fn switch_to_open_tab(container_id: &str, tab_id: &str, cx: &mut App) {
    AppState::global(cx).update(cx, |st, cx| {
        st.workspace.tab_click(container_id, tab_id);
        st.workspace.set_tab_stopped(tab_id, false);
        st.workspace_changed(cx);
    });
}

/// A process in another terminal runs this session. A toast vanished in 3 seconds and could not be copied from: the user needs the PID to `kill` it and
/// the command to find the terminal that runs it (#1), so this is a dialog with the two things worth copying.
fn show_blocked_external(s: &SessionMeta, pid: u32, cwd: &str, window: &mut Window, cx: &mut App) {
    let command = resume_command(s);
    let rx = window.prompt(
        PromptLevel::Info,
        &ts!("session.blocked.title"),
        Some(&ts!("session.blocked.detail", pid = pid, cwd = cwd, cmd = command)),
        &[PromptButton::ok(ts!("session.blocked.copy_pid")), PromptButton::new(ts!("session.blocked.copy_cmd")), PromptButton::cancel(ts!("session.blocked.close"))],
        cx,
    );
    let command = resume_command(s);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Some(text) = blocked_copy_text(rx.await.ok(), pid, command) else { return };
        let _ = cx.update(|cx| copy_text(text, &ts!("common.copied"), cx));
    })
    .detach();
}

/// Whether a session can be opened as a **new** tab: no tab of this app has it and no process runs it (#374). A split or a drag that skips this check
/// starts a second `claude -r` for a session that is already running, and the two processes then write one transcript each from their own context.
/// An unknown session counts as free (nothing to collide with).
pub fn session_is_free_to_open(session_id: &str, cx: &App) -> bool {
    let state = AppState::global(cx).read(cx);
    let Some(s) = state.session(session_id) else { return true };
    decide_open(&state.workspace.state.root, s) == OpenDecision::OpenNew
}

/// Opens a brand-new tab for `s`, going through the capacity cap first (#D-2090 wiring phase). Shared by the sidebar's
/// own open (this file) and link.sock's `resume` when it has nowhere to revive (`resume_session` below). Returns
/// the tab id that now holds it, so a remote caller (link.sock) can force its terminal to actually spawn before
/// replying (#D-2118) -- the local sidebar/⌘K callers just discard it, same as before.
fn do_open_new(s: &SessionMeta, permission_mode: Option<&str>, cx: &mut App) -> String {
    ensure_symlink(s);
    let title = crate::sidebar::groups::session_title(&s.display_name, &s.first_user_msg, &s.short_id);
    let state = AppState::global(cx);
    state.update(cx, |st, cx| {
        let opened = st.workspace.open_session(&s.session_id, &s.short_id, &s.cwd, Some(&title), tool_of(s), permission_mode);
        st.workspace_changed(cx);
        match opened {
            Opened::New { tab_id } | Opened::Existing { tab_id, .. } => tab_id,
        }
    })
}

/// The capacity cap acting on a **local** trigger (sidebar click / ⌘K / Enter / "恢复" (Resume)): unlike the remote
/// link.sock path, the person triggering this is sitting right at the machine, so `AskEachTime` gets an actual
/// confirm dialog here instead of degrading to a refusal (#D-2090; see `capacity_block` below for the remote side
/// of that split). `action` is the thing to actually do once there is room -- opening a new tab, a split, or
/// reviving a stopped one are otherwise identical from here on (#D-2106 added the second and third).
fn with_capacity_check(window: &mut Window, cx: &mut App, action: impl FnOnce(&mut App) + 'static) {
    use crate::state::capacity::EvictionDecision;
    match capacity_decision(cx) {
        None => action(cx),
        Some((limit, EvictionDecision::Blocked(_))) => show_toast(limit.reason().to_string(), toast::CAPACITY_BLOCKED, cx),
        Some((_, EvictionDecision::AutoSleep { session_id })) => {
            sleep_eviction_victim(&session_id, cx);
            action(cx);
        }
        Some((_, EvictionDecision::AskToSleep { session_id: victim })) => {
            let label = AppState::global(cx).read(cx).session(&victim).map(|m| m.short_id.clone()).unwrap_or_else(|| victim.clone());
            let rx = window.prompt(
                PromptLevel::Warning,
                &ts!("capacity.ask_evict.title"),
                Some(&ts!("capacity.ask_evict.detail", session = label)),
                &[PromptButton::ok(ts!("capacity.ask_evict.confirm")), PromptButton::cancel(ts!("common.cancel"))],
                cx,
            );
            cx.spawn(async move |cx: &mut AsyncApp| {
                if rx.await.ok() != Some(0) {
                    return;
                }
                let _ = cx.update(|cx| {
                    sleep_eviction_victim(&victim, cx);
                    action(cx);
                });
            })
            .detach();
        }
    }
}

fn open_new_session(s: SessionMeta, window: &mut Window, cx: &mut App) {
    with_capacity_check(window, cx, move |cx| {
        do_open_new(&s, None, cx);
    });
}

/// Puts the eviction queue's victim to sleep (#287's stop-but-keep-tab, via `WorkspaceView::stop_tabs_now`
/// directly rather than the confirm-having `stop_tabs`): the victim is always idle (`capacity::evictable`'s own
/// precondition), so the busy-confirm `stop_tabs` would show never applies here, and skipping it means this needs
/// no `Window` -- important for the `AskToSleep` branch above, which calls this from inside an async continuation
/// after its own confirm dialog, where there is no `Window` to give it.
fn sleep_eviction_victim(session_id: &str, cx: &mut App) {
    let Some(h) = host(cx) else { return };
    let ws = h.read(cx).workspace.clone();
    let tids = stoppable_tabs(&AppState::global(cx).read(cx).workspace.state, session_id);
    if tids.is_empty() {
        return;
    }
    let session_id = session_id.to_string();
    // Deferred like `do_resume_tab` (#361): a stopped tab's own resume button runs this from inside a `WorkspaceView` update, and updating
    // that entity again right here aborts the app. The deferred resume queued after this one still runs after it, so the victim is asleep
    // before the resumed session starts.
    cx.defer(move |cx| {
        ws.update(cx, |w, cx| w.stop_tabs_now(&tids, cx));
        // Marks it for the sidebar (#D-2106): "put to sleep by the cap", not "the user stopped it". `sessions_changed`
        // self-heals this the moment the session is seen running again, from any resume path.
        AppState::global(cx).update(cx, |s, _| {
            s.evicted_sessions.insert(session_id);
        });
    });
}

/// The live capacity decision (#D-2090 wiring phase): resource readings + the active session list + the user's chosen
/// threshold/policy settings. `None` means there is room, proceed as normal. Returns the triggering `CapacityLimit`
/// alongside the decision so callers that end up refusing (`Blocked`, or a remote caller's `AskToSleep`) have a
/// reason to report without recomputing it.
pub fn capacity_decision(cx: &App) -> Option<(crate::state::capacity::CapacityLimit, crate::state::capacity::EvictionDecision)> {
    use crate::state::capacity::*;
    let state = AppState::global(cx);
    let s = state.read(cx);
    let active_count = s.sessions.iter().filter(|m| m.running).count();
    let available_mem_ratio = crate::state::resources::available_mem_ratio().unwrap_or(1.0);
    let load_1m = crate::state::resources::load_1m().unwrap_or(0.0);
    let limits = limits_from_prefs(s.prefs.capacity.max_active, s.prefs.capacity.min_free_mem_percent, s.prefs.capacity.max_load_1m);
    let limit = capacity_limit(active_count, available_mem_ratio, load_1m, limits)?;
    let pinned: std::collections::HashSet<String> = s.prefs.pinned_sessions.iter().cloned().collect();
    let focused = focused_session_ids(&s.workspace.state.root);
    let candidates = active_candidates(&s.sessions, &pinned, &focused);
    let victim = eviction_victim(&candidates);
    let policy = policy_from_str(&s.prefs.capacity.eviction_policy);
    Some((limit, decide_eviction(limit, victim, policy)))
}

/// The three capacity thresholds (#316), as the local-session link protocol tags them (#D-2099: the supervisor's own
/// automation wants to switch on this instead of parsing the English message).
fn core_capacity_kind(limit: crate::state::capacity::CapacityLimit) -> makit_core::link::CapacityLimitKind {
    use crate::state::capacity::CapacityLimit::*;
    use makit_core::link::CapacityLimitKind as K;
    match limit {
        Count => K::Count,
        LowMemory => K::LowMemory,
        HighLoad => K::HighLoad,
    }
}

/// The capacity cap acting on `open` / `resume` through the local-session link (#D-2066, #D-2078, #D-2090): a
/// remote caller never gets asked interactively -- it cannot see or answer a confirm dialog on this machine (TRD
/// #316: "a caller across the link cannot decide on behalf of the local user") -- so `AskToSleep` resolves the same as `Off` here, a plain
/// refusal with the reason. `Auto` still actually sleeps the victim and lets the request through; `None` means
/// there is room. Readings that cannot be taken (non-macOS, `vm_stat` missing) fail open: a cap nobody can
/// satisfy would make the cap itself the outage.
pub fn capacity_block(cx: &mut App) -> Option<makit_core::link::OpenError> {
    use crate::state::capacity::EvictionDecision;
    match capacity_decision(cx)? {
        (_, EvictionDecision::AutoSleep { session_id }) => {
            sleep_eviction_victim(&session_id, cx);
            None
        }
        (limit, _) => Some(makit_core::link::OpenError::capacity(core_capacity_kind(limit), limit.reason())),
    }
}

/// Resume an ended session asked for through the local-session link (#299, #D-2044). Whether it is already
/// running is checked by the caller (the `resume` op, before this is even reached) -- this only decides where:
/// reuse the tab it still has (stopped, or just sitting on its exited terminal) instead of opening a second one
/// (`state::binding::decide_link_resume`). Plain `open_session` above cannot be reused here: its "switch to an
/// existing tab" path only clears `stopped`, which does nothing for a tab whose terminal simply exited on its own
/// without ever being marked stopped, leaving it sitting dead instead of actually resuming -- `resume_tab` is the
/// one path that rebuilds the terminal in both cases.
///
/// Whether to open a *new* tab when there is nothing to reuse is the caller's call, not makit's (#D-2138/#D-2140:
/// that policy belongs to whoever is orchestrating resumes across sessions -- the supervisor's own loop, which defaults to
/// `allow_new_tab: false`). When it is `false` and `decide_link_resume` comes back `OpenNew`, this refuses with
/// `OpenError::no_tab` and opens nothing.
///
/// Remote-only (called from `link_switch`'s `MainOp::Resume`, which already ran `capacity_block` before this):
/// the local sidebar/palette resume a stopped tab through `WorkspaceView::resume_tab` directly, uncapped for now
/// (#D-2090 phasing: manually resuming one tab you already know is a one-off, visible action, not the cause of this incident; left for later)
///
/// Returns the tab id it just revived / opened and which it was -- the caller (`link_switch::run`) uses the id to
/// force that one tab's terminal to actually spawn before replying `ok` (#D-2118: this used to reply `ok` right
/// after this call returned, while the PTY itself only gets built on the next render pass, so a fast follow-up
/// `screen` / `input` from the other side saw "session not open in makit").
/// `permission_mode` (#D-2168) only matters when the `OpenNew` branch really opens a new tab: the `Revive` branch reuses an existing tab,
/// whose launch command was fixed long ago, so there is no new command to build and it is silently ignored -- an architectural limit, not an omission
pub fn resume_session(session_id: &str, allow_new_tab: bool, permission_mode: Option<&str>, cx: &mut App) -> Result<(String, makit_core::link::ResumeAction), makit_core::link::OpenError> {
    use makit_core::link::{OpenError, ResumeAction, ResumePlan};
    let state = AppState::global(cx);
    let Some(s) = state.read(cx).session(session_id).cloned() else {
        return Err(OpenError::from("session not found"));
    };
    match decide_link_resume(&state.read(cx).workspace.state.root, session_id) {
        LinkResumeDecision::Revive { tab_id } => {
            let Some(h) = host(cx) else { return Err(OpenError::from("makit window is not ready")) };
            let ws = h.read(cx).workspace.clone();
            // #338: a tab whose tool exited leaves only its shell behind. Reporting that as `reused_tab` without
            // starting anything is what left 11 sessions `ended` (2026-12-03), so type the resume command into it.
            match ws.read(cx).tab_resume_plan(&tab_id, cx) {
                ResumePlan::ReuseLive => Ok((tab_id, ResumeAction::ReusedTab)),
                ResumePlan::TypeCommand => {
                    let text = format!("{}\r", resume_command(&s));
                    ws.update(cx, |w, cx| w.type_into_tab(&tab_id, &text, cx));
                    Ok((tab_id, ResumeAction::RestartedInTab))
                }
                ResumePlan::Revive => {
                    ws.update(cx, |w, cx| w.resume_tab(&tab_id, cx));
                    Ok((tab_id, ResumeAction::ReusedTab))
                }
            }
        }
        LinkResumeDecision::OpenNew if !allow_new_tab => Err(OpenError::no_tab("no tab for this session and allow_new_tab is false")),
        LinkResumeDecision::OpenNew => {
            // claude-only (#D-2168): `tool_arg` returns `None` for claude itself (it's the default everywhere
            // else matches on it), so `is_none()` here means "this session's tool is claude". codex/opencode's
            // own flags mean something different, so a `permission_mode` meant for claude is silently dropped
            // rather than handed to a tool it was never meant for.
            let permission_mode = permission_mode.filter(|_| tool_of(&s).is_none());
            Ok((do_open_new(&s, permission_mode, cx), ResumeAction::OpenedNewTab))
        }
    }
}

/// The tabs bound to this session that can be stopped (#287)
pub fn stoppable_tabs(ws: &crate::workspace::model::WorkspaceState, session_id: &str) -> Vec<String> {
    collect_containers(&ws.root)
        .into_iter()
        .flat_map(|c| c.tabs.iter())
        .filter(|t| t.session_id.as_deref() == Some(session_id) && crate::workspace::model::can_stop(t))
        .map(|t| t.id.clone())
        .collect()
}

/// Shared gate for `stop`/`close` (#D-2299/#D-2300): refuse by default while the session is busy or waiting for approval -- the local UI equivalent shows a confirm
/// dialog asking 「真的要停吗」 (Really stop?), but no one on a remote caller can click it, so refuse outright with a structured reason; `force:true` equals clicking confirm.
fn refuse_unless_force(s: &SessionMeta, force: bool) -> Result<(), makit_core::link::OpenError> {
    use crate::sidebar::groups::{run_state, RunState};
    use makit_core::link::OpenError;
    let rs = run_state(s.running, &s.status, &s.waiting_for);
    if force || !crate::workspace::model::stop_needs_confirm(rs) {
        return Ok(());
    }
    let label = match rs {
        RunState::Busy => "busy",
        RunState::Waiting => "waiting for approval",
        RunState::Idle | RunState::Stopped => unreachable!("stop_needs_confirm only returns true for Busy/Waiting"),
    };
    Err(OpenError::needs_force(format!("session {} is {label}; pass force:true to do this anyway", s.short_id)))
}

/// Link.sock `stop` (#D-2299): by `session_id`, stop the process of the one tab bound to it (the protocol assumes one tab per session, like
/// `resume`/`has_tab`), keeping the tab itself (equivalent to the sidebar's 「停止会话」 (Stop session), run directly without the confirm dialog). No tab bound
/// to it (already `none`/`stopped`) counts as nothing to do and returns `Ok`, not an error -- `force` only decides whether to bypass the busy confirm,
/// it doesn't change what "nothing to stop" means.
pub fn stop_session_for_link(session_id: &str, force: bool, cx: &mut App) -> Result<(), makit_core::link::OpenError> {
    use makit_core::link::OpenError;
    let state = AppState::global(cx);
    let Some(s) = state.read(cx).session(session_id).cloned() else {
        return Err(OpenError::from("session not found"));
    };
    refuse_unless_force(&s, force)?;
    let Some(tab_id) = state.read(cx).workspace.tab_of_session(session_id) else {
        return Ok(());
    };
    let Some(h) = host(cx) else { return Err(OpenError::from("makit window is not ready")) };
    let ws = h.read(cx).workspace.clone();
    ws.update(cx, |w, cx| w.stop_tabs_now(&[tab_id], cx));
    Ok(())
}

/// Link `archive` / `unarchive` (#372): the file is already written; bring the app's list in line (a stopped tab of an archived session goes, as with the sidebar's archive).
pub fn set_archived_for_link(session_id: &str, archived: bool, cx: &mut App) {
    if archived {
        close_session_tabs(session_id, cx);
    }
    update_session(session_id, cx, |m| {
        m.archived = archived;
        if archived {
            m.running = false;
            m.status = "idle".into();
        }
    });
}

/// Link `delete` (#372): the files are already in the trash; drop the session from the app's list and close its tab.
pub fn remove_session_for_link(session_id: &str, cx: &mut App) {
    close_session_tabs(session_id, cx);
    AppState::global(cx).update(cx, |s, cx| {
        s.sessions.retain(|m| m.session_id != session_id);
        s.sessions_changed(cx);
    });
}

/// Link.sock `close` (#D-2300): by `session_id`, actually close the one tab bound to it (the tab goes away, not kept marked stopped);
/// the process is killed the usual close-tab way (#3's `MAKIT_PTY_ID` cleanup). Refusal rules as in [`stop_session_for_link`]; no tab bound to it
/// is also "nothing to do" and returns `Ok`.
pub fn close_session_for_link(session_id: &str, force: bool, cx: &mut App) -> Result<(), makit_core::link::OpenError> {
    use makit_core::link::OpenError;
    let state = AppState::global(cx);
    let Some(s) = state.read(cx).session(session_id).cloned() else {
        return Err(OpenError::from("session not found"));
    };
    refuse_unless_force(&s, force)?;
    let found = {
        let st = state.read(cx);
        st.workspace.tab_of_session(session_id).and_then(|tid| st.workspace.locate_tab(&tid).map(|(c, _)| (c.id.clone(), tid)))
    };
    let Some((cid, tid)) = found else {
        return Ok(());
    };
    let Some(h) = host(cx) else { return Err(OpenError::from("makit window is not ready")) };
    let ws = h.read(cx).workspace.clone();
    ws.update(cx, |w, cx| w.close_tab(&cid, &tid, cx));
    Ok(())
}

/// Sidebar "Stop": stop every tab of this session, keeping them (#287)
pub fn stop_session_tabs(session_id: &str, window: &mut Window, cx: &mut App) {
    let Some(h) = host(cx) else { return };
    let ws = h.read(cx).workspace.clone();
    let tids = stoppable_tabs(&AppState::global(cx).read(cx).workspace.state, session_id);
    ws.update(cx, |w, cx| w.stop_tabs(tids, window, cx));
}

fn do_open_split(s: &SessionMeta, dir: Dir, cx: &mut App) {
    ensure_symlink(s);
    let spec = TabSpec {
        kind: TabKind::Resume,
        cwd: s.cwd.clone(),
        init_command: Some(resume_init_command(&s.session_id, tool_of(s), None)),
        session_id: Some(s.session_id.clone()),
        session_short_id: Some(s.short_id.clone()),
    };
    let state = AppState::global(cx);
    state.update(cx, |st, cx| {
        let cid = st.workspace.state.active_container_id.clone();
        st.workspace.split_with_session(&cid, dir, Side::After, &spec);
        st.workspace_changed(cx);
    });
}

/// ⌘K open in split (`handleSplitWithSession`, dir V = side by side, H = stacked): capacity-checked like `open_session` (#D-2106 --
/// #D-2090 left this one unchecked, and the supervisor asked for it to close the gap)
pub fn open_session_split(session_id: &str, dir: Dir, window: &mut Window, cx: &mut App) {
    let Some(s) = AppState::global(cx).read(cx).session(session_id).cloned() else { return };
    // #374: a split used to start a second process for a session that was already open; now it goes to the open one (or explains who runs it)
    if !session_is_free_to_open(session_id, cx) {
        log::info!(target: "session", "split session {}: already open or running, not splitting", s.short_id);
        open_session(session_id, window, cx);
        return;
    }
    log::info!(target: "session", "split session {}: opening a new split", s.short_id);
    with_capacity_check(window, cx, move |cx| do_open_split(&s, dir, cx));
}

fn do_resume_tab(tab_id: &str, cx: &mut App) {
    let tab_id = tab_id.to_string();
    // Most callers are already inside a `WorkspaceView` update: the stopped page's own button, Enter on a stopped tab, a terminal that asks to
    // be resumed. Updating that same entity again from here is a double lease, which GPUI answers by aborting the whole app. So the update is
    // deferred until the current one has finished (stopped-session resume crashed on every use, 0.2.41 and earlier).
    cx.defer(move |cx| {
        let Some(h) = host(cx) else { return };
        let ws = h.read(cx).workspace.clone();
        ws.update(cx, |w, cx| w.resume_tab(&tab_id, cx));
    });
}

/// Resumes a tab the user already knows about: a stopped tab's own "恢复" (Resume) button, the sidebar's right-click "恢复" (Resume),
/// Enter on a stopped tab, or a terminal whose process exited on its own offering "press Enter to resume" (#287).
/// Capacity-checked like `open_session` (#D-2106 -- #D-2090 left this one unchecked: a one-off, visible action on a
/// tab the user already has, not the automated mass-open that caused the original incident -- but the supervisor asked for
/// it anyway, closing the gap). The victim `eviction_victim` might pick is never this same tab: it only ever
/// considers *running* sessions, and a tab worth resuming is by definition not one.
pub fn resume_known_tab(tab_id: &str, window: &mut Window, cx: &mut App) {
    let tab_id = tab_id.to_string();
    // #374: the tab's own 「恢复」 only looked at the tab's terminal. When the session already runs somewhere else (another tab, or a terminal outside this app),
    // starting it here made a second process on the same transcript.
    let state = AppState::global(cx);
    let known = {
        let st = state.read(cx);
        st.workspace.locate_tab(&tab_id).and_then(|(_, t)| t.session_id.clone()).and_then(|sid| st.session(&sid).cloned())
    };
    if let Some(s) = known {
        match crate::state::binding::decide_resume_known(&state.read(cx).workspace.state.root, &s, &tab_id) {
            crate::state::binding::ResumeKnownDecision::Proceed => {}
            crate::state::binding::ResumeKnownDecision::Switch { container_id, tab_id: live } => {
                log::info!(target: "session", "resume tab {tab_id} of session {}: already running in tab {live}, switching", s.short_id);
                state.update(cx, |st, cx| {
                    st.workspace.tab_click(&container_id, &live);
                    st.workspace_changed(cx);
                });
                return;
            }
            crate::state::binding::ResumeKnownDecision::BlockedExternal { pid, cwd } => {
                log::info!(target: "session", "resume tab {tab_id} of session {}: running outside this app (pid {pid}), not starting", s.short_id);
                show_blocked_external(&s, pid, &cwd, window, cx);
                return;
            }
        }
    }
    with_capacity_check(window, cx, move |cx| do_resume_tab(&tab_id, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_command_per_tool() {
        let mut s = crate::state::sessions::tests::session("abc");
        s.cwd = "/Users/me/p".into();
        assert_eq!(resume_command(&s), "cd /Users/me/p && claude -r abc");
        s.tool = "codex".into();
        assert_eq!(resume_command(&s), "cd /Users/me/p && codex resume abc");
        s.last_cwd = String::new();
        assert_eq!(best_cwd(&s), "/Users/me/p");
        s.last_cwd = "/Users/me/q".into();
        assert_eq!(best_cwd(&s), "/Users/me/q", "Finder 显示优先 last_cwd");
    }

    /// #D-2299/#D-2300: the busy/waiting-needs-`force` judgment itself, independent of `stop_session_for_link` /
    /// `close_session_for_link` (those need a real `cx: &mut App` to drive `Workspace`/`host`, same as
    /// `resume_session` next to them -- this project's convention is to pull the judgment out into something
    /// plain to unit-test and leave the GPUI-threaded wrapper itself to real-app verification).
    #[test]
    fn refuse_unless_force_only_blocks_busy_or_waiting_without_force() {
        let mut s = crate::state::sessions::tests::session("abc");
        s.running = true;
        s.status = "idle".into();
        assert!(refuse_unless_force(&s, false).is_ok(), "idle never needs force");
        assert!(refuse_unless_force(&s, true).is_ok());

        s.running = false;
        s.status = "idle".into(); // state_of/run_state reads this as Stopped when `running` is false
        assert!(refuse_unless_force(&s, false).is_ok(), "a stopped session has nothing busy to force past");

        s.running = true;
        s.status = "busy".into();
        let err = refuse_unless_force(&s, false).expect_err("busy without force must refuse");
        assert!(err.needs_force);
        assert!(err.message.contains("busy"));
        assert!(refuse_unless_force(&s, true).is_ok(), "force skips the busy refusal");

        s.status = "waiting".into();
        s.waiting_for = "approval needed".into();
        let err = refuse_unless_force(&s, false).expect_err("waiting for approval without force must refuse");
        assert!(err.needs_force);
        assert!(refuse_unless_force(&s, true).is_ok());

        // #308: "waiting" + "input needed" is just sitting at the prompt, not a real approval dialog -- must not
        // need force
        s.waiting_for = "input needed".into();
        assert!(refuse_unless_force(&s, false).is_ok(), "settled prompt-wait is not a real waiting state");
    }
}

#[cfg(test)]
mod blocked_dialog_tests {
    use super::blocked_copy_text;

    /// Why this is tested: the dialog exists so the user can paste the PID into `kill` or the command into another terminal. Swapped
    /// buttons would put the command where a PID is expected, and Close must never touch the clipboard.
    #[test]
    fn each_button_copies_its_own_thing_and_close_copies_nothing() {
        let cmd = "cd /p && claude -r abc".to_string();
        assert_eq!(blocked_copy_text(Some(0), 4242, cmd.clone()), Some("4242".to_string()));
        assert_eq!(blocked_copy_text(Some(1), 4242, cmd.clone()), Some(cmd.clone()));
        assert_eq!(blocked_copy_text(Some(2), 4242, cmd.clone()), None, "Close");
        assert_eq!(blocked_copy_text(None, 4242, cmd), None, "dialog dismissed");
    }
}
