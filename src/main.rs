use mushr::{
    ansi::{Cell, Parser},
    config::{ConfigStore, OpenSession, OpenSessions, Security, SessionTarget, WorldProfile},
    controls::{self, Controls, Key, Screen},
    input::InputBuffer,
    panes::{self, Panes},
    profiles::{self, Player, Profile},
    protocol::Telnet,
    terminal::Terminal,
    transport::Transport,
};
use std::{
    io::{self, Read, Write},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
mod idle;
mod menu;
mod network;
mod startup;
use menu::Overlay;
type Result<T> = std::result::Result<T, String>;
enum Event {
    Input(Vec<u8>),
    End,
    Connected(usize),
    Echo(usize, bool),
    Gmcp(usize, String, Option<String>),
    Data(usize, Vec<u8>),
    Closed(usize, String),
}
enum Command {
    Send(Vec<u8>),
    Resize(u16, u16),
    Close,
}
enum OpenMode {
    Connect,
    Restore { disconnected: bool },
}
struct Session {
    id: usize,
    target: SessionTarget,
    disconnected: bool,
    profile: Profile,
    player: Player,
    panes: Panes,
    editor: InputBuffer,
    parser: Parser,
    prompt_seen: String,
    tx: SyncSender<Command>,
    connected: bool,
    last_send: Instant,
    connected_at: Instant,
    last_submit: Instant,
    echo: bool,
    hidden: bool,
    secret: String,
    unread: bool,
    info: String,
    room: String,
    vitals: String,
}
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}
fn plain(line: &[Cell]) -> String {
    line.iter().map(|c| c.ch).collect()
}
impl Session {
    fn send(&mut self, text: &str) -> Result<()> {
        if !self.connected {
            return Err("Disconnected".into());
        }
        if text.contains(['\n', '\r']) {
            return Err("Expected one command".into());
        }
        self.tx
            .try_send(Command::Send(Telnet::encode_command(text)))
            .map_err(|_| "Connection busy or closed")?;
        self.last_send = Instant::now();
        Ok(())
    }
    fn sensitive(&self) -> bool {
        self.echo || self.hidden || self.player.sensitive()
    }
    fn submit(&mut self) -> Result<()> {
        let raw = self.editor.text().to_owned();
        let sensitive = self.sensitive() || self.player.redact(&raw) != raw;
        let out = if !self.sensitive() && raw.starts_with("//") {
            raw[1..].to_owned()
        } else if sensitive {
            raw.clone()
        } else {
            self.panes.expand(&raw)?
        };
        self.send(&out)?;
        self.last_submit = self.last_send;
        if sensitive || self.player.redact(&out) != out {
            if !raw.is_empty() {
                self.secret = raw.clone();
            }
            self.editor.clear()
        } else {
            self.player.sent(&raw, &out);
            self.editor.submit();
        }
        self.hidden = false;
        Ok(())
    }
    fn login(&mut self, commands: Vec<String>) {
        for c in commands {
            if let Err(e) = self.send(c.strip_suffix("\r\n").unwrap_or(&c)) {
                self.info = e;
                break;
            }
        }
    }
    fn notify(&mut self, (bell, activity): (bool, bool)) {
        if bell {
            print!("\x07");
            let _ = io::stdout().flush();
        }
        self.unread |= activity;
    }
    fn redact(&self, text: &str) -> String {
        let text = self.player.redact(text);
        if self.secret.is_empty() {
            text
        } else {
            text.replace(&self.secret, "[hidden]")
        }
    }
    fn data(&mut self, data: &[u8]) {
        for mut line in self.parser.feed(data) {
            let text = plain(&line);
            let actions = self
                .player
                .receive(text.strip_prefix(&self.prompt_seen).unwrap_or(&text));
            self.prompt_seen.clear();
            self.login(actions);
            let safe = self.redact(&text);
            if safe != text {
                line = safe
                    .chars()
                    .map(|ch| Cell {
                        ch,
                        ..Default::default()
                    })
                    .collect()
            }
            let (flags, logged) = self.panes.line_with_log(line);
            self.player.output_line(&logged);
            self.notify(flags);
        }
        let partial = plain(self.parser.partial());
        if !partial.is_empty() {
            let actions = self
                .player
                .receive(partial.strip_prefix(&self.prompt_seen).unwrap_or(&partial));
            self.prompt_seen = partial;
            self.login(actions);
        }
    }
    fn gmcp(&mut self, name: &str, data: &str) {
        let flags = self.panes.gmcp(name, &self.redact(data));
        self.notify(flags);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(data) {
            if name.eq_ignore_ascii_case("Room.Info") {
                self.room = v["name"].as_str().unwrap_or_default().into()
            }
            if name.eq_ignore_ascii_case("Char.Vitals") {
                self.vitals = ["hp", "maxhp", "mp", "maxmp", "mana", "move", "maxmove"]
                    .iter()
                    .filter_map(|k| {
                        v.get(k).map(|x| {
                            format!(
                                "{k} {}",
                                x.as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| x.to_string())
                            )
                        })
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    }
}
struct App {
    offline: InputBuffer,
    recent: mushr::input::CommandHistory,
    store: ConfigStore,
    controls: Controls,
    sessions: Vec<Session>,
    active: usize,
    terminal_focused: bool,
    unread_deadline: Option<(usize, Instant)>,
    next_id: usize,
    tx: SyncSender<Event>,
    overlay: Option<Overlay>,
    info_pane: Option<menu::InfoPane>,
    notice: String,
    quit: bool,
    size: (u16, u16),
    theme: u8,
    show_status: bool,
    show_online: bool,
    show_idle: bool,
    show_typed: bool,
    input_height: u16,
    output_width: u16,
    input_width: u16,
    input_divider_drag: Option<u16>,
}

fn backup_path(path: &str) -> Result<std::path::PathBuf> {
    if path.trim().is_empty() {
        return Err("Enter a backup file path".into());
    }
    let path = std::path::Path::new(path);
    if let Ok(relative) = path.strip_prefix("~") {
        return std::env::home_dir()
            .map(|home| home.join(relative))
            .ok_or_else(|| "Could not locate your home directory".into());
    }
    Ok(path.to_owned())
}

const BACKUP_FILENAME: &str = "mushr-backup.json";

pub(crate) fn export_path(path: &str) -> Result<std::path::PathBuf> {
    let mut resolved = backup_path(path)?;
    if resolved.is_dir() || path.ends_with(std::path::MAIN_SEPARATOR) || path.ends_with('/') {
        resolved.push(BACKUP_FILENAME);
    } else if resolved.extension().is_none() {
        let mut name = resolved.into_os_string();
        name.push(".json");
        resolved = name.into();
    }
    std::path::absolute(resolved).map_err(|e| e.to_string())
}

impl App {
    fn export_backup(&mut self, path: &str) -> Result<()> {
        let path = export_path(path)?;
        self.store.export_backup(&path).map_err(|e| e.to_string())?;
        self.notice = format!("Configuration backup exported to {}", path.display());
        Ok(())
    }

    fn import_backup(&mut self, path: &str) -> Result<()> {
        for session in &mut self.sessions {
            let _ = session.panes.flush_scrollback();
        }
        self.store
            .import_backup(&backup_path(path)?)
            .map_err(|e| e.to_string())?;
        self.reload_configuration()?;
        self.notice = "Configuration imported".into();
        Ok(())
    }

    fn factory_reset(&mut self) -> Result<()> {
        for session in &mut self.sessions {
            let _ = session.panes.flush_scrollback();
        }
        self.store.factory_reset().map_err(|e| e.to_string())?;
        self.reload_configuration()?;
        self.notice = "Factory settings restored".into();
        Ok(())
    }

    fn reload_configuration(&mut self) -> Result<()> {
        // Keep next_id monotonic so late network events cannot reach new sessions.
        for mut session in self.sessions.drain(..) {
            let _ = session.tx.try_send(Command::Close);
            session.player.discard_history();
            session.panes.discard_scrollback();
        }
        self.active = 0;
        self.offline = InputBuffer::new();
        self.recent = mushr::input::CommandHistory::new(100);
        self.input_divider_drag = None;
        (
            self.theme,
            self.show_status,
            self.input_height,
            self.output_width,
            self.input_width,
            self.show_online,
            self.show_idle,
            self.show_typed,
        ) = self.store.load_appearance();
        self.controls = Controls::new(&self.store)?;
        Ok(())
    }

    fn input_rows(&self) -> u16 {
        let reserved = if self.info_pane.is_some() { 5 } else { 3 };
        self.input_height
            .min(self.size.1.saturating_sub(reserved).max(1))
    }

    fn info_height(&self) -> u16 {
        if self.info_pane.is_none() {
            return 0;
        }
        let available = self.size.1.saturating_sub(2 + self.input_rows());
        available
            .div_ceil(2)
            .max(2)
            .min(available.saturating_sub(1))
    }

    fn output_size(&self) -> (u16, u16) {
        (
            self.size.0,
            self.size
                .1
                .saturating_sub(2 + self.input_rows() + self.info_height()),
        )
    }

    fn resize_sessions(&self) {
        let (width, height) = self.output_size();
        for session in &self.sessions {
            let _ = session.tx.try_send(Command::Resize(width, height));
        }
    }

    fn save_appearance(&self) -> Result<()> {
        mushr::config::write_json_atomic(
            &self.store.paths.root.join("appearance.json"),
            &(
                self.theme,
                self.show_status,
                self.input_height,
                self.output_width,
                self.input_width,
                self.show_online,
                self.show_idle,
                self.show_typed,
            ),
            false,
        )
        .map_err(|e| e.to_string())
    }
    fn current(&mut self) -> Result<&mut Session> {
        self.sessions
            .get_mut(self.active)
            .ok_or("Connect to a world first".into())
    }
    fn quick(&mut self, addr: &str) -> Result<()> {
        let (addr, tls) = addr
            .strip_prefix("tls://")
            .map_or((addr, false), |s| (s, true));
        let (host, port) = addr
            .rsplit_once(':')
            .ok_or("Enter host:port or tls://host:port")?;
        let port = port
            .parse::<u16>()
            .ok()
            .filter(|p| *p > 0)
            .ok_or("Invalid port")?;
        let host = host.trim_matches(['[', ']']);
        if host.is_empty() || host.contains(['/', ' ']) {
            return Err("Invalid host".into());
        }
        let mut world = WorldProfile::new("quick", addr, host, port);
        if tls {
            world.security = Security::Tls
        }
        let target = SessionTarget::Quick {
            host: host.into(),
            port,
            tls,
        };
        self.open_target(
            Profile {
                world,
                character: None,
            },
            target,
            OpenMode::Connect,
        )?;
        self.save_open_sessions()
    }
    fn open(&mut self, p: Profile) -> Result<()> {
        let target = SessionTarget::World {
            world_id: p.world.id.clone(),
            character_id: p.character.as_ref().map(|c| c.id.clone()),
        };
        self.open_target(p, target, OpenMode::Connect)?;
        self.save_open_sessions()
    }

    fn save_open_sessions(&self) -> Result<()> {
        let state = OpenSessions {
            sessions: self
                .sessions
                .iter()
                .map(|s| OpenSession {
                    target: s.target.clone(),
                    disconnected: s.disconnected,
                })
                .collect(),
            active: self.active,
        };
        self.store
            .save_open_sessions(&state)
            .map_err(|e| format!("Could not save open worlds: {e}"))
    }

    fn restore_open_sessions(&mut self, requested: Option<&str>) -> Result<()> {
        let mut state = self
            .store
            .load_open_sessions()
            .map_err(|e| format!("Could not restore open worlds: {e}"))?;
        let mut selected = None;
        let mut errors = Vec::new();
        let mut can_prune = true;
        let worlds = self.store.load_worlds().map_err(|e| e.to_string());
        let mut request_error = None;
        let mut explicit = None;
        if let (Some(value), Ok(worlds)) = (requested, &worlds) {
            match startup::requested_target(worlds, value) {
                Ok(target) => {
                    let index = state
                        .sessions
                        .iter()
                        .position(|s| s.target == target)
                        .unwrap_or_else(|| {
                            state.sessions.push(OpenSession {
                                target,
                                disconnected: false,
                            });
                            state.sessions.len() - 1
                        });
                    explicit = Some(index);
                    state.active = index;
                }
                Err(error) => request_error = Some(error),
            }
        }
        for (index, entry) in state.sessions.into_iter().enumerate() {
            let profile: Result<Option<Profile>> = match &entry.target {
                SessionTarget::World {
                    world_id,
                    character_id,
                } => worlds.as_ref().map_err(Clone::clone).map(|worlds| {
                    let world = worlds.iter().find(|w| w.id == *world_id)?.clone();
                    let character = match character_id {
                        Some(id) => Some(world.characters.iter().find(|c| c.id == *id)?.clone()),
                        None => None,
                    };
                    Some(Profile { world, character })
                }),
                SessionTarget::Quick { host, port, tls } if !host.is_empty() && *port != 0 => {
                    let mut world =
                        WorldProfile::new("quick", format!("{host}:{port}"), host, *port);
                    if *tls {
                        world.security = Security::Tls;
                    }
                    Ok(Some(Profile {
                        world,
                        character: None,
                    }))
                }
                _ => Ok(None),
            };
            let result = match profile {
                Ok(Some(p)) => self.open_target(
                    p,
                    entry.target,
                    if explicit == Some(index) {
                        OpenMode::Connect
                    } else {
                        OpenMode::Restore {
                            disconnected: entry.disconnected,
                        }
                    },
                ),
                Ok(None) => {
                    errors.push("World or character unavailable".into());
                    continue;
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(()) if index == state.active => selected = Some(self.active),
                Ok(()) => (),
                Err(e) => {
                    can_prune = false;
                    errors.push(e);
                }
            }
        }
        let restored_count = self.sessions.len();
        if let Ok(worlds) = &worlds {
            for profile in startup::profiles(worlds) {
                let target = SessionTarget::World {
                    world_id: profile.world.id.clone(),
                    character_id: profile.character.as_ref().map(|c| c.id.clone()),
                };
                if !self.sessions.iter().any(|s| s.target == target)
                    && let Err(error) = self.open_target(profile, target, OpenMode::Connect)
                {
                    errors.push(error);
                }
            }
        } else if errors.is_empty()
            && let Err(error) = worlds
        {
            errors.push(error);
            can_prune = false;
        }
        self.active = selected.unwrap_or(0);
        if can_prune
            && (explicit.is_some() || !errors.is_empty() || self.sessions.len() != restored_count)
            && let Err(e) = self.save_open_sessions()
        {
            errors.push(e);
        }
        if errors.is_empty() {
            request_error.map_or(Ok(()), Err)
        } else {
            Err(format!(
                "Some worlds could not be restored: {}",
                errors.join("; ")
            ))
        }
    }

    fn open_target(&mut self, p: Profile, target: SessionTarget, mode: OpenMode) -> Result<()> {
        let (disconnected, connect) = match mode {
            OpenMode::Connect => (false, true),
            OpenMode::Restore { disconnected } => (
                disconnected,
                !disconnected
                    && matches!(&target, SessionTarget::World { .. })
                    && (p.world.auto_connect
                        || p.character
                            .as_ref()
                            .map_or(p.world.connect_at_startup, |c| c.connect_at_startup)),
            ),
        };
        let w = &p.world;
        let player = if connect {
            Player::new(&self.store, &p)?
        } else {
            Player::offline(&self.store, &p)?
        };
        let mut panes = Panes::new(
            &self.store,
            Some(&w.id),
            p.character.as_ref().map(|c| c.id.as_str()),
        )?;
        if let Err(e) = panes.open_scrollback(&target) {
            self.notice = format!("Could not restore scrollback: {e}");
        }
        let mut editor = InputBuffer::with_history_capacity(player.history_limit());
        for entry in player.history() {
            editor.history_mut().push(entry)
        }
        let (tx, rx) = mpsc::sync_channel(128);
        let id = self.next_id;
        if connect {
            let features = network::features(&self.store, &w.id)?;
            let world = w.clone();
            let events = self.tx.clone();
            let (width, height) = self.output_size();
            let _ = tx.try_send(Command::Resize(width, height));
            thread::spawn(move || network::network(id, world, features, events, rx));
        }
        self.next_id += 1;
        self.active = self.sessions.len();
        self.sessions.push(Session {
            id,
            target,
            disconnected,
            profile: p,
            player,
            panes,
            editor,
            parser: Parser::default(),
            prompt_seen: String::new(),
            tx,
            connected: false,
            last_send: Instant::now(),
            connected_at: Instant::now(),
            last_submit: Instant::now(),
            echo: false,
            hidden: false,
            secret: String::new(),
            unread: false,
            info: if connect {
                "Connecting…"
            } else {
                "Disconnected"
            }
            .into(),
            room: String::new(),
            vitals: String::new(),
        });
        self.overlay = None;
        Ok(())
    }
    fn event(&mut self, event: Event) {
        let id = match &event {
            Event::Input(bytes) => {
                let keys = self.controls.feed_raw(bytes, false);
                self.keys(keys);
                return;
            }
            Event::End => {
                self.quit = true;
                return;
            }
            Event::Connected(i)
            | Event::Closed(i, _)
            | Event::Data(i, _)
            | Event::Echo(i, _)
            | Event::Gmcp(i, ..) => *i,
        };
        let Some((index, s)) = self
            .sessions
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.id == id)
        else {
            return;
        };
        s.panes
            .set_background(index != self.active || !self.terminal_focused);
        match event {
            Event::Connected(_) => {
                s.connected = true;
                s.last_send = Instant::now();
                s.connected_at = s.last_send;
                s.last_submit = s.last_send;
                s.info = "Connected".into();
                let commands = s.player.connected();
                s.login(commands)
            }
            Event::Closed(_, reason) => {
                s.connected = false;
                s.info = reason;
                s.unread = index != self.active;
            }
            Event::Data(_, data) => {
                s.data(&data);
                s.unread |= index != self.active
            }
            Event::Echo(_, echo) => s.echo = echo,
            Event::Gmcp(_, name, payload) => s.gmcp(&name, payload.as_deref().unwrap_or_default()),
            _ => {}
        }
    }
    fn tick_unread(&mut self, now: Instant) -> bool {
        let Some(session) = self
            .sessions
            .get_mut(self.active)
            .filter(|s| self.terminal_focused && s.panes.has_unread())
        else {
            self.unread_deadline = None;
            return false;
        };

        // A session can become visible without a terminal focus event.
        // More output in the same session must not postpone the deadline.
        match self.unread_deadline {
            Some((id, deadline)) if id == session.id => {
                if now < deadline {
                    return false;
                }
                self.unread_deadline = None;
                session.panes.clear_all_unread();
                true
            }
            _ => {
                self.unread_deadline = Some((session.id, now + Duration::from_secs(60)));
                false
            }
        }
    }

    fn keys(&mut self, keys: Vec<Key>) {
        for key in keys {
            if let Key::TerminalFocus(focused) = key {
                if !focused {
                    self.unread_deadline = None;
                }
                self.terminal_focused = focused;
                continue;
            }
            self.notice.clear();
            if let Err(e) = self.key(key) {
                self.notice = e
            }
            if self.quit {
                break;
            }
        }
    }
}
fn main() -> io::Result<()> {
    let store = ConfigStore::at_default_location();
    let _terminal = Terminal::enter()?;
    let controls = Controls::new(&store).map_err(io::Error::other)?;
    let (tx, rx) = mpsc::sync_channel(128);
    let appearance = store.load_appearance();
    let mut app = App {
        offline: InputBuffer::new(),
        recent: mushr::input::CommandHistory::new(100),
        store,
        controls,
        sessions: vec![],
        active: 0,
        terminal_focused: true,
        unread_deadline: None,
        next_id: 0,
        tx: tx.clone(),
        overlay: None,
        info_pane: None,
        notice: String::new(),
        quit: false,
        size: Terminal::size(),
        theme: appearance.0,
        show_status: appearance.1,
        input_height: appearance.2,
        output_width: appearance.3,
        input_width: appearance.4,
        show_online: appearance.5,
        show_idle: appearance.6,
        show_typed: appearance.7,
        input_divider_drag: None,
    };
    let argument = std::env::args().nth(1);
    if let Some(addr) = argument.as_deref().filter(|s| s.contains(':')) {
        if let Err(e) = app.quick(addr) {
            app.notice = e
        }
    } else {
        if let Err(e) = app.restore_open_sessions(argument.as_deref()) {
            app.notice = e;
        }
        if app.sessions.is_empty() && argument.is_none() {
            app.menu("Menu");
        }
    }
    thread::spawn(move || {
        let mut buf = [0; 4096];
        let mut input = io::stdin().lock();
        while let Ok(n) = input.read(&mut buf) {
            if n == 0 || tx.send(Event::Input(buf[..n].to_vec())).is_err() {
                break;
            }
        }
        let _ = tx.send(Event::End);
    });
    let mut screen = Screen::default();
    let mut capture = None;
    let mut dirty = true;
    let mut last = Instant::now();
    let mut displayed_times = None;
    while !app.quit && !mushr::terminal::termination_requested() {
        let size = Terminal::size();
        if size != app.size {
            app.size = size;
            dirty = true;
            app.resize_sessions();
        }
        for s in &mut app.sessions {
            if let Err(e) = s.panes.tick_scrollback(Instant::now()) {
                s.info = format!("Could not save scrollback: {e}");
                dirty = true;
            }
            if let Err(message) = s.tick_idle(Instant::now()) {
                s.info = message;
                dirty = true;
            }
            dirty |= s.player.poll_log_error();
            if let Some(msg) = s.player.tick() {
                s.info = msg;
                dirty = true
            }
        }
        if app.overlay.is_none()
            && let Some(s) = app.sessions.get_mut(app.active)
        {
            dirty |= s.panes.tick_copy(Instant::now());
        }
        dirty |= app.tick_unread(Instant::now());
        let times = app.counter_times();
        if times != displayed_times {
            displayed_times = times;
            dirty = true;
        }
        if capture != Some(app.controls.mouse_enabled()) {
            Terminal::set_mouse_enabled(app.controls.mouse_enabled())?;
            capture = Some(app.controls.mouse_enabled());
        }
        if dirty {
            let (rows, cursor) = app.frame();
            screen.draw(rows, cursor)?;
            dirty = false
        }
        if let Ok(event) = rx.recv_timeout(Duration::from_millis(32)) {
            let start = Instant::now();
            for e in std::iter::once(event).chain(rx.try_iter().take(63)) {
                if matches!(e, Event::Input(_)) {
                    last = Instant::now()
                }
                app.event(e);
                dirty = true;
                if app.quit || start.elapsed() > Duration::from_millis(12) {
                    break;
                }
            }
        }
        if last.elapsed() > Duration::from_millis(65) {
            let keys = app.controls.feed_raw(&[], true);
            dirty |= !keys.is_empty();
            app.keys(keys)
        }
    }
    Ok(())
}

#[cfg(test)]
mod export_path_tests {
    use super::*;

    #[test]
    fn export_names_get_a_default_extension() {
        let current = std::env::current_dir().unwrap();
        assert_eq!(
            export_path("my backup").unwrap(),
            current.join("my backup.json")
        );
        assert_eq!(
            export_path("my backup.custom").unwrap(),
            current.join("my backup.custom")
        );
        assert!(export_path("  ").is_err());
    }

    #[test]
    fn export_to_directory_uses_default_filename() {
        let current = std::env::current_dir().unwrap();
        assert_eq!(
            export_path(".").unwrap(),
            current.join(".").join(BACKUP_FILENAME)
        );
        let directory = format!("new-directory{}", std::path::MAIN_SEPARATOR);
        assert_eq!(
            export_path(&directory).unwrap(),
            current.join(directory).join(BACKUP_FILENAME)
        );
    }
}
