//! Regression tests use the real manager/session over a loopback firmware peer.
use super::super::types::{Gh3220LinkConfig, Gh3220LinkKind};
use super::*;
use gh_uprotocol::{Frame, FrameDecoder};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) struct Device {
    pub(crate) manager: Arc<Gh3220Manager>,
    pub(crate) commands: Arc<Mutex<Vec<Frame>>>,
    peer: tokio::task::JoinHandle<()>,
}
impl Drop for Device {
    fn drop(&mut self) {
        self.peer.abort();
    }
}
pub(crate) async fn device(reply: impl Fn(&Frame) -> Option<Vec<u8>> + Send + 'static) -> Device {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let commands = Arc::new(Mutex::new(Vec::new()));
    let received = commands.clone();
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut decoder = FrameDecoder::new();
        let mut bytes = [0; 512];
        while let Ok(n) = socket.read(&mut bytes).await {
            if n == 0 {
                break;
            }
            for frame in decoder.push(&bytes[..n]) {
                received.lock().unwrap().push(frame.clone());
                if let Some(payload) = reply(&frame) {
                    if socket
                        .write_all(&Frame::new(frame.cmd, payload).encode().unwrap())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    });
    let bus = Arc::new(crate::service::event_bus::EventBus::new(16));
    let ble = Arc::new(crate::device::ble::BleManager::new(bus.clone()));
    let manager = Arc::new(Gh3220Manager::new(ble, bus, None));
    manager.set_debug_tcp_enabled(true);
    manager
        .connect(Gh3220LinkConfig {
            kind: Gh3220LinkKind::Tcp,
            address,
            write_uuid: None,
            notify_uuid: None,
            mtu: None,
        })
        .await
        .unwrap();
    Device {
        manager,
        commands,
        peer,
    }
}
fn result_payload(item: u8, n: usize) -> Vec<u8> {
    let mut payload = vec![item, n as u8];
    for value in 0..n {
        payload.extend_from_slice(&(value as u16).to_le_bytes());
    }
    payload
}

#[test]
fn result_metadata_and_empty_detection() {
    assert!(MptResult {
        item: mpt::item::NONE,
        values: vec![]
    }
    .is_empty());
    assert!(MptResult {
        item: mpt::item::BASE_NOISE,
        values: vec![]
    }
    .is_empty());
    let result = MptResult {
        item: mpt::item::PPG_NOISE,
        values: vec![1; 24],
    };
    assert!(!result.is_empty());
    assert_eq!(result.item_name(), Some("ppg_noise"));
}

#[tokio::test]
async fn work_mode_rejects_empty_extra_and_negative_acks() {
    for ack in [vec![], vec![0, 0], vec![1], vec![0xff]] {
        let d = device(move |_| Some(ack.clone())).await;
        assert!(MptSession::new(&d.manager).enter().await.is_err());
    }
}

#[tokio::test]
async fn set_and_stop_reject_malformed_or_negative_acks() {
    for ack in [vec![], vec![0, 0], vec![1], vec![0xff]] {
        let d = device(move |_| Some(ack.clone())).await;
        let session = MptSession::new(&d.manager);
        assert!(session.run_item(mpt::item::CHIP_INIT).await.is_err());
        assert!(session.stop_item().await.is_err());
    }
}

#[tokio::test]
async fn result_requires_complete_contract_count_for_every_item() {
    for (item, count) in [(0, 1usize), (1, 16), (2, 4), (3, 24), (4, 24), (5, 24)] {
        for actual in [0, count - 1, count + 1] {
            let d = device(move |_| Some(result_payload(item, actual))).await;
            assert!(
                MptSession::new(&d.manager).get_result().await.is_err(),
                "item {item} count {actual}"
            );
        }
        let d = device(move |_| Some(result_payload(item, count))).await;
        assert_eq!(
            MptSession::new(&d.manager)
                .get_result()
                .await
                .unwrap()
                .values
                .len(),
            count
        );
    }
}

#[tokio::test]
async fn result_rejects_trailing_bytes_and_status_rejects_invalid_running() {
    let d = device(|frame| {
        Some(if frame.cmd == mpt::GET_STATUS {
            vec![0, 2]
        } else {
            vec![0, 1, 1, 0, 99]
        })
    })
    .await;
    let session = MptSession::new(&d.manager);
    assert!(session.get_result().await.is_err());
    assert!(session.get_status().await.is_err());
}

#[tokio::test]
async fn instant_items_collect_without_sampling_floor() {
    for (item, n) in [(0, 1), (1, 16)] {
        let d = device(move |frame| {
            Some(match frame.cmd {
                mpt::SET_ITEM => vec![0],
                mpt::GET_STATUS => vec![mpt::item::NONE, 0],
                mpt::GET_RESULT => result_payload(item, n),
                _ => vec![0],
            })
        })
        .await;
        let cancel = AtomicBool::new(false);
        let result = tokio::time::timeout(
            Duration::from_millis(500),
            MptSession::new(&d.manager).run_and_collect(item, &cancel),
        )
        .await;
        assert!(result.is_ok(), "instant item incurred sampling floor");
        assert_eq!(result.unwrap().unwrap().values.len(), n);
    }
}

#[tokio::test]
async fn cancellation_before_start_sends_no_set_item() {
    let d = device(|_| Some(vec![0])).await;
    let cancel = AtomicBool::new(true);
    assert!(MptSession::new(&d.manager)
        .run_and_collect(0, &cancel)
        .await
        .is_err());
    assert!(!d
        .commands
        .lock()
        .unwrap()
        .iter()
        .any(|f| f.cmd == mpt::SET_ITEM));
}

#[tokio::test]
async fn cancelled_status_and_result_requests_return_promptly() {
    for result_phase in [false, true] {
        let d = device(|_| None).await;
        let session = MptSession::new(&d.manager);
        let cancel = AtomicBool::new(false);
        let change = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel.store(true, Ordering::SeqCst);
        };
        let operation = async {
            if result_phase {
                session
                    .wait_for_result(0, &cancel, Instant::now() + Duration::from_secs(3))
                    .await
                    .map(|_| ())
            } else {
                session.wait_until_idle(0, &cancel).await
            }
        };
        let (_, result) = tokio::time::timeout(Duration::from_millis(300), async {
            tokio::join!(change, operation)
        })
        .await
        .expect("cancel must interrupt an in-flight query");
        assert!(result.unwrap_err().to_string().contains("用户中止"));
    }
}

#[tokio::test]
async fn result_deadline_bounds_inflight_request_and_prevents_post_deadline_send() {
    let d = device(|_| None).await;
    let session = MptSession::new(&d.manager);
    let cancel = AtomicBool::new(false);
    let result = tokio::time::timeout(
        Duration::from_millis(350),
        session.wait_for_result(0, &cancel, Instant::now() + Duration::from_millis(60)),
    )
    .await
    .expect("result query must respect remaining deadline");
    assert!(matches!(
        result,
        Err(Gh3220Error::Timeout {
            cmd: mpt::GET_RESULT
        })
    ));
    let count = d.commands.lock().unwrap().len();
    assert!(matches!(
        session.wait_for_result(0, &cancel, Instant::now()).await,
        Err(Gh3220Error::Timeout { .. })
    ));
    assert_eq!(d.commands.lock().unwrap().len(), count);
}

#[tokio::test]
async fn unpublished_result_retries_but_other_item_is_never_accepted() {
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = attempts.clone();
    let d = device(move |_| {
        Some(if seen.fetch_add(1, Ordering::SeqCst) == 0 {
            vec![mpt::item::NONE, 0]
        } else {
            result_payload(0, 1)
        })
    })
    .await;
    let session = MptSession::new(&d.manager);
    let cancel = AtomicBool::new(false);
    let result = session
        .wait_for_result(0, &cancel, Instant::now() + Duration::from_millis(500))
        .await
        .unwrap();
    assert_eq!(result.item, 0);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);

    let d = device(|_| Some(result_payload(1, 16))).await;
    assert!(MptSession::new(&d.manager)
        .wait_for_result(0, &cancel, Instant::now() + Duration::from_millis(500))
        .await
        .is_err());
}

#[tokio::test]
async fn session_and_drop_compensation_do_not_follow_reconnection() {
    let d = device(|_| Some(vec![0])).await;
    let old_session = MptSession::new(&d.manager);
    let guard = MptGuard::enter(&d.manager).await.unwrap();
    d.manager.disconnect().await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    d.manager
        .connect(Gh3220LinkConfig {
            kind: Gh3220LinkKind::Tcp,
            address,
            write_uuid: None,
            notify_uuid: None,
            mtu: None,
        })
        .await
        .unwrap();
    let (mut new_socket, _) = listener.accept().await.unwrap();
    assert!(matches!(
        old_session.run_item(0).await,
        Err(Gh3220Error::Disconnected)
    ));
    drop(guard);
    let mut byte = [0];
    assert!(
        tokio::time::timeout(Duration::from_millis(80), new_socket.read(&mut byte))
            .await
            .is_err(),
        "old MPT cleanup must not write to replacement connection"
    );
}

#[tokio::test]
async fn work_mode_requires_an_ack_instead_of_assuming_silent_success() {
    let d = device(|_| None).await;
    assert!(matches!(
        MptSession::new(&d.manager).enter().await,
        Err(Gh3220Error::Timeout {
            cmd: command::WORK_MODE
        })
    ));
}

#[tokio::test]
async fn cancellation_during_polling_attempts_stop_and_preserves_cancellation_error() {
    let d = device(|frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![0]),
        mpt::GET_STATUS => Some(vec![mpt::item::BASE_NOISE, 1]),
        _ => None,
    })
    .await;
    let cancel = AtomicBool::new(false);
    let change = async {
        loop {
            if d.commands
                .lock()
                .unwrap()
                .iter()
                .any(|f| f.cmd == mpt::GET_STATUS)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        cancel.store(true, Ordering::SeqCst);
    };
    let operation = MptSession::new(&d.manager);
    let (_, result) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(
            change,
            operation.run_and_collect(mpt::item::BASE_NOISE, &cancel)
        )
    })
    .await
    .expect("STOP must remain bounded by its command timeout");
    assert!(d
        .commands
        .lock()
        .unwrap()
        .iter()
        .any(|f| f.cmd == mpt::STOP_ITEM));
    assert!(result.unwrap_err().to_string().contains("用户中止"));
}

#[tokio::test]
async fn target_item_with_running_zero_is_not_completion() {
    let d = device(|_| Some(vec![mpt::item::CHIP_INIT, 0])).await;
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        MptSession::new(&d.manager)
            .wait_idle(0, &cancel, Instant::now() + Duration::from_millis(60))
            .await,
        Err(Gh3220Error::Timeout {
            cmd: mpt::GET_STATUS
        })
    ));
}

#[tokio::test]
async fn cancelled_inflight_query_still_allows_stop_and_exit_recovery() {
    let d = device(|frame| match frame.cmd {
        mpt::GET_STATUS => None,
        _ => Some(vec![0]),
    })
    .await;
    let session = MptSession::new(&d.manager);
    let cancel = AtomicBool::new(false);
    let change = async {
        loop {
            if d.commands
                .lock()
                .unwrap()
                .iter()
                .any(|f| f.cmd == mpt::GET_STATUS)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        cancel.store(true, Ordering::SeqCst);
    };
    let (_, result) = tokio::time::timeout(Duration::from_millis(500), async {
        tokio::join!(change, session.run_and_collect(0, &cancel))
    })
    .await
    .expect("cancel should interrupt the status request and allow recovery ACK");
    assert!(result.unwrap_err().to_string().contains("用户中止"));
    assert!(d
        .commands
        .lock()
        .unwrap()
        .iter()
        .any(|f| f.cmd == mpt::STOP_ITEM));
    session
        .exit()
        .await
        .expect("uncertain query must still permit different-command EXIT recovery");
}

#[tokio::test]
async fn query_and_stop_use_zero_length_payloads() {
    let d = device(|frame| {
        Some(match frame.cmd {
            mpt::GET_STATUS => vec![mpt::item::NONE, 0],
            mpt::GET_RESULT => vec![mpt::item::NONE, 0],
            _ => vec![0],
        })
    })
    .await;
    let session = MptSession::new(&d.manager);
    session.stop_item().await.unwrap();
    session.get_status().await.unwrap();
    session.get_result().await.unwrap();
    assert!(d
        .commands
        .lock()
        .unwrap()
        .iter()
        .all(|f| f.payload.is_empty()));
}

#[tokio::test]
async fn guard_compensates_failed_enter_and_failed_exit() {
    for fail_enter in [true, false] {
        let d = device(move |frame| {
            Some(if frame.payload == [mpt::WORK_MODE_ENTER] && !fail_enter {
                vec![0]
            } else {
                vec![1]
            })
        })
        .await;
        let entered = MptGuard::enter(&d.manager).await;
        if fail_enter {
            assert!(entered.is_err());
        } else {
            assert!(entered.unwrap().exit().await.is_err());
        }
        tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                let exits = d
                    .commands
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|f| f.cmd == command::WORK_MODE && f.payload == [mpt::WORK_MODE_EXIT])
                    .count();
                if exits >= if fail_enter { 1 } else { 2 } {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("failed transition must leave guard armed for compensation");
    }
}
