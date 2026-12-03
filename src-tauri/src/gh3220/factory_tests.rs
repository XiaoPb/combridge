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
