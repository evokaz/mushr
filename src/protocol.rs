//! Incremental Telnet framing and protocol extensions used by MUDs.
//!
//! This parser is independent of sockets. Feed arbitrary packet fragments to
//! [`Telnet::feed`] and write `Output::reply` back to the connection.

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};

pub const IAC: u8 = 255;
pub const DONT: u8 = 254;
pub const DO: u8 = 253;
pub const WONT: u8 = 252;
pub const WILL: u8 = 251;
pub const SB: u8 = 250;
pub const SE: u8 = 240;

pub const ECHO: u8 = 1;
pub const SGA: u8 = 3;
pub const TTYPE: u8 = 24;
pub const EOR: u8 = 25;
pub const NAWS: u8 = 31;
pub const CHARSET: u8 = 42;
const REQUEST: u8 = 1;
const ACCEPTED: u8 = 2;
const REJECTED: u8 = 3;
pub const MCCP2: u8 = 86;
pub const GMCP: u8 = 201;

const TTYPE_IS: u8 = 0;
const TTYPE_SEND: u8 = 1;

#[derive(Default)]
enum State {
    #[default]
    Data,
    Command,
    Negotiation(u8),
    SubOption,
    Sub,
    SubIac,
}

/// RFC 1143 Q-method state. `queued` records an opposite request made while a
/// negotiation is still in flight, preventing duplicate option loops.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
enum QState {
    #[default]
    No,
    Yes,
    WantNo {
        queued: bool,
    },
    WantYes {
        queued: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GmcpMessage {
    pub package: String,
    pub payload: Option<String>,
}

#[derive(Default, Debug)]
pub struct Output {
    pub data: Vec<u8>,
    pub reply: Vec<u8>,
    pub prompt: bool,
    pub gmcp: Vec<GmcpMessage>,
    pub protocol_error: Option<String>,
}

/// A bounded streaming MCCP2 decoder.
pub struct MccpDecoder {
    state: InflateState,
    output_limit: usize,
    pending: Vec<u8>,
}
impl MccpDecoder {
    pub fn new() -> Self {
        Self {
            state: InflateState::new(DataFormat::Zlib),
            output_limit: 16 * 1024 * 1024,
            pending: Vec::new(),
        }
    }
    fn feed(&mut self, input: &[u8]) -> Result<(Vec<u8>, usize, bool, Vec<u8>), String> {
        const MAX_PENDING: usize = 4 * 1024 * 1024;
        if input.len() > MAX_PENDING || self.pending.len().saturating_add(input.len()) > MAX_PENDING
        {
            return Err("MCCP2 compressed input exceeded the safety limit".into());
        }
        self.pending.extend_from_slice(input);
        let mut output = Vec::new();
        while !self.pending.is_empty() {
            let mut chunk = [0u8; 8192];
            let result = inflate(&mut self.state, &self.pending, &mut chunk, MZFlush::None);
            if result.bytes_consumed == 0 && result.bytes_written == 0 {
                break;
            }
            self.pending.drain(..result.bytes_consumed);
            if output.len().saturating_add(result.bytes_written) > self.output_limit {
                return Err("MCCP2 output exceeded the per-packet safety limit".into());
            }
            output.extend_from_slice(&chunk[..result.bytes_written]);
            match result.status {
                Ok(MZStatus::StreamEnd) => {
                    // Bytes after the zlib stream are already buffered here. They are raw
                    // Telnet data and must be parsed after the stream is disabled.
                    let trailing = std::mem::take(&mut self.pending);
                    return Ok((output, input.len(), true, trailing));
                }
                Ok(_) => {}
                Err(error) => return Err(format!("MCCP2 decompression failed: {error:?}")),
            }
            if result.bytes_consumed == 0 {
                break;
            }
        }
        Ok((
            output,
            input.len().saturating_sub(self.pending.len()),
            false,
            Vec::new(),
        ))
    }
}
impl Default for MccpDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Incremental Telnet parser, safe to retain one value per connection.
pub struct Telnet {
    state: State,
    sub: Vec<u8>,
    local: [bool; 256],
    remote: [bool; 256],
    local_q: [QState; 256],
    remote_q: [QState; 256],
    mccp: Option<MccpDecoder>,
    client_name: String,
    client_version: String,
    features: (bool, bool),
    size: (u16, u16),
}
impl Default for Telnet {
    fn default() -> Self {
        Self {
            state: State::default(),
            sub: Vec::new(),
            local: [false; 256],
            remote: [false; 256],
            local_q: [QState::No; 256],
            remote_q: [QState::No; 256],
            mccp: None,
            features: (true, true),
            size: (80, 24),
            client_name: "mushr".into(),
            client_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}
impl Telnet {
    pub fn new(client_name: impl Into<String>, client_version: impl Into<String>) -> Self {
        Self {
            client_name: client_name.into(),
            client_version: client_version.into(),
            ..Self::default()
        }
    }
    pub fn set_features(&mut self, gmcp: bool, mccp: bool) {
        self.features = (gmcp, mccp)
    }
    pub fn resize(&mut self, width: u16, height: u16) -> Vec<u8> {
        self.size = (width, height);
        self.window_size(width, height)
    }
    pub fn mccp_active(&self) -> bool {
        self.mccp.is_some()
    }
    pub fn remote_enabled(&self, option: u8) -> bool {
        self.remote[option as usize]
    }
    pub fn local_enabled(&self, option: u8) -> bool {
        self.local[option as usize]
    }

    /// Ask the server to enable or disable an option on its side using the RFC 1143 Q method.
    /// Repeating a request while it is already pending emits no duplicate command.
    pub fn request_remote(&mut self, option: u8, enable: bool) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        self.remote_q[index] = match (self.remote_q[index], enable) {
            (QState::No, true) => {
                reply.extend([IAC, DO, option]);
                QState::WantYes { queued: false }
            }
            (QState::Yes, false) => {
                reply.extend([IAC, DONT, option]);
                QState::WantNo { queued: false }
            }
            (QState::WantNo { .. }, true) => QState::WantNo { queued: true },
            (QState::WantYes { .. }, false) => QState::WantYes { queued: true },
            (state, _) => state,
        };
        reply
    }

    /// Ask the server to enable or disable an option on our side using the RFC 1143 Q method.
    pub fn request_local(&mut self, option: u8, enable: bool) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        self.local_q[index] = match (self.local_q[index], enable) {
            (QState::No, true) => {
                reply.extend([IAC, WILL, option]);
                QState::WantYes { queued: false }
            }
            (QState::Yes, false) => {
                reply.extend([IAC, WONT, option]);
                QState::WantNo { queued: false }
            }
            (QState::WantNo { .. }, true) => QState::WantNo { queued: true },
            (QState::WantYes { .. }, false) => QState::WantYes { queued: true },
            (state, _) => state,
        };
        reply
    }

    pub fn feed(&mut self, input: &[u8]) -> Output {
        if self.mccp.is_some() {
            let mut output = Output::default();
            let (decoded, _consumed, ended, trailing_bytes) =
                match self.mccp.as_mut().expect("checked above").feed(input) {
                    Ok(value) => value,
                    Err(error) => {
                        self.mccp = None;
                        output.protocol_error = Some(error);
                        return output;
                    }
                };
            let mut decoded_output = self.feed_uncompressed(&decoded);
            output.data.append(&mut decoded_output.data);
            output.reply.append(&mut decoded_output.reply);
            output.gmcp.append(&mut decoded_output.gmcp);
            output.prompt |= decoded_output.prompt;
            output.protocol_error = decoded_output.protocol_error;
            if ended {
                self.mccp = None;
                if !trailing_bytes.is_empty() {
                    let trailing = self.feed_uncompressed(&trailing_bytes);
                    output.data.extend(trailing.data);
                    output.reply.extend(trailing.reply);
                    output.gmcp.extend(trailing.gmcp);
                    output.prompt |= trailing.prompt;
                    if output.protocol_error.is_none() {
                        output.protocol_error = trailing.protocol_error;
                    }
                }
            }
            return output;
        }
        self.feed_uncompressed(input)
    }

    fn feed_uncompressed(&mut self, input: &[u8]) -> Output {
        let mut output = Output::default();
        let mut position = 0;
        while position < input.len() {
            let byte = input[position];
            match self.state {
                State::Data => {
                    if byte == IAC {
                        self.state = State::Command;
                    } else {
                        output.data.push(byte);
                    }
                }
                State::Command => {
                    self.state = State::Data;
                    match byte {
                        IAC => output.data.push(IAC),
                        WILL | WONT | DO | DONT => self.state = State::Negotiation(byte),
                        SB => self.state = State::SubOption,
                        249 | 239 => output.prompt = true,
                        _ => {}
                    }
                }
                State::Negotiation(command) => {
                    match command {
                        WILL => output
                            .reply
                            .extend(self.receive_remote_will(byte, self.accept_remote(byte))),
                        WONT => output.reply.extend(self.receive_remote_wont(byte)),
                        DO => output
                            .reply
                            .extend(self.receive_local_do(byte, self.accept_local(byte))),
                        DONT => output.reply.extend(self.receive_local_dont(byte)),
                        _ => {}
                    }
                    self.state = State::Data;
                }
                State::SubOption => {
                    self.sub.clear();
                    self.sub.push(byte);
                    self.state = State::Sub;
                }
                State::Sub => {
                    if byte == IAC {
                        self.state = State::SubIac;
                    } else if self.sub.len() < 4096 {
                        self.sub.push(byte);
                    }
                }
                State::SubIac => {
                    if byte == SE {
                        self.finish_subnegotiation(&mut output);
                        self.state = State::Data;
                        // MCCP2 starts immediately after its uncompressed marker. A server may
                        // put the first zlib bytes in the same socket packet as IAC SE.
                        if self.mccp.is_some() && position + 1 < input.len() {
                            let trailing = self.feed(&input[position + 1..]);
                            output.data.extend(trailing.data);
                            output.reply.extend(trailing.reply);
                            output.gmcp.extend(trailing.gmcp);
                            output.prompt |= trailing.prompt;
                            if output.protocol_error.is_none() {
                                output.protocol_error = trailing.protocol_error;
                            }
                            return output;
                        }
                    } else {
                        if byte == IAC && self.sub.len() < 4096 {
                            self.sub.push(IAC);
                        }
                        self.state = State::Sub;
                    }
                }
            }
            position += 1;
        }
        output
    }
    fn accept_remote(&self, option: u8) -> bool {
        matches!(option, ECHO | SGA | EOR | CHARSET)
            || (option == GMCP && self.features.0)
            || (option == MCCP2 && self.features.1)
    }
    fn accept_local(&self, option: u8) -> bool {
        matches!(option, SGA | TTYPE | NAWS | CHARSET) || (option == GMCP && self.features.0)
    }

    fn receive_remote_will(&mut self, option: u8, accept: bool) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        let state = self.remote_q[index];
        match state {
            QState::No => {
                if accept {
                    self.remote_q[index] = QState::Yes;
                    self.remote[index] = true;
                    reply.extend([IAC, DO, option]);
                    if option == GMCP {
                        reply.extend(self.gmcp_hello());
                    }
                } else {
                    reply.extend([IAC, DONT, option]);
                }
            }
            QState::Yes => {}
            QState::WantYes { queued } => {
                if queued {
                    self.remote_q[index] = QState::WantNo { queued: false };
                    self.remote[index] = false;
                    reply.extend([IAC, DONT, option]);
                } else {
                    self.remote_q[index] = QState::Yes;
                    self.remote[index] = true;
                    if option == GMCP {
                        reply.extend(self.gmcp_hello());
                    }
                }
            }
            QState::WantNo { queued } => {
                // We are waiting for WONT after asking the server to disable the option.
                // Reject a late WILL and leave the outstanding request intact.
                self.remote[index] = false;
                self.remote_q[index] = QState::WantNo { queued };
                reply.extend([IAC, DONT, option]);
            }
        }
        reply
    }

    fn receive_remote_wont(&mut self, option: u8) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        match self.remote_q[index] {
            QState::No => {}
            QState::Yes => {
                self.remote_q[index] = QState::No;
                self.remote[index] = false;
                reply.extend([IAC, DONT, option]);
            }
            QState::WantYes { .. } => {
                self.remote_q[index] = QState::No;
                self.remote[index] = false;
            }
            QState::WantNo { queued } => {
                self.remote[index] = false;
                if queued {
                    self.remote_q[index] = QState::WantYes { queued: false };
                    reply.extend([IAC, DO, option]);
                } else {
                    self.remote_q[index] = QState::No;
                }
            }
        }
        reply
    }

    fn receive_local_do(&mut self, option: u8, accept: bool) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        let state = self.local_q[index];
        match state {
            QState::No => {
                if accept {
                    self.local_q[index] = QState::Yes;
                    self.local[index] = true;
                    reply.extend([IAC, WILL, option]);
                    if option == CHARSET {
                        reply.extend([IAC, SB, CHARSET, REQUEST]);
                        reply.extend(b";UTF-8");
                        reply.extend([IAC, SE]);
                    }
                    if option == NAWS {
                        reply.extend(Self::naws(self.size.0, self.size.1));
                    }
                } else {
                    reply.extend([IAC, WONT, option]);
                }
            }
            QState::Yes => {}
            QState::WantYes { queued } => {
                if queued {
                    self.local_q[index] = QState::WantNo { queued: false };
                    self.local[index] = false;
                    reply.extend([IAC, WONT, option]);
                } else {
                    self.local_q[index] = QState::Yes;
                    self.local[index] = true;
                    if option == CHARSET {
                        reply.extend([IAC, SB, CHARSET, REQUEST]);
                        reply.extend(b";UTF-8");
                        reply.extend([IAC, SE]);
                    }
                    if option == NAWS {
                        reply.extend(Self::naws(self.size.0, self.size.1));
                    }
                }
            }
            QState::WantNo { queued } => {
                self.local[index] = false;
                self.local_q[index] = QState::WantNo { queued };
                reply.extend([IAC, WONT, option]);
            }
        }
        reply
    }

    fn receive_local_dont(&mut self, option: u8) -> Vec<u8> {
        let index = option as usize;
        let mut reply = Vec::new();
        match self.local_q[index] {
            QState::No => {}
            QState::Yes => {
                self.local_q[index] = QState::No;
                self.local[index] = false;
                reply.extend([IAC, WONT, option]);
            }
            QState::WantYes { .. } => {
                self.local_q[index] = QState::No;
                self.local[index] = false;
            }
            QState::WantNo { queued } => {
                self.local[index] = false;
                if queued {
                    self.local_q[index] = QState::WantYes { queued: false };
                    reply.extend([IAC, WILL, option]);
                } else {
                    self.local_q[index] = QState::No;
                }
            }
        }
        reply
    }

    fn finish_subnegotiation(&mut self, output: &mut Output) {
        if self.sub.is_empty() {
            return;
        }
        let option = self.sub[0];
        let body = &self.sub[1..];
        match option {
            MCCP2 if body.is_empty() && self.remote_enabled(MCCP2) && self.mccp.is_none() => {
                self.mccp = Some(MccpDecoder::new())
            }
            CHARSET if self.remote_enabled(CHARSET) && body.first() == Some(&REQUEST) => {
                // RFC 2066 permits a translation-table marker and version before the list.
                let offers = &body[1..];
                let list = offers
                    .strip_prefix(b"[TTABLE]")
                    .map_or(offers, |rest| rest.get(1..).unwrap_or_default());
                let utf8 = list.split_first().and_then(|(separator, names)| {
                    names.split(|byte| byte == separator).find(|name| {
                        name.eq_ignore_ascii_case(b"UTF-8") || name.eq_ignore_ascii_case(b"UTF8")
                    })
                });
                output.reply.extend([IAC, SB, CHARSET]);
                if let Some(name) = utf8 {
                    output.reply.push(ACCEPTED);
                    output.reply.extend(name);
                } else {
                    output.reply.push(REJECTED);
                }
                output.reply.extend([IAC, SE]);
            }
            TTYPE if body == [TTYPE_SEND] && self.local[TTYPE as usize] => {
                let mut reply = vec![IAC, SB, TTYPE, TTYPE_IS];
                append_escaped(&mut reply, self.client_name.as_bytes());
                reply.extend([IAC, SE]);
                output.reply.extend(reply);
            }
            GMCP if self.remote_enabled(GMCP) || self.local_enabled(GMCP) => {
                if let Ok(text) = std::str::from_utf8(body) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        let (package, payload) = trimmed
                            .split_once(' ')
                            .map_or((trimmed, None), |(p, rest)| {
                                (p, Some(rest.trim().to_owned()))
                            });
                        output.gmcp.push(GmcpMessage {
                            package: package.to_owned(),
                            payload,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    fn gmcp_hello(&self) -> Vec<u8> {
        let hello = format!(
            "Core.Hello {}",
            serde_json::json!({"client": self.client_name, "version": self.client_version})
        );
        let supports = b"Core.Supports.Set [\"Core 1\",\"Char 1\",\"Room 1\"]";
        let mut result = Vec::new();
        for message in [hello.as_bytes(), supports.as_slice()] {
            result.extend([IAC, SB, GMCP]);
            append_escaped(&mut result, message);
            result.extend([IAC, SE]);
        }
        result
    }
    pub fn naws(width: u16, height: u16) -> Vec<u8> {
        let mut value = vec![IAC, SB, NAWS];
        for byte in width.to_be_bytes().into_iter().chain(height.to_be_bytes()) {
            value.push(byte);
            if byte == IAC {
                value.push(IAC);
            }
        }
        value.extend([IAC, SE]);
        value
    }
    pub fn window_size(&self, width: u16, height: u16) -> Vec<u8> {
        if self.local[NAWS as usize] {
            Self::naws(width, height)
        } else {
            Vec::new()
        }
    }
    pub fn encode_command(command: &str) -> Vec<u8> {
        let mut value = Vec::with_capacity(command.len() + 2);
        append_escaped(&mut value, command.as_bytes());
        value.extend(b"\r\n");
        value
    }
}
fn append_escaped(target: &mut Vec<u8>, bytes: &[u8]) {
    for &byte in bytes {
        target.push(byte);
        if byte == IAC {
            target.push(IAC);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn charset_selects_utf8_and_preserves_command_bytes() {
        let mut telnet = Telnet::default();
        assert_eq!(telnet.feed(&[IAC, WILL, CHARSET]).reply, [IAC, DO, CHARSET]);
        assert!(telnet.feed(b"\xff\xfa*\x01;ISO-8859-1;ut").reply.is_empty());
        assert_eq!(
            telnet.feed(b"f-8\xff\xf0").reply,
            b"\xff\xfa*\x02utf-8\xff\xf0"
        );
        assert_eq!(
            Telnet::encode_command("say éè"),
            b"say \xc3\xa9\xc3\xa8\r\n"
        );
        assert_eq!(
            telnet.feed(b"\xff\xfa*\x01 ASCII\xff\xf0").reply,
            b"\xff\xfa*\x03\xff\xf0"
        );
    }

    #[test]
    fn charset_requests_utf8_once_when_invited() {
        let mut telnet = Telnet::default();
        assert_eq!(
            telnet.feed(&[IAC, DO, CHARSET]).reply,
            b"\xff\xfb*\xff\xfa*\x01;UTF-8\xff\xf0"
        );
        assert!(telnet.feed(&[IAC, DO, CHARSET]).reply.is_empty());
    }

    #[test]
    fn fragmented_negotiation_is_idempotent() {
        let mut telnet = Telnet::default();
        assert!(telnet.feed(&[IAC]).data.is_empty());
        assert!(telnet.feed(&[WILL]).reply.is_empty());
        assert_eq!(telnet.feed(&[SGA, b'x']).reply, vec![IAC, DO, SGA]);
        assert!(telnet.feed(&[WILL, SGA]).reply.is_empty());
        assert_eq!(telnet.feed(&[IAC, IAC]).data, vec![IAC]);
    }
    #[test]
    fn ttype_and_gmcp_are_answered() {
        let mut telnet = Telnet::new("test-client", "1");
        let negotiation = telnet.feed(&[IAC, DO, TTYPE, IAC, WILL, GMCP]);
        assert!(
            negotiation
                .reply
                .windows(3)
                .any(|x| x == [IAC, WILL, TTYPE])
        );
        let gmcp = telnet.feed(&[
            IAC, SB, GMCP, b'R', b'o', b'o', b'm', b'.', b'I', b'n', b'f', b'o', b' ', b'{', b'}',
            IAC, SE,
        ]);
        assert_eq!(
            gmcp.gmcp,
            vec![GmcpMessage {
                package: "Room.Info".into(),
                payload: Some("{}".into())
            }]
        );
    }
    #[test]
    fn mccp_start_marker_switches_to_compressed_stream() {
        let mut telnet = Telnet::default();
        let mut packet = vec![IAC, WILL, MCCP2, IAC, SB, MCCP2, IAC, SE];
        packet.extend([120, 156, 203, 72, 205, 201, 201, 7, 0, 6, 44, 2, 21]);
        packet.extend(b" raw");
        let started = telnet.feed(&packet);
        assert!(started.reply.windows(3).any(|x| x == [IAC, DO, MCCP2]));
        assert_eq!(started.data, b"hello raw");
        assert!(!telnet.mccp_active());
    }
    #[test]
    fn fragmented_mccp_keeps_decoder_state() {
        let mut telnet = Telnet::default();
        let marker = [IAC, WILL, MCCP2, IAC, SB, MCCP2, IAC, SE];
        telnet.feed(&marker);
        let compressed = [120, 156, 203, 72, 205, 201, 201, 7, 0, 6, 44, 2, 21];
        let mut result = Output::default();
        for fragment in compressed.chunks(2) {
            let part = telnet.feed(fragment);
            result.data.extend(part.data);
            result.reply.extend(part.reply);
        }
        assert_eq!(result.data, b"hello");
        assert!(!telnet.mccp_active());
    }

    #[test]
    fn q_method_handles_duplicates_and_toggles_without_loops() {
        let mut telnet = Telnet::default();
        assert_eq!(telnet.request_remote(SGA, true), vec![IAC, DO, SGA]);
        assert!(telnet.request_remote(SGA, true).is_empty());
        assert!(telnet.feed(&[IAC, WILL, SGA]).reply.is_empty());
        assert!(telnet.feed(&[IAC, WILL, SGA]).reply.is_empty());
        assert!(telnet.remote_enabled(SGA));
        assert_eq!(telnet.request_remote(SGA, false), vec![IAC, DONT, SGA]);
        assert!(telnet.request_remote(SGA, false).is_empty());
        assert!(telnet.feed(&[IAC, WONT, SGA]).reply.is_empty());
        assert!(telnet.feed(&[IAC, WONT, SGA]).reply.is_empty());
        assert!(!telnet.remote_enabled(SGA));
    }

    #[test]
    fn q_method_queues_an_opposite_request_during_handshake() {
        let mut telnet = Telnet::default();
        assert_eq!(telnet.request_local(TTYPE, true), vec![IAC, WILL, TTYPE]);
        assert!(telnet.request_local(TTYPE, false).is_empty());
        // The peer accepts the first request. Q method immediately sends the queued disable.
        assert_eq!(telnet.feed(&[IAC, DO, TTYPE]).reply, vec![IAC, WONT, TTYPE]);
        assert!(telnet.feed(&[IAC, DONT, TTYPE]).reply.is_empty());
        assert!(!telnet.local_enabled(TTYPE));
    }
    #[test]
    fn naws_escapes_iac_and_commands_end_lines() {
        assert_eq!(
            Telnet::naws(255, 24),
            vec![IAC, SB, NAWS, 0, 255, 255, 0, 24, IAC, SE]
        );
        assert_eq!(
            Telnet::encode_command("say hello"),
            b"say hello\r\n".to_vec()
        );
        let mut escaped = Vec::new();
        append_escaped(&mut escaped, &[IAC]);
        assert_eq!(escaped, vec![IAC, IAC]);
    }
}
