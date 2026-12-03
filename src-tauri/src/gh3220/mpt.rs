//! GH3220 固件产测会话。每项由成功的 SET_ITEM ACK 开始，固件同时清除旧结果；
//! 随后等待状态空闲，再读取匹配测项且数量完整的结果。
//!
//! 当前协议要求 WORK_MODE、SET_ITEM、STOP_ITEM 都返回单字节状态 ACK。
//! 缺包、非法包和非零状态均为失败，不对旧固件的静默行为做探测或兼容。

use std::future::Future;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gh_uprotocol::{cmd, command, mpt, Frame};
use tokio::time::Instant;

use super::manager::Gh3220Manager;
use super::session::Session;
use super::types::Gh3220Error;

const POLL_INTERVAL_MS: u64 = 100;
const CANCEL_POLL_MS: u64 = 10;
const COMPLETE_MARGIN_MS: u64 = 1_200;
const SET_ITEM_TIMEOUT_MS: u64 = 6_000;
const RESULT_POLL_MAX_MS: u64 = 2_000;
const MPT_QUERY_TIMEOUT_MS: u64 = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MptResult {
    /// 测项编号；0xFF 表示尚未发布结果。
    pub item: u8,
    pub values: Vec<u16>,
}

impl MptResult {
    pub fn is_empty(&self) -> bool {
        self.item == mpt::item::NONE || self.values.is_empty()
    }

    pub fn item_name(&self) -> Option<&'static str> {
        mpt::item_name(self.item)
    }
}

/// 创建时固定连接，整轮请求和退出补救均不会跟随 manager 的重连。
/// 构造只借用 manager，不分配探测状态，也不执行 I/O。
pub struct MptSession<'a> {
    session: Result<Arc<Session>, Gh3220Error>,
    _manager: PhantomData<&'a Gh3220Manager>,
}

impl<'a> MptSession<'a> {
    pub fn new(manager: &'a Gh3220Manager) -> Self {
        Self {
            session: manager.mpt_session(),
            _manager: PhantomData,
        }
    }

    fn connection(&self) -> Result<&Arc<Session>, Gh3220Error> {
        self.session.as_ref().map_err(Clone::clone)
    }

    async fn request(&self, req: cmd::Request, timeout_ms: u64) -> Result<Vec<u8>, Gh3220Error> {
        Ok(self
            .connection()?
            .request_with_timeout(req.cmd, req.payload, Duration::from_millis(timeout_ms))
            .await?
            .payload)
    }

    fn ack(payload: &[u8], cmd: u8) -> Result<u8, Gh3220Error> {
        if payload.len() != 1 {
            return Err(Gh3220Error::Protocol(format!(
                "MPT 0x{cmd:02X} ACK 长度应为 1，实际 {}",
                payload.len()
            )));
        }
        match payload[0] {
            0 => Ok(0),
            code => Err(Gh3220Error::Status { code }),
        }
    }

    async fn send_work_mode(&self, mode: u8) -> Result<(), Gh3220Error> {
        let payload = self
            .request(cmd::Request::mpt_work_mode(mode), MPT_QUERY_TIMEOUT_MS)
            .await?;
        Self::ack(&payload, command::WORK_MODE)?;
        tracing::info!(mode, "[gh3220 mpt] 工作模式切换已确认");
        Ok(())
    }

    pub async fn enter(&self) -> Result<(), Gh3220Error> {
        self.send_work_mode(mpt::WORK_MODE_ENTER).await
    }

    pub async fn exit(&self) -> Result<(), Gh3220Error> {
        self.send_work_mode(mpt::WORK_MODE_EXIT).await
    }

    pub async fn exit_unconfirmed(&self) -> Result<(), Gh3220Error> {
        Self::send_exit_unconfirmed(self.connection()?).await
    }

    async fn send_exit_unconfirmed(session: &Session) -> Result<(), Gh3220Error> {
        let frame = Frame::new(command::WORK_MODE, vec![mpt::WORK_MODE_EXIT]);
        tokio::time::timeout(
            Duration::from_millis(MPT_QUERY_TIMEOUT_MS),
            session.send(&frame),
        )
        .await
        .map_err(|_| Gh3220Error::Timeout {
            cmd: command::WORK_MODE,
        })?
    }

    /// 同步上下文的尽力退出；仅向本轮仍开放的 Session 发送，不宣称设备已恢复。
    pub fn exit_now(&self) {
        let Ok(session) = self.connection().cloned() else {
            return;
        };
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("[gh3220 mpt] 无运行时，无法投递退出补救");
            return;
        };
        session.quarantine_command(command::WORK_MODE);
        handle.spawn(async move {
            match Self::send_exit_unconfirmed(&session).await {
                Ok(()) => tracing::warn!("[gh3220 mpt] 已发送退出补救，尚未确认设备恢复"),
                Err(e) => tracing::warn!(error = %e, "[gh3220 mpt] 退出补救发送失败"),
            }
        });
    }

    /// 成功 ACK 表示本项配置和启动完成，旧结果已被固件清空。
    pub async fn run_item(&self, item: u8) -> Result<u8, Gh3220Error> {
        expected_count(item)?;
        let payload = self
            .request(cmd::Request::mpt_set_item(item), SET_ITEM_TIMEOUT_MS)
            .await?;
        Self::ack(&payload, mpt::SET_ITEM)
    }

    pub async fn stop_item(&self) -> Result<u8, Gh3220Error> {
        let payload = self
            .request(
                cmd::Request::new(mpt::STOP_ITEM, Vec::new()),
                MPT_QUERY_TIMEOUT_MS,
            )
            .await?;
        Self::ack(&payload, mpt::STOP_ITEM)
    }

    pub async fn get_status(&self) -> Result<(u8, bool), Gh3220Error> {
        let payload = self
            .request(
                cmd::Request::new(mpt::GET_STATUS, Vec::new()),
                MPT_QUERY_TIMEOUT_MS,
            )
            .await?;
        if payload.len() != 2
            || payload[1] > 1
            || (payload[0] != mpt::item::NONE && expected_count(payload[0]).is_err())
            || (payload[0] == mpt::item::NONE && payload[1] != 0)
        {
            return Err(Gh3220Error::Protocol("MPT 状态回包非法".to_string()));
        }
        Ok((payload[0], payload[1] == 1))
    }

    pub async fn get_result(&self) -> Result<MptResult, Gh3220Error> {
        let payload = self
            .request(
                cmd::Request::new(mpt::GET_RESULT, Vec::new()),
                MPT_QUERY_TIMEOUT_MS,
            )
            .await?;
        let (item, values) = cmd::parse_mpt_result(&payload)?;
        if payload.len() != 2 + values.len() * 2 {
            return Err(Gh3220Error::Protocol("MPT 结果包含多余字节".to_string()));
        }
        let count = if item == mpt::item::NONE {
            0
        } else {
            expected_count(item)?
        };
        if values.len() != count {
            return Err(Gh3220Error::Protocol(format!(
                "MPT item {item} 结果数量应为 {count}，实际 {}；请检查固件产测采样和结果发布",
                values.len()
            )));
        }
        Ok(MptResult { item, values })
    }

    /// deadline 包括查询、排队和轮询等待，取消在所有等待阶段都能被观察到。
    async fn bounded<T>(
        future: impl Future<Output = Result<T, Gh3220Error>>,
        cancel: &AtomicBool,
        deadline: Instant,
        cmd: u8,
    ) -> Result<T, Gh3220Error> {
        if cancel.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        if Instant::now() >= deadline {
            return Err(Gh3220Error::Timeout { cmd });
        }
        let cancellation = async {
            loop {
                if cancel.load(Ordering::SeqCst) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(CANCEL_POLL_MS)).await;
            }
        };
        let value = tokio::select! {
            biased;
            _ = cancellation => return Err(cancelled()),
            _ = tokio::time::sleep_until(deadline) => return Err(Gh3220Error::Timeout { cmd }),
            result = future => result?,
        };
        if cancel.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        if Instant::now() >= deadline {
            return Err(Gh3220Error::Timeout { cmd });
        }
        Ok(value)
    }

    async fn poll_delay(
        cancel: &AtomicBool,
        deadline: Instant,
        cmd: u8,
    ) -> Result<(), Gh3220Error> {
        Self::bounded(
            async {
                tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
                Ok(())
            },
            cancel,
            deadline,
            cmd,
        )
        .await
    }

    pub async fn wait_until_idle(&self, item: u8, cancel: &AtomicBool) -> Result<(), Gh3220Error> {
        let duration = mpt::sampling_duration_ms(item)
            .ok_or_else(|| Gh3220Error::Invalid(format!("未知 MPT 测项 {item}")))?;
        self.wait_idle(
            item,
            cancel,
            Instant::now() + Duration::from_millis(duration + COMPLETE_MARGIN_MS),
        )
        .await
    }

    async fn wait_idle(
        &self,
        item: u8,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<(), Gh3220Error> {
        loop {
            let (status_item, running) =
                Self::bounded(self.get_status(), cancel, deadline, mpt::GET_STATUS).await?;
            if status_item != item && status_item != mpt::item::NONE {
                return Err(Gh3220Error::Protocol(format!(
                    "MPT 状态属于 item {status_item}，预期 {item}"
                )));
            }
            if !running && status_item == mpt::item::NONE {
                return Ok(());
            }
            Self::poll_delay(cancel, deadline, mpt::GET_STATUS).await?;
        }
    }

    async fn wait_for_result(
        &self,
        item: u8,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<MptResult, Gh3220Error> {
        loop {
            let result =
                Self::bounded(self.get_result(), cancel, deadline, mpt::GET_RESULT).await?;
            if result.item == item {
                return Ok(result);
            }
            // NONE 表示本轮尚未发布；其他测项绝不能归入本项。
            if result.item != mpt::item::NONE {
                return Err(Gh3220Error::Protocol(format!(
                    "MPT 结果属于 item {}，预期 {item}",
                    result.item
                )));
            }
            Self::poll_delay(cancel, deadline, mpt::GET_RESULT).await?;
        }
    }

    pub async fn run_and_collect(
        &self,
        item: u8,
        cancel: &AtomicBool,
    ) -> Result<MptResult, Gh3220Error> {
        expected_count(item)?;
        if cancel.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        let name = mpt::item_name(item).unwrap_or("unknown");
        tracing::info!(item, name, "[gh3220 mpt] 启动测项");
        let duration = mpt::sampling_duration_ms(item).unwrap_or(0);
        let start = Instant::now();
        let total_deadline = start
            + Duration::from_millis(
                SET_ITEM_TIMEOUT_MS + duration + COMPLETE_MARGIN_MS + RESULT_POLL_MAX_MS,
            );
        let outcome = async {
            Self::bounded(
                self.run_item(item),
                cancel,
                start + Duration::from_millis(SET_ITEM_TIMEOUT_MS),
                mpt::SET_ITEM,
            )
            .await?;
            let idle_deadline = (Instant::now()
                + Duration::from_millis(duration + COMPLETE_MARGIN_MS))
            .min(total_deadline);
            self.wait_idle(item, cancel, idle_deadline).await?;
            let result_deadline =
                (Instant::now() + Duration::from_millis(RESULT_POLL_MAX_MS)).min(total_deadline);
            self.wait_for_result(item, cancel, result_deadline).await
        }
        .await;
        if outcome.is_err() && cancel.load(Ordering::SeqCst) {
            // 等待 STOP 的正常 ACK 超时；只使用本轮连接，不能跟随 manager 重连。
            if let Err(e) = self.stop_item().await {
                tracing::warn!(error = %e, "[gh3220 mpt] 中止测项补救失败");
            }
        }
        match &outcome {
            Ok(result) => {
                tracing::info!(item, name, n = result.values.len(), "[gh3220 mpt] 测项完成")
            }
            Err(e) => tracing::warn!(item, name, error = %e, "[gh3220 mpt] 测项未完成"),
        }
        outcome
    }
}

fn cancelled() -> Gh3220Error {
    Gh3220Error::Invalid("用户中止".to_string())
}

fn expected_count(item: u8) -> Result<usize, Gh3220Error> {
    match item {
        mpt::item::CHIP_INIT => Ok(1),
        mpt::item::CHIP_UID => Ok(16),
        mpt::item::BASE_NOISE => Ok(4),
        mpt::item::PPG_NOISE | mpt::item::LPCTR | mpt::item::LPLCTR => Ok(24),
        _ => Err(Gh3220Error::Invalid(format!("未知 MPT 测项 {item}"))),
    }
}

/// 在发送进入命令前就武装，进入/退出失败或 future 被取消仍会尝试退出。
pub struct MptGuard<'a> {
    session: MptSession<'a>,
    exited: bool,
}

impl<'a> MptGuard<'a> {
    pub async fn enter(manager: &'a Gh3220Manager) -> Result<Self, Gh3220Error> {
        let guard = Self {
            session: MptSession::new(manager),
            exited: false,
        };
        guard.session.enter().await?;
        Ok(guard)
    }

    pub fn session(&self) -> &MptSession<'a> {
        &self.session
    }

    pub async fn exit(mut self) -> Result<(), Gh3220Error> {
        self.session.exit().await?;
        self.exited = true;
        Ok(())
    }
}

impl Drop for MptGuard<'_> {
    fn drop(&mut self) {
        if !self.exited {
            self.session.exit_now();
        }
    }
}

#[cfg(test)]
#[path = "mpt_tests.rs"]
pub(super) mod regression_tests;
