use std::ffi::CString;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use wyrmyon_link::Relays;
use wyrmyon_link_udp::{Bridge, Phase, Settings, ffi};
use wyrmyon_testkit::MailboxServer;

fn settings(server: &MailboxServer, app: &str) -> Settings {
    Settings {
        relay_url: server.url(),
        iroh_relays: Relays::Disabled,
        ..Settings::new("example.org/game", app)
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A host program: answers every datagram with "echo:" and the datagram.
fn echo() -> u16 {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = socket.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut buffer = vec![0; 65_536];
        while let Ok((size, from)) = socket.recv_from(&mut buffer) {
            let mut answer = b"echo:".to_vec();
            answer.extend_from_slice(&buffer[..size]);
            let _ = socket.send_to(&answer, from);
        }
    });
    port
}

fn ask(socket: &UdpSocket, port: u16, datagram: &[u8]) -> Vec<u8> {
    socket
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut buffer = vec![0; 65_536];
    for _ in 0..100 {
        socket
            .send_to(datagram, (Ipv4Addr::LOCALHOST, port))
            .unwrap();
        if let Ok((size, _)) = socket.recv_from(&mut buffer) {
            return buffer[..size].to_vec();
        }
    }
    panic!("no answer");
}

#[tokio::test(flavor = "multi_thread")]
async fn followers_programs_reach_the_hosts_and_hear_its_answers() {
    let server = MailboxServer::start().await;
    let (host_settings, a, b) = (
        settings(&server, "game-v1"),
        settings(&server, "game-v1"),
        settings(&server, "game-v1"),
    );
    tokio::task::spawn_blocking(move || {
        let host = Bridge::host(host_settings, 2, echo()).unwrap();
        let code = host.code().unwrap().to_owned();
        assert_eq!(host.status().phase, Phase::Waiting);
        let mut followers = Vec::new();
        for follower in [a, b] {
            let bridge = Bridge::join(follower, &code).unwrap();
            assert!(bridge.code().is_none());
            until("linked", || bridge.port() != 0);
            assert_eq!(bridge.status().phase, Phase::Linked);
            let program = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            assert_eq!(ask(&program, bridge.port(), b"input"), b"echo:input");
            // Too big for a datagram: it goes as a channel message, whole.
            let big = vec![7u8; 5000];
            let answer = ask(&program, bridge.port(), &big);
            assert_eq!((answer.len(), &answer[..5]), (5005, &b"echo:"[..]));
            followers.push(bridge);
        }
        until("both linked", || host.status().linked == 2);
        let status = host.status();
        assert_eq!((status.phase, status.relayed), (Phase::Linked, false));
        // One leaves: the host goes on with the other.
        drop(followers.pop());
        until("one left", || host.status().linked == 1);
        assert_eq!(
            (host.status().phase, host.status().text.as_str()),
            (Phase::Linked, "A player left")
        );
        drop(host);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_hears_when_the_host_leaves() {
    let server = MailboxServer::start().await;
    let (host_settings, follower) = (settings(&server, "game-v1"), settings(&server, "game-v1"));
    tokio::task::spawn_blocking(move || {
        let host = Bridge::host(host_settings, 2, echo()).unwrap();
        let bridge = Bridge::join(follower, host.code().unwrap()).unwrap();
        until("linked", || bridge.port() != 0);
        drop(host);
        until("ended", || bridge.status().phase == Phase::Ended);
        assert_eq!(bridge.status().text, "The other side left");
        assert_eq!(bridge.port(), 0);
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_of_another_game_is_told_so() {
    let server = MailboxServer::start().await;
    let (host_settings, follower) = (settings(&server, "game-v1"), settings(&server, "other-v1"));
    tokio::task::spawn_blocking(move || {
        let host = Bridge::host(host_settings, 2, echo()).unwrap();
        let bridge = Bridge::join(follower, host.code().unwrap()).unwrap();
        until("ended", || bridge.status().phase == Phase::Ended);
        assert_eq!(bridge.status().text, "That code is for another game");
        assert!(Bridge::join(settings(&server, "game-v1"), "not a code").is_err());
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn three_wrong_codes_retire_the_hosts_code() {
    let server = MailboxServer::start().await;
    let host_settings = settings(&server, "game-v1");
    let guessers: Vec<Settings> = (0..3).map(|_| settings(&server, "game-v1")).collect();
    tokio::task::spawn_blocking(move || {
        let host = Bridge::host(host_settings, 2, echo()).unwrap();
        let nameplate = host.code().unwrap().split('-').next().unwrap().to_owned();
        for (i, guesser) in guessers.into_iter().enumerate() {
            let bridge = Bridge::join(guesser, &format!("{nameplate}-wrong-guess")).unwrap();
            until("refused", || bridge.status().phase == Phase::Ended);
            assert!(
                bridge.status().text.starts_with("The code did not match"),
                "{}",
                bridge.status().text
            );
            if i < 2 {
                assert_eq!(host.status().phase, Phase::Waiting);
            }
        }
        until("retired", || host.status().phase == Phase::Ended);
        assert_eq!(
            host.status().text,
            "Too many wrong codes: host a new session for a new code"
        );
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follower_with_no_mailbox_is_told_why() {
    let settings = Settings {
        relay_url: "ws://127.0.0.1:9/v1".to_owned(),
        iroh_relays: Relays::Disabled,
        ..Settings::new("example.org/game", "game-v1")
    };
    tokio::task::spawn_blocking(move || {
        let bridge = Bridge::join(settings, "1234567-some-words").unwrap();
        until("ended", || bridge.status().phase == Phase::Ended);
        assert_ne!(bridge.status().text, "");
        assert_eq!(bridge.port(), 0);
    })
    .await
    .unwrap();
}

#[test]
fn the_c_interface_refuses_what_is_missing_and_closes_null() {
    let mut error = [0 as std::ffi::c_char; 64];
    let appid = CString::new("example.org/game").unwrap();
    let app = CString::new("game-v1").unwrap();
    let joined = ffi::wyrmyon_udp_join(
        appid.as_ptr(),
        app.as_ptr(),
        std::ptr::null(),
        error.as_mut_ptr(),
        64,
    );
    assert!(joined.is_null());
    // SAFETY: copy_out wrote a NUL-terminated string.
    let why = unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) };
    assert_eq!(why.to_str().unwrap(), "Missing argument");
    let bad = CString::new("not a code").unwrap();
    assert!(
        ffi::wyrmyon_udp_join(
            appid.as_ptr(),
            app.as_ptr(),
            bad.as_ptr(),
            error.as_mut_ptr(),
            64
        )
        .is_null()
    );
    assert!(ffi::wyrmyon_udp_host(std::ptr::null(), app.as_ptr(), 1).is_null());
    // SAFETY: null is allowed everywhere.
    unsafe {
        assert_eq!(
            ffi::wyrmyon_udp_status(
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0
            ),
            -1
        );
        assert_eq!(ffi::wyrmyon_udp_port(std::ptr::null()), 0);
        assert_eq!(
            ffi::wyrmyon_udp_code(std::ptr::null(), std::ptr::null_mut(), 0),
            0
        );
        ffi::wyrmyon_udp_close(std::ptr::null_mut());
    }
}
