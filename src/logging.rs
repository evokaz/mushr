//! Asynchronous per-connection transcript logging.
//!
//! The UI and network workers enqueue log entries while a dedicated writer
//! thread handles disk I/O. The queue is bounded so callers can observe
//! backpressure and keep the application responsive.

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
        world_id: &str,
        character_id: Option<&str>,
        config: &LoggingConfig,
    ) -> Self {
        let base = config
            .directory
            .as_deref()
            .map(Path::new)
            .unwrap_or(directory);
        let world = sanitize_component(world_id, "world");
        let character = character_id
            .map(|value| sanitize_component(value, "character"))
            .unwrap_or_else(|| "manual".into());
        let template = config.filename.as_deref().unwrap_or("{world}-{character}");
        let filename = template
            .replace("{world}", &world)
            .replace("{character}", &character);
        let filename = sanitize_filename(&filename);
        let filename = if filename.ends_with(".log") {
            filename
        } else {
            format!("{filename}.log")
        };
        let filename = match config.rotation {
            LogRotation::PerConnection => {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                format!(
                    "{}-{}-{}-{seq}.log",
                    filename.trim_end_matches(".log"),
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos(),
                    std::process::id()
                )
            }
            LogRotation::Daily => filename,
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
    pub fn start(options: LogOptions) -> io::Result<Self> {
        if let Some(parent) = options.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let start_day = utc_date_stamp();
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path(&options, &start_day))?;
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
        self.worker_error.lock().ok().and_then(|slot| slot.clone())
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
    while let Ok(event) = receiver.recv() {
        if options.rotation == LogRotation::Daily
            && matches!(event, LogEvent::Output(_) | LogEvent::Command(_))
        {
            let current = utc_date_stamp();
            if current != day {
                file.flush()?;
                file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(log_path(&options, &current))?;
                day = current;
            }
        }
        match event {
            LogEvent::Output(output) => write_entry(&mut file, &output, false, &options)?,
            LogEvent::Command(command) if options.include_commands => {
                write_entry(&mut file, &command, true, &options)?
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

fn write_entry(file: &mut File, text: &str, command: bool, options: &LogOptions) -> io::Result<()> {
    let text = if options.preserve_ansi {
        text.to_owned()
    } else {
        strip_ansi(text)
    };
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

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn sanitize_component(value: &str, fallback: &str) -> String {
    let sanitized: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        fallback.to_owned()
    } else {
        sanitized
    }
}

fn sanitize_filename(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        "connection.log".into()
    } else {
        sanitized
    }
}

fn log_path(options: &LogOptions, day: &str) -> PathBuf {
    if options.rotation == LogRotation::PerConnection {
        return options.path.clone();
    }
    let stem = options
        .path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    options.path.with_file_name(format!("{stem}-{day}.log"))
}

fn utc_date_stamp() -> String {
    let days = SystemTime::now()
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
        let directory = PathBuf::from("/tmp/mushr-logs");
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
