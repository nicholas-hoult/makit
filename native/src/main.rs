//! makit's native GPUI interface (#226). The entry point only calls `app::run`; see lib.rs for the structure.
//!
//! The exceptions are the `mcp` subcommand (#372, a stdio MCP server for outside programs) and the `hook` subcommand (#215 phase 1): Claude Code starts this process for every hook event, via
//! `"$EXE" hook "$SOCK"` installed in `~/.claude/hooks/makit-hook.sh`, so it has to branch off before any GPUI window is created,
//! or every hook event would flash the UI.

// Release builds on Windows are GUI-subsystem so no console window opens next to the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("hook") => std::process::exit(makit_core::hook::hook_cli(args.next().as_deref())),
        // #372: a stdio MCP server for outside programs; like `hook`, it must never create a window
        Some("mcp") => std::process::exit(makit_core::mcp::mcp_cli()),
        _ => {}
    }
    makit_native::app::run();
}
