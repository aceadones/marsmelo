//! Put text on the clipboard, with the tool each system ships.

use std::io::{self, Write};
use std::process::{Command, Stdio};

pub fn copy(text: &str) -> io::Result<()> {
    let (tool, bytes) = if cfg!(windows) {
        // clip.exe reads UTF-16 when it starts with a byte order mark.
        let wide = std::iter::once(0xFEFFu16).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        ("clip.exe", wide)
    } else {
        ("/usr/bin/pbcopy", text.as_bytes().to_vec())
    };
    let mut c = Command::new(tool);
    // pbcopy goes by the locale; without one it would garble anything that is not plain ASCII.
    c.env("LC_CTYPE", "UTF-8").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    let mut child = c.spawn()?;
    child.stdin.take().ok_or_else(|| io::Error::other("no input"))?.write_all(&bytes)?;
    if child.wait()?.success() { Ok(()) } else { Err(io::Error::other("the clipboard did not take it")) }
}
