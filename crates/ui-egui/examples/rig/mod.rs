// Runs one agent session through an app's real agent link and records it: the same file for every app.
use super::automation;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const DT: f32 = 1.0 / 30.0;

pub struct Session {
    replies: Receiver<(usize, String, Result<Value, String>)>,
    pub left: usize,
}

/// Connects as an agent's client does: the connection file, the token file, the handshake.
fn client(dir: &Path) -> automation::client::ControlClient {
    let start = Instant::now();
    let found = loop {
        if let Ok(Some(found)) = automation::agents::read_connection(dir) {
            break found;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "the window never published its agent connection");
        std::thread::sleep(Duration::from_millis(20));
    };
    let token = std::fs::read_to_string(dir.join(automation::agents::TOKEN_FILE)).expect("token file");
    super::connect(([127, 0, 0, 1], found.port).into(), token.trim())
}

/// `calls` one after the other, or each on its own connection at once.
pub fn start(dir: &Path, method: &'static str, key: &'static str, calls: Vec<(&'static str, Value)>, at_once: bool) -> Session {
    let (tx, replies) = channel();
    let left = calls.len();
    let dir = dir.to_path_buf();
    // A command named `batch` sends its params as one `command.batch`.
    let call = move |client: &mut automation::client::ControlClient, command: &str, params: Value| {
        if command == "batch" { client.call("command.batch", params) } else { client.call(method, json!({key: command, "params": params})) }
    };
    if at_once {
        for (i, (command, params)) in calls.into_iter().enumerate() {
            let (tx, dir) = (tx.clone(), dir.clone());
            std::thread::spawn(move || {
                let reply = call(&mut client(&dir), command, params);
                let _ = tx.send((i, command.to_owned(), reply));
            });
        }
    } else {
        std::thread::spawn(move || {
            let mut client = client(&dir);
            for (i, (command, params)) in calls.into_iter().enumerate() {
                let reply = call(&mut client, command, params);
                if tx.send((i, command.to_owned(), reply)).is_err() {
                    return;
                }
            }
        });
    }
    Session { replies, left }
}

impl Session {
    /// Steps the window until every reply came; calls `each` after every step with the replies of that step.
    pub fn run(&mut self, mut step: impl FnMut(), mut each: impl FnMut(Option<(String, Result<Value, String>)>)) {
        let start = Instant::now();
        while self.left > 0 {
            assert!(start.elapsed() < Duration::from_secs(600), "{} replies never came", self.left);
            step();
            match self.replies.try_recv() {
                Ok((_, command, reply)) => {
                    self.left -= 1;
                    each(Some((command, reply)));
                }
                Err(TryRecvError::Empty) => each(None),
                Err(TryRecvError::Disconnected) => panic!("the client stopped with {} replies left", self.left),
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
