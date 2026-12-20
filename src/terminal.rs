use std::io::{self, Write};
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
static TERMINATION_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn termination_handler(_: libc::c_int) {
    TERMINATION_REQUESTED.store(true, Ordering::SeqCst);
}

/// Return whether a termination signal was received while the terminal was active.
/// The application loop should exit promptly so `Terminal::drop` restores the terminal.
pub fn termination_requested() -> bool {
    #[cfg(unix)]
    {
        TERMINATION_REQUESTED.load(Ordering::SeqCst)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

#[cfg(unix)]
fn install_signal_handlers() {
    TERMINATION_REQUESTED.store(false, Ordering::SeqCst);
    unsafe {
        let handler = termination_handler as *const () as libc::sighandler_t;
        let _ = libc::signal(libc::SIGINT, handler);
        let _ = libc::signal(libc::SIGTERM, handler);
        #[cfg(not(target_os = "redox"))]
        let _ = libc::signal(libc::SIGHUP, handler);
    }
}

pub struct Terminal {
    #[cfg(unix)]
    original: libc::termios,
    #[cfg(windows)]
    input_mode: u32,
    #[cfg(windows)]
    output_mode: u32,
}
impl Terminal {
    /// Enable or disable SGR mouse reporting. Coordinates are delivered by the
    /// terminal as one-based values and decoded by `controls::Controls`.
    pub fn set_mouse_enabled(enabled: bool) -> io::Result<()> {
        let sequence = if enabled {
            "\x1b[?1002h\x1b[?1006h"
        } else {
            "\x1b[?1006l\x1b[?1002l"
        };
        io::stdout().write_all(sequence.as_bytes())?;
        io::stdout().flush()
    }
    #[cfg(unix)]
    pub fn enter() -> io::Result<Self> {
        unsafe {
            let mut original = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut original) != 0 {
                return Err(io::Error::last_os_error());
            }
            let mut raw = original;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            let setup = io::stdout()
                .write_all(b"\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[?1004h")
                .and_then(|_| io::stdout().flush());
            if let Err(error) = setup {
                let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &original);
                return Err(error);
            }
            install_signal_handlers();
            Ok(Self { original })
        }
    }
    #[cfg(windows)]
    pub fn enter() -> io::Result<Self> {
        use windows_sys::Win32::System::Console::*;
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE);
            let output = GetStdHandle(STD_OUTPUT_HANDLE);
            let mut input_mode = 0;
            let mut output_mode = 0;
            if GetConsoleMode(input, &mut input_mode) == 0
                || GetConsoleMode(output, &mut output_mode) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if SetConsoleMode(
                input,
                (input_mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT))
                    | ENABLE_VIRTUAL_TERMINAL_INPUT,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if SetConsoleMode(output, output_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) == 0 {
                let error = io::Error::last_os_error();
                let _ = SetConsoleMode(input, input_mode);
                return Err(error);
            }
            let setup = io::stdout()
                .write_all(b"\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[?1004h")
                .and_then(|_| io::stdout().flush());
            if let Err(error) = setup {
                let _ = SetConsoleMode(input, input_mode);
                let _ = SetConsoleMode(output, output_mode);
                return Err(error);
            }
            Ok(Self {
                input_mode,
                output_mode,
            })
        }
    }
    #[cfg(unix)]
    pub fn size() -> (u16, u16) {
        unsafe {
            let mut w: libc::winsize = std::mem::zeroed();
            if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut w) == 0
                && w.ws_col > 0
                && w.ws_row > 0
            {
                (w.ws_col, w.ws_row)
            } else {
                (80, 24)
            }
        }
    }
    #[cfg(windows)]
    pub fn size() -> (u16, u16) {
        use windows_sys::Win32::System::Console::*;
        unsafe {
            let mut info = std::mem::zeroed::<CONSOLE_SCREEN_BUFFER_INFO>();
            if GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) != 0 {
                (
                    (info.srWindow.Right - info.srWindow.Left + 1) as u16,
                    (info.srWindow.Bottom - info.srWindow.Top + 1) as u16,
                )
            } else {
                (80, 24)
            }
        }
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = io::stdout()
            .write_all(b"\x1b[0m\x1b[?1006l\x1b[?1002l\x1b[?1004l\x1b[?2004l\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        #[cfg(unix)]
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::System::Console::*;
            SetConsoleMode(GetStdHandle(STD_INPUT_HANDLE), self.input_mode);
            SetConsoleMode(GetStdHandle(STD_OUTPUT_HANDLE), self.output_mode);
        }
    }
}

/// A retained terminal screen. Only rows changed since the previous draw are
/// written, reducing flicker and output volume on slow terminals.
#[derive(Default)]
pub struct Screen {
    previous: Vec<String>,
}

impl Screen {
    /// Draw rows and place the cursor at zero-based `(column, row)`.
    pub fn draw(&mut self, rows: Vec<String>, cursor: Option<(usize, usize)>) -> io::Result<()> {
        let mut frame = String::new();
        if self.previous.len() != rows.len() {
            self.previous.clear();
            frame.push_str("\x1b[?25l\x1b[2J\x1b[H");
        }
        let row_count = self.previous.len().max(rows.len());
        for index in 0..row_count {
            let current = rows.get(index).map(String::as_str).unwrap_or("");
            let old = self.previous.get(index).map(String::as_str);
            if old != Some(current) {
                // Clear before writing. Clearing after a full-width row can wrap
                // to the next terminal line and erase a prompt there.
                frame.push_str(&format!("\x1b[{};1H\x1b[K{}", index + 1, current));
            }
        }
        match cursor {
            Some((column, row)) => {
                frame.push_str(&format!("\x1b[{};{}H\x1b[?25h", row + 1, column + 1))
            }
            None => frame.push_str("\x1b[?25l"),
        }
        let mut stdout = io::stdout().lock();
        stdout.write_all(frame.as_bytes())?;
        stdout.flush()?;
        self.previous = rows;
        Ok(())
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.previous.clear();
        let mut stdout = io::stdout().lock();
        stdout.write_all(b"\x1b[2J\x1b[H")?;
        stdout.flush()
    }
}
