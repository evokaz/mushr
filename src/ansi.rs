//! A bounded streaming parser that only permits SGR styling from the server.
use std::sync::Arc;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub style: Arc<str>,
}
#[derive(Default)]
pub struct Parser {
    state: State,
    escape: Vec<u8>,
    utf8: Vec<u8>,
    style: String,
    shared_style: Arc<str>,
    line: Vec<Cell>,
    cursor: usize,
}
#[derive(Default)]
enum State {
    #[default]
    Text,
    Escape,
    Csi,
    Osc,
    OscEscape,
}
impl Parser {
    pub fn feed(&mut self, data: &[u8]) -> Vec<Vec<Cell>> {
        let mut lines = Vec::new();
        for &b in data {
            match self.state {
                State::Text => match b {
                    27 => {
                        self.flush_utf8(true);
                        self.state = State::Escape;
                    }
                    b'\n' => {
                        self.flush_utf8(true);
                        lines.push(std::mem::take(&mut self.line));
                        self.cursor = 0;
                    }
                    b'\r' => {
                        self.flush_utf8(true);
                        self.cursor = 0;
                    }
                    8 => {
                        self.flush_utf8(true);
                        self.cursor = self.cursor.saturating_sub(1);
                    }
                    9 => {
                        self.flush_utf8(true);
                        for _ in 0..(8 - self.cursor % 8) {
                            self.put(' ')
                        }
                    }
                    0..=31 | 127 => {}
                    32..=126 if self.utf8.is_empty() => self.put(b as char),
                    _ => {
                        self.utf8.push(b);
                        self.flush_utf8(false);
                    }
                },
                State::Escape => {
                    self.state = match b {
                        b'[' => {
                            self.escape.clear();
                            State::Csi
                        }
                        b']' | b'P' | b'_' | b'^' | b'X' => State::Osc,
                        _ => State::Text,
                    };
                }
                State::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        if b == b'm' && self.escape.iter().all(|c| c.is_ascii_digit() || *c == b';')
                        {
                            let s = String::from_utf8_lossy(&self.escape);
                            if s.is_empty() || s == "0" {
                                self.style.clear();
                            } else {
                                if self.style.len() > 256 {
                                    self.style.clear();
                                }
                                self.style.push_str("\x1b[");
                                self.style.push_str(&s);
                                self.style.push('m');
                            }
                            self.shared_style = Arc::from(self.style.as_str());
                        }
                        self.state = State::Text;
                    } else if self.escape.len() < 128 {
                        self.escape.push(b);
                    } else {
                        self.state = State::Text;
                    }
                }
                State::Osc => {
                    if b == 7 {
                        self.state = State::Text;
                    } else if b == 27 {
                        self.state = State::OscEscape;
                    }
                }
                State::OscEscape => self.state = if b == b'\\' { State::Text } else { State::Osc },
            }
        }
        lines
    }
    fn flush_utf8(&mut self, finish: bool) {
        loop {
            match std::str::from_utf8(&self.utf8) {
                Ok(s) => {
                    let chars: Vec<_> = s.chars().collect();
                    self.utf8.clear();
                    for c in chars {
                        self.put(c);
                    }
                    break;
                }
                Err(e) if e.valid_up_to() > 0 => {
                    let count = e.valid_up_to();
                    let s = String::from_utf8_lossy(&self.utf8[..count]).into_owned();
                    self.utf8.drain(..count);
                    for c in s.chars() {
                        self.put(c);
                    }
                }
                Err(e) => {
                    if let Some(n) = e.error_len() {
                        self.utf8.drain(..n);
                        self.put('�');
                    } else if finish {
                        self.utf8.clear();
                        self.put('�');
                    } else {
                        break;
                    }
                }
            }
        }
    }
    fn put(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let cell = Cell {
            ch,
            style: self.shared_style.clone(),
        };
        if self.cursor < self.line.len() {
            self.line[self.cursor] = cell;
        } else if self.line.len() < 4096 {
            self.line.push(cell);
        }
        self.cursor = self.cursor.saturating_add(1).min(4096);
    }
    pub fn partial(&self) -> &[Cell] {
        &self.line
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_unicode_and_escape_sequences() {
        let mut p = Parser::default();
        p.feed(b"\x1b[31");
        p.feed(&[b'm', 0xc3]);
        let lines = p.feed(&[0xa9, b'\n']);
        assert_eq!(lines[0][0].ch, 'é');
        assert_eq!(lines[0][0].style.as_ref(), "\x1b[31m");
    }
    #[test]
    fn osc_is_never_passed_to_terminal() {
        let mut p = Parser::default();
        let l = p.feed(b"a\x1b]52;c;secret\x07b\n");
        assert_eq!(l[0].iter().map(|c| c.ch).collect::<String>(), "ab");
    }
}
