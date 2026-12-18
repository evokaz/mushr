//! Copy text to the system clipboard, with an OSC 52 terminal fallback.

use std::io::{self, Write};
use std::process::{Command, Stdio};

fn copy_with(program: &str, args: &[&str], text: &str) -> io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(text.as_bytes());
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("clipboard command failed"))
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = *chunk.get(1).unwrap_or(&0);
        let c = *chunk.get(2).unwrap_or(&0);
        result.push(ALPHABET[(a >> 2) as usize] as char);
        result.push(ALPHABET[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        result.push(if chunk.len() > 1 {
            ALPHABET[(((b & 15) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        result.push(if chunk.len() > 2 {
            ALPHABET[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    result
}

pub enum CopyResult {
    Copied,
    SentToTerminal,
}

/// Copy UTF-8 text using a local clipboard utility when available.
/// OSC 52 requires the terminal to allow clipboard writes.
pub fn copy(text: &str) -> io::Result<CopyResult> {
    #[cfg(target_os = "macos")]
    if copy_with("pbcopy", &[], text).is_ok() {
        return Ok(CopyResult::Copied);
    }
    #[cfg(target_os = "windows")]
    if copy_with("clip.exe", &[], text).is_ok() {
        return Ok(CopyResult::Copied);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    for (program, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
    ] {
        if copy_with(program, args, text).is_ok() {
            return Ok(CopyResult::Copied);
        }
    }
    let mut stdout = io::stdout().lock();
    write!(stdout, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
    stdout.flush()?;
    Ok(CopyResult::SentToTerminal)
}

#[test]
fn osc52_encodes_utf8_and_padding() {
    assert_eq!(base64(b"a"), "YQ==");
    assert_eq!(base64(b"ab"), "YWI=");
    assert_eq!(base64("界".as_bytes()), "55WM");
}
