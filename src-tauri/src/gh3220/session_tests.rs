use super::*;
use crate::device::ble::BleManager;
use crate::gh3220::types::{Gh3220LinkConfig, Gh3220LinkKind};
use crate::service::event_bus::EventBus;
use gh_uprotocol::{command, mpt, FrameDecoder};
use tokio::io::AsyncReadExt;

async fn connected() -> (Arc<Session>, tokio::net::TcpStream) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bus = Arc::new(EventBus::new(16));
    let config = Gh3220LinkConfig {
        kind: Gh3220LinkKind::Tcp,
        address: listener.local_addr().unwrap().to_string(),
        write_uuid: None,
        notify_uuid: None,
        mtu: None,
    };
    let conn = Gh3220Link::connect(&config, Arc::new(BleManager::new(bus)), true)
        .await
        .unwrap();
    let (peer, _) = listener.accept().await.unwrap();
    (Arc::new(Session::new(Arc::new(conn.link))), peer)
}

async fn sent(peer: &mut tokio::net::TcpStream) -> Frame {
    tokio::time::timeout(Duration::from_secs(1), async {
        let mut decoder = FrameDecoder::new();
        let mut bytes = [0; 256];
        loop {
            let n = peer.read(&mut bytes).await.unwrap();
            assert_ne!(n, 0);
            if let Some(frame) = decoder.push(&bytes[..n]).into_iter().next() {
                return frame;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn cancelled_request_releases_pending_and_allows_coordinated_stop() {
    let (session, mut peer) = connected().await;
    let task = tokio::spawn({
        let session = session.clone();
        async move { session.request(mpt::GET_STATUS, vec![]).await }
    });
    assert_eq!(sent(&mut peer).await.cmd, mpt::GET_STATUS);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(!session.dispatch(Frame::new(mpt::GET_STATUS, vec![0xFF, 0])));
    let stop = tokio::spawn({
        let session = session.clone();
        async move { session.request(mpt::STOP_ITEM, vec![]).await }
    });
    assert_eq!(sent(&mut peer).await.cmd, mpt::STOP_ITEM);
    assert!(session.dispatch(Frame::new(mpt::STOP_ITEM, vec![0])));
    assert_eq!(stop.await.unwrap().unwrap().payload, vec![0]);
    assert!(
        session.request(mpt::GET_STATUS, vec![]).await.is_err(),
        "cancelled command requires reconnect"
    );
}

#[tokio::test]
async fn timeout_rejects_same_command_and_only_allows_recovery() {
    let (session, mut peer) = connected().await;
    assert!(matches!(
        session
            .request_with_timeout(mpt::GET_RESULT, vec![], Duration::from_millis(20))
            .await,
        Err(Gh3220Error::Timeout { .. })
    ));
    assert_eq!(sent(&mut peer).await.cmd, mpt::GET_RESULT);
    assert!(!session.dispatch(Frame::new(mpt::GET_RESULT, vec![0, 1, 1, 0])));
    assert!(session.request(mpt::GET_RESULT, vec![]).await.is_err());
    assert!(session.request(mpt::SET_ITEM, vec![1]).await.is_err());
    let exit = tokio::spawn({
        let session = session.clone();
        async move {
            session
                .request(command::WORK_MODE, vec![mpt::WORK_MODE_EXIT])
                .await
        }
    });
    assert_eq!(sent(&mut peer).await.payload, vec![mpt::WORK_MODE_EXIT]);
    session.dispatch(Frame::new(command::WORK_MODE, vec![0]));
    assert!(exit.await.unwrap().is_ok());
}

#[tokio::test]
async fn queued_request_uses_original_deadline() {
    let (session, mut peer) = connected().await;
    let task = tokio::spawn({
        let session = session.clone();
        async move { session.request(mpt::GET_STATUS, vec![]).await }
    });
    sent(&mut peer).await;
    let result = tokio::time::timeout(
        Duration::from_millis(150),
        session.request_with_timeout(mpt::GET_RESULT, vec![], Duration::from_millis(30)),
    )
    .await;
    session.close();
    assert!(matches!(
        task.await.unwrap(),
        Err(Gh3220Error::Disconnected)
    ));
    assert!(matches!(
        result,
        Ok(Err(Gh3220Error::Timeout {
            cmd: mpt::GET_RESULT
        }))
    ));
}

#[tokio::test]
async fn closed_session_drops_old_ack_and_cannot_satisfy_new_session() {
    let (old, mut old_peer) = connected().await;
    let task = tokio::spawn({
        let old = old.clone();
        async move { old.request(mpt::GET_RESULT, vec![]).await }
    });
    sent(&mut old_peer).await;
    old.close();
    assert!(matches!(
        task.await.unwrap(),
        Err(Gh3220Error::Disconnected)
    ));
    let (new, mut new_peer) = connected().await;
    let task = tokio::spawn({
        let new = new.clone();
        async move { new.request(mpt::GET_RESULT, vec![]).await }
    });
    sent(&mut new_peer).await;
    assert!(!old.dispatch(Frame::new(mpt::GET_RESULT, vec![0, 1, 1, 0])));
    assert!(!task.is_finished());
    assert!(new.dispatch(Frame::new(mpt::GET_RESULT, vec![0, 1, 2, 0])));
    assert_eq!(task.await.unwrap().unwrap().payload, vec![0, 1, 2, 0]);
}
