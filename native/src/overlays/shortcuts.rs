//! Shortcut reference table on the settings page: **reads the single table `actions::keymap()`** (fixes #224 "two shortcut tables");
//! this file only does display: key notation turned into ⌘⇧ symbols, grouping by axis, several keys of one action merged into one row,
//! and runs like ⌘1…⌘9 collapsed into "⌘1–⌘9".
//!
//! Why test this separately: changing a binding means changing only the keymap and the settings page follows, provided the grouping
//! rules here put every entry into some group (a miss means "this key can't be found in settings"); the tests check coverage entry by entry.

use crate::ts;
use crate::actions::{Owner, Shortcut};

/// GPUI key notation -> display (`alt-cmd-left` -> `⌥⌘←`; modifiers ordered ⌃⌥⌘⇧ like the Tauri version's settings page: ⌘⇧D, ⌥⌘←, ⌃⇧Tab)
pub fn format_keys(keys: &str) -> String {
    let (mut ctrl, mut alt, mut shift, mut cmd) = (false, false, false, false);
    let mut rest = keys;
    loop {
        let before = rest;
        for (m, flag) in [("ctrl-", &mut ctrl), ("alt-", &mut alt), ("shift-", &mut shift), ("cmd-", &mut cmd)] {
            if let Some(r) = rest.strip_prefix(m) {
                // "cmd--": the "-" left after stripping cmd- is the key itself
                if !r.is_empty() {
                    *flag = true;
                    rest = r;
                }
            }
        }
        if rest == before {
            break;
        }
    }
    let key = match rest {
        "left" => "←".to_string(),
        "right" => "→".into(),
        "up" => "↑".into(),
        "down" => "↓".into(),
        "enter" => "↩".into(),
        "escape" => "Esc".into(),
        "tab" => "Tab".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "backspace" => "⌫".into(),
        "delete" => "⌦".into(),
        "space" => "Space".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        // macOS reports the shifted character: display it like the Tauri version, as ⇧ + the base key
        "{" => {
            shift = true;
            "[".into()
        }
        "}" => {
            shift = true;
            "]".into()
        }
        "+" => {
            shift = true;
            "=".into()
        }
        k => k.to_uppercase(),
    };
    let mut out = String::new();
    for (on, sym) in [(ctrl, "⌃"), (alt, "⌥"), (cmd, "⌘"), (shift, "⇧")] {
        if on {
            out.push_str(sym);
        }
    }
    out + &key
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    /// Keys for display (already formatted). When `range` is true this is [first, last]
    pub keys: Vec<String>,
    pub desc: String,
    pub range: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutGroup {
    pub title: &'static str,
    pub rows: Vec<ShortcutRow>,
}

/// Group order (the Tauri version settings page's five groups, plus a "terminal" group)
pub const GROUP_TITLES: [&str; 6] = [
    "shortcut.group.search",
    "shortcut.group.tab",
    "shortcut.group.pane",
    "shortcut.group.sidebar",
    "shortcut.group.terminal",
    "shortcut.group.panel",
];

/// Text-field editing keys are not makit shortcuts and are not listed (overlay single-line inputs, the sidebar search box)
pub fn is_listed(s: &Shortcut) -> bool {
    !matches!(s.context, Some("TextInput") | Some("SidebarSearch"))
}

/// Which group a shortcut belongs to (index into GROUP_TITLES)
pub fn group_of(s: &Shortcut) -> usize {
    // Font size keys are global (context None) but belong to the "terminal" group
    if s.owner == Owner::Terminal {
        return 4;
    }
    match s.context {
        Some("Terminal") => return 4,
        Some(_) => return 5,
        None => {}
    }
    let name = s.action.name();
    if name.starts_with("workspace::") {
        return if name.contains("Split") || name.contains("FocusPane") || name.contains("Maximize") { 2 } else { 1 };
    }
    // ⌘⇧F focuses the sidebar search: the Tauri version put it in the "search" group with ⌘K / ⌘F
    if name.contains("Search") || name.contains("Find") {
        return 0;
    }
    if s.owner == Owner::Sidebar || name.ends_with("::ToggleSidebar") {
        return 3;
    }
    0
}

/// Whole table -> grouped display
pub fn shortcut_groups(km: &[Shortcut]) -> Vec<ShortcutGroup> {
    // Per group: (row, index of the km entry whose action this row is for)
    let mut groups: Vec<Vec<(ShortcutRow, usize)>> = vec![Vec::new(); GROUP_TITLES.len()];
    for (i, s) in km.iter().enumerate().filter(|(_, s)| is_listed(s)) {
        let rows = &mut groups[group_of(s)];
        let key = format_keys(s.keys);
        match rows.iter_mut().find(|(_, j)| km[*j].action.partial_eq(s.action.as_ref())) {
            Some((row, _)) => {
                if !row.keys.contains(&key) {
                    row.keys.push(key);
                }
            }
            None => rows.push((ShortcutRow { keys: vec![key], desc: ts!(s.desc), range: false }, i)),
        }
    }
    GROUP_TITLES
        .iter()
        .zip(groups)
        .map(|(title, rows)| ShortcutGroup { title, rows: collapse_numbered(rows.into_iter().map(|(r, _)| r).collect()) })
        .collect()
}

/// Runs like "⌘1 第 1 个标签" (tab 1) … "⌘9 第 9 个标签" (tab 9) collapse into one row "⌘1–⌘9 第 N 个标签" (tab N)
fn collapse_numbered(rows: Vec<ShortcutRow>) -> Vec<ShortcutRow> {
    // A row with a single key ending in digit d whose description contains d -> (key prefix without the digit, description with the digit as N, d)
    fn numbered(r: &ShortcutRow) -> Option<(String, String, u32)> {
        let [k] = r.keys.as_slice() else { return None };
        let d = k.chars().last()?.to_digit(10)?;
        let ds = d.to_string();
        r.desc.contains(&ds).then(|| (k[..k.len() - 1].to_string(), r.desc.replacen(&ds, "N", 1), d))
    }
    let mut out: Vec<ShortcutRow> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if let Some((prefix, desc, 1)) = numbered(&rows[i]) {
            let mut j = i + 1;
            while j < rows.len() && numbered(&rows[j]) == Some((prefix.clone(), desc.clone(), (j - i + 1) as u32)) {
                j += 1;
            }
            if j - i >= 3 {
                out.push(ShortcutRow { keys: vec![rows[i].keys[0].clone(), rows[j - 1].keys[0].clone()], desc, range: true });
                i = j;
                continue;
            }
        }
        out.push(rows[i].clone());
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::keymap;

    #[test]
    fn formats_mac_symbols() {
        assert_eq!(format_keys("cmd-shift-d"), "⌘⇧D");
        assert_eq!(format_keys("alt-cmd-left"), "⌥⌘←");
        assert_eq!(format_keys("alt-cmd-enter"), "⌥⌘↩");
        assert_eq!(format_keys("ctrl-shift-tab"), "⌃⇧Tab");
        // macOS reports the shifted character (actions binds cmd-}); display it like the Tauri version, as ⇧ + the base key
        assert_eq!(format_keys("cmd-}"), "⌘⇧]");
        assert_eq!(format_keys("cmd-{"), "⌘⇧[");
        assert_eq!(format_keys("cmd-+"), "⌘⇧=");
        assert_eq!(format_keys("cmd-,"), "⌘,");
        assert_eq!(format_keys("cmd-="), "⌘=");
        assert_eq!(format_keys("cmd--"), "⌘-", "减号本身就是分隔符");
        assert_eq!(format_keys("cmd-shift-["), "⌘⇧[");
        assert_eq!(format_keys("shift-pageup"), "⇧PgUp");
        assert_eq!(format_keys("escape"), "Esc");
        assert_eq!(format_keys("up"), "↑");
        assert_eq!(format_keys("shift-cmd-k"), "⌘⇧K", "修饰键顺序和写法无关");
    }

    #[test]
    fn every_listed_binding_lands_in_exactly_one_row() {
        let km = keymap();
        let groups = shortcut_groups(&km);
        assert_eq!(groups.iter().map(|g| g.title).collect::<Vec<_>>(), GROUP_TITLES.to_vec());
        for s in km.iter().filter(|s| is_listed(s)) {
            let shown = format_keys(s.keys);
            // The same key means different things in different panels (↓ = next sidebar item / next notification / next ⌘K item), one row each;
            // what we check: this entry lands in **its own action's row**, exactly once. Rows merge by action; the description is the action's first entry's
            let desc = ts!(km.iter().find(|k| is_listed(k) && k.action.partial_eq(s.action.as_ref())).unwrap().desc);
            let hits: usize = groups
                .iter()
                .flat_map(|g| &g.rows)
                .filter(|r| r.desc == desc || r.range)
                .filter(|r| {
                    if r.range {
                        // Range row: anything between first and last counts
                        let (a, b) = (&r.keys[0], &r.keys[1]);
                        let (pa, pb) = (&a[..a.len() - 1], &b[..b.len() - 1]);
                        pa == pb && shown.starts_with(pa) && shown.len() == a.len() && shown.as_str() >= a.as_str() && shown.as_str() <= b.as_str()
                    } else {
                        r.keys.contains(&shown)
                    }
                })
                .count();
            assert_eq!(hits, 1, "{} 应该正好出现在一行里", s.keys);
        }
        assert!(!groups.iter().flat_map(|g| &g.rows).any(|r| r.keys.iter().any(|k| k == "⌘A")), "输入框的编辑键不展示");
    }

    #[test]
    fn same_action_merges_and_numbers_collapse() {
        let groups = shortcut_groups(&keymap());
        let rows = |t: &str| groups.iter().find(|g| g.title == t).unwrap().rows.clone();
        let tab = rows("shortcut.group.tab");
        let next = tab.iter().find(|r| r.desc == "下一个标签").unwrap();
        assert!(next.keys.contains(&"⌘]".to_string()) && next.keys.contains(&"⌃Tab".to_string()), "同一个 action 并成一行");
        let n = tab.iter().find(|r| r.range).unwrap();
        assert_eq!(n.keys, ["⌘1", "⌘9"]);
        assert_eq!(n.desc, "第 N 个标签");
        let pane = rows("shortcut.group.pane");
        assert!(pane.iter().any(|r| r.range && r.keys == ["⌥⌘1", "⌥⌘9"]));
        assert!(pane.iter().any(|r| r.keys == ["⌘D"]), "左右分屏归 pane 轴");
        // Maximize has two aliases, the reference terminal's ⌘⇧↩ and the old ⌥⌘↩, shown side by side in one row
        assert!(pane.iter().any(|r| r.keys.contains(&"⌥⌘↩".to_string()) && r.keys.contains(&"⌘⇧↩".to_string())));
        let search = rows("shortcut.group.search");
        for k in ["⌘K", "⌘F", "⌘⇧F", "⌘I", "⌘R", "⌘,"] {
            assert!(search.iter().any(|r| r.keys.contains(&k.to_string())), "{k} 在搜索 / 命令组");
        }
        let side = rows("shortcut.group.sidebar");
        assert!(side.iter().any(|r| r.keys == ["⌘B"]) && side.iter().any(|r| r.keys == ["⌘L"]));
        assert!(rows("shortcut.group.panel").iter().any(|r| r.keys == ["Esc"]));
        assert!(rows("shortcut.group.terminal").iter().any(|r| r.keys.contains(&"⌘=".to_string())));
        let _ = Owner::F0;
    }
}
