//! Automatic login flows for traditional MUSH, MUX, and MUD prompts.
//!
//! `LoginMachine` does not perform I/O. The connection worker supplies server
//! output and writes the returned `LoginAction::Send` values to its socket.
//! Secret-bearing actions carry a flag and have a redacting `Debug` formatter,
//! which makes accidental diagnostic logging less likely.

use std::fmt;
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_ATTEMPTS: u8 = 1;
pub const DEFAULT_PROMPT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginMode {
    /// Do not send credentials automatically.
    Manual,
    /// Render `{name}` and `{password}` in one command when the connection starts.
    Template { template: String },
    /// Wait for literal name and password prompts. Matching is ASCII case-insensitive by default.
    Prompts {
        username_prompt: String,
        password_prompt: String,
        case_sensitive: bool,
    },
}

#[derive(Clone, Eq, PartialEq)]
pub struct LoginConfig {
    pub mode: LoginMode,
    pub username: String,
    pub password: String,
    pub max_attempts: u8,
    pub prompt_timeout: Duration,
}

impl fmt::Debug for LoginConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LoginConfig")
            .field("mode", &self.mode)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("max_attempts", &self.max_attempts)
            .field("prompt_timeout", &self.prompt_timeout)
            .finish()
    }
}

impl LoginConfig {
    pub fn manual() -> Self {
        Self {
            mode: LoginMode::Manual,
            username: String::new(),
            password: String::new(),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            prompt_timeout: DEFAULT_PROMPT_TIMEOUT,
        }
    }

    pub fn template(
        username: impl Into<String>,
        password: impl Into<String>,
        template: impl Into<String>,
    ) -> Self {
        Self {
            mode: LoginMode::Template {
                template: template.into(),
            },
            username: username.into(),
            password: password.into(),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            prompt_timeout: DEFAULT_PROMPT_TIMEOUT,
        }
    }

    pub fn prompts(
        username: impl Into<String>,
        password: impl Into<String>,
        username_prompt: impl Into<String>,
        password_prompt: impl Into<String>,
    ) -> Self {
        Self {
            mode: LoginMode::Prompts {
                username_prompt: username_prompt.into(),
                password_prompt: password_prompt.into(),
                case_sensitive: false,
            },
            username: username.into(),
            password: password.into(),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            prompt_timeout: DEFAULT_PROMPT_TIMEOUT,
        }
    }

    pub fn validate(&self) -> Result<(), LoginConfigError> {
        if self.max_attempts == 0 {
            return Err(LoginConfigError::ZeroAttempts);
        }
        if self.prompt_timeout.is_zero() {
            return Err(LoginConfigError::ZeroTimeout);
        }
        if self.username.contains(['\r', '\n']) || self.password.contains(['\r', '\n']) {
            return Err(LoginConfigError::CredentialContainsNewline);
        }
        match &self.mode {
            LoginMode::Manual => {}
            LoginMode::Template { template } => {
                if template.trim().is_empty() {
                    return Err(LoginConfigError::EmptyTemplate);
                }
            }
            LoginMode::Prompts {
                username_prompt,
                password_prompt,
                ..
            } => {
                if username_prompt.is_empty() || password_prompt.is_empty() {
                    return Err(LoginConfigError::EmptyPrompt);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginConfigError {
    ZeroAttempts,
    ZeroTimeout,
    CredentialContainsNewline,
    EmptyTemplate,
    EmptyPrompt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoginState {
    Idle,
    WaitingForUsername,
    WaitingForPassword,
    Complete,
    Failed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginFailure {
    TimedOut { attempts: u8 },
    ConnectionClosed,
}

#[derive(Clone, Eq, PartialEq)]
pub struct SendCommand {
    pub text: String,
    pub sensitive: bool,
}

impl fmt::Debug for SendCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SendCommand")
            .field(
                "text",
                if self.sensitive {
                    &"<redacted>"
                } else {
                    &self.text
                },
            )
            .field("sensitive", &self.sensitive)
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginAction {
    Send(SendCommand),
    Retry { attempt: u8 },
    Complete,
    Failed(LoginFailure),
}

pub struct LoginMachine {
    config: LoginConfig,
    state: LoginState,
    attempt: u8,
    deadline: Option<Instant>,
    prompt_buffer: String,
    scan_from: usize,
}

impl LoginMachine {
    pub fn new(config: LoginConfig) -> Result<Self, LoginConfigError> {
        config.validate()?;
        Ok(Self {
            config,
            state: LoginState::Idle,
            attempt: 0,
            deadline: None,
            prompt_buffer: String::new(),
            scan_from: 0,
        })
    }

    pub fn state(&self) -> LoginState {
        self.state
    }
    pub fn attempt(&self) -> u8 {
        self.attempt
    }
    pub fn config(&self) -> &LoginConfig {
        &self.config
    }

    /// Begin the configured flow. Calling this again after the flow starts is harmless.
    pub fn start(&mut self, now: Instant) -> Vec<LoginAction> {
        if self.state != LoginState::Idle {
            return Vec::new();
        }
        self.attempt = 1;
        self.deadline = Some(now + self.config.prompt_timeout);
        match &self.config.mode {
            LoginMode::Manual => {
                self.state = LoginState::Complete;
                Vec::new()
            }
            LoginMode::Template { template } => {
                let command =
                    render_template(template, &self.config.username, &self.config.password);
                self.state = LoginState::Complete;
                self.deadline = None;
                vec![
                    LoginAction::Send(SendCommand {
                        text: with_line_ending(&command),
                        sensitive: !self.config.password.is_empty(),
                    }),
                    LoginAction::Complete,
                ]
            }
            LoginMode::Prompts { .. } => {
                self.state = LoginState::WaitingForUsername;
                Vec::new()
            }
        }
    }

    /// Process server output. Prompt matching works across packet boundaries and does not need a newline.
    pub fn receive(&mut self, output: &[u8], now: Instant) -> Vec<LoginAction> {
        if !matches!(
            self.state,
            LoginState::WaitingForUsername | LoginState::WaitingForPassword
        ) {
            return Vec::new();
        }
        self.prompt_buffer
            .push_str(&String::from_utf8_lossy(output));
        self.trim_buffer();
        let mut actions = Vec::new();
        while let Some((username_prompt, password_prompt, case_sensitive)) = self.prompts() {
            let (pattern, next_state) = match self.state {
                LoginState::WaitingForUsername => (username_prompt, LoginState::WaitingForPassword),
                LoginState::WaitingForPassword => (password_prompt, LoginState::Complete),
                _ => break,
            };
            let Some((start, end)) =
                find_prompt(&self.prompt_buffer, self.scan_from, pattern, case_sensitive)
            else {
                break;
            };
            self.scan_from = end.max(start + 1);
            match next_state {
                LoginState::WaitingForPassword => {
                    self.state = next_state;
                    actions.push(LoginAction::Send(SendCommand {
                        text: with_line_ending(&self.config.username),
                        sensitive: false,
                    }));
                    self.deadline = Some(now + self.config.prompt_timeout);
                }
                LoginState::Complete => {
                    self.state = LoginState::Complete;
                    self.deadline = None;
                    actions.push(LoginAction::Send(SendCommand {
                        text: with_line_ending(&self.config.password),
                        sensitive: true,
                    }));
                    actions.push(LoginAction::Complete);
                }
                _ => {}
            }
        }
        actions
    }

    /// Advance timeout handling. A retry resets prompt matching and is bounded by `max_attempts`.
    pub fn tick(&mut self, now: Instant) -> Vec<LoginAction> {
        if !matches!(
            self.state,
            LoginState::WaitingForUsername | LoginState::WaitingForPassword
        ) {
            return Vec::new();
        }
        if self.deadline.is_some_and(|deadline| now < deadline) {
            return Vec::new();
        }
        if self.attempt < self.config.max_attempts {
            self.attempt += 1;
            self.state = LoginState::WaitingForUsername;
            self.deadline = Some(now + self.config.prompt_timeout);
            self.prompt_buffer.clear();
            self.scan_from = 0;
            vec![LoginAction::Retry {
                attempt: self.attempt,
            }]
        } else {
            self.state = LoginState::Failed;
            self.deadline = None;
            vec![LoginAction::Failed(LoginFailure::TimedOut {
                attempts: self.attempt,
            })]
        }
    }

    pub fn connection_closed(&mut self) -> Vec<LoginAction> {
        if matches!(self.state, LoginState::Complete | LoginState::Failed) {
            return Vec::new();
        }
        self.state = LoginState::Failed;
        self.deadline = None;
        vec![LoginAction::Failed(LoginFailure::ConnectionClosed)]
    }

    /// Replace configured secrets before writing server output or local commands to a log.
    pub fn redact(&self, text: &str) -> String {
        redact_secrets(text, [self.config.password.as_str()])
    }

    fn prompts(&self) -> Option<(&str, &str, bool)> {
        match &self.config.mode {
            LoginMode::Prompts {
                username_prompt,
                password_prompt,
                case_sensitive,
            } => Some((username_prompt, password_prompt, *case_sensitive)),
            _ => None,
        }
    }

    fn trim_buffer(&mut self) {
        const MAX_BUFFER: usize = 8192;
        const KEEP_BUFFER: usize = 4096;
        if self.prompt_buffer.len() > MAX_BUFFER {
            let mut remove = self.prompt_buffer.len() - KEEP_BUFFER;
            while remove > 0 && !self.prompt_buffer.is_char_boundary(remove) {
                remove -= 1;
            }
            self.prompt_buffer.drain(..remove);
            self.scan_from = self.scan_from.saturating_sub(remove);
        }
    }
}

fn render_template(template: &str, username: &str, password: &str) -> String {
    template
        .replace("{name}", username)
        .replace("{username}", username)
        .replace("{password}", password)
}

fn with_line_ending(command: &str) -> String {
    let command = command.trim_end_matches(['\r', '\n']);
    format!("{command}\r\n")
}

fn find_prompt(
    haystack: &str,
    from: usize,
    needle: &str,
    case_sensitive: bool,
) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let bytes = haystack.as_bytes();
    let pattern = needle.as_bytes();
    if pattern.len() > bytes.len() {
        return None;
    }
    let start = from.min(bytes.len());
    for index in start..=bytes.len() - pattern.len() {
        let matches = if case_sensitive {
            bytes[index..index + pattern.len()] == *pattern
        } else {
            bytes[index..index + pattern.len()]
                .iter()
                .zip(pattern)
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
        };
        if matches {
            return Some((index, index + pattern.len()));
        }
    }
    None
}

pub fn redact_secrets<'a>(text: &str, secrets: impl IntoIterator<Item = &'a str>) -> String {
    let mut redacted = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            redacted = redacted.replace(secret, "<redacted>");
        }
    }
    redacted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant() -> Instant {
        Instant::now()
    }

    #[test]
    fn template_login_renders_placeholders_and_marks_secret() {
        let config = LoginConfig::template("Alice", "s3cret", "connect {name} {password}");
        let config_debug = format!("{config:?}");
        assert!(config_debug.contains("<redacted>"));
        assert!(!config_debug.contains("s3cret"));
        let mut machine = LoginMachine::new(config).unwrap();
        let actions = machine.start(instant());
        assert_eq!(machine.state(), LoginState::Complete);
        assert_eq!(
            actions[0],
            LoginAction::Send(SendCommand {
                text: "connect Alice s3cret\r\n".into(),
                sensitive: true
            })
        );
        assert_eq!(
            format!("{:?}", actions[0]),
            "Send(SendCommand { text: \"<redacted>\", sensitive: true })"
        );
    }

    #[test]
    fn prompts_match_without_newline_and_across_fragments() {
        let config = LoginConfig::prompts("Alice", "s3cret", "Name:", "Password:");
        let mut machine = LoginMachine::new(config).unwrap();
        let now = instant();
        machine.start(now);
        assert!(machine.receive(b"Na", now).is_empty());
        assert_eq!(
            machine.receive(b"me:", now),
            vec![LoginAction::Send(SendCommand {
                text: "Alice\r\n".into(),
                sensitive: false
            })]
        );
        assert!(machine.receive(b"Pass", now).is_empty());
        let actions = machine.receive(b"word:", now);
        assert_eq!(
            actions[0],
            LoginAction::Send(SendCommand {
                text: "s3cret\r\n".into(),
                sensitive: true
            })
        );
        assert_eq!(machine.state(), LoginState::Complete);
    }

    #[test]
    fn timeout_retries_then_fails_at_bound() {
        let mut config = LoginConfig::prompts("A", "p", "Name:", "Password:");
        config.max_attempts = 2;
        config.prompt_timeout = Duration::from_secs(1);
        let mut machine = LoginMachine::new(config).unwrap();
        let now = instant();
        machine.start(now);
        assert_eq!(
            machine.tick(now + Duration::from_secs(2)),
            vec![LoginAction::Retry { attempt: 2 }]
        );
        assert_eq!(
            machine.tick(now + Duration::from_secs(4)),
            vec![LoginAction::Failed(LoginFailure::TimedOut { attempts: 2 })]
        );
        assert_eq!(machine.state(), LoginState::Failed);
    }

    #[test]
    fn redaction_handles_repeated_secret_and_empty_secret() {
        assert_eq!(
            redact_secrets("password=p password=p", ["p"]),
            "<redacted>assword=<redacted> <redacted>assword=<redacted>"
        );
        let machine = LoginMachine::new(LoginConfig::manual()).unwrap();
        assert_eq!(machine.redact("safe output"), "safe output");
    }
}
