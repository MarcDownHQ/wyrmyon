//! A wormhole code links programs that speak UDP. The host's program listens on a local UDP port; every follower
//! who joins with the host's code gets a channel, and the datagrams between the follower's program and the
//! host's cross it. A follower's program sends to a local port the bridge opens on loopback and hears the host's
//! program's answers there, as if the host were on the same machine.
//!
//! Datagrams go as iroh datagrams (unreliable, never held up by a lost one), and a datagram too big for the path
//! goes as a channel message instead. Nothing is added to them: each side's program sees the other's bytes.
//!
//! `ffi` is the C interface (`include/wyrmyon_link_udp.h`), for a program that is not written in Rust.

pub mod ffi;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::net::UdpSocket;
use tokio::runtime::Runtime;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use wyrmyon_link::{Channel, Code, Error, Host, Route};

pub use wyrmyon_link::Settings;

/// Where a bridge stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The host is waiting for followers, a follower for the host.
    Waiting,
    /// At least one channel is up.
    Linked,
    /// Over: `Status::text` says why.
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    /// Channels up now (a follower: 0 or 1).
    pub linked: usize,
    /// Whether any channel up goes through a relay.
    pub relayed: bool,
    /// What happened last, for the player (never the code).
    pub text: String,
}

struct Shared {
    status: Status,
    port: u16,
    routes: Vec<(usize, watch::Receiver<Option<Route>>)>, // each channel's path, read when asked
    next_id: usize,
    carrying: usize, // channels being carried, from the moment one is accepted until it is closed
}

type State = Arc<Mutex<Shared>>;

fn lock(state: &State) -> std::sync::MutexGuard<'_, Shared> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A host or a follower, running on its own threads until dropped.
pub struct Bridge {
    runtime: Option<Runtime>,
    task: Option<JoinHandle<()>>,
    state: State,
    code: Option<String>,
    stop: watch::Sender<bool>,
}

impl Bridge {
    /// A host on a fresh code (`words` words after the number). Every follower's datagrams go to
    /// 127.0.0.1:`port`, where the host's program listens.
    pub fn host(settings: Settings, words: usize, port: u16) -> std::io::Result<Self> {
        let runtime = runtime()?;
        let host = Host::new(settings, words);
        let code = host.code().to_string();
        let state = new_state("Waiting for players");
        let (stop, stopped) = watch::channel(false);
        let task = runtime.spawn(accept(host, port, Arc::clone(&state), stopped));
        Ok(Self {
            runtime: Some(runtime),
            task: Some(task),
            state,
            code: Some(code),
            stop,
        })
    }

    /// A follower of the host whose code this is. Once linked, `port` is where the program sends to the host.
    pub fn join(settings: Settings, code: &str) -> Result<Self, String> {
        let code: Code = code
            .trim()
            .parse()
            .map_err(|_| "That is not an invite code".to_owned())?;
        let runtime = runtime().map_err(|e| e.to_string())?;
        let state = new_state("Connecting to the host");
        let (stop, stopped) = watch::channel(false);
        let task = runtime.spawn(follow(settings, code, Arc::clone(&state), stopped));
        Ok(Self {
            runtime: Some(runtime),
            task: Some(task),
            state,
            code: None,
            stop,
        })
    }

    /// The host's code, to give the followers.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// A follower's local port (0 until linked).
    #[must_use]
    pub fn port(&self) -> u16 {
        lock(&self.state).port
    }

    #[must_use]
    pub fn status(&self) -> Status {
        let shared = lock(&self.state);
        let mut status = shared.status.clone();
        status.linked = shared.routes.len();
        status.relayed = shared
            .routes
            .iter()
            .any(|(_, route)| *route.borrow() == Some(Route::Relay));
        status
    }
}

impl Drop for Bridge {
    /// Closes every channel, so that the other side hears it at once (not at the 30 s idle timeout). Must not be
    /// called from inside an async runtime.
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        if let Some(runtime) = self.runtime.take() {
            let state = Arc::clone(&self.state);
            runtime.block_on(async move {
                for _ in 0..50 {
                    if lock(&state).carrying == 0 {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            });
            // A follower's channel runs in this task: it is aborted only once the channel closed.
            if let Some(task) = self.task.take() {
                task.abort();
            }
            runtime.shutdown_timeout(std::time::Duration::from_secs(1));
        }
    }
}

fn runtime() -> std::io::Result<Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("wyrmyon-link-udp")
        .enable_all()
        .build()
}

fn new_state(text: &str) -> State {
    Arc::new(Mutex::new(Shared {
        status: Status {
            phase: Phase::Waiting,
            linked: 0,
            relayed: false,
            text: text.to_owned(),
        },
        port: 0,
        routes: Vec::new(),
        next_id: 0,
        carrying: 0,
    }))
}

fn say(state: &State, phase: Phase, text: &str) {
    let mut shared = lock(state);
    shared.status.phase = phase;
    text.clone_into(&mut shared.status.text);
}

fn describe(error: &Error) -> String {
    match error {
        Error::Wormhole(_) => format!("The code did not match ({error})"),
        Error::OtherApp(_) => "That code is for another game".to_owned(),
        _ => error.to_string(),
    }
}

async fn accept(host: Host, port: u16, state: State, stop: watch::Receiver<bool>) {
    let target = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut wrong = 0;
    loop {
        match host.accept().await {
            Ok(channel) => {
                say(&state, Phase::Linked, "A player joined");
                lock(&state).carrying += 1;
                tokio::spawn(carry(
                    channel,
                    Some(target),
                    Arc::clone(&state),
                    true,
                    stop.clone(),
                ));
            }
            // A wrong code: someone guessing. Each failed exchange gives a guesser one try; a few typos are
            // allowed, then the code is retired.
            Err(Error::Wormhole(_)) if wrong < 2 => wrong += 1,
            Err(Error::Wormhole(_)) => {
                say(
                    &state,
                    Phase::Ended,
                    "Too many wrong codes: host a new session for a new code",
                );
                return;
            }
            Err(e) => {
                let phase = lock(&state).status.phase;
                say(&state, phase, &describe(&e));
            }
        }
    }
}

async fn follow(settings: Settings, code: Code, state: State, stop: watch::Receiver<bool>) {
    let channel = match wyrmyon_link::join(&settings, code).await {
        Ok(channel) => channel,
        Err(e) => return say(&state, Phase::Ended, &describe(&e)),
    };
    say(&state, Phase::Linked, "Connected to the host");
    lock(&state).carrying += 1;
    carry(channel, None, state, false, stop).await;
}

/// Carries datagrams between a channel and a local socket until either ends. `target`: where the local program
/// listens (the host's), or None to answer whoever sent last (a follower's program).
async fn carry(
    channel: Channel,
    target: Option<SocketAddr>,
    state: State,
    host: bool,
    mut stop: watch::Receiver<bool>,
) {
    let _carried = Carried(Arc::clone(&state));
    let socket = match UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await {
        Ok(socket) => socket,
        Err(e) => return say(&state, Phase::Ended, &e.to_string()),
    };
    let id = {
        let mut shared = lock(&state);
        let id = shared.next_id;
        shared.next_id += 1;
        if !host {
            shared.port = socket.local_addr().map_or(0, |a| a.port());
        }
        shared.routes.push((id, channel.route()));
        id
    };
    let mut program = target;
    let mut buffer = vec![0u8; 65_536];
    let ended = loop {
        // Every way out goes through one line per reason, whichever side or branch sees it first.
        let from_peer = tokio::select! {
            // (wait_for, not changed: a channel accepted after the bridge was closed sees the close too)
            () = async { drop(stop.wait_for(|stopped| *stopped).await) } => break "Closed",
            sent = socket.recv_from(&mut buffer) => {
                let Ok((size, from)) = sent else { break "The local port failed" };
                program = target.or(Some(from));
                // Only the host's program speaks for the host; the rest goes over the channel.
                let theirs = target.is_none_or(|t| t == from);
                if theirs && !forward(&channel, &buffer[..size]).await {
                    break "The other side left";
                }
                continue;
            }
            got = channel.receive_datagram() => got,
            got = channel.receive() => got,
        };
        let Ok(Some(datagram)) = from_peer else {
            break "The other side left";
        };
        deliver(&socket, program, &datagram).await;
    };
    {
        let mut shared = lock(&state);
        shared.routes.retain(|(i, _)| *i != id);
        if !host {
            shared.port = 0;
        }
    }
    if host {
        let left = lock(&state).routes.is_empty();
        say(
            &state,
            if left { Phase::Waiting } else { Phase::Linked },
            "A player left",
        );
    } else {
        say(&state, Phase::Ended, ended);
    }
    channel.abort().await;
}

/// Counts a carried channel off however `carry` ends.
struct Carried(State);

impl Drop for Carried {
    fn drop(&mut self) {
        lock(&self.0).carrying -= 1;
    }
}

/// Sends a datagram from the local program over the channel: as a datagram when the path takes it (its size can
/// shrink between asking and sending), else as a message. False when the channel is gone.
async fn forward(channel: &Channel, datagram: &[u8]) -> bool {
    let fits = channel
        .max_datagram_size()
        .is_some_and(|max| datagram.len() <= max);
    (fits && channel.send_datagram(datagram).is_ok()) || channel.send(datagram).await.is_ok()
}

async fn deliver(socket: &UdpSocket, program: Option<SocketAddr>, datagram: &[u8]) {
    if let Some(to) = program {
        let _ = socket.send_to(datagram, to).await;
    }
}

#[cfg(test)]
mod tests {
    use super::{Error, describe};

    #[test]
    fn the_player_reads_why_in_words() {
        assert_eq!(
            describe(&Error::OtherApp("game-v1".into())),
            "That code is for another game"
        );
        assert_eq!(
            describe(&Error::Refused("busy".into())),
            "the other side gave up: busy"
        );
    }
}
