//! Redirects the process's stdout and stderr (Windows) to pipes read by
//! threads that:
//! 1. forward the bytes unchanged to the original output, if there was one
//!    (console, file or pipe), so the app behaves as it does without the
//!    library (including `print!` without a newline, such as prompts);
//! 2. copy every complete line to the log (`[stdout]` / `[stderr]`).
//!
//! This way any `println!`/`eprintln!` from the app or its dependencies is
//! logged, even in apps without a console (`windows_subsystem = "windows"`).

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle, WriteConsoleW,
};
use windows_sys::Win32::System::Pipes::CreatePipe;

/// Original stderr, if there was one: the optional log echo goes there.
static ORIGINAL_STDERR: OnceLock<usize> = OnceLock::new();

fn valid(h: HANDLE) -> bool {
    !h.is_null() && h != INVALID_HANDLE_VALUE
}

fn is_console(h: HANDLE) -> bool {
    let mut mode = 0u32;
    unsafe { GetConsoleMode(h, &mut mode) != 0 }
}

/// Writes text to a handle: UTF-16 for a console (as the standard library
/// does), raw bytes for a file or a pipe.
fn write_text(h: HANDLE, console: bool, text: &str) {
    if console {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut n = 0u32;
        unsafe { WriteConsoleW(h, utf16.as_ptr().cast(), utf16.len() as u32, &mut n, std::ptr::null()) };
    } else {
        write_bytes(h, text.as_bytes());
    }
}

fn write_bytes(h: HANDLE, mut data: &[u8]) {
    while !data.is_empty() {
        let mut n = 0u32;
        let ok = unsafe { WriteFile(h, data.as_ptr(), data.len() as u32, &mut n, std::ptr::null_mut()) };
        if ok == 0 || n == 0 {
            return;
        }
        data = &data[n as usize..];
    }
}

pub fn redirect() {
    for (id, name) in [(STD_OUTPUT_HANDLE, "stdout"), (STD_ERROR_HANDLE, "stderr")] {
        redirect_one(id, name);
    }
}

fn redirect_one(id: STD_HANDLE, name: &'static str) {
    unsafe {
        let original = GetStdHandle(id);
        let mut read: HANDLE = std::ptr::null_mut();
        let mut write: HANDLE = std::ptr::null_mut();
        if CreatePipe(&mut read, &mut write, std::ptr::null(), 0) == 0 {
            log::warn!(target: "rust_testing", "Could not create the pipe for {name}");
            return;
        }
        if SetStdHandle(id, write) == 0 {
            log::warn!(target: "rust_testing", "Could not redirect {name}");
            return;
        }
        if id == STD_ERROR_HANDLE && valid(original) {
            let _ = ORIGINAL_STDERR.set(original as usize);
        }
        let (read, original) = (read as usize, original as usize);
        let _ = std::thread::Builder::new()
            .name(format!("rust-testing-{name}"))
            .spawn(move || pump(read as HANDLE, original as HANDLE, name));
    }
}

fn pump(h: HANDLE, original: HANDLE, name: &'static str) {
    let echo = valid(original).then_some((original, is_console(original)));
    let mut buf = [0u8; 4096];
    let mut lines: Vec<u8> = Vec::new();
    // Bytes waiting to complete a UTF-8 character (console echo only).
    let mut utf8: Vec<u8> = Vec::new();
    loop {
        let mut n = 0u32;
        let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) };
        if ok == 0 || n == 0 {
            break;
        }
        let data = &buf[..n as usize];

        // 1. Immediate echo to the original output.
        match echo {
            Some((o, true)) => {
                utf8.extend_from_slice(data);
                let upto = match std::str::from_utf8(&utf8) {
                    Ok(_) => utf8.len(),
                    // Incomplete sequence at the end: wait for the rest.
                    Err(e) if e.error_len().is_none() => e.valid_up_to(),
                    Err(_) => utf8.len(),
                };
                write_text(o, true, &String::from_utf8_lossy(&utf8[..upto]));
                utf8.drain(..upto);
            }
            Some((o, false)) => write_bytes(o, data),
            None => {}
        }

        // 2. Complete lines to the log.
        lines.extend_from_slice(data);
        while let Some(p) = lines.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = lines.drain(..=p).collect();
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\r', '\n']);
            if name == "stderr" {
                log::warn!(target: "stderr", "{text}");
            } else {
                log::info!(target: "stdout", "{text}");
            }
        }
    }
}

/// Writes a log line to the original console (stderr), if there was one.
pub fn write_original_console(line: &str) {
    if let Some(&h) = ORIGINAL_STDERR.get() {
        let h = h as HANDLE;
        write_text(h, is_console(h), &format!("{line}\n"));
    }
}
