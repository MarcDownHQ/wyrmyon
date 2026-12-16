//! The C interface end to end, against the in-process mailbox (`WYRMYON_RELAY_URL`), relays off. Its own test
//! binary: the environment it sets is the whole process's.

use std::ffi::{CStr, CString, c_char, c_int};
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use wyrmyon_link_udp::ffi;
use wyrmyon_testkit::MailboxServer;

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

fn status(bridge: *const wyrmyon_link_udp::Bridge) -> (c_int, c_int, c_int, String) {
    let (mut linked, mut relayed) = (0, 0);
    let mut text = [0 as c_char; 8];
    // SAFETY: a live bridge, valid out pointers, a buffer of 8.
    let phase = unsafe {
        ffi::wyrmyon_udp_status(
            bridge,
            &raw mut linked,
            &raw mut relayed,
            text.as_mut_ptr(),
            8,
        )
    };
    // SAFETY: copy_out NUL-terminates it.
    let text = unsafe { CStr::from_ptr(text.as_ptr()) }
        .to_str()
        .unwrap()
        .to_owned();
    (phase, linked, relayed, text)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_c_program_hosts_and_a_c_program_joins_with_the_code() {
    let server = MailboxServer::start().await;
    // SAFETY: this test binary runs this one test, before any thread reads the environment.
    unsafe {
        std::env::set_var("WYRMYON_RELAY_URL", server.url());
        std::env::set_var("WYRMYON_IROH_RELAYS", "disabled");
    }
    tokio::task::spawn_blocking(|| {
        let host_program = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = host_program.local_addr().unwrap().port();
        let appid = CString::new("example.org/game").unwrap();
        let app = CString::new("game-v1").unwrap();
        let host = ffi::wyrmyon_udp_host(appid.as_ptr(), app.as_ptr(), port);
        assert!(!host.is_null());
        // The code, whole, then cut short on a small buffer (the length is still the whole code's).
        let mut code = [0 as c_char; 128];
        // SAFETY: a live bridge, a buffer of 128.
        let length = unsafe { ffi::wyrmyon_udp_code(host, code.as_mut_ptr(), 128) };
        // SAFETY: NUL-terminated.
        let whole = unsafe { CStr::from_ptr(code.as_ptr()) }.to_owned();
        assert_eq!(length, whole.to_bytes().len());
        let mut short = [0 as c_char; 4];
        // SAFETY: a buffer of 4.
        assert_eq!(
            unsafe { ffi::wyrmyon_udp_code(host, short.as_mut_ptr(), 4) },
            length
        );
        // SAFETY: NUL-terminated.
        assert_eq!(
            unsafe { CStr::from_ptr(short.as_ptr()) }.to_bytes(),
            &whole.to_bytes()[..3]
        );
        // SAFETY: a live bridge; a host has no port.
        assert_eq!(unsafe { ffi::wyrmyon_udp_port(host) }, 0);
        assert_eq!(status(host).0, 0);

        let mut error = [0 as c_char; 64];
        let guest = ffi::wyrmyon_udp_join(
            appid.as_ptr(),
            app.as_ptr(),
            whole.as_ptr(),
            error.as_mut_ptr(),
            64,
        );
        assert!(!guest.is_null());
        // SAFETY: a live bridge.
        until("linked", || unsafe { ffi::wyrmyon_udp_port(guest) } != 0);
        // SAFETY: a live bridge, a buffer of 128.
        assert_eq!(
            unsafe { ffi::wyrmyon_udp_code(guest, code.as_mut_ptr(), 128) },
            0
        );
        let (phase, linked, relayed, text) = status(guest);
        assert_eq!((phase, linked, relayed), (1, 1, 0));
        assert_eq!(text, "Connect"); // "Connected to the host", cut to the buffer
        until("the host linked", || status(host).1 == 1);

        // The guest's program reaches the host's, and hears its answer.
        let guest_program = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        // SAFETY: a live bridge.
        let guest_port = unsafe { ffi::wyrmyon_udp_port(guest) };
        host_program
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        let mut buffer = [0u8; 64];
        let from = loop {
            guest_program
                .send_to(b"hello", (Ipv4Addr::LOCALHOST, guest_port))
                .unwrap();
            if let Ok((size, from)) = host_program.recv_from(&mut buffer) {
                assert_eq!(&buffer[..size], b"hello");
                break from;
            }
        };
        // A stranger on this machine writing to the host's side of the bridge is not heard: only the host's program
        // speaks for the host.
        let stranger = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        stranger.send_to(b"stranger", from).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        host_program.send_to(b"welcome", from).unwrap();
        guest_program
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let (size, _) = guest_program.recv_from(&mut buffer).unwrap();
        assert_eq!(&buffer[..size], b"welcome");

        // The host leaves: the guest's bridge says it ended.
        // SAFETY: each closed once, not used after.
        unsafe { ffi::wyrmyon_udp_close(host) };
        until("the guest saw the host leave", || status(guest).0 == -1);
        assert_eq!(status(guest).1, 0);
        // SAFETY: closed once.
        unsafe { ffi::wyrmyon_udp_close(guest) };
    })
    .await
    .unwrap();
}
