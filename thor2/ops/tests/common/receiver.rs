//! A real `sync recv` receiver on a free loopback port, for the tests that ship to one.

use crate::sandbox::Sandbox;
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

/// The shared secret every fixture receiver and every shipper in these tests uses.
pub const TOKEN: &str = "test-shared-secret";

/// A `sync recv` child process, killed on drop so a failing assertion never leaves a
/// listener running past its test.
pub struct Receiver(Child);

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Receivers start in a line. A port picked by binding port 0 and dropping the listener is
/// free again at once, so two tests picking at the same moment were handed the same port:
/// the second receiver failed to bind and exited, and its test talked to the first test's
/// receiver. Holding this lock from the pick until the receiver listens keeps the port
/// taken before the next pick.
static RECEIVER_START: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Receiver {
    /// Start `sync recv` on a free port, backed by the store at `db`, with `extra` arguments
    /// after `--bind`, and return it with that port once it accepts connections. `sync recv
    /// --bind` cannot report which port it bound, so the port is picked here.
    pub fn start(sandbox: &Sandbox, db: &Path, extra: &[&OsStr]) -> (Receiver, u16) {
        let _one_at_a_time = RECEIVER_START.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut child = sandbox
            .command(env!("CARGO_BIN_EXE_sync"))
            .args(["recv", "--db"])
            .arg(db)
            .args(["--bind", &format!("127.0.0.1:{port}")])
            .args(extra)
            .env("THOR_SYNC_TOKEN", TOKEN)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to start the fixture `sync recv` process");

        let addr: std::net::SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        // Generous: a loaded machine was measured taking more than 10 seconds to start it.
        let deadline = Instant::now() + Duration::from_secs(60);
        // A connection to itself is no listener: on Linux a connect to the still free port can
        // pick that very port as its source (TCP simultaneous open), and then the drain ran
        // before the receiver had bound and was refused.
        let listening = || {
            std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(200))
                .is_ok_and(|s| !serve::replica_reach::is_self_connect(&s))
        };
        while !listening() {
            assert!(Instant::now() < deadline, "the fixture receiver never started listening on {addr}");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(child.try_wait().unwrap().is_none(), "the receiver exited at once: port {port} was not its own");
        (Receiver(child), port)
    }
}
