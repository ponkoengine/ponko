//! One tool call and what its client can still say of it, and the loop that
//! reads the client's messages while calls run.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Server;

/// The least time between two progress messages of a call.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// Sends one message to the client.
type Send = Arc<dyn Fn(&Value) + std::marker::Send + Sync>;

/// A tool call that runs. The default one can't be cancelled and tells
/// nobody how far it is.
#[derive(Default)]
pub(crate) struct Call {
    cancelled: AtomicBool,
    progress: Option<(Value, Send)>,
    /// When progress was last sent, and how much.
    sent: Mutex<Option<(Instant, f64)>>,
}

impl Call {
    fn new(params: &Value, send: &Send) -> Self {
        let token = params["_meta"]["progressToken"].clone();
        Self {
            progress: (token.is_string() || token.is_number()).then(|| (token, send.clone())),
            ..Self::default()
        }
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Tells a client that asked for it how far the call is, now and then.
    pub(crate) fn progress(&self, done: f64, total: Option<f64>, message: impl FnOnce() -> String) {
        let Some((token, send)) = &self.progress else { return };
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        // The protocol wants it to grow with every message.
        if sent.is_some_and(|(at, before)| at.elapsed() < PROGRESS_EVERY || done <= before) {
            return;
        }
        *sent = Some((Instant::now(), done));
        let mut params = json!({ "progressToken": token, "progress": done, "message": message() });
        if let Some(total) = total {
            params["total"] = json!(total);
        }
        send(&json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": params }));
    }
}

/// Tools that wait for a build or for ticks: each runs on a thread of its
/// own, and others are answered meanwhile.
fn takes_long(tool: &str) -> bool {
    matches!(
        tool,
        "launch" | "launch_status" | "run_ticks" | "watch" | "run_input_scenario"
    )
}

/// The calls that a client may still cancel, by request id.
type Running = Arc<Mutex<HashMap<String, Arc<Call>>>>;

/// Answers the messages of `input`, one a line, on `output` until it ends.
///
/// Tool calls run beside the loop, so that it always reads: quick ones one
/// after the other, in the order they came, and each long one by itself from
/// its turn on.
pub(crate) fn serve(
    server: Server,
    input: impl BufRead,
    output: impl Write + std::marker::Send + 'static,
) -> std::io::Result<()> {
    let server = Arc::new(server);
    // The first error of the output, which ends the loop.
    let output = Arc::new(Mutex::new((output, None::<std::io::Error>)));
    let out = output.clone();
    let send: Send = Arc::new(move |msg: &Value| {
        let mut out = out.lock().unwrap_or_else(PoisonError::into_inner);
        if out.1.is_none() {
            let sent = writeln!(out.0, "{msg}").and_then(|()| out.0.flush());
            out.1 = sent.err();
        }
    });
    let running = Running::default();
    let (calls, turns) = mpsc::channel::<(Value, Arc<Call>)>();
    let worker = {
        let (server, send, running) = (server.clone(), send.clone(), running.clone());
        std::thread::spawn(move || {
            let mut long = Vec::new();
            for (msg, call) in turns {
                let answer = {
                    let (server, send, running) = (server.clone(), send.clone(), running.clone());
                    let long = takes_long(msg["params"]["name"].as_str().unwrap_or(""));
                    let run = move || {
                        // A cancelled request gets no answer.
                        let reply = (!call.is_cancelled()).then(|| server.answer(&msg, &call)).flatten();
                        let key = msg["id"].to_string();
                        running.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
                        if let Some(reply) = reply.filter(|_| !call.is_cancelled()) {
                            send(&reply);
                        }
                    };
                    if long {
                        Some(std::thread::spawn(run))
                    } else {
                        run();
                        None
                    }
                };
                long.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
                long.extend(answer);
            }
            for t in long {
                let _ = t.join();
            }
        })
    };
    let read = (|| {
        for line in input.lines() {
            let line = line?;
            if let Some(e) = output.lock().unwrap_or_else(PoisonError::into_inner).1.take() {
                return Err(e);
            }
            if line.trim().is_empty() {
                continue;
            }
            let msg = match serde_json::from_str::<Value>(&line) {
                Ok(msg) => msg,
                Err(e) => {
                    send(&json!({
                        "jsonrpc": "2.0", "id": null,
                        "error": { "code": -32700, "message": format!("parse error: {e}") },
                    }));
                    continue;
                }
            };
            let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
            match msg["method"].as_str() {
                Some("tools/call") if msg.get("id").is_some() => {
                    let call = Arc::new(Call::new(&msg["params"], &send));
                    running.insert(msg["id"].to_string(), call.clone());
                    let _ = calls.send((msg, call));
                }
                Some("notifications/cancelled") => {
                    if let Some(call) = running.get(&msg["params"]["requestId"].to_string()) {
                        call.cancelled.store(true, Ordering::Relaxed);
                    }
                }
                _ => {
                    drop(running);
                    if let Some(reply) = server.answer(&msg, &Call::default()) {
                        send(&reply);
                    }
                }
            }
        }
        Ok(())
    })();
    // What was asked is still answered, except for builds of games that would
    // end at once.
    drop(calls);
    if read.is_err() {
        // Nobody hears the answers.
        for call in running.lock().unwrap_or_else(PoisonError::into_inner).values() {
            call.cancelled.store(true, Ordering::Relaxed);
        }
    }
    server.launches.cancel_builds();
    let _ = worker.join();
    server.launches.end_all();
    read
}
