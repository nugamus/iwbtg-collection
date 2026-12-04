//! One client per user (#647): a second launch hands its `.iwbz` to the running client.
//!
//! The first instance listens on a loopback port it writes to `instance.port` in the per-user
//! data folder. A later launch with a package connects, sends the path and exits; the running
//! client opens it through `import::open_handed_over`, the same path a dropped file takes, so a
//! bad file gets the same notice. No data folder, or a stale port file, just means this launch
//! becomes the primary: single instance is a convenience, never a start-up failure.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::storage::Store;

/// The file in the data folder that names the running instance's port.
const PORT_FILE: &str = "instance.port";

/// The longest path a hand-off accepts, in bytes. A local socket is a trust boundary: refuse
/// anything absurd before allocating for it.
const MAX_PATH_BYTES: usize = 64 * 1024;

/// Paths a later launch handed over, drained by `import::open_handed_over`.
static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// A later launch: send `package` to the running client and return true (the caller exits), or
/// return false when none is listening and this launch becomes the primary.
pub fn hand_off(package: &Path) -> bool {
    port().is_some_and(|port| send_to(port, package))
}

/// The paths a later launch handed over since the last call.
pub fn take_pending() -> Vec<PathBuf> {
    PENDING
        .lock()
        .map(|mut pending| std::mem::take(&mut *pending))
        .unwrap_or_default()
}

/// Starts listening for a later launch, before the window opens; the thread lives for the
/// process. A missing data folder or a failed bind leaves the client without a hand-off.
pub fn serve() {
    let Some(store) = Store::data() else {
        return;
    };
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    let Ok(port) = listener.local_addr().map(|address| address.port()) else {
        return;
    };
    if store.write_text(PORT_FILE, &port.to_string()).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            receive(stream);
        }
    });
}

/// The port the running client wrote, when there is one.
fn port() -> Option<u16> {
    let store = Store::data()?;
    store.read_text(PORT_FILE).ok().flatten()?.trim().parse().ok()
}

/// Sends `package` to `port`, with a short connect timeout so a stale port file does not stall
/// start-up.
fn send_to(port: u16, package: &Path) -> bool {
    let Ok(path) = std::path::absolute(package) else {
        return false;
    };
    // A non-UTF-8 name cannot cross the wire; such a file opens normally in a new instance.
    let Some(text) = path.to_str() else {
        return false;
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let bytes = text.as_bytes();
    let Ok(len) = u32::try_from(bytes.len()) else {
        return false;
    };
    stream.write_all(&len.to_le_bytes()).is_ok() && stream.write_all(bytes).is_ok()
}

/// Reads one length-prefixed path off a later launch and queues it.
fn receive(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut len = [0; 4];
    if stream.read_exact(&mut len).is_err() {
        return;
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_PATH_BYTES {
        return;
    }
    let mut bytes = vec![0; len];
    if stream.read_exact(&mut bytes).is_err() {
        return;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return;
    };
    if let Ok(mut pending) = PENDING.lock() {
        pending.push(PathBuf::from(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test, so the stale port cannot be grabbed by the listener of a test running beside it.
    #[test]
    fn a_later_launch_reaches_the_running_instance_but_a_stale_port_does_not() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        let port = listener.local_addr().expect("a bound address").port();
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                receive(stream);
            }
        });
        let package = std::path::absolute("game.iwbz").expect("an absolute path");
        assert!(send_to(port, &package));

        let mut handed = Vec::new();
        for _ in 0..100 {
            handed = take_pending();
            if !handed.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(handed, vec![package]);

        let stale_listener = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        let stale_port = stale_listener.local_addr().expect("a bound address").port();
        drop(stale_listener);
        assert!(!send_to(stale_port, Path::new("game.iwbz")));
    }
}
