mod support;

use std::io::Write as _;
use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};
use support::{finish, read_code, wyrm};
use tokio::io::AsyncWriteExt;
use tokio::process::Child;
use wyrmyon_testkit::MailboxServer;
use wyrmyon_transport_classic::{Role, Transit, TransitInfo};
use wyrmyon_transport_iroh::{IrohInfo, IrohTransport, Relays, Role as IrohRole};
use wyrmyon_wormhole::{Config, Mood, Wormhole};

fn config(server: &MailboxServer, iroh: bool) -> Config {
    let app_versions = if iroh {
        json!({"wyrmyon": {"transports": ["iroh-v1"]}})
    } else {
        json!({})
    };
    config_with(server, app_versions)
}

fn config_with(server: &MailboxServer, app_versions: Value) -> Config {
    Config {
        relay_url: server.url(),
        app_versions,
        ..Config::default()
    }
}

async fn wyrm_receives(
    server: &MailboxServer,
    args: &[&str],
    dir: &Path,
    iroh: bool,
) -> (Wormhole, Child) {
    let pending = wyrmyon_wormhole::create(&config(server, iroh), 2)
        .await
        .unwrap();
    let child = wyrm(&server.url())
        .arg("receive")
        .args(args)
        .arg(pending.code().as_str())
        .current_dir(dir)
        .spawn()
        .unwrap();
    let wormhole = tokio::time::timeout(support::TIMEOUT, pending.pair())
        .await
        .expect("the receiving wyrm never paired")
        .unwrap();
    (wormhole, child)
}

async fn wyrm_sends(
    server: &MailboxServer,
    args: &[&str],
    dir: &Path,
    iroh: bool,
) -> (Wormhole, Child) {
    let mut child = wyrm(&server.url())
        .arg("send")
        .args(args)
        .current_dir(dir)
        .spawn()
        .unwrap();
    let code = read_code(child.stderr.take().unwrap())
        .await
        .parse()
        .unwrap();
    let pending = wyrmyon_wormhole::join(&config(server, iroh), code)
        .await
        .unwrap();
    let wormhole = tokio::time::timeout(support::TIMEOUT, pending.pair())
        .await
        .expect("the sending wyrm never paired")
        .unwrap();
    (wormhole, child)
}

async fn until(wormhole: &mut Wormhole, key: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(support::TIMEOUT, wormhole.receive_json())
            .await
            .unwrap_or_else(|_| panic!("the wyrm never sent {key}"))
            .unwrap();
        if let Some(value) = msg.get(key) {
            return value.clone();
        }
    }
}

async fn fails(child: Child) -> String {
    let (ok, _, stderr) = finish(child).await;
    assert!(!ok, "wyrm succeeded: {stderr}");
    stderr
}

#[tokio::test(flavor = "multi_thread")]
async fn the_receiver_skips_what_it_does_not_know_and_still_takes_text() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) =
        wyrm_receives(&server, &["--hide-progress"], dir.path(), false).await;
    let transit = Transit::new(Role::Sender, sender.transit_key()).await;
    sender.send_json(&json!({"chat": "hello?"})).await.unwrap();
    sender
        .send_json(&json!({"answer": {"file_ack": "ok"}}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"message": "still here"}}))
        .await
        .unwrap();
    assert_eq!(
        until(&mut sender, "answer").await,
        json!({"message_ack": "ok"})
    );
    sender.close(Mood::Happy).await;
    let (ok, stdout, stderr) = finish(receiver).await;
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "still here\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_receiver_refuses_bad_offers_and_says_why() {
    let server = MailboxServer::start().await;
    let cases: Vec<(Value, bool, &str)> = vec![
        (
            json!({"hologram": {"size": 1}}),
            true,
            "cannot receive this kind",
        ),
        (
            json!({"hologram": {"size": 2}}),
            false,
            "cannot receive this kind",
        ),
        (
            json!({"file": {"filename": "x", "filesize": 1}}),
            false,
            "did not offer a connection",
        ),
        (
            json!({"file": {"filename": "..", "filesize": 1}}),
            true,
            "name is not usable",
        ),
        (
            json!({"directory": {"mode": "tar", "dirname": "d", "zipsize": 1, "numbytes": 1, "numfiles": 1}}),
            true,
            "unknown directory transfer mode",
        ),
    ];
    for (offer, with_transit, why) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (mut sender, receiver) =
            wyrm_receives(&server, &["--accept-file"], dir.path(), false).await;
        if with_transit {
            let transit = Transit::new(Role::Sender, sender.transit_key()).await;
            sender
                .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
                .await
                .unwrap();
        }
        sender.send_json(&json!({ "offer": offer })).await.unwrap();
        let error = until(&mut sender, "error").await;
        assert!(error.as_str().unwrap().contains(why), "{error}");
        sender.close(Mood::Happy).await;
        fails(receiver).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sender_error_after_transit_ends_the_receiver() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) = wyrm_receives(&server, &[], dir.path(), false).await;
    let transit = Transit::new(Role::Sender, sender.transit_key()).await;
    sender
        .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"error": "changed my mind"}))
        .await
        .unwrap();
    sender.close(Mood::Happy).await;
    assert!(fails(receiver).await.contains("changed my mind"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_stdout_is_reported_to_the_sender() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, mut receiver) = wyrm_receives(&server, &[], dir.path(), false).await;
    drop(receiver.stdout.take());
    sender
        .send_json(&json!({"offer": {"message": "nobody reads this"}}))
        .await
        .unwrap();
    let error = until(&mut sender, "error").await;
    assert!(
        error.as_str().unwrap().contains("could not write"),
        "{error}"
    );
    sender.close(Mood::Happy).await;
    fails(receiver).await;
}

async fn offer_file(sender: &mut Wormhole, name: &str, data: &[u8]) -> (Transit, TransitInfo) {
    let transit = Transit::new(Role::Sender, sender.transit_key()).await;
    sender
        .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"file": {"filename": name, "filesize": data.len()}}}))
        .await
        .unwrap();
    let mut theirs = None;
    loop {
        let msg = sender.receive_json().await.unwrap();
        if let Some(info) = msg.get("transit") {
            theirs = Some(serde_json::from_value(info.clone()).unwrap());
        }
        if msg.get("answer").is_some() || msg.get("error").is_some() {
            return (transit, theirs.unwrap());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn output_paths_are_honoured_or_refused() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) = wyrm_receives(
        &server,
        &["--accept-file", "-o", "renamed.bin"],
        dir.path(),
        false,
    )
    .await;
    let (transit, theirs) = offer_file(&mut sender, "original.bin", b"data").await;
    let mut pipe = transit.connect(&theirs).await.unwrap();
    pipe.send_record(b"data").await.unwrap();
    pipe.flush().await.unwrap();
    let ack: Value = serde_json::from_slice(&pipe.receive_record().await.unwrap()).unwrap();
    assert_eq!(ack["ack"], "ok");
    sender.close(Mood::Happy).await;
    assert!(finish(receiver).await.0);
    assert_eq!(
        std::fs::read(dir.path().join("renamed.bin")).unwrap(),
        b"data"
    );

    let (mut sender, receiver) = wyrm_receives(
        &server,
        &["--accept-file", "-o", "missing/dir/x"],
        dir.path(),
        false,
    )
    .await;
    let transit = Transit::new(Role::Sender, sender.transit_key()).await;
    sender
        .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"file": {"filename": "x", "filesize": 1}}}))
        .await
        .unwrap();
    let error = until(&mut sender, "error").await;
    assert!(error.as_str().unwrap().contains("cannot write"), "{error}");
    sender.close(Mood::Happy).await;
    fails(receiver).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_destination_that_appears_mid_transfer_is_never_overwritten() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) =
        wyrm_receives(&server, &["--accept-file"], dir.path(), false).await;
    let (transit, theirs) = offer_file(&mut sender, "late.txt", b"theirs").await;
    std::fs::write(dir.path().join("late.txt"), b"mine").unwrap();
    let mut pipe = transit.connect(&theirs).await.unwrap();
    pipe.send_record(b"theirs").await.unwrap();
    pipe.flush().await.unwrap();
    assert!(fails(receiver).await.contains("appeared"));
    assert_eq!(std::fs::read(dir.path().join("late.txt")).unwrap(), b"mine");
    sender.close(Mood::Happy).await;
}

fn zip_with(size: usize) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("big", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&vec![1u8; size]).unwrap();
    zip.finish().unwrap().into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_zip_bigger_than_its_offer_over_iroh_leaves_nothing_behind() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) = wyrm_receives(&server, &["--accept-file"], dir.path(), true).await;
    let iroh = IrohTransport::bind(IrohRole::Sender, Relays::Disabled)
        .await
        .unwrap();
    let zip = zip_with(10_000);
    let zip_path = dir.path().join("big.zip");
    std::fs::write(&zip_path, &zip).unwrap();
    let offered = wyrmyon_transport_iroh::Offered::import(&zip_path)
        .await
        .unwrap();
    std::fs::remove_file(&zip_path).unwrap();
    sender
        .send_json(&json!({"wyrmyon-iroh-v1": serde_json::to_value(iroh.info().await).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"directory": {
            "mode": "zipfile/deflated", "dirname": "d",
            "zipsize": zip.len(), "numbytes": 10, "numfiles": 1}}}))
        .await
        .unwrap();
    let theirs: IrohInfo =
        serde_json::from_value(until(&mut sender, "wyrmyon-iroh-v1").await).unwrap();
    until(&mut sender, "answer").await;
    let mut pipe = iroh.connect(&theirs, sender.key()).await.unwrap();
    pipe.provide(&offered).await.unwrap();
    assert!(fails(receiver).await.contains("more than"));
    assert!(!dir.path().join("d").exists());
    pipe.abort().await;
    offered.close().await;
    sender.close(Mood::Happy).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sender_fails_on_answers_it_does_not_expect() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut receiver, sender) = wyrm_sends(&server, &["--text", "hi"], dir.path(), false).await;
    until(&mut receiver, "offer").await;
    receiver.send_json(&json!({"transit": {}})).await.unwrap();
    receiver
        .send_json(&json!({"answer": {"maybe": true}}))
        .await
        .unwrap();
    receiver.close(Mood::Happy).await;
    fails(sender).await;

    std::fs::write(dir.path().join("f"), b"file").unwrap();
    let (mut receiver, sender) = wyrm_sends(&server, &["f"], dir.path(), false).await;
    until(&mut receiver, "offer").await;
    receiver
        .send_json(&json!({"offer": {"message": "me too"}}))
        .await
        .unwrap();
    receiver
        .send_json(&json!({"answer": {"file_ack": "later"}}))
        .await
        .unwrap();
    receiver.close(Mood::Happy).await;
    fails(sender).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iroh_receiver_must_send_its_address() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f"), b"file").unwrap();
    let (mut receiver, sender) = wyrm_sends(&server, &["f"], dir.path(), true).await;
    until(&mut receiver, "offer").await;
    receiver
        .send_json(&json!({"answer": {"file_ack": "ok"}}))
        .await
        .unwrap();
    receiver.close(Mood::Happy).await;
    fails(sender).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_acknowledgement_fails_the_sender() {
    let server = MailboxServer::start().await;
    for ack in [json!({"ack": "no"}), json!({"ack": "ok", "sha256": "00"})] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), b"file").unwrap();
        let (mut receiver, sender) = wyrm_sends(&server, &["f"], dir.path(), false).await;
        let theirs: TransitInfo =
            serde_json::from_value(until(&mut receiver, "transit").await).unwrap();
        let transit = Transit::new(Role::Receiver, receiver.transit_key()).await;
        receiver
            .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
            .await
            .unwrap();
        receiver
            .send_json(&json!({"answer": {"file_ack": "ok"}}))
            .await
            .unwrap();
        let mut pipe = transit.connect(&theirs).await.unwrap();
        assert_eq!(pipe.receive_record().await.unwrap(), b"file");
        pipe.send_record(ack.to_string().as_bytes()).await.unwrap();
        pipe.flush().await.unwrap();
        fails(sender).await;
        receiver.close(Mood::Happy).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn text_can_come_from_stdin() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut child = wyrm(&server.url())
        .args(["send", "--text", "-"])
        .stdin(Stdio::piped())
        .current_dir(dir.path())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"piped words").await.unwrap();
    drop(stdin);
    let code = read_code(child.stderr.take().unwrap())
        .await
        .parse()
        .unwrap();
    let mut receiver = wyrmyon_wormhole::join(&config(&server, false), code)
        .await
        .unwrap()
        .pair()
        .await
        .unwrap();
    assert_eq!(
        until(&mut receiver, "offer").await,
        json!({"message": "piped words"})
    );
    receiver
        .send_json(&json!({"answer": {"message_ack": "ok"}}))
        .await
        .unwrap();
    receiver.close(Mood::Happy).await;
    assert!(finish(child).await.0);
}

#[cfg(unix)]
async fn in_a_terminal(
    server: &MailboxServer,
    dir: &Path,
    command: &str,
    answers: &[(&str, &str)],
) -> (bool, String) {
    use support::TIMEOUT;
    use tokio::io::AsyncReadExt;
    let mut child = tokio::process::Command::new("python3")
        .args([
            "-c",
            "import pty, sys; sys.exit(pty.spawn(sys.argv[1:]) >> 8)",
        ])
        .arg(env!("CARGO_BIN_EXE_wyrm"))
        .args(command.split_whitespace())
        .env("WYRMYON_RELAY_URL", server.url())
        .env("WYRMYON_TRANSIT_HELPER", "tcp:127.0.0.1:9")
        .env("WYRMYON_IROH_RELAYS", "disabled")
        .env("WYRMYON_CACHE_DIR", support::cache_dir())
        .env("TERM", "xterm")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("python3 on PATH");
    let (mut stdin, mut stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut seen = String::new();
    for (prompt, answer) in answers {
        let wait = async {
            while !seen.contains(prompt) {
                let mut buf = [0u8; 1024];
                let n = stdout.read(&mut buf).await.unwrap();
                assert!(n > 0, "the prompt never came: {seen}");
                seen.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        };
        tokio::time::timeout(TIMEOUT, wait).await.unwrap();
        seen.clear();
        let typed = if answer.ends_with('\x03') {
            (*answer).to_owned()
        } else {
            format!("{answer}\n")
        };
        stdin.write_all(typed.as_bytes()).await.unwrap();
    }
    let mut rest = String::new();
    let _ = tokio::time::timeout(TIMEOUT, stdout.read_to_string(&mut rest)).await;
    let status = tokio::time::timeout(TIMEOUT, child.wait())
        .await
        .unwrap()
        .unwrap();
    (status.success(), rest)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn in_a_terminal_the_receiver_asks_for_the_code_and_for_consent() {
    let server = MailboxServer::start().await;
    for (answer, accepted) in [("y", true), ("n", false), ("", true), ("\x04", false)] {
        let dir = tempfile::tempdir().unwrap();
        let pending = wyrmyon_wormhole::create(&config(&server, false), 2)
            .await
            .unwrap();
        let code = pending.code().to_string();
        let questions = [("wormhole code", code.as_str()), ("(Y/n)", answer)];
        let terminal = in_a_terminal(&server, dir.path(), "receive", &questions);
        let peer = async {
            let mut sender = pending.pair().await.unwrap();
            let (transit, theirs) = offer_file(&mut sender, "asked.txt", b"ask").await;
            if accepted {
                let mut pipe = transit.connect(&theirs).await.unwrap();
                pipe.send_record(b"ask").await.unwrap();
                pipe.flush().await.unwrap();
                let _ = pipe.receive_record().await.unwrap();
            }
            sender.close(Mood::Happy).await;
        };
        let ((ok, _), ()) = tokio::join!(terminal, peer);
        assert_eq!(ok, accepted);
        assert_eq!(dir.path().join("asked.txt").exists(), accepted);
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_at_the_consent_prompt_ends_wyrm() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let pending = wyrmyon_wormhole::create(&config(&server, false), 2)
        .await
        .unwrap();
    let code = pending.code().to_string();
    let questions = [("wormhole code", code.as_str()), ("(Y/n)", "\x03")];
    let terminal = in_a_terminal(&server, dir.path(), "receive", &questions);
    let peer = async {
        let mut sender = pending.pair().await.unwrap();
        let transit = Transit::new(Role::Sender, sender.transit_key()).await;
        sender
            .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
            .await
            .unwrap();
        sender
            .send_json(&json!({"offer": {"file": {"filename": "asked.txt", "filesize": 3}}}))
            .await
            .unwrap();
        (sender, transit)
    };
    let ((ok, said), _peer) = tokio::join!(terminal, peer);
    assert!(!ok);
    assert!(said.contains("interrupted"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_motd_is_shown_and_progress_can_be_hidden() {
    let mut welcome = serde_json::Map::new();
    welcome.insert("motd".into(), json!("maintenance tonight"));
    let server = MailboxServer::start_with_welcome(welcome).await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) = wyrm_receives(
        &server,
        &["--accept-file", "--hide-progress"],
        dir.path(),
        false,
    )
    .await;
    let (transit, theirs) = offer_file(&mut sender, "m.txt", b"motd").await;
    let mut pipe = transit.connect(&theirs).await.unwrap();
    pipe.send_record(b"motd").await.unwrap();
    pipe.flush().await.unwrap();
    let _ = pipe.receive_record().await.unwrap();
    sender.close(Mood::Happy).await;
    let (ok, _, stderr) = finish(receiver).await;
    assert!(ok, "{stderr}");
    assert!(
        stderr.contains("Server (at relay): maintenance tonight"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_file_is_reported_to_an_iroh_receiver() {
    use std::os::unix::fs::PermissionsExt;
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked.bin");
    std::fs::write(&locked, b"secret").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&locked).is_ok() {
        return;
    }
    let (mut receiver, sender) = wyrm_sends(&server, &["locked.bin"], dir.path(), true).await;
    let error = until(&mut receiver, "error").await;
    assert!(
        error.as_str().unwrap().contains("could not read"),
        "{error}"
    );
    receiver.close(Mood::Happy).await;
    fails(sender).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn bare_wyrm_in_a_terminal_asks_for_the_code_and_completes_its_words() {
    let server = MailboxServer::start().await;
    for (command, words) in [("", 2), ("receive --code-length 3", 3)] {
        let dir = tempfile::tempdir().unwrap();
        let pending = wyrmyon_wormhole::create(&config(&server, false), words)
            .await
            .unwrap();
        let code = pending.code().to_string();
        let mut parts = code.split('-');
        let mut typed = format!("{}-", parts.next().unwrap());
        let mut so_far = typed.clone();
        for word in parts {
            let short = &word[..word.len() - 1];
            let unique =
                wyrmyon_wormhole::code::completions(&format!("{so_far}{short}"), words).len() == 1;
            typed.push_str(if unique { short } else { word });
            typed.push('\t');
            so_far = format!("{so_far}{word}-");
        }
        let questions = [("wormhole code", typed.as_str())];
        let terminal = in_a_terminal(&server, dir.path(), command, &questions);
        let peer = async {
            let mut sender = pending.pair().await.unwrap();
            sender
                .send_json(&json!({"offer": {"message": "completed"}}))
                .await
                .unwrap();
            until(&mut sender, "answer").await;
            sender.close(Mood::Happy).await;
        };
        let ((ok, output), ()) = tokio::join!(terminal, peer);
        assert!(ok, "{output}");
        assert!(output.contains("completed"), "{output}");
    }
}

fn collections() -> Value {
    json!({"wyrmyon": {"transports": ["iroh-v1"], "offers": ["collection-v1"]}})
}

async fn wyrm_sends_to(
    server: &MailboxServer,
    args: &[&str],
    dir: &Path,
    app_versions: Value,
) -> (Wormhole, Child) {
    let mut child = wyrm(&server.url())
        .arg("send")
        .args(args)
        .current_dir(dir)
        .spawn()
        .unwrap();
    let code = read_code(child.stderr.take().unwrap())
        .await
        .parse()
        .unwrap();
    let wormhole = wyrmyon_wormhole::join(&config_with(server, app_versions), code)
        .await
        .unwrap()
        .pair()
        .await
        .unwrap();
    (wormhole, child)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_wyrm_gets_a_zip_and_a_newer_one_a_collection() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    std::fs::write(dir.path().join("d/x"), b"x").unwrap();
    for (app_versions, expected) in [
        (json!({"wyrmyon": {"transports": ["iroh-v1"]}}), "directory"),
        (collections(), "wyrmyon-collection-v1"),
    ] {
        let (mut receiver, sender) = wyrm_sends_to(&server, &["d"], dir.path(), app_versions).await;
        let offer = until(&mut receiver, "offer").await;
        assert!(offer.get(expected).is_some(), "{offer}");
        receiver
            .send_json(&json!({"error": "no thanks"}))
            .await
            .unwrap();
        receiver.close(Mood::Happy).await;
        fails(sender).await;
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn a_list_of_files_too_big_for_a_receiver_goes_as_a_zip() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let deep = dir
        .path()
        .join("d")
        .join(vec!["d".repeat(250); 14].join("/"));
    std::fs::create_dir_all(&deep).unwrap();
    for n in 0..4500 {
        std::fs::write(deep.join(format!("{n:0>240}")), b"").unwrap();
    }
    let (mut receiver, sender) = wyrm_sends_to(&server, &["d"], dir.path(), collections()).await;
    let offer = until(&mut receiver, "offer").await;
    assert_eq!(offer["directory"]["numfiles"], 4500, "{offer}");
    receiver
        .send_json(&json!({"error": "no thanks"}))
        .await
        .unwrap();
    receiver.close(Mood::Happy).await;
    fails(sender).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collection_offered_without_iroh_is_refused() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let (mut sender, receiver) =
        wyrm_receives(&server, &["--accept-file"], dir.path(), false).await;
    let transit = Transit::new(Role::Sender, sender.transit_key()).await;
    sender
        .send_json(&json!({"transit": serde_json::to_value(transit.info()).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"wyrmyon-collection-v1": {
            "name": "d", "numbytes": 1, "numfiles": 1}}}))
        .await
        .unwrap();
    let error = until(&mut sender, "error").await;
    assert!(error.as_str().unwrap().contains("without iroh"), "{error}");
    sender.close(Mood::Happy).await;
    assert!(fails(receiver).await.contains("without iroh"));
    assert!(!dir.path().join("d").exists());
}

struct CollectionPeer {
    sender: Wormhole,
    receiver: Child,
    offered: wyrmyon_transport_iroh::Offered,
    iroh: IrohTransport,
}

async fn offer_collection(
    server: &MailboxServer,
    args: &[&str],
    at: &Path,
    source: &Path,
    name: &str,
) -> CollectionPeer {
    let pending = wyrmyon_wormhole::create(&config_with(server, collections()), 2)
        .await
        .unwrap();
    let receiver = wyrm(&server.url())
        .arg("receive")
        .args(args)
        .arg(pending.code().as_str())
        .current_dir(at)
        .spawn()
        .unwrap();
    let mut sender = pending.pair().await.unwrap();
    std::fs::write(source, b"evil").unwrap();
    let (offered, _) = wyrmyon_transport_iroh::Offered::import_collection(
        &[wyrmyon_transport_iroh::Source {
            path: source.to_owned(),
            name: name.into(),
            mode: 0o644,
        }],
        &[],
    )
    .await
    .unwrap();
    let iroh = IrohTransport::bind(IrohRole::Sender, Relays::Disabled)
        .await
        .unwrap();
    sender
        .send_json(&json!({"wyrmyon-iroh-v1": serde_json::to_value(iroh.info().await).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"wyrmyon-collection-v1": {
            "name": "d", "numbytes": 4, "numfiles": 1}}}))
        .await
        .unwrap();
    CollectionPeer {
        sender,
        receiver,
        offered,
        iroh,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collection_naming_paths_outside_its_directory_leaves_nothing_behind() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("inside");
    std::fs::create_dir(&inside).unwrap();
    let peer = offer_collection(
        &server,
        &["--accept-file"],
        &inside,
        &dir.path().join("source"),
        "../escaped",
    )
    .await;
    let CollectionPeer {
        mut sender,
        receiver,
        offered,
        iroh,
    } = peer;
    let theirs: IrohInfo =
        serde_json::from_value(until(&mut sender, "wyrmyon-iroh-v1").await).unwrap();
    until(&mut sender, "answer").await;
    let mut pipe = iroh.connect(&theirs, sender.key()).await.unwrap();
    pipe.provide(&offered).await.unwrap();
    let said = fails(receiver).await;
    assert!(said.contains("`..` path segment"), "{said}");
    assert!(!inside.join("d").exists());
    assert!(!inside.join("escaped").exists() && !dir.path().join("escaped").exists());
    pipe.abort().await;
    offered.close().await;
    sender.close(Mood::Happy).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collection_is_refused_where_it_cannot_be_written() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    for (args, why) in [
        (&["--accept-file"][..], "refusing to overwrite"),
        (
            &["--accept-file", "-o", "missing/d"][..],
            "cannot write there",
        ),
    ] {
        let peer = offer_collection(&server, args, dir.path(), &dir.path().join("src"), "x").await;
        let CollectionPeer {
            mut sender,
            receiver,
            offered,
            iroh,
        } = peer;
        let error = until(&mut sender, "error").await;
        assert!(error.as_str().unwrap().contains(why), "{error}");
        fails(receiver).await;
        iroh.close().await;
        offered.close().await;
        sender.close(Mood::Happy).await;
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_file_in_a_directory_is_reported_to_either_kind_of_peer() {
    use std::os::unix::fs::PermissionsExt;
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    let locked = dir.path().join("d/locked.bin");
    std::fs::write(&locked, b"secret").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&locked).is_ok() {
        return;
    }
    for app_versions in [json!({}), collections()] {
        let (mut receiver, sender) = wyrm_sends_to(&server, &["d"], dir.path(), app_versions).await;
        let error = until(&mut receiver, "error").await;
        assert!(
            error.as_str().unwrap().contains("could not read"),
            "{error}"
        );
        receiver.close(Mood::Happy).await;
        fails(sender).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_collection_of_too_many_files_is_refused_before_accepting() {
    let server = MailboxServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let pending = wyrmyon_wormhole::create(&config_with(&server, collections()), 2)
        .await
        .unwrap();
    let receiver = wyrm(&server.url())
        .args(["receive", "--accept-file", pending.code().as_str()])
        .current_dir(dir.path())
        .spawn()
        .unwrap();
    let mut sender = pending.pair().await.unwrap();
    let iroh = IrohTransport::bind(IrohRole::Sender, Relays::Disabled)
        .await
        .unwrap();
    sender
        .send_json(&json!({"wyrmyon-iroh-v1": serde_json::to_value(iroh.info().await).unwrap()}))
        .await
        .unwrap();
    sender
        .send_json(&json!({"offer": {"wyrmyon-collection-v1": {
            "name": "d", "numbytes": 0,
            "numfiles": wyrmyon_transport_iroh::MAX_FILES + 1}}}))
        .await
        .unwrap();
    let error = until(&mut sender, "error").await;
    assert!(
        error.as_str().unwrap().contains("too many files"),
        "{error}"
    );
    assert!(fails(receiver).await.contains("too many files"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    iroh.close().await;
    sender.close(Mood::Happy).await;
}
