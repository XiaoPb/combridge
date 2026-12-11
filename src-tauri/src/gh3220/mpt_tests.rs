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
    // 宽松解析：任何自洽的 `[item][n][n×u16]` 都能读出来（数量问题交给契约校验）
    for (item, count) in [(0, 1usize), (1, 16), (2, 4), (3, 24), (4, 24), (5, 24)] {
        for actual in [0, count - 1, count + 1] {
            let d = device(move |_| Some(result_payload(item, actual))).await;
            let parsed = MptSession::new(&d.manager).get_result().await;
            assert!(parsed.is_ok(), "item {item} count {actual} 应能解析");
            // 但契约校验必须拒绝
            let result = parsed.unwrap();
            if actual == count {
                assert!(MptSession::validate_contract(item, &result).is_ok());
            } else {
                assert!(
                    matches!(
                        MptSession::validate_contract(item, &result),
                        Err(MptItemError::ResultCountMismatch { .. })
                    ),
                    "item {item} count {actual} 应报数量不符"
                );
            }
        }
    }
}

/// 真机 LPLCTR 会返回 `n=0`：必须能区分出「数量不符」而不是「协议错误」。
#[tokio::test]
async fn zero_count_result_is_count_mismatch_not_protocol_error() {
    let d = device(|_| Some(result_payload(mpt::item::LPLCTR, 0))).await;
    let result = MptSession::new(&d.manager).get_result().await.unwrap();
    assert_eq!(result.item, mpt::item::LPLCTR);
    assert!(result.values.is_empty());
    match MptSession::validate_contract(mpt::item::LPLCTR, &result) {
        Err(MptItemError::ResultCountMismatch { expected, actual }) => {
            assert_eq!((expected, actual), (24, 0));
        }
        other => panic!("应报数量不符，实际 {other:?}"),
    }
}

/// `item=0xFF` 且 `n>0`：旧实现报「包含多余字节」，现在按「未发布」处理。
#[tokio::test]
async fn unpublished_result_with_payload_is_not_a_protocol_error() {
    let d = device(|_| Some(result_payload(mpt::item::NONE, 4))).await;
    let result = MptSession::new(&d.manager).get_result().await.unwrap();
    assert_eq!(result.item, mpt::item::NONE);
    assert!(matches!(
        MptSession::validate_contract(mpt::item::BASE_NOISE, &result),
        Err(MptItemError::ResultUnpublished)
    ));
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

    // 其它测项的结果可以读出来，但**绝不能归入本项** —— 由契约校验拒绝。
    // （解析层现在保持宽松：`0xFF, n>0` 这类真实回包不再被当成协议错误。）
    let d = device(|_| Some(result_payload(1, 16))).await;
    let other = MptSession::new(&d.manager)
        .wait_for_result(0, &cancel, Instant::now() + Duration::from_millis(500))
        .await
        .unwrap();
    assert_eq!(other.item, 1);
    assert!(matches!(
        MptSession::validate_contract(0, &other),
        Err(MptItemError::ResultItemMismatch { got: 1 })
    ));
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

/// `0x81`/`0x82`/`0x83` 都必须带 1 字节占位：固件 `gh3220_frame.c` 丢弃
/// `payload_len == 0` 的帧（真机实测）。以前 `stop_item` 手写了空 payload，
/// 导致中止/清理从未真正下发到固件。
#[tokio::test]
async fn query_and_stop_use_placeholder_payloads() {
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
    let commands = d.commands.lock().unwrap();
    for frame in commands.iter() {
        assert_eq!(
            frame.payload,
            vec![0x00],
            "0x{:02X} 必须带 1 字节占位，实际 {:?}",
            frame.cmd,
            frame.payload
        );
    }
    // 具体到 STOP_ITEM：必须真的发出去
    assert!(commands.iter().any(|f| f.cmd == mpt::STOP_ITEM));
}

/// 失败后必须补发 `0x82`：不然固件停在采样状态，下一项的数值全部不可信。
///
/// 旧实现只在 `cancel` 时补停，超时/协议错路径直接返回。
#[tokio::test]
async fn failure_always_attempts_stop_with_placeholder() {
    // 0x80 正常 ACK，但 0x83 永远说"仍在 running"→ 必定 idle 超时
    let d = device(|frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![0]),
        mpt::GET_STATUS => Some(vec![mpt::item::BASE_NOISE, 1]),
        mpt::STOP_ITEM => Some(vec![0]),
        _ => None,
    })
    .await;
    let cancel = AtomicBool::new(false);
    let outcome = MptSession::new(&d.manager)
        .run_item_tracked(mpt::item::BASE_NOISE, &cancel)
        .await;
    assert!(
        matches!(outcome, Err(MptItemError::IdleTimeout { .. })),
        "应报 IDLE_TIMEOUT，实际 {outcome:?}"
    );

    let commands = d.commands.lock().unwrap();
    let stops: Vec<_> = commands
        .iter()
        .filter(|f| f.cmd == mpt::STOP_ITEM)
        .collect();
    assert!(!stops.is_empty(), "超时后必须补发 0x82，实际未发送");
    for frame in stops {
        assert_eq!(frame.payload, vec![0x00], "0x82 必须带占位字节");
    }
}

/// `0x80` 被拒绝时不需要补停（设备明确没启动），但要给出专用判定码。
#[tokio::test]
async fn rejected_set_item_reports_dedicated_code_without_stop() {
    let d = device(|frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![1]),
        _ => None,
    })
    .await;
    let cancel = AtomicBool::new(false);
    let outcome = MptSession::new(&d.manager)
        .run_item_tracked(mpt::item::PPG_NOISE, &cancel)
        .await;
    assert!(
        matches!(outcome, Err(MptItemError::SetItemRejected { status: 1 })),
        "应报 SET_ITEM_REJECTED，实际 {outcome:?}"
    );
    assert!(!d
        .commands
        .lock()
        .unwrap()
        .iter()
        .any(|f| f.cmd == mpt::STOP_ITEM));
}

/// 结果一直不发布（永远 0xFF）→ RESULT_UNPUBLISHED，而不是笼统的协议错误。
#[tokio::test]
async fn unpublished_result_maps_to_dedicated_code() {
    let d = device(|frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![0]),
        mpt::GET_STATUS => Some(vec![mpt::item::NONE, 0]),
        mpt::GET_RESULT => Some(vec![mpt::item::NONE, 0]),
        _ => Some(vec![0]),
    })
    .await;
    let cancel = AtomicBool::new(false);
    let outcome = MptSession::new(&d.manager)
        .run_item_tracked(mpt::item::CHIP_INIT, &cancel)
        .await;
    assert!(
        matches!(outcome, Err(MptItemError::ResultUnpublished)),
        "应报 RESULT_UNPUBLISHED，实际 {outcome:?}"
    );
}

/// `0x83` 回的是别的测项：继续等，不判错（设备可能残留上一项状态）。
#[tokio::test]
async fn idle_tolerates_other_item_then_succeeds() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let d = device(move |frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![0]),
        mpt::GET_STATUS => Some(if seen.fetch_add(1, Ordering::SeqCst) < 2 {
            vec![mpt::item::CHIP_UID, 1] // 残留的上一项状态
        } else {
            vec![mpt::item::NONE, 0]
        }),
        mpt::GET_RESULT => Some(result_payload(mpt::item::BASE_NOISE, 4)),
        _ => Some(vec![0]),
    })
    .await;
    let cancel = AtomicBool::new(false);
    let outcome = MptSession::new(&d.manager)
        .run_item_tracked(mpt::item::BASE_NOISE, &cancel)
        .await
        .expect("残留其它测项状态不应导致失败");
    assert_eq!(outcome.result.values.len(), 4);
    assert!(outcome.contract_error.is_none());
    assert!(outcome.sampling_ms > 0, "应记录采样耗时");
}

/// 真机 LPLCTR 返回 `n=0`：数值仍要返回（可落盘），但契约校验必须报出来。
#[tokio::test]
async fn zero_channel_item_returns_values_with_contract_error() {
    let d = device(|frame| match frame.cmd {
        mpt::SET_ITEM => Some(vec![0]),
        mpt::GET_STATUS => Some(vec![mpt::item::NONE, 0]),
        mpt::GET_RESULT => Some(result_payload(mpt::item::LPLCTR, 0)),
        _ => Some(vec![0]),
    })
    .await;
    let cancel = AtomicBool::new(false);
    let outcome = MptSession::new(&d.manager)
        .run_item_tracked(mpt::item::LPLCTR, &cancel)
        .await
        .expect("结果已发布，读取本身应成功");
    assert!(outcome.result.values.is_empty());
    match outcome.contract_error {
        Some(MptItemError::ResultCountMismatch { expected, actual }) => {
            assert_eq!((expected, actual), (24, 0));
        }
        other => panic!("应报数量不符，实际 {other:?}"),
    }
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
