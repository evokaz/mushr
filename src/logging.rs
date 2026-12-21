//! Asynchronous per-connection transcript logging.
//!
//! The UI and network workers enqueue log entries while a dedicated writer
//! thread handles disk I/O. The queue is bounded so callers can observe
//! backpressure and keep the application responsive.

mod directory;
mod local_time;

use crate::config::{LogRotation, LoggingConfig};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone)]
pub struct LogOptions {
    pub path: PathBuf,
    pub timestamps: bool,
    pub include_commands: bool,
    pub preserve_ansi: bool,
    pub rotation: LogRotation,
    pub queue_capacity: usize,
}

impl LogOptions {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            timestamps: true,
            include_commands: false,
            preserve_ansi: false,
            rotation: LogRotation::PerConnection,
            queue_capacity: 256,
        }
    }

    /// Build a stable filename for one world/character connection.
    pub fn for_connection(
        directory: &Path,
        world_name: &str,
        character_id: Option<&str>,
        config: &LoggingConfig,
    ) -> Self {
        let base = config
            .directory
            .as_deref()
            .map(Path::new)
            .unwrap_or(directory);
        let world = sanitize_component(world_name, "world");
        let character = character_id
            .map(|value| sanitize_component(value, "character"))
            .unwrap_or_else(|| "manual".into());
        let template = config.filename.as_deref().unwrap_or("{world}-{character}");
        let template = template
            .replace("{world}", &world)
            .replace("{char}", &character)
            .replace("{character}", &character);
        let extension = if config.preserve_ansi { "html" } else { "log" };
        // Keep the date marker until the writer opens each daily file.
        let filename = template
            .split("{date}")
            .map(sanitize_literal)
            .collect::<Vec<_>>()
            .join("{date}");
        let filename = match filename.as_str() {
            "" | "." | ".." => "connection.log",
            name => name,
        };
        let stem = filename
            .strip_suffix(".log")
            .or_else(|| filename.strip_suffix(".html"))
            .unwrap_or(filename);
        let filename = match config.rotation {
            LogRotation::PerConnection => {
                let stem = stem.replace("{date}", &utc_date_stamp());
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                format!(
                    "{}-{}-{}-{seq}.{extension}",
                    stem,
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos(),
                    std::process::id()
                )
            }
            LogRotation::Continuous => match config.filename.as_deref() {
                None | Some("" | "." | "..") => format!("{world}-{character}.{extension}"),
                Some(_) => filename.replace("{date}", &utc_date_stamp()),
            },
            LogRotation::Daily => format!("{stem}.{extension}"),
        };
        Self {
            path: base.join(filename),
            timestamps: config.timestamps,
            include_commands: config.include_commands,
            preserve_ansi: config.preserve_ansi,
            rotation: config.rotation.clone(),
            queue_capacity: 256,
        }
    }
}

#[derive(Debug)]
enum LogEvent {
    Output(String),
    Command(String),
    Flush(mpsc::SyncSender<io::Result<()>>),
    Shutdown(mpsc::SyncSender<io::Result<()>>),
}

/// A bounded asynchronous writer for a single connection transcript.
pub struct TranscriptLogger {
    sender: Option<SyncSender<LogEvent>>,
    worker: Option<JoinHandle<io::Result<()>>>,
    worker_error: Arc<Mutex<Option<String>>>,
}

impl TranscriptLogger {
    pub fn start(mut options: LogOptions) -> io::Result<Self> {
        options.path = directory::expand_home(&options.path)?;
        if let Some(parent) = options.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let start_day = utc_date_stamp();
        let file = open_log(&log_path(&options, &start_day), options.preserve_ansi)?;
        let (sender, receiver) = mpsc::sync_channel(options.queue_capacity.max(1));
        let worker_error = Arc::new(Mutex::new(None));
        let error_slot = Arc::clone(&worker_error);
        let worker = thread::Builder::new()
            .name("mushr-log-writer".into())
            .spawn(move || {
                let result = writer_loop(file, receiver, options, start_day);
                if let Err(error) = &result
                    && let Ok(mut slot) = error_slot.lock()
                {
                    *slot = Some(error.to_string());
                }
                result
            })?;
        Ok(Self {
            sender: Some(sender),
            worker: Some(worker),
            worker_error,
        })
    }

    pub fn path_error(&self) -> Option<String> {
        let stopped = self.worker.as_ref().is_none_or(JoinHandle::is_finished);
        self.worker_error
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
            .or_else(|| stopped.then(|| "log writer stopped".into()))
    }

    pub fn append_output(&self, output: impl Into<String>) -> io::Result<()> {
        self.try_send(LogEvent::Output(output.into()))
    }

    pub fn append_command(&self, command: impl Into<String>) -> io::Result<()> {
        self.try_send(LogEvent::Command(command.into()))
    }

    fn try_send(&self, event: LogEvent) -> io::Result<()> {
        if let Some(error) = self.path_error() {
            return Err(io::Error::other(error));
        }
        let Some(sender) = &self.sender else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "logger is shut down",
            ));
        };
        match sender.try_send(event) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "log queue is full",
            )),
            Err(TrySendError::Disconnected(_)) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "log writer stopped",
            )),
        }
    }

    /// Ask the writer to flush entries currently queued.
    pub fn flush(&self) -> io::Result<()> {
        if let Some(error) = self.path_error() {
            return Err(io::Error::other(error));
        }
        let Some(sender) = &self.sender else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "logger is shut down",
            ));
        };
        let (reply, result) = mpsc::sync_channel(0);
        sender
            .send(LogEvent::Flush(reply))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "log writer stopped"))?;
        result
            .recv()
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "log writer stopped"))?
    }

    /// Flush and stop the writer, returning any disk error observed by it.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.shutdown_inner()
    }

    fn shutdown_inner(&mut self) -> io::Result<()> {
        let Some(sender) = self.sender.take() else {
            return Ok(());
        };
        let (reply, result) = mpsc::sync_channel(0);
        let send_result = sender.send(LogEvent::Shutdown(reply));
        let ack = if send_result.is_ok() {
            result.recv().unwrap_or_else(|_| {
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "log writer stopped",
                ))
            })
        } else {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "log writer stopped",
            ))
        };
        let join_result = self
            .worker
            .take()
            .map(|worker| match worker.join() {
                Ok(result) => result,
                Err(_) => Err(io::Error::other("log writer panicked")),
            })
            .unwrap_or(Ok(()));
        ack.and(join_result)
    }
}

impl Drop for TranscriptLogger {
    fn drop(&mut self) {
        let _ = self.shutdown_inner();
    }
}

fn writer_loop(
    mut file: File,
    receiver: mpsc::Receiver<LogEvent>,
    options: LogOptions,
    mut day: String,
) -> io::Result<()> {
    let mut html = HtmlTranscript::default();
    while let Ok(event) = receiver.recv() {
        if options.rotation == LogRotation::Daily
            && matches!(event, LogEvent::Output(_) | LogEvent::Command(_))
        {
            let current = utc_date_stamp();
            if current != day {
                file.flush()?;
                file = open_log(&log_path(&options, &current), options.preserve_ansi)?;
                day = current;
            }
        }
        match event {
            LogEvent::Output(output) => {
                write_entry(&mut file, &output, false, &options, &mut html)?
            }
            LogEvent::Command(command) if options.include_commands => {
                write_entry(&mut file, &command, true, &options, &mut html)?
            }
            LogEvent::Command(_) => {}
            LogEvent::Flush(reply) => {
                let result = file.flush();
                let response = result.as_ref().map(|_| ()).map_err(clone_error);
                let _ = reply.send(response);
                result?;
            }
            LogEvent::Shutdown(reply) => {
                let result = file.flush();
                let response = result.as_ref().map(|_| ()).map_err(clone_error);
                let _ = reply.send(response);
                return result;
            }
        }
    }
    file.flush()
}

fn clone_error(error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), error.to_string())
}

fn write_entry(
    file: &mut File,
    text: &str,
    command: bool,
    options: &LogOptions,
    html: &mut HtmlTranscript,
) -> io::Result<()> {
    if options.preserve_ansi {
        return html.write(file, text, command, options.timestamps);
    }
    let text = strip_ansi(text);
    if text.is_empty() {
        return Ok(());
    }
    for (index, line) in text.split_inclusive('\n').enumerate() {
        if options.timestamps {
            write!(file, "[{}] ", timestamp())?;
        }
        if command {
            file.write_all(b"> ")?;
        }
        file.write_all(line.as_bytes())?;
        if index == 0 && !line.ends_with('\n') && text.contains('\n') {
            file.write_all(b"\n")?;
        }
    }
    if !text.ends_with('\n') {
        file.write_all(b"\n")?;
    }
    Ok(())
}

fn timestamp() -> String {
    local_time::format_timestamp(SystemTime::now())
}

fn append_html_timestamp(rendered: &mut String) {
    rendered.push_str("<span class=\"timestamp\">[");
    for ch in timestamp().chars() {
        push_html_char(rendered, ch);
    }
    rendered.push_str("] </span>");
}

fn sanitize_component(value: &str, fallback: &str) -> String {
    let sanitized = sanitize_literal(value);
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        fallback.to_owned()
    } else {
        sanitized
    }
}

fn sanitize_literal(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '{' | '}'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect()
}

fn log_path(options: &LogOptions, day: &str) -> PathBuf {
    if options.rotation != LogRotation::Daily {
        return options.path.clone();
    }
    let stem = options
        .path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let extension = if options.preserve_ansi { "html" } else { "log" };
    let dated = if stem.contains("{date}") {
        stem.replace("{date}", day)
    } else {
        format!("{stem}-{day}")
    };
    options.path.with_file_name(format!("{dated}.{extension}"))
}

fn utc_date_stamp() -> String {
    utc_date_stamp_at(SystemTime::now())
}

fn utc_date_stamp_at(time: SystemTime) -> String {
    let days = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400;
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}")
}

/// Remove terminal control sequences before writing a plain transcript.
pub fn strip_ansi(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != 0x1b {
            result.push(bytes[index]);
            index += 1;
            continue;
        }
        index += 1;
        if index >= bytes.len() {
            break;
        }
        match bytes[index] {
            b'[' => {
                index += 1;
                while index < bytes.len() {
                    let byte = bytes[index];
                    index += 1;
                    if (0x40..=0x7e).contains(&byte) {
                        break;
                    }
                }
            }
            b']' => {
                index += 1;
                while index < bytes.len() {
                    let byte = bytes[index];
                    index += 1;
                    if byte == 7 {
                        break;
                    }
                    if byte == 0x1b && index < bytes.len() && bytes[index] == b'\\' {
                        index += 1;
                        break;
                    }
                }
            }
            _ => index += 1,
        }
    }
    String::from_utf8_lossy(&result).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_path(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("mushr-logging-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root.join("world.log")
    }

    #[test]
    fn stopped_writer_is_detected_without_another_append() {
        let path = temporary_path("stopped");
        let mut logger = TranscriptLogger::start(LogOptions::new(&path)).unwrap();
        assert_eq!(logger.path_error(), None);
        logger.shutdown_inner().unwrap();
        assert_eq!(logger.path_error().as_deref(), Some("log writer stopped"));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn asynchronous_writer_flushes_output_and_commands() {
        let path = temporary_path("roundtrip");
        let mut options = LogOptions::new(&path);
        options.include_commands = true;
        options.queue_capacity = 8;
        let logger = TranscriptLogger::start(options).unwrap();
        logger.append_output("\x1b[31mHello\x1b[0m\n").unwrap();
        logger.append_command("look").unwrap();
        logger.shutdown().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("Hello"));
        assert!(text.contains("> look"));
        assert!(!text.contains('\x1b'));
        assert!(text.starts_with('['));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn connection_path_is_sanitized_and_ansi_can_be_preserved() {
        let directory = std::env::temp_dir();
        let config = LoggingConfig {
            preserve_ansi: true,
            ..LoggingConfig::default()
        };
        let options = LogOptions::for_connection(&directory, "../Ares", Some("Alice/1"), &config);
        assert_eq!(options.path.parent(), Some(directory.as_path()));
        assert!(
            options
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".._Ares-Alice_1-")
        );
        assert_ne!(
            options.path,
            LogOptions::for_connection(&directory, "../Ares", Some("Alice/1"), &config).path
        );
        let mut daily = LogOptions::new(directory.join("test.log"));
        daily.rotation = LogRotation::Daily;
        assert_eq!(
            log_path(&daily, "2026-12-17"),
            directory.join("test-2026-12-17.log")
        );
        assert_eq!(strip_ansi("a\x1b[31mb\x1b[0mc"), "abc");
    }

    #[test]
    fn daily_template_refreshes_only_filename_dates() {
        let directory = Path::new("logs/{date}");
        let config = LoggingConfig {
            filename: Some("{date}-{world}/{char}-{character}-{date}.log".into()),
            rotation: LogRotation::Daily,
            ..LoggingConfig::default()
        };
        let options = LogOptions::for_connection(directory, "Home", None, &config);
        for day in ["2026-12-31", "2027-01-01"] {
            assert_eq!(
                log_path(&options, day),
                directory.join(format!("{day}-Home_manual-manual-{day}.log"))
            );
        }
    }

    #[test]
    fn connection_template_expands_date_before_unique_suffix() {
        let config = LoggingConfig {
            filename: Some("{char}-{date}.log".into()),
            ..LoggingConfig::default()
        };
        let before = utc_date_stamp();
        let options = LogOptions::for_connection(Path::new("logs"), "Home", Some("Hero"), &config);
        let name = options.path.file_name().unwrap().to_str().unwrap();
        assert!(
            [before, utc_date_stamp()]
                .iter()
                .any(|day| name.starts_with(&format!("Hero-{day}-")))
        );
        assert!(name.ends_with(".log"));
    }

    #[test]
    fn color_transcript_writes_escaped_html_with_controls() {
        let path = temporary_path("color");
        let config = LoggingConfig {
            preserve_ansi: true,
            timestamps: false,
            ..LoggingConfig::default()
        };
        let options = LogOptions::for_connection(path.parent().unwrap(), "world", None, &config);
        let path = options.path.clone();
        assert_eq!(path.extension().unwrap(), "html");
        let logger = TranscriptLogger::start(options).unwrap();
        let line = "\x1b[31m<red & bright>\x1b[0m\n";
        logger.append_output(line).unwrap();
        logger.shutdown().unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("color:#aa0000;"));
        assert!(content.contains("&lt;red &amp; bright&gt;"));
        assert!(content.contains("Hide timestamps") && content.contains("Hide colors"));
        assert!(!content.contains('\u{1b}'));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn html_handles_fragmented_styles_and_terminal_controls() {
        let path = temporary_path("html-fragments").with_extension("html");
        let mut options = LogOptions::new(&path);
        options.preserve_ansi = true;
        let logger = TranscriptLogger::start(options).unwrap();
        logger.append_output("\x1b[38;2;12;").unwrap();
        logger.append_output("34;56mhello\x1b]52;c;secret").unwrap();
        logger.append_output("\x07world\x1b[0m").unwrap();
        logger.shutdown().unwrap();
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("color:#0c2238;"));
        assert!(content.contains("hello") && content.contains("world"));
        assert!(!content.contains("secret") && !content.contains('\u{1b}'));
        assert!(content.contains("class=\"timestamp\""));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn continuous_reopens_the_exact_filename_across_sessions() {
        let path = temporary_path("continuous");
        let dir = path.parent().unwrap();
        for (template, expected, color) in [
            ("{world}-{char}.html", "example-hero.html", true),
            ("transcript.txt", "transcript.txt", false),
            ("no-extension", "no-extension", false),
        ] {
            let config = LoggingConfig {
                filename: Some(template.into()),
                rotation: LogRotation::Continuous,
                preserve_ansi: color,
                timestamps: false,
                ..LoggingConfig::default()
            };
            for line in ["first session", "second session"] {
                let options = LogOptions::for_connection(dir, "example", Some("hero"), &config);
                let logger = TranscriptLogger::start(options).unwrap();
                logger.append_output(line).unwrap();
                logger.shutdown().unwrap();
            }
            let content = fs::read_to_string(dir.join(expected)).unwrap();
            assert!(
                content.find("first session").unwrap() < content.find("second session").unwrap()
            );
            assert_eq!(
                content.matches("<!doctype html>").count(),
                usize::from(color)
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn daily_html_appends_without_repeating_the_header() {
        let path = temporary_path("html-daily");
        let config = LoggingConfig {
            preserve_ansi: true,
            rotation: LogRotation::Daily,
            filename: Some("custom.log".into()),
            ..LoggingConfig::default()
        };
        let options = LogOptions::for_connection(path.parent().unwrap(), "world", None, &config);
        let actual = log_path(&options, &utc_date_stamp());
        assert_eq!(actual.extension().unwrap(), "html");
        for line in ["first", "second"] {
            let logger = TranscriptLogger::start(options.clone()).unwrap();
            logger.append_output(line).unwrap();
            logger.shutdown().unwrap();
        }
        let content = fs::read_to_string(actual).unwrap();
        assert_eq!(content.matches("<!doctype html>").count(), 1);
        assert!(content.contains("first") && content.contains("second"));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn shutdown_drains_bounded_queue() {
        let path = temporary_path("queue");
        let mut options = LogOptions::new(&path);
        options.queue_capacity = 32;
        let logger = TranscriptLogger::start(options).unwrap();
        for line in 0..100 {
            loop {
                match logger.append_output(format!("line {line}\n")) {
                    Ok(()) => break,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::yield_now(),
                    Err(error) => panic!("logging failed: {error}"),
                }
            }
        }
        logger.shutdown().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("line ").count(), 100);
        let _ = fs::remove_file(path);
    }
}

const HTML_HEADER: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>mushr transcript</title>
<style>
body { background:#17191c; color:#ddd; font:14px monospace; }
.controls { position:sticky; top:0; background:#17191c; padding:8px; }
.transcript { white-space:pre-wrap; overflow-wrap:anywhere; }
body:has(#hide-timestamps:checked) .transcript .timestamp { display:none; }
body:has(#hide-colors:checked) .transcript .ansi { color:inherit !important; background:transparent !important; text-decoration:none !important; font-weight:normal !important; font-style:normal !important; }
</style></head><body>
<div class="controls"><label><input id="hide-timestamps" type="checkbox"> Hide timestamps</label>
<label><input id="hide-colors" type="checkbox"> Hide colors</label></div>
"#;

fn open_log(path: &Path, html: bool) -> io::Result<File> {
    static OPEN_LOCK: Mutex<()> = Mutex::new(());
    let _guard = OPEN_LOCK
        .lock()
        .map_err(|_| io::Error::other("log open lock poisoned"))?;
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    if html && file.metadata()?.len() == 0 {
        file.write_all(HTML_HEADER.as_bytes())?;
    }
    Ok(file)
}

#[derive(Default)]
struct HtmlTranscript {
    escape: String,
    state: EscapeState,
    style: HtmlStyle,
}

#[derive(Default)]
enum EscapeState {
    #[default]
    Text,
    Escape,
    Csi,
    Osc,
    OscEscape,
}

#[derive(Default)]
struct HtmlStyle {
    foreground: Option<String>,
    background: Option<String>,
    bold: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl HtmlStyle {
    fn sgr(&mut self, sequence: &str) {
        let codes: Vec<u16> = sequence
            .split(';')
            .map(|s| s.parse().unwrap_or(0))
            .collect();
        let mut i = 0;
        while i < codes.len() {
            match codes[i] {
                0 => *self = Self::default(),
                1 => self.bold = true,
                3 => self.italic = true,
                4 => self.underline = true,
                7 => self.inverse = true,
                22 => self.bold = false,
                23 => self.italic = false,
                24 => self.underline = false,
                27 => self.inverse = false,
                30..=37 | 90..=97 => self.foreground = Some(ansi_color(codes[i])),
                40..=47 | 100..=107 => self.background = Some(ansi_color(codes[i] - 10)),
                39 => self.foreground = None,
                49 => self.background = None,
                38 | 48 => {
                    let foreground = codes[i] == 38;
                    let color = match codes.get(i + 1) {
                        Some(5) if i + 2 < codes.len() => {
                            i += 2;
                            Some(indexed_color(codes[i].min(255) as u8))
                        }
                        Some(2) if i + 4 < codes.len() => {
                            let color = format!(
                                "#{:02x}{:02x}{:02x}",
                                codes[i + 2].min(255),
                                codes[i + 3].min(255),
                                codes[i + 4].min(255)
                            );
                            i += 4;
                            Some(color)
                        }
                        _ => None,
                    };
                    if let Some(color) = color {
                        if foreground {
                            self.foreground = Some(color);
                        } else {
                            self.background = Some(color);
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn css(&self) -> String {
        let (foreground, background) = if self.inverse {
            (
                Some(self.background.as_deref().unwrap_or("#17191c")),
                Some(self.foreground.as_deref().unwrap_or("#ddd")),
            )
        } else {
            (self.foreground.as_deref(), self.background.as_deref())
        };
        let mut css = String::new();
        if let Some(color) = foreground {
            css.push_str(&format!("color:{color};"));
        }
        if let Some(color) = background {
            css.push_str(&format!("background-color:{color};"));
        }
        if self.bold {
            css.push_str("font-weight:bold;");
        }
        if self.italic {
            css.push_str("font-style:italic;");
        }
        if self.underline {
            css.push_str("text-decoration:underline;");
        }
        css
    }
}

fn ansi_color(code: u16) -> String {
    const COLORS: [&str; 16] = [
        "#000000", "#aa0000", "#00aa00", "#aa5500", "#0000aa", "#aa00aa", "#00aaaa", "#aaaaaa",
        "#555555", "#ff5555", "#55ff55", "#ffff55", "#5555ff", "#ff55ff", "#55ffff", "#ffffff",
    ];
    let index = if code >= 90 { code - 90 + 8 } else { code - 30 };
    COLORS[index as usize].to_owned()
}

fn indexed_color(index: u8) -> String {
    match index {
        0..=7 => ansi_color(30 + u16::from(index)),
        8..=15 => ansi_color(90 + u16::from(index - 8)),
        16..=231 => {
            const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let index = usize::from(index - 16);
            format!(
                "#{:02x}{:02x}{:02x}",
                LEVELS[index / 36],
                LEVELS[index / 6 % 6],
                LEVELS[index % 6]
            )
        }
        _ => {
            let level = 8 + (index - 232) * 10;
            format!("#{level:02x}{level:02x}{level:02x}")
        }
    }
}

fn push_html_char(rendered: &mut String, c: char) {
    match c {
        '&' => rendered.push_str("&amp;"),
        '<' => rendered.push_str("&lt;"),
        '>' => rendered.push_str("&gt;"),
        '"' => rendered.push_str("&quot;"),
        '\'' => rendered.push_str("&#39;"),
        _ => rendered.push(c),
    }
}

impl HtmlTranscript {
    fn write(
        &mut self,
        file: &mut File,
        text: &str,
        command: bool,
        timestamps: bool,
    ) -> io::Result<()> {
        let mut rendered = String::new();
        let mut line_start = true;
        let mut span_open = false;
        let mut css = self.style.css();
        for ch in text.chars() {
            match self.state {
                EscapeState::Text => match ch {
                    '\x1b' => self.state = EscapeState::Escape,
                    '\r' => {}
                    '\n' => {
                        if line_start && timestamps {
                            append_html_timestamp(&mut rendered);
                        }
                        if span_open {
                            rendered.push_str("</span>");
                            span_open = false;
                        }
                        rendered.push('\n');
                        line_start = true;
                    }
                    c if c == '\t' || !c.is_control() => {
                        if line_start {
                            if timestamps {
                                append_html_timestamp(&mut rendered);
                            }
                            if command {
                                rendered.push_str("&gt; ");
                            }
                            line_start = false;
                        }
                        if !span_open && !css.is_empty() {
                            rendered.push_str(&format!("<span class=\"ansi\" style=\"{css}\">"));
                            span_open = true;
                        }
                        push_html_char(&mut rendered, c);
                    }
                    _ => {}
                },
                EscapeState::Escape => {
                    self.state = match ch {
                        '[' => {
                            self.escape.clear();
                            EscapeState::Csi
                        }
                        ']' | 'P' | '_' | '^' | 'X' => EscapeState::Osc,
                        _ => EscapeState::Text,
                    };
                }
                EscapeState::Csi => {
                    if ('@'..='~').contains(&ch) {
                        if ch == 'm' && self.escape.chars().all(|c| c.is_ascii_digit() || c == ';')
                        {
                            if span_open {
                                rendered.push_str("</span>");
                                span_open = false;
                            }
                            self.style.sgr(&self.escape);
                            css = self.style.css();
                        }
                        self.state = EscapeState::Text;
                    } else if self.escape.len() < 128 {
                        self.escape.push(ch);
                    } else {
                        self.state = EscapeState::Text;
                    }
                }
                EscapeState::Osc => {
                    if ch == '\x07' {
                        self.state = EscapeState::Text;
                    } else if ch == '\x1b' {
                        self.state = EscapeState::OscEscape;
                    }
                }
                EscapeState::OscEscape => {
                    self.state = if ch == '\\' {
                        EscapeState::Text
                    } else {
                        EscapeState::Osc
                    };
                }
            }
        }
        if span_open {
            rendered.push_str("</span>");
        }
        if !line_start {
            rendered.push('\n');
        }
        if rendered.is_empty() {
            return Ok(());
        }
        file.write_all(format!("<div class=\"transcript\">{rendered}</div>\n").as_bytes())
    }
}
