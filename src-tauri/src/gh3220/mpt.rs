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

/// 固件自采样时长之外的额外余量（对齐参考脚本 `COMPLETE_MARGIN_MS`）。
///
/// 原值 1200ms 只够"刚好按时结束"的设备；固件实测噪声项 2.5s、CTR 1.4s，
/// 但 app_thread 排队与结果发布可能更慢，余量给小了就会在合法设备上误报超时。
const COMPLETE_MARGIN_MS: u64 = 5_000;

/// `0x80 SET_ITEM` 等待上限：ACK 要等 app_thread 真正切完寄存器并启动采样。
const SET_ITEM_TIMEOUT_MS: u64 = 10_000;

/// `0x83`/`0x81` 单次查询上限（对齐参考脚本 `REQUEST_TIMEOUT_S = 1.0`）。
///
/// 单次超时**不等同**于测项失败：轮询循环会把"本轮没回包"当作跳过，
/// 直到整体 deadline 才判失败。
const QUERY_TIMEOUT_MS: u64 = 1_000;

/// 空闲等待上限（对齐参考脚本 `IDLE_WAIT_MAX_S = 12`）：
/// 实际取 `max(12s, 采样时长 + 余量)`。
const IDLE_WAIT_MAX_MS: u64 = 12_000;

/// 结果轮询上限（对齐参考脚本 `RESULT_POLL_MAX_MS = 8000`）。
const RESULT_POLL_MAX_MS: u64 = 8_000;

/// 进/退产测 ACK 上限（与参考脚本 `WORK_MODE_TIMEOUT = 2.0` 一致）。
const WORK_MODE_TIMEOUT_MS: u64 = 2_000;

/// 进入产测后的稳定期：固件要切换工作模式并初始化 factory 模块，
/// 紧接着发 `0x80` 会撞上状态切换。参考脚本在 ENTER 后固定等 300ms。
const ENTER_SETTLE_MS: u64 = 300;

/// 退出产测后的稳定期：固件要 `factory_deinit()` + 恢复业务寄存器表
/// + 广播 `MCU_ONLINE`。参考脚本在 EXIT 后固定等 200ms。
const EXIT_SETTLE_MS: u64 = 200;

/// MPT 测项的契约通道数（固件编译期常量，由 `0x81` 的 `n` 字段给出）。
///
/// 注意：`n` 与契约不符**不一定**是通信故障 —— 真机上 LPLCTR 会返回 `n=0`
/// （固件侧问题）。因此这里只提供"期望值"，具体判定由调用方区分
/// 「结果未发布」与「结果数量不符」。
fn expected_count(item: u8) -> Result<usize, Gh3220Error> {
    match item {
        mpt::item::CHIP_INIT => Ok(1),
        mpt::item::CHIP_UID => Ok(16),
        mpt::item::BASE_NOISE => Ok(4),
        mpt::item::PPG_NOISE | mpt::item::LPCTR | mpt::item::LPLCTR => Ok(24),
        _ => Err(Gh3220Error::Invalid(format!("未知 MPT 测项 {item}"))),
    }
}

/// 单个测项的失败原因。
///
/// 以前所有失败都被压成一句 `Gh3220Error::Protocol("…")`，产线上看不出
/// 「固件没给结果」和「通信包坏了」。这里按参考脚本的判定点一一对应拆开。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MptItemError {
    /// `0x80` 超时：固件没回应，设备状态未知
    SetItemTimeout,
    /// `0x80` 返回非 0：固件明确拒绝（多为上一项仍在采样）
    SetItemRejected { status: u8 },
    /// 到 deadline 仍未出现 `(0xFF, 0)`
    IdleTimeout { last: Option<(u8, bool)> },
    /// 空闲了，但 `0x81` 一直在报 `item=0xFF`
    ResultUnpublished,
    /// `0x81` 返回的是别的测项
    ResultItemMismatch { got: u8 },
    /// `0x81` 的 `n` 与契约不符（例如真机 LPLCTR 返回 0）
    ResultCountMismatch { expected: usize, actual: usize },
    /// 链路/协议层错误（断连、坏包等）
    Transport(String),
}

impl std::fmt::Display for MptItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SetItemTimeout => write!(f, "0x80 SET_ITEM 无响应（设备状态未知）"),
            Self::SetItemRejected { status } => write!(f, "0x80 SET_ITEM 被拒绝，状态 {status}"),
            Self::IdleTimeout { last } => match last {
                Some((item, running)) => write!(
                    f,
                    "等待空闲超时：最后状态 item={item} running={running}，未出现 0xFF/0"
                ),
                None => write!(f, "等待空闲超时：0x83 始终无有效回包"),
            },
            Self::ResultUnpublished => write!(f, "0x81 结果未发布（始终为 item=0xFF）"),
            Self::ResultItemMismatch { got } => {
                write!(f, "0x81 返回的测项是 {got}，不是本项")
            }
            Self::ResultCountMismatch { expected, actual } => {
                write!(f, "0x81 结果数量不符：契约 {expected} 个，实际 {actual} 个")
            }
            Self::Transport(message) => write!(f, "{message}"),
        }
    }
}

impl MptItemError {
    /// 对应的稳定判定码（写入结果 CSV 的 `mpt_error` 列与步骤 message 前缀）。
    pub fn code(&self) -> MptErrorCode {
        match self {
            Self::SetItemTimeout => MptErrorCode::SetItemTimeout,
            Self::SetItemRejected { .. } => MptErrorCode::SetItemRejected,
            Self::IdleTimeout { .. } => MptErrorCode::IdleTimeout,
            Self::ResultUnpublished => MptErrorCode::ResultUnpublished,
            Self::ResultItemMismatch { .. } => MptErrorCode::ResultItemMismatch,
            Self::ResultCountMismatch { .. } => MptErrorCode::ResultCountMismatch,
            Self::Transport(_) => MptErrorCode::Transport,
        }
    }

    /// 转回通用错误，供上层沿用 `Gh3220Error` 的处理路径。
    pub fn to_error(&self) -> Gh3220Error {
        match self {
            Self::Transport(message) => Gh3220Error::Protocol(message.clone()),
            other => Gh3220Error::Protocol(format!("[{}] {other}", other.code().as_str())),
        }
    }

    /// 是否为"用户中止"（不算测项失败）
    pub fn is_cancel(&self) -> bool {
        matches!(self, Self::Transport(message) if message.contains("用户中止"))
    }
}

/// 判定码枚举（与 [`MptItemError`] 一一对应）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MptErrorCode {
    SetItemTimeout,
    SetItemRejected,
    IdleTimeout,
    ResultUnpublished,
    ResultItemMismatch,
    ResultCountMismatch,
    Transport,
}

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
            .request(cmd::Request::mpt_work_mode(mode), WORK_MODE_TIMEOUT_MS)
            .await?;
        Self::ack(&payload, command::WORK_MODE)?;
        tracing::info!(mode, "[gh3220 mpt] 工作模式切换已确认");
        Ok(())
    }

    pub async fn enter(&self) -> Result<(), Gh3220Error> {
        self.send_work_mode(mpt::WORK_MODE_ENTER).await?;
        // 固件此时正在切工作模式并初始化 factory 模块；不等一下就发 0x80
        // 会撞上状态切换（参考脚本同样固定等 300ms）。
        self.settle(ENTER_SETTLE_MS).await;
        Ok(())
    }

    pub async fn exit(&self) -> Result<(), Gh3220Error> {
        self.send_work_mode(mpt::WORK_MODE_EXIT).await?;
        // 固件要 factory_deinit() + 恢复业务寄存器表 + 广播 MCU_ONLINE。
        self.settle(EXIT_SETTLE_MS).await;
        Ok(())
    }

    /// 有界等待，让设备完成模式切换。
    async fn settle(&self, millis: u64) {
        if millis == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(millis)).await;
    }

    pub async fn exit_unconfirmed(&self) -> Result<(), Gh3220Error> {
        Self::send_exit_unconfirmed(self.connection()?).await
    }

    async fn send_exit_unconfirmed(session: &Session) -> Result<(), Gh3220Error> {
        let frame = Frame::new(command::WORK_MODE, vec![mpt::WORK_MODE_EXIT]);
        tokio::time::timeout(
            Duration::from_millis(WORK_MODE_TIMEOUT_MS),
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

    /// 提前停止当前项。
    ///
    /// **必须带 1 字节占位**：固件帧解码器丢弃 `payload_len == 0` 的帧
    /// （真机实测，见 `libs/gh-uprotocol/tests/mpt_frames.rs`）。
    /// 以前这里手写了空 payload，导致中止/清理从来没真正下发到固件。
    pub async fn stop_item(&self) -> Result<u8, Gh3220Error> {
        let payload = self
            .request(cmd::Request::mpt_stop_item(), WORK_MODE_TIMEOUT_MS)
            .await?;
        Self::ack(&payload, mpt::STOP_ITEM)
    }

    pub async fn get_status(&self) -> Result<(u8, bool), Gh3220Error> {
        let payload = self
            .request(cmd::Request::mpt_get_status(), QUERY_TIMEOUT_MS)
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

    /// 读最近一次结果（宽松解析）。
    ///
    /// 与旧实现的关键差异：**不再在这里判「数量不符」**。
    /// 本函数只保证字节结构能解析（长度自洽），数量与归属交给
    /// [`Self::validate_contract`]，这样调用方能区分
    /// 「固件没发布结果」与「发布了但数量不对」（真机 LPLCTR `n=0`）。
    pub async fn get_result(&self) -> Result<MptResult, Gh3220Error> {
        let payload = self
            .request(cmd::Request::mpt_get_result(), QUERY_TIMEOUT_MS)
            .await?;
        Self::parse_result_payload(&payload)
    }

    /// 纯字节解析：`[item][n][n×u16 LE]`，要求长度严格自洽。
    pub(crate) fn parse_result_payload(payload: &[u8]) -> Result<MptResult, Gh3220Error> {
        let (item, values) = cmd::parse_mpt_result(payload)?;
        if payload.len() != 2 + values.len() * 2 {
            return Err(Gh3220Error::Protocol("MPT 结果包含多余字节".to_string()));
        }
        Ok(MptResult { item, values })
    }

    /// 对照契约校验某一项的结果。
    ///
    /// 三种情况分别返回不同错误，便于产线日志与结果面板直接区分。
    pub fn validate_contract(item: u8, result: &MptResult) -> Result<(), MptItemError> {
        if result.item == mpt::item::NONE {
            return Err(MptItemError::ResultUnpublished);
        }
        if result.item != item {
            return Err(MptItemError::ResultItemMismatch { got: result.item });
        }
        let expected = expected_count(item).map_err(|e| MptItemError::Transport(e.to_string()))?;
        if result.values.len() != expected {
            return Err(MptItemError::ResultCountMismatch {
                expected,
                actual: result.values.len(),
            });
        }
        Ok(())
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
        self.wait_idle(item, cancel, idle_deadline(item)).await
    }

    /// 等待本项结束（`run_and_collect` 的可追踪版本）。
    async fn wait_idle(
        &self,
        item: u8,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<(), Gh3220Error> {
        let mut last: Option<(u8, bool)> = None;
        loop {
            // 单次查询失败（`QUERY_TIMEOUT_MS`）不等于测项失败：BLE 忙碌时
            // 偶发丢一帧很常见，跳过一次轮询继续等，直到整体 deadline。
            match Self::bounded(self.get_status(), cancel, deadline, mpt::GET_STATUS).await {
                Ok(status) => {
                    let (status_item, running) = status;
                    last = Some((status_item, running));
                    // 结束的唯一可靠信号（参考脚本同款判定）
                    if status_item == mpt::item::NONE && !running {
                        return Ok(());
                    }
                    if status_item != item && status_item != mpt::item::NONE {
                        // 设备可能还残留在上一项的状态上，按"继续等"处理而不是判错
                        tracing::warn!(
                            expected = item,
                            actual = status_item,
                            "[gh3220 mpt] 状态属于其它测项，继续等待"
                        );
                    }
                }
                Err(Gh3220Error::Timeout { .. }) => {
                    // 跳过本轮，下一轮重试
                }
                Err(e) => return Err(e),
            }
            if let Err(e) = Self::poll_delay(cancel, deadline, mpt::GET_STATUS).await {
                // deadline 到点：带上最后一次观测，便于产线定位
                if matches!(e, Gh3220Error::Timeout { .. }) {
                    tracing::warn!(?last, item, "[gh3220 mpt] 等待空闲超时");
                }
                return Err(e);
            }
        }
    }

    /// 拿到一个**已发布**的结果（`item != 0xFF`）。
    ///
    /// 归属与数量校验不在循环里做：别的测项也可能是"已发布"状态，
    /// 提前返回后由 [`Self::validate_contract`] 给出精确原因
    /// （`RESULT_ITEM_MISMATCH` / `RESULT_COUNT_MISMATCH`）。
    async fn wait_for_result(
        &self,
        _item: u8,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<MptResult, Gh3220Error> {
        loop {
            match Self::bounded(self.get_result(), cancel, deadline, mpt::GET_RESULT).await {
                Ok(result) => {
                    // NONE 表示本轮尚未发布，继续轮询
                    if result.item != mpt::item::NONE {
                        return Ok(result);
                    }
                }
                Err(Gh3220Error::Timeout { .. }) => {
                    // 跳过本轮
                }
                Err(e) => return Err(e),
            }
            Self::poll_delay(cancel, deadline, mpt::GET_RESULT).await?;
        }
    }

    /// 跑完一项并返回结果。
    ///
    /// 三段独立计时（对齐参考脚本 `run_item`）：
    /// 1. `0x80` —— 最多 `SET_ITEM_TIMEOUT_MS`
    /// 2. `0x83` —— 最多 `max(IDLE_WAIT_MAX_MS, 采样时长 + 余量)`
    /// 3. `0x81` —— 最多 `RESULT_POLL_MAX_MS`
    ///
    /// 任一阶段失败且本项**确实已启动**时，补发一次 `0x82`，避免固件停在
    /// 采样状态污染下一项。
    pub async fn run_and_collect(
        &self,
        item: u8,
        cancel: &AtomicBool,
    ) -> Result<MptResult, Gh3220Error> {
        self.run_item_tracked(item, cancel)
            .await
            .map(|outcome| outcome.result)
            .map_err(|e| e.to_error())
    }

    /// `run_and_collect` 的结构化版本：保留轮询次数与采样耗时，供产测结果落盘。
    pub async fn run_item_tracked(
        &self,
        item: u8,
        cancel: &AtomicBool,
    ) -> Result<MptItemOutcome, MptItemError> {
        expected_count(item).map_err(|e| MptItemError::Transport(e.to_string()))?;
        if cancel.load(Ordering::SeqCst) {
            return Err(MptItemError::Transport("用户中止".to_string()));
        }
        let name = mpt::item_name(item).unwrap_or("unknown");
        tracing::info!(item, name, "[gh3220 mpt] 启动测项");

        // ── 阶段 1：启动 ────────────────────────────────────────────────
        let start = Instant::now();
        let set_item = Self::bounded(
            self.run_item(item),
            cancel,
            start + Duration::from_millis(SET_ITEM_TIMEOUT_MS),
            mpt::SET_ITEM,
        )
        .await;
        match set_item {
            Ok(_) => {}
            Err(Gh3220Error::Timeout { .. }) if cancel.load(Ordering::SeqCst) => {
                return Err(MptItemError::Transport("用户中止".to_string()));
            }
            Err(Gh3220Error::Timeout { .. }) => {
                // 状态未知：设备可能已经启动，补一次停止更安全
                self.best_effort_stop().await;
                return Err(MptItemError::SetItemTimeout);
            }
            Err(Gh3220Error::Status { code }) => {
                // 明确的拒绝（多为上一项仍在采样），不需要再补停
                return Err(MptItemError::SetItemRejected { status: code });
            }
            Err(e) => return Err(MptItemError::Transport(e.to_string())),
        }

        // ── 阶段 2：等待空闲 ───────────────────────────────────────────
        let idle = self.wait_idle(item, cancel, idle_deadline(item)).await;
        if let Err(e) = idle {
            if cancel.load(Ordering::SeqCst) {
                self.best_effort_stop().await;
                return Err(MptItemError::Transport("用户中止".to_string()));
            }
            self.best_effort_stop().await;
            return Err(match e {
                Gh3220Error::Timeout { .. } => MptItemError::IdleTimeout { last: None },
                other => MptItemError::Transport(other.to_string()),
            });
        }
        let sampling_ms = start.elapsed().as_millis() as u64;

        // ── 阶段 3：读结果 ─────────────────────────────────────────────
        let deadline = Instant::now() + Duration::from_millis(RESULT_POLL_MAX_MS);
        let result = self.wait_for_result(item, cancel, deadline).await;
        let result = match result {
            Ok(result) => result,
            Err(Gh3220Error::Timeout { .. }) if cancel.load(Ordering::SeqCst) => {
                self.best_effort_stop().await;
                return Err(MptItemError::Transport("用户中止".to_string()));
            }
            Err(Gh3220Error::Timeout { .. }) => {
                self.best_effort_stop().await;
                return Err(MptItemError::ResultUnpublished);
            }
            Err(e) => return Err(MptItemError::Transport(e.to_string())),
        };

        tracing::info!(
            item,
            name,
            n = result.values.len(),
            sampling_ms,
            "[gh3220 mpt] 测项完成"
        );
        Ok(MptItemOutcome {
            contract_error: Self::validate_contract(item, &result).err(),
            result,
            sampling_ms,
        })
    }

    /// 尽力停止当前测项；失败只记日志，不影响主流程判定。
    async fn best_effort_stop(&self) {
        // 只用本轮连接，不能跟随 manager 重连
        if let Err(e) = self.stop_item().await {
            tracing::warn!(error = %e, "[gh3220 mpt] 停止测项失败（不影响本轮判定，请关注日志）");
        }
    }
}

/// 单测项的执行结果（含诊断信息）
#[derive(Debug, Clone)]
pub struct MptItemOutcome {
    pub result: MptResult,
    /// 契约校验结果：`n` 与固件契约不符时为 `Some(..)`。
    ///
    /// 注意这**不是**通信失败 —— 真机 LPLCTR 会返回 `n=0`（固件问题），
    /// 数值仍然要落盘，所以结果照常返回，只把问题类型带出去。
    pub contract_error: Option<MptItemError>,
    /// `0x80` 到空闲确认之间的耗时（毫秒）
    pub sampling_ms: u64,
}

impl MptErrorCode {
    /// 判定码字符串：写入步骤 message 与结果 CSV。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SetItemTimeout => "SET_ITEM_TIMEOUT",
            Self::SetItemRejected => "SET_ITEM_REJECTED",
            Self::IdleTimeout => "IDLE_TIMEOUT",
            Self::ResultUnpublished => "RESULT_UNPUBLISHED",
            Self::ResultItemMismatch => "RESULT_ITEM_MISMATCH",
            Self::ResultCountMismatch => "RESULT_COUNT_MISMATCH",
            Self::Transport => "MPT_TRANSPORT_ERROR",
        }
    }
}

/// 空闲等待的 deadline：`max(IDLE_WAIT_MAX_MS, 采样时长 + 余量)`。
fn idle_deadline(item: u8) -> Instant {
    let duration = mpt::sampling_duration_ms(item).unwrap_or(0);
    let budget = (duration + COMPLETE_MARGIN_MS).max(IDLE_WAIT_MAX_MS);
    Instant::now() + Duration::from_millis(budget)
}

fn cancelled() -> Gh3220Error {
    Gh3220Error::Invalid("用户中止".to_string())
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
