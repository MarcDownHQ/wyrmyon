use std::time::Duration;

use serde_json::json;
use wyrmyon_link::{Code, Error, Host, Relays, Settings, join, join_until};
use wyrmyon_testkit::MailboxServer;
use wyrmyon_wormhole::Config;

const APPID: &str = "example.org/watch";

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), future)
        .await
        .expect("timed out")
}

fn settings(server: &MailboxServer, app: &str) -> Settings {
    Settings {
        relay_url: server.url(),
        iroh_relays: Relays::Disabled,
        ..Settings::new(APPID, app)
    }
}

#[tokio::test]
async fn one_code_links_a_host_to_followers_one_after_another() {
    let server = MailboxServer::start().await;
    let host = Host::new(settings(&server, "watch-v1"), 2);
    assert!(host.code().is_reusable());
    for follower in ["first", "second"] {
        let joining = settings(&server, "watch-v1");
        let (hosted, followed) =
            within(async { tokio::join!(host.accept(), join(&joining, host.code().clone())) })
                .await;
        let (hosted, followed) = (hosted.unwrap(), followed.unwrap());
        within(async {
            hosted.send(follower.as_bytes()).await.unwrap();
            assert_eq!(
                followed.receive().await.unwrap().unwrap(),
                follower.as_bytes()
            );
            followed.send(b"ack").await.unwrap();
            assert_eq!(hosted.receive().await.unwrap().unwrap(), b"ack");
        })
        .await;
        hosted.close().await;
        followed.close().await;
    }
    assert_eq!(server.claimed_nameplates(), Vec::<String>::new());
    assert!(server.moods().iter().all(|mood| mood == "happy"));
}

#[tokio::test]
async fn a_host_can_listen_on_a_code_the_app_chose() {
    let server = MailboxServer::start().await;
    let code: Code = "4815162-3f9a0c7e21d4b8a5".parse().unwrap();
    let host = Host::with_code(settings(&server, "watch-v1"), code.clone());
    assert_eq!(host.code(), &code);
    let joining = settings(&server, "watch-v1");
    let (hosted, followed) =
        within(async { tokio::join!(host.accept(), join(&joining, code)) }).await;
    let (hosted, followed) = (hosted.unwrap(), followed.unwrap());
    within(async {
        hosted.send(b"hello").await.unwrap();
        assert_eq!(followed.receive().await.unwrap().unwrap(), b"hello");
    })
    .await;
    hosted.close().await;
    followed.close().await;
}

#[tokio::test]
async fn a_side_that_stops_waiting_gives_the_code_back() {
    let server = MailboxServer::start().await;
    let code: Code = "4815162-3f9a0c7e21d4b8a5".parse().unwrap();
    let wait = || tokio::time::sleep(Duration::from_millis(200));
    // A follower comes while no host listens, and gives up.
    let joining = settings(&server, "watch-v1");
    let gone = within(join_until(&joining, code.clone(), wait())).await;
    assert!(gone.unwrap().is_none());
    // A host listens while no follower comes, and gives up.
    let host = Host::with_code(settings(&server, "watch-v1"), code.clone());
    assert!(within(host.accept_until(wait())).await.unwrap().is_none());
    assert_eq!(server.claimed_nameplates(), Vec::<String>::new());
    // Neither left a claim behind: the next two sides meet on the same code.
    let (hosted, followed) =
        within(async { tokio::join!(host.accept(), join(&joining, code)) }).await;
    hosted.unwrap().close().await;
    followed.unwrap().close().await;
}

#[tokio::test]
async fn a_follower_of_another_app_is_turned_away_on_both_sides() {
    let server = MailboxServer::start().await;
    let host = Host::new(settings(&server, "watch-v1"), 2);
    let joining = settings(&server, "other-v1");
    let (hosted, followed) =
        within(async { tokio::join!(host.accept(), join(&joining, host.code().clone())) }).await;
    assert!(matches!(hosted, Err(Error::OtherApp(app)) if app == "watch-v1"));
    assert!(matches!(followed, Err(Error::OtherApp(app)) if app == "other-v1"));
}

#[tokio::test]
async fn a_plain_wormhole_client_hears_why_it_is_refused() {
    let server = MailboxServer::start().await;
    let host = Host::new(settings(&server, "watch-v1"), 2);
    let plain = Config {
        relay_url: server.url(),
        appid: APPID.to_owned(),
        app_versions: json!({}),
    };
    let (hosted, said) = within(async {
        tokio::join!(host.accept(), async {
            let mut wormhole = wyrmyon_wormhole::join(&plain, host.code().clone())
                .await
                .unwrap()
                .pair()
                .await
                .unwrap();
            wormhole.receive_json().await.unwrap()
        })
    })
    .await;
    assert!(matches!(hosted, Err(Error::OtherApp(_))));
    assert_eq!(said, json!({"error": "this code is for watch-v1"}));
}

#[tokio::test]
async fn a_refusal_and_a_malformed_address_end_the_link() {
    let server = MailboxServer::start().await;
    let host = Host::new(settings(&server, "watch-v1"), 2);
    let peer = Config {
        relay_url: server.url(),
        appid: APPID.to_owned(),
        app_versions: json!({"wyrmyon": {"transports": ["iroh-v1"], "offers": ["watch-v1"]}}),
    };
    for (answer, refused) in [
        (json!({"error": "busy"}), true),
        (json!({"wyrmyon-iroh-v1": "not an address"}), false),
    ] {
        let (hosted, ()) = within(async {
            tokio::join!(host.accept(), async {
                let mut wormhole = wyrmyon_wormhole::join(&peer, host.code().clone())
                    .await
                    .unwrap()
                    .pair()
                    .await
                    .unwrap();
                wormhole.send_json(&json!({"chatter": true})).await.unwrap();
                wormhole.send_json(&answer).await.unwrap();
                wormhole.receive_json().await.unwrap();
                wormhole.close(wyrmyon_wormhole::Mood::Happy).await;
            })
        })
        .await;
        match hosted {
            Err(Error::Refused(why)) => assert!(refused && why == "busy"),
            Err(Error::Wormhole(e)) => assert!(!refused, "{e}"),
            other => panic!("unexpected {:?}", other.err()),
        }
    }
}

#[tokio::test]
async fn a_wrong_code_fails_the_key_exchange() {
    let server = MailboxServer::start().await;
    let host = Host::new(settings(&server, "watch-v1"), 2);
    let wrong: Code = format!("{}-wrong-guess", host.code().nameplate())
        .parse()
        .unwrap();
    let joining = settings(&server, "watch-v1");
    let (hosted, followed) =
        within(async { tokio::join!(host.accept(), join(&joining, wrong)) }).await;
    assert!(matches!(hosted, Err(Error::Wormhole(_))));
    assert!(matches!(followed, Err(Error::Wormhole(_))));
    assert!(server.moods().iter().any(|mood| mood == "scary"));
}
