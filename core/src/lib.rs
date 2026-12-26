//! makit-core: makit's business logic, independent of any UI framework (#226).
//!
//! The GPUI app (`native/`) calls this directly.
//!
//! | Module | Contents |
//! |---|---|
//! | `sessions` | Session scanning (`list_sessions` full / `list_sessions_by_paths` incremental), details, single meta, reverse lookup by cwd |
//! | `scan_cache` | Incremental jsonl cursor (inode + offset), persisted to `scan-cache.json` |
//! | `running` | Running state (`~/.claude/sessions/*.json`), pty_id -> session binding |
//! | `process` | Process table, process environment variables, descendant processes, killing processes when a tab closes (process tree + `MAKIT_PTY_ID` marker) |
//! | `recovery` | Recovery after the launch directory is lost (rebuild / point to a new location), storage-key symlink |
//! | `archive` | Archive (`archived.json`) |
//! | `paths` | Opening paths, batch existence checks, tool logos |
//! | `watcher` | Session directory watching, calls back with `WatchEvent` |
//! | `hook` | Claude Code Notification hook: script installation + unix socket server, calls back for each line |
//! | `mcp` | `makit-native mcp` (#372): a stdio MCP server for outside programs, a thin client of `link` (list / read / rename / send) |
//! | `link` | Local session link `~/.makit/link.sock` (#299): other programs on this machine can list sessions and read conversations (read-only) |
//! | `link_v2` | UBot's extra surface of the session interface (#344): device identity, session tags (role / request id), `session_opened` / `session_ended` events |
//! | `pty_prep` | Pure logic before PTY launch: cwd correction / cwd gate / resume id / shell integration files |
//! | `pty_batch` | PTY output coalescing cadence |
//! | `perf` | perf.log instrumentation |
//! | `ai_provider` | Codex session parsing |
//! | `instance` | Single-instance lock (#291) |
//! | `transcript` | Conversation model: claude jsonl / codex rollout -> unified `Item` list + incremental reader (#231) |
//! | `statusline_store` | What the status line helper reports (#340): per-session snapshots, account usage windows, `usage.json`, the `--settings` file |
//! | `worktree` | git worktree listing |

pub mod i18n;
pub mod ai_provider;
pub mod archive;
pub mod claude_config;
pub mod doctor;
pub mod environment;
pub mod fsid;
pub mod hook;
pub mod last_running;
pub mod link;
pub mod link_v2;
pub mod mcp;
pub mod instance;
pub mod opencode;
pub mod paths;
pub mod perf;
pub mod process;
pub mod pty_batch;
pub mod statusline_store;
pub mod pty_prep;
pub mod reader_pool;
pub mod recovery;
pub mod running;
pub mod scan_cache;
pub mod search;
pub mod sessions;
pub mod transcript;
pub mod trash;
pub mod update;
pub mod watcher;
pub mod worktree;

pub use process::ProcessInfo;
pub use running::{PtyBinding, RunningMeta};
pub use sessions::{ConversationMessage, SessionMeta};

// UI-facing strings: `locales/{zh,en}.json`, looked up with `ts!("key")`. Chinese is the fallback.
rust_i18n::i18n!("locales", fallback = "zh");
