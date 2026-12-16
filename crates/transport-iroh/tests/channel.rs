use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wyrmyon_transport_iroh::{Channel, IrohTransport, MAX_MESSAGE, Relays, Role, Route};
use wyrmyon_wormhole::Key;

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), future)
        .await
        .expect("timed out")
}

async fn channels() -> (Channel, Channel) {
    let key = Key::from_bytes([3; 32]);
    let host = IrohTransport::bind(Role::Sender, Relays::Disabled)
        .await
        .unwrap();
    let guest = IrohTransport::bind(Role::Receiver, Relays::Disabled)
        .await
        .unwrap();
    let (host_info, guest_info) = (host.info().await, guest.info().await);
    within(async {
        let (host, guest) = tokio::join!(
            host.connect(&guest_info, &key),
            guest.connect(&host_info, &key)
        );
        let (host, guest) =
            tokio::join!(host.unwrap().into_channel(), guest.unwrap().into_channel());
        (host.unwrap(), guest.unwrap())
    })
    .await
}

#[tokio::test]
async fn messages_cross_both_ways_whole_and_in_order() {
    let (host, guest) = channels().await;
    assert!(host.describe().starts_with("iroh"));
    assert_ne!(*guest.route().borrow(), Some(Route::Relay));
    within(async {
        for message in [&b"tick 1"[..], b"", &vec![7; MAX_MESSAGE]] {
            host.send(message).await.unwrap();
        }
        assert_eq!(guest.receive().await.unwrap().unwrap(), b"tick 1");
        assert_eq!(guest.receive().await.unwrap().unwrap(), b"");
        assert_eq!(guest.receive().await.unwrap().unwrap().len(), MAX_MESSAGE);
        guest.send(b"pong").await.unwrap();
        assert_eq!(host.receive().await.unwrap().unwrap(), b"pong");
    })
    .await;
    host.close().await;
    guest.close().await;
}

#[tokio::test]
async fn sending_and_receiving_run_at_once_and_a_dropped_receive_loses_nothing() {
    let (host, guest) = channels().await;
    let guest = Arc::new(guest);
    within(async {
        let waiting = tokio::time::timeout(Duration::from_millis(50), guest.receive()).await;
        assert!(waiting.is_err(), "nothing was sent yet");
        let reader = tokio::spawn({
            let guest = Arc::clone(&guest);
            async move { guest.receive().await.unwrap().unwrap() }
        });
        guest.send(b"meanwhile").await.unwrap();
        host.send(b"after the drop").await.unwrap();
        assert_eq!(reader.await.unwrap(), b"after the drop");
        assert_eq!(host.receive().await.unwrap().unwrap(), b"meanwhile");
    })
    .await;
    host.close().await;
    Arc::into_inner(guest).unwrap().close().await;
}

#[tokio::test]
async fn an_oversized_message_is_refused_before_it_leaves() {
    let (host, guest) = channels().await;
    assert!(host.send(&vec![0; MAX_MESSAGE + 1]).await.is_err());
    host.close().await;
    guest.close().await;
}

#[tokio::test]
async fn closing_one_side_ends_the_other_cleanly() {
    let (host, guest) = channels().await;
    within(async {
        host.send(b"last").await.unwrap();
        host.close().await;
        assert_eq!(guest.receive().await.unwrap().unwrap(), b"last");
        assert_eq!(guest.receive().await.unwrap(), None);
    })
    .await;
    guest.close().await;
}

#[tokio::test]
async fn an_aborted_side_is_an_error_not_an_end() {
    let (host, guest) = channels().await;
    host.abort().await;
    assert!(within(guest.receive()).await.is_err());
    guest.close().await;
}

#[tokio::test]
async fn a_side_that_never_opens_a_channel_is_not_taken_for_one() {
    let key = Key::from_bytes([4; 32]);
    let host = IrohTransport::bind(Role::Sender, Relays::Disabled)
        .await
        .unwrap();
    let guest = IrohTransport::bind(Role::Receiver, Relays::Disabled)
        .await
        .unwrap();
    let (host_info, guest_info) = (host.info().await, guest.info().await);
    within(async {
        let (host, guest) = tokio::join!(
            host.connect(&guest_info, &key),
            guest.connect(&host_info, &key)
        );
        let host = host.unwrap();
        let ((), guest) = tokio::join!(host.abort(), guest.unwrap().into_channel());
        assert!(guest.is_err());
    })
    .await;
}

#[tokio::test]
async fn either_side_opens_streams_beside_the_messages() {
    let (host, guest) = channels().await;
    within(async {
        let mut bulk = host.open_stream().await.unwrap();
        let mut back = guest.open_stream().await.unwrap();
        let big = vec![9; 3 * MAX_MESSAGE];
        bulk.write_all(&big).await.unwrap();
        bulk.flush().await.unwrap();
        bulk.shutdown().await.unwrap();
        host.send(b"after the bulk").await.unwrap();
        assert_eq!(guest.receive().await.unwrap().unwrap(), b"after the bulk");
        let mut bulk_in = guest.accept_stream().await.unwrap().unwrap();
        let mut got = Vec::new();
        bulk_in.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, big);
        back.write_all(b"reply").await.unwrap();
        back.shutdown().await.unwrap();
        let (_, mut recv) = host.accept_stream().await.unwrap().unwrap().into_split();
        assert_eq!(recv.read_to_end(64).await.unwrap(), b"reply");
    })
    .await;
    let guest = Arc::new(guest);
    let waiting = tokio::spawn({
        let guest = guest.clone();
        async move { guest.accept_stream().await }
    });
    host.close().await;
    assert!(within(waiting).await.unwrap().unwrap().is_none());
}

#[tokio::test]
async fn an_aborted_side_ends_its_streams_with_an_error() {
    let (host, guest) = channels().await;
    let guest = Arc::new(guest);
    let waiting = tokio::spawn({
        let guest = guest.clone();
        async move { guest.accept_stream().await.map(|s| s.is_some()) }
    });
    host.abort().await;
    assert!(within(waiting).await.unwrap().is_err());
    assert!(within(guest.open_stream()).await.is_err());
}

#[tokio::test]
async fn datagrams_cross_both_ways_and_an_oversized_one_is_refused() {
    let (host, guest) = channels().await;
    let size = host.max_datagram_size().expect("datagrams are on");
    assert!(size >= 1100, "room for a game's packet: {size}");
    within(async {
        // Loopback loses nothing in practice; a few tries cover a datagram sent before the path settled. (The size grows as MTU discovery finds room.)
        let mut got = None;
        for _ in 0..50 {
            host.send_datagram(b"input 7").unwrap();
            if let Ok(datagram) =
                tokio::time::timeout(Duration::from_millis(100), guest.receive_datagram()).await
            {
                got = datagram.unwrap();
                break;
            }
        }
        assert_eq!(got.unwrap(), b"input 7");
        // A game's packet (1,100 bytes) fits any path; the size can change between asking and sending.
        guest.send_datagram(&[9; 1100]).unwrap();
        assert_eq!(host.receive_datagram().await.unwrap().unwrap().len(), 1100);
    })
    .await;
    assert!(host.send_datagram(&vec![0; 70_000]).is_err());
    let closing = tokio::spawn(async move { guest.receive_datagram().await });
    host.close().await;
    assert_eq!(within(closing).await.unwrap().unwrap(), None);
}
