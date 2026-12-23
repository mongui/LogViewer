//! "Make LogViewer the default app for .log files".
//!
//! Linux: `xdg-mime` makes `logviewer.desktop` (installed by
//! `packaging/linux/install.sh`) the default for `text/x-log`.
//!
//! Windows: since Windows 8 an app cannot make itself the default (the user's choice
//! is signed in the registry). What it can do: register LogViewer as a
//! program able to open .log files (under HKCU, no admin rights needed) and
//! open the Windows "How do you want to open this file?" dialog, where the
//! user ticks "Always use this app".

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::Command;

/// No console window for `reg.exe`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
const PROG_ID: &str = "LogViewer.log";

/// Registers LogViewer for .log files and opens the Windows app picker.
#[cfg(windows)]
pub fn make_default_for_log() -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.display().to_string();
    let classes = r"HKCU\Software\Classes";
    let prog = format!(r"{classes}\{PROG_ID}");
    reg(&[&prog, "/ve", "/d", "Log file"])?;
    reg(&[
        &format!(r"{prog}\DefaultIcon"),
        "/ve",
        "/d",
        &format!("{exe},0"),
    ])?;
    reg(&[
        &format!(r"{prog}\shell\open\command"),
        "/ve",
        "/d",
        &format!("\"{exe}\" \"%1\""),
    ])?;
    // Shows up in "Open with" for .log files.
    reg(&[
        &format!(r"{classes}\.log\OpenWithProgids"),
        "/v",
        PROG_ID,
        "/t",
        "REG_NONE",
    ])?;

    // The dialog needs a real .log file.
    let dir = std::env::temp_dir().join("LogViewer");
    std::fs::create_dir_all(&dir)?;
    let sample = dir.join("LogViewer.log");
    if !sample.exists() {
        std::fs::write(&sample, b"")?;
    }
    Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(&sample)
        .spawn()?;
    Ok(())
}

#[cfg(windows)]
fn reg(args: &[&str]) -> std::io::Result<()> {
    let out = Command::new("reg.exe")
        .arg("add")
        .args(args)
        .arg("/f")
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ))
    }
}

/// Makes `logviewer.desktop` the default app for .log files.
#[cfg(not(windows))]
pub fn make_default_for_log() -> std::io::Result<()> {
    let out = std::process::Command::new("xdg-mime")
        .args(["default", "logviewer.desktop", "text/x-log"])
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ))
    }
}
