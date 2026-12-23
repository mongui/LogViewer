//! Single instance: the first window listens on a local port and writes the
//! port and a token to `instance.lock` (config folder). When another one is
//! launched with logs (e.g. double-clicking a .log file), it hands them over
//! to the first one and exits.
//!
//! Protocol: one connection per launch carrying `token\npath1\npath2\n…`.
//! With no paths it only brings the window to the front.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::Sender;

use crate::config::paths;

/// Message received from another instance.
pub enum Request {
    /// Bring the window to the front.
    Focus,
    Open(PathBuf),
}

fn lock_file() -> Option<PathBuf> {
    paths::config_file("instance.lock")
}

/// Tries to hand `files` (absolute paths) over to an already running
/// instance. `true` if there is one and it received them: this process must
/// then exit.
pub fn forward(files: &[PathBuf]) -> bool {
    let Some(content) = lock_file().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return false;
    };
    let Some((port, token)) = content.trim().split_once(' ') else {
        return false;
    };
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    // A lock left by a run that crashed doesn't connect: carry on.
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let mut msg = format!("{token}\n");
    for f in files {
        msg.push_str(&f.to_string_lossy());
        msg.push('\n');
    }
    stream.write_all(msg.as_bytes()).is_ok() && stream.flush().is_ok()
}

/// Server of the main instance. Dropping it stops listening and deletes the
/// lock (if it still owns it).
pub struct Server {
    stop: Arc<AtomicBool>,
    token: String,
}

impl Server {
    /// Starts listening; each request arrives through `tx` and wakes the UI.
    pub fn start(tx: Sender<Request>, ctx: egui::Context) -> Option<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        listener.set_nonblocking(true).ok()?;
        let port = listener.local_addr().ok()?.port();
        let token = new_token();
        std::fs::write(lock_file()?, format!("{port} {token}")).ok()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, token2) = (stop.clone(), token.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        handle(stream, &token2, &tx);
                        ctx.request_repaint();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(150));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(150)),
                }
            }
        });
        Some(Server { stop, token })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(p) = lock_file()
            && std::fs::read_to_string(&p).is_ok_and(|c| c.trim().ends_with(&self.token))
        {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn handle(stream: TcpStream, token: &str, tx: &Sender<Request>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut lines = BufReader::new(stream).lines();
    // Nothing is opened without the right token.
    if lines.next().and_then(Result::ok).as_deref() != Some(token) {
        return;
    }
    let _ = tx.send(Request::Focus);
    for line in lines.map_while(Result::ok) {
        if !line.is_empty() {
            let _ = tx.send(Request::Open(PathBuf::from(line)));
        }
    }
}

fn new_token() -> String {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    h.write_u32(std::process::id());
    let a = h.finish();
    let b = RandomState::new().build_hasher().finish();
    format!("{a:016x}{b:016x}")
}
