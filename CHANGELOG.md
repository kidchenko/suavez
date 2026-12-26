# Changelog

## Unreleased

- Choose which agents to connect on first launch. The first Homebrew upgrade
  from 0.0.3 or earlier opens setup with detected agents checked. Choose
  **Connect selected** to reconnect. Future upgrades remember your connections.
- Codex now labels hooks **Sua Vez**. On macOS and Windows, review them in
  `/hooks` and approve them again if prompted, even if only the label changed.

- **Check for updates…**, above Quit, opens Sua Vez's web page with your
  version, and the page tells you whether a newer one is out. The app itself
  still never goes online.
- On macOS, clicking a notification brings the session's terminal to the front,
  as it does on Windows, instead of opening Script Editor. Notifications now
  come from Sua Vez itself, which asks once for permission.

## [0.0.3] - 2026-10-23

- Icons in the menu, from Lucide: each session shows its state in the bubble's
  colours, and the actions have their own. **Quit** is ⌘Q and **Edit config
  file…** is ⌘, on macOS, and Settings ends with the version.
- The bubble in the menu bar is sized and stroked like the icons of Cafe, Porta
  and Cota, so they line up when they sit side by side.

## [0.0.2] - 2026-10-23

- No second notification for Claude Code sessions inside Claude Desktop, which
  already sends its own. The bubble still turns. Turn it off under
  **Settings → Quiet for Claude Desktop sessions**.
- On macOS 26 the menu no longer closes the first time you open Settings after
  launch, and it stays open while sessions update underneath it.
- `brew upgrade` no longer disconnects Sua Vez from your agents for good. The
  cask runs the new `suavez uninstall --package`, so opening the app after an
  upgrade reconnects it. Upgrades also keep **Run at login**.
- `suavez status | head` ends quietly instead of crashing on the closed pipe.

## [0.0.1] - 2026-10-22

First release.

- Tray app for Windows and macOS: a speech bubble that shows dots while a
  coding agent works, turns green when it finishes, and turns amber when it's
  blocked on a permission prompt or a question.
- Works with Claude Code, Codex, Gemini CLI and Devin. Sessions from all of
  them share one menu, labelled with the agent.
- Notifications when an agent finishes or needs you. Turns under 30 seconds and
  prompts answered within 8 seconds stay quiet, and so does anything from the
  terminal you're already in (in WezTerm, the pane you're in). All three are
  adjustable.
- A menu listing every open session by project folder, most urgent first.
  Clicking a session, or on Windows its notification, brings its terminal to
  the front and marks it as seen. In WezTerm it switches to the session's tab.
  Preferences sit one level down, under Settings.
- Connects to each agent the first time it finds it installed, by adding hooks
  to that agent's settings and keeping everything else in the file as it was.
  Devin rides on Claude Code's hooks. One "Connect to …" toggle per agent, or
  `suavez install [agent]` / `uninstall [agent]`.
  On macOS it waits until it runs from Applications rather than the disk
  image, so the hooks never point at a file that disappears on eject.
- `suavez status` prints the connections and what every session is doing.
- Run at login.
- Windows installer (Inno Setup), Chocolatey and winget manifests, a universal
  macOS DMG, and a Homebrew cask. Uninstalling through any of them removes the
  hooks.
- Landing page in `docs/`.
