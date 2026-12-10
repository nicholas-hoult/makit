<h1 align="center">makit</h1>

<p align="center"><b>跑 AI 会话的高性能终端。</b></p>

<h2 align="center">Claude Code、Codex、opencode，一个终端全搞定。</h2>

<p align="center">
  makit 是专门跑 AI 编程会话的终端，原生写的，轻、快。<br>
  分屏、多标签同时跑；以前开过的会话在侧栏里点一下接着聊，在等你的会标出来。
</p>

简体中文 | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Español](README.es.md) | [Français](README.fr.md) | [Português](README.pt-BR.md) | [Deutsch](README.de.md) | [官网](https://makit.unitysight.com/)

<p align="center">
  <a href="#许可"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="平台：macOS 与 Windows 预览版" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <a href="https://github.com/nicholas-hoult/makit/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/nicholas-hoult/makit"></a>
</p>

<p align="center">
  <a href="#安装">安装</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#快捷键">快捷键</a> ·
  <a href="#它会碰你哪些东西">隐私说明</a> ·
  <a href="#从源码构建">从源码构建</a>
</p>

**原生、轻量（安装包 7.7 MB）。** 内置多套精美主题，支持 iTerm2 主题导入。 Rust + GPUI，不是套壳网页。本地运行，不上传。**支持 macOS、Windows 预览版，Linux 将在 0.3 推出。** 支持 **Claude Code**、**Codex** 和 **opencode**。

⭐ **觉得有用的话，欢迎 Star 和 Fork。** 用着不顺、想要什么功能，直接提 [Issue](https://github.com/nicholas-hoult/makit/issues) 就行；也欢迎 PR。

<p align="center">
  <img src="screenshots/dark.zh.jpg" alt="makit：左侧是按时间分组的会话列表，右侧是分屏终端" width="900">
</p>

> **先说清楚三件事**
> - 主要是 macOS 版（Intel + Apple Silicon 通用包）。Windows 是预览版，Linux 计划 0.3。
> - **已签名并公证**（0.2.7 起）：双击即可打开。0.2.7 之前的版本没有签名，见下面的「第一次打开」。
> - 需要你本机已经装好 Claude Code、Codex 或 opencode。makit 不代替它们，只是管理它们的会话。

---

## 为什么做它

一个 AI 编程会话，是活在终端窗口里的一段对话。关了窗口、改了目录名、重启了电脑，对话其实还在磁盘上，只是没有东西再指向它了。同时开着几个项目时，你分不清哪个窗口在等你，上周二那个会话也"不知道在哪儿"。

makit 换了一个单位：**会话本身是对象，不是窗口。** 它读 Claude Code、Codex、opencode 本来就写在磁盘上的会话记录，所以不管会话是在哪个终端里起的，都列在这里，带着项目、状态和历史，窗口关了它们也还在。

Unix 早就用"作业控制"解决过进程的同类问题，这里是给 AI 会话配的同一套：

| Unix 作业控制 | makit |
|---|---|
| `jobs`：列出作业和状态 | 会话列表：运行中 / 等你 / 空闲 / 已停止 / 已归档 |
| `Stopped (tty input)`：卡在等你输入 | **等待审批 / 等待回答**，并通知 |
| `fg %n`：拉回前台 | 一键恢复，回到原来的目录 |
| 终端一关，作业就没了 | 会话记录在磁盘上：窗口关了、重启了、目录改名了都还在 |

## 它能做什么

### 不再弄丢会话
扫描 `~/.claude` 和 `~/.codex`，按项目或状态分组，跨全部会话搜索。在任何终端里起的会话都会出现，包括早就停了的。不用迁移，也不上传任何东西。

### 知道谁在等你
每个会话一个状态点；会话在等审批或等你回答时弹桌面通知（Claude Code，需要在设置里安装 hook）。开十个会话，看一个地方就够，不用翻十个窗口。

### 接着上次聊
在原来的工作目录里恢复会话。启动目录被删或搬走了，makit 会重建链接，Claude Code 的会话不会"丢"。

### 把对话重新读一遍，而且能重排 *（实验功能，默认关）*
agent 的输出是按写入时的宽度硬换行的。在设置里打开可重排视图后，历史会从会话文件按当前窗口宽度重新排版，活动的那一段仍是真终端。

### 分屏终端
树形分屏，拖动调大小，一个屏幕盯住多个会话。

## 另外

- **轻**：原生 Rust + GPUI，不是套壳网页。安装包 7.7 MB（单架构），通用包约 15 MB。
- **快**：5000 个会话时列表约 0.6–0.9 秒就绪；很长的对话里每新增一条记录约 0.04 ms（数据和方法见下面的「性能」）。
- **九种语言**：中文、English、日本語、한국어、Español、Français、Português、Deutsch、العربية（暂时仍按从左到右排版）。界面默认跟随系统语言，设置里可切换。除中文和英文外，其余是机器翻译，还没有母语者校对，欢迎指正。
- **好看**：内置多套精美主题，支持 iTerm2 主题导入。自动跟随系统深 / 浅色。
- **跨平台**：支持 macOS、Windows 预览版，Linux 将在 0.3 推出。

<p align="center"><img src="screenshots/demo-search.zh.gif" alt="⌘K 搜索所有会话，一键恢复" width="720"><br><sub>⌘K 搜索所有会话，一键恢复</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="会话从运行中变成等待审批" width="720"><br><sub>会话从运行中变成等待审批</sub></p>

<p align="center"><img src="screenshots/demo-switch.zh.gif" alt="切换窗格和标签" width="720"><br><sub>切换窗格和标签</sub></p>

### 界面

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="浅色主题 GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="深色主题 Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="浅色主题 Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### 性能

在 **1,200 个会话**（60 个项目 × 20 个会话）的侧栏：

<p align="center">
  <img src="screenshots/stress-1200-sessions.zh.jpg" alt="1200 个会话的侧栏" width="640">
</p>

**体积**

| 指标 | 实测 |
|---|---|
| 安装包（`.dmg`，单架构） | 7.7 MB |
| 可执行文件（单架构） | 18.9 MB |
| 安装包（通用，Intel + Apple Silicon） | 约 15 MB |

**会话很多时的启动和内存**

「会话列表就绪」是从进程启动到会话列表可以给侧栏用的时间。「冷」是第一次启动（没有扫描缓存），「热」是之后几次启动的中位数（最小–最大）。内存是启动 8 秒后的常驻内存。

| 场景 | 会话数 | 磁盘占用 | 冷 | 热 | makit 内存 |
|---|---|---|---|---|---|
| 小会话 | 24 | 1 MB | 561 ms | 616（562–745）ms | 55 MB |
| 小会话 | 600 | 3 MB | 778 ms | 594（560–742）ms | 57 MB |
| 小会话 | 1,200 | 5 MB | 736 ms | 691（587–753）ms | 59 MB |
| 小会话 | 5,000 | 20 MB | 1,049 ms | 890（770–1,450）ms | 73 MB |
| 2 MB 的会话 | 200 | 401 MB | 1,644 ms | 703（513–1,325）ms | 57 MB |
| 1 MB 的会话 | 1,000 | 1,004 MB | 3,258 ms | 1,519（864–4,634）ms | 67 MB |
| 8 个分屏终端，各开一个 shell | 24 | 1 MB | 595 ms | 724（636–949）ms | 64 MB（加 8 个 shell 共 80 MB） |

**单个超长对话**（在对话视图里打开：第一次完整读取，以及之后每新增一条记录的耗时，各 3 次）：

| 会话文件 | 对话条数 | 第一次完整读取 | 之后每新增一条 |
|---|---|---|---|
| 5 MB | 2,774 | 24–30 ms | 0.05–0.06 ms |
| 50 MB | 27,733 | 230–236 ms | 0.04–0.05 ms |
| 200 MB | 110,931 | 0.93–0.97 s | 0.04 ms |

**测试条件**：Intel Core i7-1068NG7（2.3 GHz，4 核），macOS 26.6.2，release 构建，单架构。测试时机器不是完全空闲（后台开着 IDE 等），所以有范围。

**说明**：
- 长对话的第一次读取和大小成线性关系。之后**每次更新**在常见情况下（新记录接在对话末尾）是常数时间；回退重写、或并行工具调用的回复分叉时，会整体重建一次视图（50 MB 约 23 ms）。修复前（#269）每次更新都要把整段对话重走一遍（5 MB 约 1.4 ms，200 MB 约 110 ms）。第一次读取的数字是在另一个时间点重新测的，和上一轮不是严格对照。
- 测试用的是合成会话（交替的用户 / 助手记录，每条约 1.7 KB，像真实会话一样互相链接），不是真实对话内容。
- 「热」用的是上一次运行写下的扫描缓存。如果上一次在缓存写完之前就被关了，下一次启动就和冷启动差不多，所以热的范围有时会很宽。
- 以上是 Intel 机器的数据，Apple Silicon 没测，可能更好。
- 还没测的：超大列表下的滚动和搜索延迟，终端超大输出的吞吐。
- 复现：`bash native/scripts/bench.sh`（用 `bundle.sh` 打出来的应用）；单个长文件用 `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`，会造一个 50 MB 的会话。

---

## 名字和故事

**makit** 有两层意思：*make it*（让它发生）和 *make + kit*（做事的工具包）。口号是 **Make It Happen —— 让任务成真**。

起因很具体：周三下午在做登录功能，屏幕上开着编辑器、终端，还有两三个 AI 编码会话，一个在等你批准、一个刚跑完、一个停在昨天。第二天你想不起昨天讨论到哪了，只能在几十个对话里翻那个关于"登录"的会话；或者终端窗口散在四处，哪个还活着、哪个在等你，只能一个个点开看。

AI 工具是围绕**会话**组织的，而开发者想的是**任务**——"登录功能做完了吗"，而不是"第 5 个会话在哪"。makit 先做最基础的一步：把散落的会话收进一个界面，看得见状态，点一下就回得去。

---

## 安装

### 下载

macOS 有通用包，Intel 和 Apple Silicon 共用同一个文件；每个版本也附一个 Windows 预览版 zip。

**[→ 前往 Releases 下载最新版](https://github.com/nicholas-hoult/makit/releases/latest)**（`makit-<版本号>-universal.dmg`，约 15 MB；知道自己芯片的话，`-arm64` / `-x64` 体积约一半）

下载 `.dmg`，打开后把 makit 拖进「应用程序」。

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

Homebrew 装的是同一个已签名、已公证的应用。

### 第一次打开

0.2.7 起应用已用 Apple Developer ID 签名并经 Apple 公证：双击 `makit.app` 就能打开，不需要放行。

**更早的版本（0.2.7 之前）没有签名**，第一次打开会被 macOS 拦下，任选一种方式放行：

**方式一：系统设置放行**

1. 双击 `makit.app`，会看到「无法打开」的提示，点「完成」
2. 打开 **系统设置 → 隐私与安全性**，往下拉，会看到「已阻止 makit」
3. 点 **仍要打开**，再确认一次

**方式二：命令行去掉隔离标记**

如果提示的是「**已损坏，无法打开**」（从浏览器下载的包常见），执行：

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

然后正常双击打开。

> 这两步只针对未签名的旧版本。不放心的话，源码全在这儿，可以自己构建（见文末）。

### 前置依赖

makit 管理的是**你已经装好的** AI CLI，所以至少要有其中一个：

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

一个都没装的话，makit 打开后会是空的。

---

## 快速开始

1. 打开 makit，左侧会列出扫描到的会话
2. `⌘K` 搜项目或任务，回车恢复
3. `⌘T` 开一个新终端标签，在里面直接敲 `claude` 或 `codex` 也行
4. `⌘D` 左右分屏，一屏看两个会话

---

## 快捷键

最常用的几个：

| 按键 | 作用 |
|---|---|
| `⌘K` | 命令面板：搜项目 / 任务，回车恢复会话 |
| `⌘T` | 新建终端标签 |
| `⌘D` / `⌘⇧D` | 左右 / 上下分屏 |
| `⌘L` | 在侧栏里定位当前标签对应的会话 |
| `⌘,` | 设置 |

<details>
<summary>全部快捷键</summary>

**会话**

| 按键 | 作用 |
|---|---|
| `⌘K` | 命令面板：搜项目 / 任务，回车恢复会话 |
| `⌘⇧F` | 聚焦侧栏搜索框 |
| `⌘L` | 在侧栏里定位当前标签对应的会话 |
| `⌘B` | 折叠 / 展开侧栏 |
| `⌘I` | 通知中心 |
| `⌘R` | 重新扫描会话列表 |
| `⌘,` | 设置 |

**标签**

| 按键 | 作用 |
|---|---|
| `⌘T` | 新建终端标签 |
| `⌘W` | 关闭当前标签（连同里面跑着的进程） |
| `⌘1` ~ `⌘9` | 切到当前分屏的第 N 个标签 |
| `⌘[` `⌘]`、`⌘←` `⌘→` | 上一个 / 下一个标签（循环） |
| `⌃Tab`、`⌃⇧Tab` | 同上 |

**分屏**

| 按键 | 作用 |
|---|---|
| `⌘D` | 左右分屏 |
| `⌘⇧D` | 上下分屏 |
| `⌥⌘1` ~ `⌥⌘9` | 切到第 N 个分屏 |
| `⌥⌘` + 方向键 | 切到相邻分屏 |
| `⌥⌘↩` | 最大化 / 还原当前分屏 |

**终端内**

| 按键 | 作用 |
|---|---|
| `⌘F` | 在当前终端里搜索 |
| `⌘=` `⌘-` `⌘0` | 字号放大 / 缩小 / 恢复 |
| `⌘` + 点击路径 | 打开那个文件或目录（相对路径按当前目录解析） |

> **`⌃` 开头的组合一律不拦**：`⌃C`、`⌃R`、`⌃L`、`⌃D` 等原样交给终端里的程序，makit 不截。唯一的例外是 `⌃Tab` 切标签。

完整列表在 app 内的设置面板里。

</details>

---

## 支持哪些 AI CLI

三种，但**能力不一样**，装之前请看清楚：

| | Claude Code | Codex | opencode |
|---|---|---|---|
| 扫描本机已有会话 | ✅ | ✅ | ✅ |
| 恢复历史会话 | ✅ | ✅ | ✅ |
| 新建会话 | ✅ | ✅ | ✅ |
| 运行状态 | ✅ | ✅（有 codex 进程打开该会话时） | ✅ |
| 忙碌状态 | ✅ | ❌ 显示为空闲 | ✅ |
| 「在等你」状态 | ✅ | ❌ | ❌ |
| 桌面通知 | ✅ | ❌ | ❌ |
| 悬停详情卡（目录、分支、首条 / 末条话题） | ✅ | ✅ | 未验证 |
| 启动目录被删后的恢复 | ✅ | 不适用（Codex 不按目录索引会话） | 未验证 |

**为什么不对称**：Claude Code 把实时状态写在 `~/.claude/sessions/<pid>.json`，makit 读它。Codex 没有等价的东西，makit 只能看有没有 codex 进程打开了这个会话：要么运行中，要么空闲，看不出忙碌或在等你。opencode 的会话存在 SQLite 数据库里，makit 只读地读它（通过系统自带的 SQLite 库），显示运行中和忙碌。

Codex 和 opencode 这两条路在真机上测得比 Claude Code 少，它们的状态显示请当作尽力而为。

其他 CLI（Gemini 等）暂不支持。

---

## 它会碰你哪些东西

一个要读 `~/.claude` 的 app，你有权知道它具体干什么。全部如下：

**读取**

- `~/.claude/projects/`、`~/.claude/sessions/`、`~/.codex/sessions/`，以及 opencode 的 SQLite 数据库（只读） — 扫描已有会话，用来生成列表和状态

**写入**

- `~/.claude/makit/` — makit 自己的数据：设置、归档记录、图标缓存、日志（`logs/`，只留最近 7 天，不含对话内容）、hook 通信用的 socket。删掉它不会影响你的会话
- `~/.claude/projects/` — **只有你对「启动目录已被删除 / 改名」的 Claude Code 会话点了恢复**，makit 才会在这里建一个符号链接，让 Claude Code 在原来的位置找到那段对话；其余时候不写
- `~/.claude/settings.json` — **只有你点了「安装 hook」按钮才会写**。不装 hook，makit 一个字都不会改它

**本机会话接口（默认关闭）**

- 只有你在设置里打开「允许本机其他程序读取我的会话」之后，makit 才会监听 `~/.makit/link.sock`（目录权限 0700、socket 权限 0600，只有你自己的用户能连）。开启后，本机其他程序可以列出你的会话、读取对话内容，**只读**，不能通过它往会话里输入。关掉这个设置会立刻关闭 socket 并删除文件。
- 另有一个独立的设置「同时允许它们回话、批准或拒绝」（默认关闭，需要先开上一个）：允许这些程序往正在等你的会话里输入回复，或批准 / 拒绝权限请求。只写进 makit 标签里开着的会话，并且只在会话停在提示处时才写，运行中不会写。

**网络**

- 只有一个请求：第一次显示工具图标时下载 `anthropic.com` / `openai.com` 的 favicon，存在本地，以后不再请求
- 不上传任何东西，没有遥测，没有账号

**进程**

- 你在 makit 里开的终端，**关掉标签页就会关掉里面的一切** —— 包括你在那个标签里手动起的后台进程（dev server 之类）。这是刻意的：一个标签就是一个会话，不该在你关掉之后还在后台烧内存和 token。要留着的进程请在 makit 之外跑。

---

## 常见问题

### 它和终端 / 多路复用器有什么不同？
makit 自带分屏终端，但它是围绕会话组织的，不是围绕窗口：不管在哪儿起的会话都列出来、保留历史，并告诉你哪个在等你。可以和你喜欢的终端一起用。

### 支持哪些 agent？
Claude Code、Codex 和 opencode。三者的会话都能列出、恢复；「在等你」状态和通知目前只有 Claude Code。

### 会上传我的会话吗？
不会。它只读本机文件。检查更新只请求版本信息，不发送任何会话内容、路径或项目名。

### 有没有签名？
有，0.2.7 起：用 Apple Developer ID 签名并经 Apple 公证。因为是个人开发者账号，证书上显示的是作者的法定姓名。0.2.7 之前的版本没有签名，打开步骤见「第一次打开」。

---

## 已知问题

目前没有已确认的阻塞性问题。碰到问题欢迎提 issue，请附上 makit 版本（设置 → 关于）、macOS 版本和「复制诊断信息」的内容。

---

## 路线图

- [x] 会话扫描、恢复、状态显示
- [x] 分屏终端、标签拖拽
- [x] 命令面板和搜索
- [x] 关掉标签页彻底清理会话进程
- [ ] 首次启动引导
- [ ] 版本更新提示
- [x] Windows 预览版（每个版本附 zip）
- [ ] Linux（0.3）

---

## 从源码构建

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# 开发模式（日常用 --fast：依赖开优化、自己的代码仍是 debug；第一次编译要几分钟到二十几分钟）
bash native/scripts/dev.sh --fast

# 打包 .app（release 构建，本机签名）
bash native/scripts/bundle.sh
# 产物在 .worktrees/.target-gpui/release/bundle/makit.app（在主目录跑）；没有 .worktrees 时在 native/target/release/bundle/
```

环境要求：macOS、Rust stable。

跑测试：

```bash
cargo test --manifest-path native/Cargo.toml   # 主程序
cargo test --manifest-path core/Cargo.toml     # 会话扫描、恢复等核心
```

---

## 技术栈

纯 Rust：界面是 [GPUI](https://www.gpui.rs/)（Zed 的 UI 框架），终端内核是 [alacritty_terminal](https://github.com/alacritty/alacritty)。构建产物是自包含的 `.app`，装完不需要 Node 或 Rust。

---

## 参与

- ⭐ 觉得有用，点个 **Star**；想改点什么，**Fork** 之后随便折腾
- 碰到问题或想要新功能，开 [Issue](https://github.com/nicholas-hoult/makit/issues)（模板里会提示附上版本号和诊断信息）
- 改动想合进来，直接提 PR；比较大的改动建议先开 Issue 聊一下

---

## 许可

双许可，任选其一：

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

除非你另外明确说明，你提交到本项目的任何贡献，都按上述双许可发布，不附加其他条款。

第三方授权：[Rust 依赖](THIRD_PARTY_LICENSES.md)、[内置配色主题](THIRD_PARTY_THEMES.md)。

## 致谢

- [GPUI](https://www.gpui.rs/)、[alacritty_terminal](https://github.com/alacritty/alacritty) —— 这个 app 的地基
- [Claude Code](https://claude.ai/code) —— 先有了它带来的工作方式，才有管理这种工作方式的需求
