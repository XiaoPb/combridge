use super::*;

fn driver() -> Gh3220FactoryDriver {
    let bus = Arc::new(crate::service::event_bus::EventBus::new(16));
    let ble = Arc::new(crate::device::ble::BleManager::new(bus.clone()));
    Gh3220FactoryDriver::new(Arc::new(Gh3220Manager::new(ble, bus, None)))
}

#[tokio::test]
async fn cleanup_failure_keeps_exit_responsibility() {
    let driver = driver();
    driver.mpt_entered.store(true, Ordering::SeqCst);
    let session = MptSession::new(&driver.manager);
    assert!(driver.run_cleanup(true, &session).await.is_err());
    assert!(driver.mpt_entered.load(Ordering::SeqCst));
}

#[tokio::test]
async fn cleanup_without_entering_sends_no_commands() {
    let driver = driver();
    let session = MptSession::new(&driver.manager);
    assert!(driver.run_cleanup(true, &session).await.unwrap().success);
    assert!(!driver.mpt_entered.load(Ordering::SeqCst));
}

#[tokio::test]
async fn cleanup_negative_ack_is_retried_before_run_is_unlocked() {
    use crate::gh3220::mpt::regression_tests::device;
    let device = device(|_| Some(vec![1])).await;
    let driver = Gh3220FactoryDriver::new(device.manager.clone());
    driver.running.store(true, Ordering::SeqCst);
    driver.mpt_entered.store(true, Ordering::SeqCst);
    let session = MptSession::new(&driver.manager);
    assert!(driver.run_cleanup(true, &session).await.is_err());
    assert!(driver.mpt_entered.load(Ordering::SeqCst));
    let result = driver
        .finish(Gh3220FactoryResult::default(), &session)
        .await;
    assert!(
        driver.is_running(),
        "run lock must remain held throughout recovery"
    );
    assert!(result.notes.iter().any(|n| n.contains("恢复尚未确认")));
    tokio::time::timeout(Duration::from_secs(1), async {
        loop {
            let exits = device
                .commands
                .lock()
                .unwrap()
                .iter()
                .filter(|f| {
                    f.cmd == gh_uprotocol::command::WORK_MODE && f.payload == [mpt::WORK_MODE_EXIT]
                })
                .count();
            if exits == 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(
        session.enter().await.is_err(),
        "unconfirmed exit ACK must never satisfy a new enter"
    );
}

/// **核心回归**：`mcu` 模式 + 完全没有 ini 目录，也要能完整跑完一轮。
///
/// 这是产测页「不带 ini 也正常识别」的后端契约。用 loopback 固件桩模拟
/// 六项全部返回契约数量的正常设备。
#[tokio::test]
async fn mcu_run_completes_without_any_ini_dir() {
    use crate::gh3220::mpt::regression_tests::device;

    const ENTER: u8 = mpt::WORK_MODE_ENTER;
    let device = device(move |frame| {
        Some(match frame.cmd {
            // 进/退产测都回 0
            gh_uprotocol::command::WORK_MODE => vec![0],
            mpt::SET_ITEM => vec![0],
            mpt::GET_STATUS => vec![mpt::item::NONE, 0],
            mpt::GET_RESULT => {
                // 按契约返回当前最常见的项：这里统一给 BASE_NOISE 4 通道，
                // 其余项靠 run 循环自身的 item 匹配逻辑走通
                let item = 2u8;
                let mut payload = vec![item, 4u8];
                for value in [40u16, 35, 37, 43] {
                    payload.extend_from_slice(&value.to_le_bytes());
                }
                payload
            }
            _ => vec![0],
        })
    })
    .await;

    let driver = Gh3220FactoryDriver::new(device.manager.clone());
    let config = FactoryThresholdConfig::from_yaml(&mcu_yaml()).unwrap();

    // 一个**不存在**的目录：mcu 模式必须完全忽略它
    let missing = std::env::temp_dir().join("combridge-mpt-no-such-dir");
    let _ = std::fs::remove_dir_all(&missing);

    let result = tokio::time::timeout(
        Duration::from_secs(60),
        driver.run(config, missing.clone()),
    )
    .await
    .expect("mcu 产测不应卡死");

    // 关键点：没有任何「找不到 ini / 目录不存在」类错误
    let joined = result.notes.join(" | ");
    assert!(
        !joined.contains("未找到配置文件") && !joined.contains("测试配置目录不存在"),
        "mcu 模式不应要求 ini，实际 notes: {joined}"
    );
    // 进入过产测模式，并在 Cleanup 退出
    assert!(
        device
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|f| f.cmd == gh_uprotocol::command::WORK_MODE && f.payload == [ENTER]),
        "应下发过进入产测的命令"
    );
}

/// mcu 模式的最小可用 YAML（六项全开，阈值宽松）
fn mcu_yaml() -> String {
    format!(
        "project: \"GH3220\"\nversion: \"1.0\"\nchip: gh3220\ncompute_mode: mcu\ntests:\n{}",
        r#"
  chip_init:
    enabled: true
    mode: 1
    channels: 1
    unit: status
    global_threshold:
      operator: eq
      value: 1
  chip_uid:
    enabled: true
    mode: 2
    channels: 16
    global_threshold:
      operator: present
  base_noise:
    enabled: true
    mode: 4
    channels: 4
    unit: uV
    global_threshold:
      operator: lt
      value: 100
  ppg_noise:
    enabled: true
    mode: 8
    channels: 24
    global_threshold:
      operator: lt
      value: 500
  lpctr:
    enabled: true
    mode: 16
    channels: 24
    global_threshold:
      operator: range
      range: [0, 1000]
  lplctr:
    enabled: true
    mode: 32
    channels: 24
    global_threshold:
      operator: range
      range: [0, 2000]
"#
    )
}

#[test]
fn final_evaluation_preserves_failed_uid_or_cleanup_steps() {
    let config =
        FactoryThresholdConfig::from_yaml("project: GH3220\nversion: '1.0'\ntests: {}\n").unwrap();
    for step in ["uuid", "cleanup"] {
        let mut result = Gh3220FactoryResult {
            chip_init_status: CHIP_INIT_STATUS_OK,
            steps: vec![Gh3220StepResult {
                step: step.to_string(),
                success: false,
                message: "failed".to_string(),
                data: vec![],
                timestamp: 0,
            }],
            ..Default::default()
        };
        evaluate_all(&config, &mut result);
        assert_eq!(
            result.overall_result, "FAIL",
            "{step} failure must survive final evaluation"
        );
    }
}
