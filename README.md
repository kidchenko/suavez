<div align="center">

<img src="assets/icon-256.png" width="112" height="112" alt="Sua Vez">

# Sua Vez

A tray icon that lights up when your coding agent finishes, or is waiting on you.<br>
For Claude Code, Codex, Gemini CLI and Devin, on Windows and macOS.

<sub><i>sua vez</i>: Portuguese for <i>your turn</i></sub>

</div>

You give an agent a task, switch to something else, and come back twenty
minutes later. Then you find it stopped after thirty seconds to ask whether it
could run `npm install`. Sua Vez is a speech bubble in the tray that turns amber
when an agent is blocked on you and green when it's done, with a notification
for each.

It's a single 0.5 MB binary with no runtime dependencies. In the tray it uses
about 2 MB of memory and no measurable CPU.

## The bubble

| | |
|---|---|
| **Outline** | Nothing going on. |
| **Outline with dots** | An agent is working. |
| **Green** | An agent finished. Your turn. |
| **Amber with `!`** | An agent is blocked on a permission prompt or a question. |

With several sessions open, from one agent or several, the bubble shows the
most urgent one. Click it, with either button, to open the menu. On macOS the
quiet states follow the menu bar's tint, and the two that need you keep their
colour.

## The menu

Every open session is listed by project folder, most urgent first. Sessions
from agents other than Claude Code carry the agent's name:

```
2 need you · 1 your turn · 1 working
─────────────────────────────────────
⚠  cota wants to use Bash · 2m ago
⚠  porta (Codex) wants to use apply_patch · just now
●  cafe (Gemini): your turn · 5m ago
…  presence-sync is working · 1m
```

Click a session to bring its terminal to the front, whether that's Windows
Terminal, WezTerm, VS Code, iTerm or Terminal.app. Clicking also marks it as
seen, and a seen session stops colouring the bubble until it finishes again.
Clicking the session's notification does the same. On macOS, Sua Vez asks
once for permission to send notifications.

In WezTerm you land on the session's own tab. Other terminals don't say which
tab a session is in, so Sua Vez finds the app instead: with several tabs in one
Windows Terminal window you get that window, and with two VS Code windows you
get the one that was in front last.

**Mark all as seen**, below the sessions, clears the colour from every
finished or blocked session. It's only there when something is coloured.

Everything you set once lives under **Settings ▸**:

| | |
|---|---|
| **Notify when it's your turn** | A notification when a turn ends. |
| **Notify when an agent needs you** | A notification when an agent is blocked on you. |
| **Quiet while its terminal is in front** | No notification while you're already in the session's terminal (in WezTerm, its pane). On by default. |
| **Quiet for Claude Desktop sessions** | No notification for Claude Code sessions inside Claude Desktop, which sends its own. The bubble still turns. On by default. |
| **Integrations ▸** | Check or uncheck an agent to add or remove its hooks. You can also ask Sua Vez to connect newly detected agents automatically. |
| **Send test notification** | Send one notification immediately, even when an agent is in front. |
| **Diagnostics…** | See the app version, connection status, and up to three recent warnings or errors on this computer. |
| **Run at login** | Per-user, no admin. |
| **Forget all sessions** | For a session stuck on "working" after a terminal crashed. Live sessions come back with their next event. |
| **Edit config file…** | Opens `config.json`. [See below.](#configuration) |

**Check for updates…**, below Settings, opens Sua Vez's page in your browser
with the version you have. The page asks GitHub for the latest release and
tells you if there's a newer one. Sua Vez itself never goes online.

### When it notifies

A notification for every reply would be noise when you're watching the
terminal anyway, so two rules keep it quiet:

- A turn that ends in under 30 seconds doesn't notify. You were almost
  certainly still looking.
- A permission prompt you answer within 8 seconds doesn't notify either.
- Nothing notifies while you're in the session's terminal. In WezTerm that
  means the session's own pane: a session finishing in another tab still
  notifies. In other terminals Sua Vez can only tell which app you're in, not
  which tab, so it stays quiet for the whole app and the bubble still turns, in
  case the finish is in a tab you aren't looking at.

All three are adjustable. Sessions that finished before Sua Vez started still turn
the bubble green, but they don't send a burst of old notifications.

Running `suavez` again while it's already in the tray makes the running copy
tell you which sessions are waiting.

## Install

### Windows

Download [**SuaVez-Setup.exe**](https://github.com/kidchenko/suavez/releases/latest/download/SuaVez-Setup.exe)
and run it. Each release also ships a portable `suavez-x.y.z-x64.exe` that runs
without installing; see [Releases](https://github.com/kidchenko/suavez/releases).

Or install the portable build with [Scoop](https://scoop.sh):

```powershell
scoop bucket add kidchenko https://github.com/kidchenko/scoop-bucket
scoop install kidchenko/suavez
```

`winget install kidchenko.SuaVez` and `choco install suavez` are coming: both
packages are waiting on review.

The binary isn't code-signed, so SmartScreen warns on first run: click **More
info → Run anyway**.

Use the installer if you want notifications to say "Sua Vez". Windows takes a
notification's name from a Start menu shortcut, and only the installer creates
one; a portable copy shows them under PowerShell's name instead. The installer
also offers to start Sua Vez when you sign in.

### macOS

```bash
brew install --cask kidchenko/tap/suavez
```

Or download [**SuaVez.dmg**](https://github.com/kidchenko/suavez/releases/latest/download/SuaVez.dmg)
(Apple silicon and Intel), open it, and drag Sua Vez into **Applications**. It
lives in the menu bar with no Dock icon.

The build isn't notarized, so Gatekeeper blocks the first launch from the DMG.
The Homebrew cask clears this for you. Otherwise, do it once, either with
**System Settings → Privacy & Security → Open Anyway** or with
`xattr -dr com.apple.quarantine /Applications/SuaVez.app`. Move the app into
Applications first, because the flag can't be cleared on the read-only disk
image.

### Connecting to your agents

Launch Sua Vez once after installing. Installing through Homebrew, winget or
Chocolatey doesn't start it, so until you do (or until you next sign in, if
it's set to run at login) nothing is connected.

On first launch, **Connect your coding agents** shows the agents Sua Vez
found. Uncheck any you want to leave alone, then choose **Connect selected**.
**Skip** leaves every agent alone. You can change your choices at any time
in the tray under **Settings → Integrations**.

**Automatically connect newly detected agents** starts off. When you turn
it on, Sua Vez connects agents it first detects from then on, usually within
15 seconds. Agents you skipped or disconnected stay off. Existing connections
carry over when the old hooks are still installed.

On your first Homebrew upgrade from 0.0.3 or earlier, the old version removes
its hooks without saving your choices. Open Sua Vez and choose **Connect
selected** to reconnect. Detected agents start checked. If you close setup,
hooks stay off until you connect agents in **Settings → Integrations**.

| Agent | Where the hooks go |
|---|---|
| Claude Code | `~/.claude/settings.json`, or `$CLAUDE_CONFIG_DIR/settings.json` |
| Codex | `~/.codex/hooks.json`, or `$CODEX_HOME/hooks.json` |
| Gemini CLI | `~/.gemini/settings.json` |
| Devin | Nothing extra. Devin loads Claude Code's hooks by default, so connecting Claude Code connects Devin too. |

Agents read hooks when a session starts, so sessions that are already open
need a restart before they show up.

**Codex users on both macOS and Windows** may need to approve the hooks
again after upgrading. Even adding the **Sua Vez** label can invalidate
approval when the command stays the same. In a new Codex session, open
`/hooks`, review the Sua Vez entries and approve the ones you trust.
Codex skips hooks that still need approval.

To connect or disconnect from a terminal:

```
suavez install            # connect every installed agent
suavez install codex      # or just one: claude, codex or gemini
suavez uninstall codex    # disconnect just Codex
suavez uninstall          # disconnect from all of them
suavez status             # connections, and what every session is doing
suavez diagnostics        # status, paths, existing backups and recent errors
suavez repair             # repair incomplete integrations
suavez repair codex       # check just Codex
```

Uninstalling through the Windows installer, winget, Chocolatey or Homebrew
removes the hooks from every agent too. If you delete a portable copy or drag
the app to the Trash, run `suavez uninstall` first, or uncheck the agents under
**Settings → Integrations**.

Package managers run `suavez uninstall --package` instead, because Homebrew
runs it on upgrades too. It takes the hooks out the same way, but the next copy
of Sua Vez restores only the agents that were connected. After `brew upgrade`, open
Sua Vez once (or sign in again, with **Run at login** on).

### Checking and repairing connections

Open **Settings → Integrations** to see each agent's status.

| Status | What to do |
|---|---|
| Connected | The expected hook entries are in place. Start a new agent session after a change. In Codex, review any new or changed hooks with `/hooks`. |
| Incomplete | Some entries are missing, duplicated, or outdated. Choose **Repair incomplete integrations** to refresh them. |
| Disconnected | Check the agent to connect it. Repair leaves it alone. |
| Not detected | Launch the agent once to create its settings folder. |
| Error | Check **Settings → Diagnostics** for a missing permission or a settings file that needs attention. |

If you removed every Sua Vez hook, reconnect the agent with its checkbox.
The status reflects configuration. Use **Send test notification** to check
that desktop notifications reach you. Diagnostics stay local. Review them
before sharing, as errors may include file paths.

Before changing an existing agent settings file, Sua Vez saves its exact
previous contents beside it as `hooks.json.suavez.bak` or
`settings.json.suavez.bak`. Each change replaces the previous backup.
A failed backup stops the edit. An unchanged file keeps its existing backup.
Treat backups as private because they contain the agent's settings.
To undo a change, quit Sua Vez and the agent and compare the backup with the
current file before restoring it.

## How it works

Each agent can run a command on certain events and pass it a JSON description
on stdin: [Claude Code](https://code.claude.com/docs/en/hooks),
[Codex](https://learn.chatgpt.com/docs/hooks),
[Gemini CLI](https://geminicli.com/docs/hooks/reference.md) and
[Devin](https://docs.devin.ai/cli/extensibility/hooks/overview.md) all call
these hooks. Sua Vez registers itself, `suavez hook`, for the events that
matter:

| Becomes | Claude Code, Codex, Devin | Gemini CLI |
|---|---|---|
| ready | `SessionStart` | `SessionStart` |
| working, and the turn's clock starts | `UserPromptSubmit` | `BeforeAgent` |
| working (any permission prompt has been answered) | `PostToolUse` | `AfterTool` |
| needs you | `PermissionRequest`, `Notification` | `Notification` (tool permission) |
| your turn | `Stop` | `AfterAgent` |
| ready, without a notification (you pressed Esc) | `Interrupt` (Codex) | |
| the session is removed | `SessionEnd` | `SessionEnd` |

The hook process writes one small JSON file per session under `sessions/` in
the data folder, pokes the tray, and exits in about 50 ms. The first event of a
session takes about twice as long, because that's when it walks up its parent
processes to find the terminal app and saves it with the session. It always
exits 0, so a failure in Sua Vez never stops an agent. For Claude Code and Devin
it prints nothing; Codex and Gemini CLI insist on a JSON reply, so for them it
prints `{}`, which changes nothing. The tray rereads the folder when poked, plus
once every 15 seconds as a fallback and to drop sessions that have been quiet
for 8 hours. Those are usually ones whose terminal closed without a
`SessionEnd`.

When Sua Vez edits an agent's settings, it only adds or removes entries whose
command is its own `hook`. Your other hooks and settings stay as they were, in
the same order. If the file isn't valid JSON, it leaves it alone and tells you
why. If you move the binary, the next launch points the hooks at the new
location.

## Configuration

`%APPDATA%\SuaVez\config.json` on Windows,
`~/Library/Application Support/SuaVez/config.json` on macOS.

```json
{
  "notifyDone": true,
  "notifyNeedsYou": true,
  "minTurnSeconds": 30,
  "graceSeconds": 8,
  "quietWhenFocused": true,
  "quietInClaudeDesktop": true,
  "staleHours": 8,
  "autoConnect": false,
  "offered": ["claude", "codex"]
}
```

| Key | |
|---|---|
| `minTurnSeconds` | Turns shorter than this don't notify when they end. `0` notifies every time. |
| `graceSeconds` | How long a permission prompt waits before it notifies. |
| `quietWhenFocused` | Skip notifications while the session's terminal is in front. |
| `quietInClaudeDesktop` | Skip notifications for sessions inside Claude Desktop, which notifies for them itself. |
| `staleHours` | Sessions quiet for this long are dropped. |
| `autoConnect` | Connect agents the first time they are detected. Off by default. |
| `offered` | Agents already detected, including any you skipped or disconnected. |

Changes made by hand are picked up within 15 seconds. The log, `suavez.log`,
is in the same folder.

## Build

Rust 1.77 or newer.

```powershell
.\build.ps1           # Windows: tests, release exe, installer if Inno Setup is installed
.\build.ps1 -Icons    # ... and regenerate the icons
```

```bash
./build.sh            # macOS: tests, release binary, dist/SuaVez.app
./build.sh --dmg      # ... and a disk image
```

The icons are drawn in code (`src/icon.rs`). `suavez --dump-icons <dir>` writes
them as raw RGBA, and `assets/make_icons.py` turns those into `icon.ico` and
the PNGs.

## Releasing

1. Bump `version` in `Cargo.toml` and add a `## [X.Y.Z] - date` section to `CHANGELOG.md`; it becomes the release notes.
2. `git tag vX.Y.Z && git push origin vX.Y.Z`

The `release` workflow builds the DMG on macOS and the installer on Windows,
publishes both to a GitHub Release, and rewrites the Chocolatey and winget
manifests with the new version and checksums. Then:

- **Chocolatey** is pushed automatically when the `CHOCO_API_KEY` secret is set.
  New packages go through community moderation, so the first one takes a while.
- **winget**: submit the `manifest-winget` artifact to
  [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs), or use
  `wingetcreate submit`.
- **Homebrew**: [kidchenko/homebrew-tap](https://github.com/kidchenko/homebrew-tap)
  bumps `Casks/suavez.rb` itself, right away when the `HOMEBREW_TAP_TOKEN` secret
  is set and otherwise on its daily run.

Running the workflow by hand from the Actions tab is a dry run: everything is
built and uploaded as artifacts, and nothing is published.

## Not yet

- Bringing the exact tab forward in terminals other than WezTerm.
- Agents running inside WSL. Their hooks run on the Linux side and can't reach
  a Windows tray.
- Cloud agents, such as Devin sessions started in the browser or Slack. There's
  nothing running on your machine to call a hook.

## License

MIT
