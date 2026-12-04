use std::io::Write;
use std::process::{Command, Stdio};

pub fn copy_png(png: &[u8]) -> Result<(), String> {
    let tools: [(&str, &[&str]); 2] = [
        ("wl-copy", &["--type", "image/png"]),
        ("xclip", &["-selection", "clipboard", "-t", "image/png"]),
    ];
    let mut last = String::from("install wl-clipboard (Wayland) or xclip (X11)");
    for (program, args) in tools {
        let mut child = match Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                last = format!("{program}: {e}");
                continue;
            }
        };
        if let Some(mut stdin) = child.stdin.take() {
            if let Err(e) = stdin.write_all(png) {
                last = format!("{program}: {e}");
                continue;
            }
        }
        match child.wait() {
            Ok(status) if status.success() => return Ok(()),
            Ok(_) => last = format!("{program} failed"),
            Err(e) => last = format!("{program}: {e}"),
        }
    }
    Err(last)
}