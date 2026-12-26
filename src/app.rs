//! The tray icon, its menu, and the notifications.
//!
//! Everything here runs on the event loop's thread. The state is the sessions
//! directory as of the last scan, plus the tracker's memory of what has been
//! announced and seen. A scan happens when a hook pokes us, when the menu is
//! used, and on a slow tick that ages out stale sessions and keeps the
//! "3m ago" labels honest.

use crate::agent::Agent;
use crate::art::{self, Ink};
use crate::config::Config;
use crate::hooks::Health;
use crate::icon::{self, Face};
use crate::log::{lerror, linfo, lwarn};
use crate::session::{self, Overall, Rules, Session, State, Tracker};
use crate::single_instance::Msg;
use crate::util::{ago, now_unix, running_from_temporary_place, span};
use crate::{autostart, hooks, notify, setup, terminal, theme, wezterm};

use std::time::{Duration, Instant, SystemTime};
use tao::event_loop::EventLoopProxy;
use tray_icon::menu::accelerator::Accelerator;
use tray_icon::menu::{
    CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
    Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const ID_SESSION: &str = "s:";
const ID_SEEN_ALL: &str = "seen-all";
const ID_NOTIFY_DONE: &str = "notify-done";
const ID_NOTIFY_NEEDS: &str = "notify-needs";
const ID_QUIET_FOCUSED: &str = "quiet-focused";
const ID_QUIET_DESKTOP: &str = "quiet-desktop";
const ID_REPAIR: &str = "repair-integrations";
const ID_DIAGNOSTICS: &str = "diagnostics";
const ID_TEST_NOTIFICATION: &str = "test-notification";
const ID_AUTO_CONNECT: &str = "auto-connect";
const ID_CONNECT: &str = "connect:";
const ID_FORGET: &str = "forget";
const ID_EDIT: &str = "edit-config";
const ID_AUTOSTART: &str = "autostart";
const ID_UPDATES: &str = "check-updates";
const ID_QUIT: &str = "quit";
/// Shared by every read-only row; nothing dispatches on it.
const ID_INERT: &str = "inert";

/// The slow tick. Hook pokes carry the news; this only ages out sessions,
/// refreshes minute labels, and is the fallback if a poke is ever lost.
const TICK: Duration = Duration::from_secs(15);
/// How often to retry a menu rebuild put off while the menu was open.
const MENU_RETRY: Duration = Duration::from_secs(1);

pub enum UserEvent {
    Menu(String),
    Instance(Msg),
    /// A notification about this session was clicked.
    Open(String),
}

#[derive(PartialEq, Eq)]
pub enum Flow {
    Continue,
    Exit,
}

pub struct App {
    cfg: Config,
    /// For notifications to report their clicks back to the event loop.
    proxy: EventLoopProxy<UserEvent>,
    tray: TrayIcon,
    dark_taskbar: bool,
    /// Whether menus are drawn dark, so their icons can be tinted to match.
    dark_menus: bool,
    sessions: Vec<Session>,
    tracker: Tracker,
    /// Agents whose hooks are in place, as of the last look.
    connected: Vec<Agent>,
    health: Vec<Health>,
    detected: Vec<Agent>,

    // What is on screen, so a scan only repaints what changed.
    face: Face,
    menu_sig: String,
    /// A rebuild was put off because the menu was open.
    menu_stale: bool,

    /// The config file's mtime as of our last read or write: anything newer is
    /// a hand edit.
    cfg_mtime: Option<SystemTime>,
    next_poll: Instant,
}

fn poll_deadline(next: Instant, now: Instant, menu_stale: bool) -> Instant {
    if menu_stale {
        next.min(now + MENU_RETRY)
    } else {
        next
    }
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Result<Self, String> {
        forward_menu_events(&proxy);

        let dark_taskbar = theme::taskbar_is_dark();
        let tray = TrayIconBuilder::new()
            .with_tooltip("Sua Vez")
            .with_icon(tray_image(Face::Idle, dark_taskbar)?)
            // Either button opens the menu, on both platforms. The menu is the
            // whole interface: a left click that did anything else would look
            // like a click that did nothing.
            .with_menu_on_left_click(true)
            .with_icon_as_template(cfg!(target_os = "macos"))
            .build()
            .map_err(|e| format!("could not create the tray icon: {e}"))?;

        let mut app = Self {
            proxy: proxy.clone(),
            cfg: Config::load(),
            tray,
            dark_taskbar,
            dark_menus: theme::menus_are_dark(),
            sessions: Vec::new(),
            tracker: Tracker::default(),
            connected: Vec::new(),
            health: Vec::new(),
            detected: Vec::new(),
            face: Face::Idle,
            menu_sig: String::new(),
            menu_stale: false,
            cfg_mtime: Config::modified(),
            next_poll: Instant::now() + TICK,
        };
        if running_from_temporary_place() {
            lwarn!("running from a disk image or translocated; not touching any hooks");
            notify::show(
                "Move Sua Vez to Applications",
                "It's running from the disk image, so it hasn't connected to your agents.",
                Some("Drag it into Applications and open it from there."),
            );
        } else {
            app.refresh_connections();
            app.setup_integrations();
            for i in hooks::installed() {
                match i.repoint() {
                    Ok(true) => linfo!("{} hooks brought up to date", i.agent.slug()),
                    Ok(false) => {}
                    Err(e) => lwarn!("could not check the {} hooks: {e}", i.agent.slug()),
                }
            }
        }
        app.refresh_connections();
        app.scan();
        Ok(app)
    }

    fn detect_agents() -> Vec<Agent> {
        hooks::INTEGRATIONS
            .iter()
            .filter(|i| i.available())
            .map(|i| i.agent)
            .collect()
    }

    fn setup_integrations(&mut self) {
        self.detected = Self::detect_agents();
        if self.cfg.needs_setup(&self.connected) {
            let choice = match setup::choose(&self.detected) {
                Ok(choice) => choice,
                Err(e) => {
                    lerror!("could not open setup: {e}");
                    notify::show(
                        "Could not open setup",
                        "Choose agents in Settings → Integrations.",
                        None,
                    );
                    setup::Selection::default()
                }
            };
            self.cfg.finish_setup(&self.detected, choice.auto_connect);
            self.save();
            self.connect_agents(&choice.agents);
        } else {
            // Existing users keep their hooks. Never opt them into new agents.
            if self.cfg.auto_connect.is_none() {
                self.cfg.finish_setup(&self.detected, false);
                self.save();
            }
            self.connect_new_agents(true);
        }
    }

    fn connect_new_agents(&mut self, startup: bool) {
        if running_from_temporary_place() {
            return;
        }
        if !startup {
            self.detected = Self::detect_agents();
        }
        let before = self.cfg.offered.len();
        let connect = self.cfg.discover(&self.detected, startup);
        self.connect_agents(&connect);
        if self.cfg.offered.len() != before || !connect.is_empty() {
            self.save();
        }
    }

    fn connect_agents(&mut self, agents: &[Agent]) {
        for &agent in agents {
            let Some(i) = hooks::get(agent) else { continue };
            if i.is_installed() && !self.cfg.restore.contains(&agent) {
                continue;
            }
            match i.install() {
                Ok(()) => {
                    self.cfg.restored(agent);
                    linfo!("connected to {}", i.agent.slug());
                    notify::show(
                        &format!("Sua Vez is connected to {}", i.label()),
                        &format!(
                            "The bubble lights up when {} finishes or needs you.",
                            i.agent.name()
                        ),
                        Some("Takes effect in new sessions."),
                    );
                }
                Err(e) => {
                    lerror!("could not connect to {}: {e}", i.agent.slug());
                    notify::show(
                        &format!("Sua Vez could not connect to {}", i.label()),
                        &e,
                        Some("Try again in Settings → Integrations."),
                    );
                }
            }
        }
        if !agents.is_empty() {
            self.refresh_connections();
        }
    }

    fn refresh_connections(&mut self) {
        self.health = hooks::INTEGRATIONS.iter().map(|i| i.health()).collect();
        self.connected = hooks::INTEGRATIONS
            .iter()
            .zip(&self.health)
            .filter(|(_, health)| health.has_hooks())
            .map(|(i, _)| i.agent)
            .collect();
    }

    fn repair_integrations(&mut self) {
        if running_from_temporary_place() {
            return;
        }
        let mut repaired = Vec::new();
        let mut failures = Vec::new();
        for (i, health) in hooks::INTEGRATIONS.iter().zip(&self.health) {
            if *health != Health::Incomplete {
                continue;
            }
            match i.repoint() {
                Ok(true) => repaired.push(i.label()),
                Ok(false) => {}
                Err(e) => {
                    lerror!("repair failed for {}: {e}", i.agent.slug());
                    failures.push(i.label());
                }
            }
        }
        self.refresh_connections();
        if !failures.is_empty() {
            notify::show(
                "Some integrations need attention",
                &failures.join(", "),
                Some("See Settings → Diagnostics."),
            );
        } else if !repaired.is_empty() {
            notify::show(
                "Integrations repaired",
                &repaired.join(", "),
                Some("Restart open agent sessions."),
            );
        } else {
            notify::show(
                "No changes needed",
                "No incomplete integrations found.",
                None,
            );
        }
    }

    pub fn handle(&mut self, event: UserEvent) -> Flow {
        match event {
            UserEvent::Instance(Msg::Changed) => self.scan(),
            UserEvent::Instance(Msg::Summon) => {
                self.scan();
                self.announce_summary();
            }
            UserEvent::Menu(id) => return self.menu(&id),
            UserEvent::Open(sid) => {
                linfo!("notification clicked for {sid}");
                self.open(&sid);
                self.repaint(true);
            }
        }
        Flow::Continue
    }

    fn menu(&mut self, id: &str) -> Flow {
        match id {
            ID_QUIT => {
                linfo!("quit requested from the tray");
                return Flow::Exit;
            }
            ID_SEEN_ALL => self.mark_all_seen(),
            ID_NOTIFY_DONE => {
                self.cfg.notify_done = !self.cfg.notify_done;
                self.save();
            }
            ID_NOTIFY_NEEDS => {
                self.cfg.notify_needs_you = !self.cfg.notify_needs_you;
                self.save();
            }
            ID_QUIET_FOCUSED => {
                self.cfg.quiet_when_focused = !self.cfg.quiet_when_focused;
                self.save();
            }
            ID_QUIET_DESKTOP => {
                self.cfg.quiet_in_claude_desktop = !self.cfg.quiet_in_claude_desktop;
                self.save();
            }
            ID_REPAIR => self.repair_integrations(),
            ID_DIAGNOSTICS => crate::diagnostics::show(),
            ID_TEST_NOTIFICATION => notify::show(
                "Sua Vez test notification",
                "Notifications are working on this device.",
                None,
            ),
            ID_AUTO_CONNECT => {
                let enable = self.cfg.auto_connect != Some(true);
                self.detected = Self::detect_agents();
                self.cfg.finish_setup(&self.detected, enable);
                self.save();
            }
            ID_FORGET => {
                linfo!("forgetting all sessions");
                session::remove_all();
                self.scan();
            }
            ID_EDIT => open_config(),
            ID_UPDATES => open_url(concat!(
                "https://josebarbosa.dev/suavez/?v=",
                env!("CARGO_PKG_VERSION")
            )),
            ID_AUTOSTART => {
                let want = !autostart::is_enabled();
                match autostart::set(want) {
                    Ok(()) => linfo!("run at login {}", if want { "on" } else { "off" }),
                    Err(e) => lerror!("{e}"),
                }
            }
            other => {
                if let Some(agent) = other.strip_prefix(ID_CONNECT).and_then(Agent::parse) {
                    self.toggle_connection(agent);
                } else if let Some(sid) = other.strip_prefix(ID_SESSION) {
                    self.open(sid);
                }
            }
        }
        self.repaint(true);
        Flow::Continue
    }

    /// Take you to a session: mark it seen, bring its terminal forward, and
    /// in WezTerm switch to its own tab. From a menu row or a notification.
    fn open(&mut self, sid: &str) {
        let Some(s) = self.sessions.iter().find(|s| s.key() == sid) else {
            return;
        };
        self.tracker.mark_seen(s);
        // Pane first: WezTerm keeps every window in one process, so it is
        // switching tabs that settles which window comes forward.
        if let Some(p) = &s.pane {
            if let Err(e) = wezterm::activate(p) {
                lwarn!("{e}");
            }
        }
        if let Some(t) = &s.terminal {
            match terminal::focus(t) {
                Ok(()) => linfo!("brought {} forward", t.name),
                Err(e) => lwarn!("{e}"),
            }
        }
    }

    pub fn tick(&mut self) {
        if Instant::now() >= self.next_poll {
            self.next_poll = Instant::now() + TICK;
            self.reload_if_edited();
            self.connect_new_agents(false);
            // The CLI and external settings editors can change hooks independently.
            self.refresh_connections();
        }
        let dark = theme::taskbar_is_dark();
        if dark != self.dark_taskbar {
            self.dark_taskbar = dark;
            self.paint_icon(true);
        }
        // The signature includes this, so a theme change redraws the menu.
        self.dark_menus = theme::menus_are_dark();
        self.scan();
    }

    /// The slow tick, or sooner if a permission prompt's grace period ends
    /// first.
    pub fn next_wake(&self) -> Instant {
        // Soon after the menu closes, so it never opens with old news.
        // Incoming hook events must not keep postponing the periodic poll.
        let tick = poll_deadline(self.next_poll, Instant::now(), self.menu_stale);
        match self.tracker.next_due(&self.sessions, &self.rules()) {
            Some(due) => {
                let wait = due.saturating_sub(now_unix());
                tick.min(Instant::now() + Duration::from_secs(wait))
            }
            None => tick,
        }
    }

    fn rules(&self) -> Rules {
        Rules {
            notify_done: self.cfg.notify_done,
            notify_needs_you: self.cfg.notify_needs_you,
            min_turn_secs: self.cfg.min_turn_seconds,
            grace_secs: self.cfg.grace_seconds,
            quiet_when_focused: self.cfg.quiet_when_focused,
            quiet_in_claude_desktop: self.cfg.quiet_in_claude_desktop,
        }
    }

    fn scan(&mut self) {
        let now = now_unix();
        let before: Vec<(String, State)> =
            self.sessions.iter().map(|s| (s.key(), s.state)).collect();
        self.sessions = session::load_all(now, self.cfg.stale_hours * 3600);
        let after: Vec<(String, State)> =
            self.sessions.iter().map(|s| (s.key(), s.state)).collect();
        if before != after {
            linfo!("sessions: {after:?}");
        }
        let rules = self.rules();
        // Its terminal app has to be in front, and for WezTerm, its own pane:
        // a finish in another tab still notifies. If WezTerm can't be asked,
        // the app being in front is the best we know.
        let in_front = |s: &Session| {
            if !s.terminal.as_ref().is_some_and(terminal::in_front) {
                return false;
            }
            let front = match &s.pane {
                Some(p) => wezterm::is_focused(p).unwrap_or(true),
                None => true,
            };
            if front {
                linfo!("no notification for {}: you're in its terminal", s.id);
            }
            front
        };
        for t in self.tracker.update(&self.sessions, now, &rules, &in_front) {
            let proxy = self.proxy.clone();
            let sid = t.session.clone();
            notify::show_clickable(
                &t.title,
                &t.body,
                None,
                Box::new(move || {
                    let _ = proxy.send_event(UserEvent::Open(sid.clone()));
                }),
            );
        }
        self.repaint(false);
    }

    fn mark_all_seen(&mut self) {
        for s in &self.sessions {
            self.tracker.mark_seen(s);
        }
        self.repaint(false);
    }

    fn toggle_connection(&mut self, agent: Agent) {
        let Some(i) = hooks::get(agent) else { return };
        // Honor the displayed checkbox even if the CLI just changed the file.
        let was = self.connected.contains(&agent);
        if !was && running_from_temporary_place() {
            notify::show(
                "Move Sua Vez to Applications first",
                "Connected from the disk image, the hooks would break once it's ejected.",
                None,
            );
            return;
        }
        let result = if was { i.uninstall() } else { i.install() };
        self.refresh_connections();
        match result {
            Ok(()) => {
                self.cfg.restored(agent);
                if !self.cfg.offered.contains(&agent) {
                    self.cfg.offered.push(agent);
                }
                self.save();
                linfo!(
                    "{} hooks {}",
                    agent.slug(),
                    if was { "removed" } else { "installed" }
                );
                notify::show(
                    &format!(
                        "{} {}",
                        if was {
                            "Disconnected from"
                        } else {
                            "Connected to"
                        },
                        i.label()
                    ),
                    "Takes effect in new sessions.",
                    None,
                );
            }
            Err(e) => {
                lerror!("{e}");
                notify::show(
                    &format!("Sua Vez could not change {}'s settings", agent.product()),
                    &e,
                    None,
                );
            }
        }
    }

    /// For a relaunch: say what is waiting, since that is presumably why
    /// someone went looking for the app.
    fn announce_summary(&self) {
        let names = session::display_names(&self.sessions);
        let waiting: Vec<&str> = self
            .sessions
            .iter()
            .filter(|s| matches!(s.state, State::NeedsYou | State::Done))
            .map(|s| names[&s.key()].as_str())
            .collect();
        if waiting.is_empty() {
            notify::show("Sua Vez", &self.header(), None);
        } else {
            notify::show(
                &if waiting.len() == 1 {
                    "1 session is waiting on you".to_string()
                } else {
                    format!("{} sessions are waiting on you", waiting.len())
                },
                &waiting.join(", "),
                None,
            );
        }
    }

    fn save(&mut self) {
        match self.cfg.save() {
            Ok(()) => self.cfg_mtime = Config::modified(),
            Err(e) => lwarn!("could not save config: {e}"),
        }
    }

    fn reload_if_edited(&mut self) {
        let mtime = Config::modified();
        if mtime.is_none() || mtime == self.cfg_mtime {
            return;
        }
        self.cfg_mtime = mtime;
        if let Some(fresh) = Config::reload() {
            if fresh != self.cfg {
                linfo!("config edited on disk");
                self.cfg = fresh;
                self.repaint(true);
            }
        }
    }

    fn repaint(&mut self, force_menu: bool) {
        self.paint_icon(false);
        self.rebuild_menu(force_menu);
    }

    fn paint_icon(&mut self, force: bool) {
        let face = match self.tracker.overall(&self.sessions) {
            Overall::NeedsYou => Face::NeedsYou,
            Overall::YourTurn => Face::YourTurn,
            Overall::Working => Face::Working,
            Overall::Idle => Face::Idle,
        };
        if face == self.face && !force {
            return;
        }
        self.face = face;
        match tray_image(face, self.dark_taskbar) {
            Ok(img) => {
                let _ = self.tray.set_icon(Some(img));
                #[cfg(target_os = "macos")]
                self.tray.set_icon_as_template(face.is_template());
            }
            Err(e) => lerror!("{e}"),
        }
    }

    fn header(&self) -> String {
        if self.connected.is_empty() {
            return "Not connected to any coding agent".into();
        }
        if self.sessions.is_empty() {
            return "No sessions".into();
        }
        let count = |state| self.sessions.iter().filter(|s| s.state == state).count();
        let parts: Vec<String> = [
            (count(State::NeedsYou), "needs you", "need you"),
            (count(State::Done), "your turn", "your turn"),
            (count(State::Working), "working", "working"),
        ]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
        if parts.is_empty() {
            "All quiet".into()
        } else {
            parts.join(" \u{00b7} ")
        }
    }

    /// Each session's menu row: id, label, whether it can be clicked, and the
    /// glyph for its state.
    fn rows(&self) -> Vec<(String, String, bool, &'static str, Ink)> {
        let now = now_unix();
        let names = session::display_names(&self.sessions);
        self.sessions
            .iter()
            .map(|s| {
                let name = menu_text(&names[&s.key()]);
                let elapsed = now.saturating_sub(s.since);
                let when = ago(elapsed);
                let seen = self.tracker.is_seen(s);
                // A seen session keeps its words but loses its colour, like
                // the bubble.
                let (glyph, ink) = match s.state {
                    State::NeedsYou if !seen => ("circle-alert", Ink::Wait),
                    State::Done if !seen => ("circle-check", Ink::Go),
                    State::Working => ("circle-dashed", Ink::Text),
                    _ => ("circle", Ink::Text),
                };
                let (label, clickable) = match s.state {
                    State::NeedsYou => (
                        format!(
                            "{} \u{00b7} {when}",
                            menu_text(&blocked_line(&names[&s.key()], &s.message))
                        ),
                        !seen,
                    ),
                    State::Done => (format!("{name}: your turn \u{00b7} {when}"), !seen),
                    State::Working => {
                        let took = if elapsed < 60 {
                            "just started".to_string()
                        } else {
                            span(elapsed)
                        };
                        (format!("{name} is working \u{00b7} {took}"), false)
                    }
                    State::Ready => (format!("{name}: ready"), false),
                };
                // Any row whose terminal is known can bring it forward.
                let clickable = clickable || s.terminal.is_some();
                (
                    format!("{ID_SESSION}{}", s.key()),
                    label,
                    clickable,
                    glyph,
                    ink,
                )
            })
            .collect()
    }

    fn glyph(&self, name: &str, ink: Ink) -> Option<MenuIcon> {
        let (rgba, edge) = art::glyph(name, ink, self.dark_menus)?;
        MenuIcon::from_rgba(rgba, edge, edge).ok()
    }

    fn rebuild_menu(&mut self, force: bool) {
        let header = self.header();
        let rows = self.rows();
        let autostart_on = autostart::is_enabled();
        let sig = format!(
            "{header}|{rows:?}|{:?}|{:?}|{:?}|{}{}{}{}{autostart_on}{}",
            self.health,
            self.detected,
            self.cfg.auto_connect,
            self.cfg.notify_done,
            self.cfg.notify_needs_you,
            self.cfg.quiet_when_focused,
            self.cfg.quiet_in_claude_desktop,
            self.dark_menus
        );
        // Rebuilding closes an open menu on some platforms, so only when
        // something on it actually changed.
        if sig == self.menu_sig && !force {
            return;
        }
        // Replacing the menu while it's open closes it on macOS. Try again
        // shortly; the signature is left as it was, so the retry rebuilds.
        if menu_is_open() {
            self.menu_stale = true;
            return;
        }
        self.menu_stale = false;
        self.menu_sig = sig;
        let _ = self.tray.set_tooltip(Some(format!("Sua Vez: {header}")));

        let menu = Menu::new();
        let _ = menu.append(&MenuItem::with_id(ID_INERT, &header, false, None));
        if !rows.is_empty() {
            let _ = menu.append(&PredefinedMenuItem::separator());
            for (id, label, clickable, glyph, ink) in &rows {
                let id = if *clickable { id.as_str() } else { ID_INERT };
                let _ = menu.append(&IconMenuItem::with_id(
                    id,
                    label,
                    *clickable,
                    self.glyph(glyph, *ink),
                    None,
                ));
            }
            let any_unseen = self.tracker.overall(&self.sessions) == Overall::NeedsYou
                || self.tracker.overall(&self.sessions) == Overall::YourTurn;
            // Only when there is something to clear; a greyed-out row is noise.
            if any_unseen {
                let _ = menu.append(&PredefinedMenuItem::separator());
                let _ = menu.append(&IconMenuItem::with_id(
                    ID_SEEN_ALL,
                    "Mark all as seen",
                    true,
                    self.glyph("check-check", Ink::Text),
                    None,
                ));
            }
        }

        // Everything you set once and leave goes one level down, so the top
        // level is just the sessions.
        let settings = Submenu::new("Settings", true);
        let _ = settings.append(&CheckMenuItem::with_id(
            ID_NOTIFY_DONE,
            "Notify when it's your turn",
            true,
            self.cfg.notify_done,
            None,
        ));
        let _ = settings.append(&CheckMenuItem::with_id(
            ID_NOTIFY_NEEDS,
            "Notify when an agent needs you",
            true,
            self.cfg.notify_needs_you,
            None,
        ));
        let _ = settings.append(&CheckMenuItem::with_id(
            ID_QUIET_FOCUSED,
            "Quiet while its terminal is in front",
            true,
            self.cfg.quiet_when_focused,
            None,
        ));
        let _ = settings.append(&CheckMenuItem::with_id(
            ID_QUIET_DESKTOP,
            "Quiet for Claude Desktop sessions",
            true,
            self.cfg.quiet_in_claude_desktop,
            None,
        ));
        let _ = settings.append(&PredefinedMenuItem::separator());
        let integrations = Submenu::new("Integrations", true);
        for (i, health) in hooks::INTEGRATIONS.iter().zip(&self.health) {
            let on = health.has_hooks();
            let available = !matches!(health, Health::Error(_) | Health::NotDetected)
                && (on || !running_from_temporary_place());
            let label = format!("{} · {}", i.label(), health.label());
            let _ = integrations.append(&CheckMenuItem::with_id(
                format!("{ID_CONNECT}{}", i.agent.slug()),
                label,
                available,
                on,
                None,
            ));
        }
        let _ = integrations.append(&PredefinedMenuItem::separator());
        let _ = integrations.append(&CheckMenuItem::with_id(
            ID_AUTO_CONNECT,
            setup::AUTO_LABEL,
            !running_from_temporary_place(),
            self.cfg.auto_connect == Some(true),
            None,
        ));
        let _ = integrations.append(&MenuItem::with_id(
            ID_REPAIR,
            "Repair incomplete integrations",
            !running_from_temporary_place() && self.health.contains(&Health::Incomplete),
            None,
        ));
        let _ = settings.append(&integrations);
        let _ = settings.append(&MenuItem::with_id(
            ID_TEST_NOTIFICATION,
            "Send test notification",
            true,
            None,
        ));
        let _ = settings.append(&MenuItem::with_id(
            ID_DIAGNOSTICS,
            "Diagnostics…",
            true,
            None,
        ));
        let _ = settings.append(&PredefinedMenuItem::separator());
        let _ = settings.append(&CheckMenuItem::with_id(
            ID_AUTOSTART,
            "Run at login",
            true,
            autostart_on,
            None,
        ));
        if !rows.is_empty() {
            let _ = settings.append(&IconMenuItem::with_id(
                ID_FORGET,
                "Forget all sessions",
                true,
                self.glyph("eraser", Ink::Text),
                None,
            ));
        }
        let _ = settings.append(&IconMenuItem::with_id(
            ID_EDIT,
            "Edit config file\u{2026}",
            true,
            self.glyph("file-cog", Ink::Text),
            shortcut(','),
        ));
        let _ = settings.append(&PredefinedMenuItem::separator());
        let _ = settings.append(&MenuItem::with_id(
            ID_INERT,
            concat!("Sua Vez ", env!("CARGO_PKG_VERSION")),
            false,
            None,
        ));

        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&settings);
        let _ = menu.append(&MenuItem::with_id(
            ID_UPDATES,
            "Check for updates\u{2026}",
            true,
            None,
        ));
        let _ = menu.append(&IconMenuItem::with_id(
            ID_QUIT,
            "Quit Sua Vez",
            true,
            self.glyph("power", Ink::Text),
            shortcut('q'),
        ));

        self.tray.set_menu(Some(Box::new(menu)));
    }
}

/// The menu row for a blocked session. "Codex needs your permission to use
/// Bash" reads better as "cota wants to use Bash", whichever agent said it.
fn blocked_line(name: &str, message: &str) -> String {
    const MIDDLE: &str = " needs your permission to use ";
    if let Some(i) = message.find(MIDDLE) {
        return format!("{name} wants to use {}", &message[i + MIDDLE.len()..]);
    }
    if message.is_empty() {
        return format!("{name} needs you");
    }
    let mut s: String = message.chars().take(48).collect();
    if s.len() < message.len() {
        s.push('\u{2026}');
    }
    format!("{name}: {s}")
}

/// A menu shortcut, shown beside the item. Only on macOS, where menus
/// customarily list them; Windows tray menus don't.
fn shortcut(key: char) -> Option<Accelerator> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    use tray_icon::menu::accelerator::{Code, Modifiers};
    let code = match key {
        'q' => Code::KeyQ,
        ',' => Code::Comma,
        _ => return None,
    };
    Some(Accelerator::new(Some(Modifiers::SUPER), code))
}

/// Whether the tray menu is open right now. On macOS the run loop is in event
/// tracking mode for exactly as long as a menu is being shown.
#[cfg(target_os = "macos")]
fn menu_is_open() -> bool {
    use objc2_app_kit::NSEventTrackingRunLoopMode;
    use objc2_foundation::NSRunLoop;
    let mode = NSRunLoop::currentRunLoop().currentMode();
    mode.is_some_and(|m| *m == *unsafe { NSEventTrackingRunLoopMode })
}

/// Windows has no such signal. Its tray menu runs a modal loop of its own,
/// and this problem hasn't been seen there.
#[cfg(windows)]
fn menu_is_open() -> bool {
    false
}

/// Windows menus treat `&` as an accelerator marker; a folder called
/// "R&D" should not grow an underline.
fn menu_text(s: &str) -> String {
    if cfg!(windows) {
        s.replace('&', "&&")
    } else {
        s.to_string()
    }
}

/// Open config.json in a text editor, creating it first if need be.
fn open_config() {
    let Some(path) = Config::path() else { return };
    if !path.exists() {
        let _ = Config::load().save();
    }
    // Notepad / TextEdit rather than the .json association, which on many
    // machines is a browser or nothing at all.
    #[cfg(windows)]
    let spawned = std::process::Command::new("notepad.exe").arg(&path).spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("/usr/bin/open")
        .arg("-t")
        .arg(&path)
        .spawn();
    if let Err(e) = spawned {
        lwarn!("could not open {}: {e}", path.display());
    }
}

/// Open a page in the default browser. Sua Vez itself never goes online; the
/// update check is the website's, comparing the version in the link.
fn open_url(url: &str) {
    #[cfg(windows)]
    let spawned = std::process::Command::new("explorer.exe").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("/usr/bin/open").arg(url).spawn();
    if let Err(e) = spawned {
        lwarn!("could not open {url}: {e}");
    }
}

fn tray_image(face: Face, dark: bool) -> Result<Icon, String> {
    Icon::from_rgba(icon::render(face, dark, icon::EDGE), icon::EDGE, icon::EDGE)
        .map_err(|e| format!("could not build the tray image: {e}"))
}

fn forward_menu_events(proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let _ = proxy.send_event(UserEvent::Menu(e.id.0));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_hook_events_do_not_postpone_the_settings_poll() {
        let now = Instant::now();
        let deadline = now + TICK;
        for seconds in 0..15 {
            let wake = now + Duration::from_secs(seconds);
            assert_eq!(poll_deadline(deadline, wake, false), deadline);
            assert!(poll_deadline(deadline, wake, true) <= deadline);
        }
    }

    #[test]
    fn permission_messages_read_naturally() {
        assert_eq!(
            blocked_line("cota", "Claude needs your permission to use Bash"),
            "cota wants to use Bash"
        );
        assert_eq!(blocked_line("cota", ""), "cota needs you");
        assert!(blocked_line("cota", &"x".repeat(80)).ends_with('\u{2026}'));
    }
}
