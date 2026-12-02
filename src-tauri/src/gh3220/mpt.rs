//! GH3220 产测（MPT）会话封装。
//!
//! 固件内置 6 项产测，**一次触发跑一项**，只上报数值不做判定（判定在 ComBridge）。
//! 与 `app` 模式（宿主从 `0x0B` 帧自己统计）是两条独立路径。
//!
//! 固件侧依据：`app_cardiff_a/docs/MPT_FACTORY_TEST.md` 与 `src/gh3220_mpt.h`。
//!
//! ## 会话时序
//!
//! ```text
//! WORK_MODE 0x07  进产测（固件不回包，发射后不管）
//!   └─ SET_ITEM 0x80 [item]  → [status]  启动单项
//!      └─ 固件自己计时 3.0s / 1.5s 采样
//!      └─ GET_STATUS 0x83 → [item][running]  轮询到 running=0
//!      └─ GET_RESULT 0x81 → [item][n][n×u16 LE]
//! WORK_MODE 0x03  退产测
//! ```
//!
//! ## 两个容易踩的坑
//!
//! 1. **`WORK_MODE` 没有响应帧**。固件 `gh3220_protocol_user.c` 的
//!    `mpt_command_handled()` 里 `WORK_MODE` 分支直接 `return true`，
//!    不调用 `mpt_reply()`。所以进/退产测必须用 `send()` 而非 `request()`，
//!    否则每次都要白等一个命令超时。
//!
//! 2. **上一项没结束就发下一项会失败**。固件返回 `status=1`。
//!    因此每次取结果前先轮询 `GET_STATUS` 确认 `running == false`。
//!
//! ## 出厂模式必须复位
//!
//! 若产测中途出错而没退产测，芯片会一直停在产测模式，用户业务（HR/SpO2）
//! 不工作。因此 [`MptGuard`] 在 Drop 时尽力发一次退出命令。

use std::time::Duration;

use gh_uprotocol::cmd;
use gh_uprotocol::{command, mpt};

use super::manager::Gh3220Manager;
use super::types::Gh3220Error;

/// 进产测后等待固件就绪的时间
const ENTER_SETTLE_MS: u64 = 300;
/// 退产测后等待固件恢复业务配置的时间
const EXIT_SETTLE_MS: u64 = 200;
/// 轮询状态的间隔
const POLL_INTERVAL_MS: u64 = 100;
/// 采样时长之外的额外等待余量（固件计时 + 读结果的下一个 tick）
const COMPLETE_MARGIN_MS: u64 = 1_200;

/// 单项产测结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MptResult {
    /// 测项编号；`0xFF` 表示固件尚无结果
    pub item: u8,
    /// 该测项的数值（固件算好的 u16，通道数由固件决定）
    pub values: Vec<u16>,
}

impl MptResult {
    pub fn is_empty(&self) -> bool {
        self.item == mpt::item::NONE || self.values.is_empty()
    }

    /// 卡控配置里的测项名（`base_noise` 等）
    pub fn item_name(&self) -> Option<&'static str> {
        mpt::item_name(self.item)
    }
}

/// MPT 会话
pub struct MptSession<'a> {
    manager: &'a Gh3220Manager,
}

impl<'a> MptSession<'a> {
    pub fn new(manager: &'a Gh3220Manager) -> Self {
        Self { manager }
    }

    /// 进入产测模式
    ///
    /// 固件不回包，用单向发送。失败时直接返回错误，由调用方决定是否继续。
    pub async fn enter(&self) -> Result<(), Gh3220Error> {
        let req = cmd::Request::mpt_work_mode(mpt::WORK_MODE_ENTER);
        self.manager.send_only(req.cmd, req.payload).await?;
        tokio::time::sleep(Duration::from_millis(ENTER_SETTLE_MS)).await;
        tracing::info!("[gh3220 mpt] 已进入产测模式");
        Ok(())
    }

    /// 退出产测模式，恢复业务配置
    pub async fn exit(&self) -> Result<(), Gh3220Error> {
        let req = cmd::Request::mpt_work_mode(mpt::WORK_MODE_EXIT);
        self.manager.send_only(req.cmd, req.payload).await?;
        tokio::time::sleep(Duration::from_millis(EXIT_SETTLE_MS)).await;
        tracing::info!("[gh3220 mpt] 已退出产测模式");
        Ok(())
    }

    /// 启动单项；返回固件状态（0 = 成功）
    pub async fn run_item(&self, item: u8) -> Result<u8, Gh3220Error> {
        let req = cmd::Request::mpt_set_item(item);
        let resp = self.manager.mpt_request(req.cmd, req.payload).await?;
        Ok(resp.first().copied().unwrap_or(0))
    }

    /// 提前停止当前项
    pub async fn stop_item(&self) -> Result<u8, Gh3220Error> {
        let req = cmd::Request::mpt_stop_item();
        let resp = self.manager.mpt_request(req.cmd, req.payload).await?;
        Ok(resp.first().copied().unwrap_or(0))
    }

    /// 查询状态：`(item, running)`
    pub async fn get_status(&self) -> Result<(u8, bool), Gh3220Error> {
        let req = cmd::Request::mpt_get_status();
        let resp = self.manager.mpt_request(req.cmd, req.payload).await?;
        gh_uprotocol::cmd::parse_mpt_status(&resp)
            .map_err(|e| Gh3220Error::Invalid(format!("MPT 状态回包非法: {e}")))
    }

    /// 读最近一项结果
    pub async fn get_result(&self) -> Result<MptResult, Gh3220Error> {
        let req = cmd::Request::mpt_get_result();
        let resp = self.manager.mpt_request(req.cmd, req.payload).await?;
        let (item, values) = gh_uprotocol::cmd::parse_mpt_result(&resp)
            .map_err(|e| Gh3220Error::Invalid(format!("MPT 结果回包非法: {e}")))?;
        Ok(MptResult { item, values })
    }

    /// 等待当前项采样结束
    ///
    /// **真机实测的判定方式**：固件在当前项结束后会把 `GET_STATUS` 的
    /// `item` 置为 `0xFF`、`running` 置 0。用 `item == 0xFF` 判定比只看
    /// `running` 可靠 —— 刚发 `SET_ITEM` 时固件还没把状态切到 running，
    /// 只看 running 会立刻认为已结束，从而读到上一项的旧结果。
    ///
    /// 时序（实测 item 2）：
    /// ```text
    /// t=0.0s  item=2   running=1
    /// t=2.5s  item=255 running=0   ← 结束，结果已缓存
    /// ```
    pub async fn wait_until_idle(&self, item: u8) -> Result<(), Gh3220Error> {
        // 先按固件时长等，避免空转轮询
        if let Some(duration) = mpt::sampling_duration_ms(item) {
            if duration > 0 {
                tokio::time::sleep(Duration::from_millis(duration)).await;
            }
        }

        let deadline = std::time::Instant::now()
            + Duration::from_millis(
                mpt::sampling_duration_ms(item).unwrap_or(0) + COMPLETE_MARGIN_MS,
            );
        loop {
            let (status_item, running) = self.get_status().await?;
            // 优先用 item==0xFF 判定结束
            if status_item == mpt::item::NONE && !running {
                return Ok(());
            }
            // 兼容：有些固件版本可能保留 item 但把 running 清零
            if status_item == item && !running {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(Gh3220Error::Timeout {
                    cmd: mpt::GET_STATUS,
                });
            }
            tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
        }
    }

    /// 跑完一项并取结果（完整流程）
    pub async fn run_and_collect(&self, item: u8) -> Result<MptResult, Gh3220Error> {
        let name = mpt::item_name(item).unwrap_or("unknown");
        tracing::info!(item, name, "[gh3220 mpt] 启动测项");

        let status = self.run_item(item).await?;
        if status != 0 {
            return Err(Gh3220Error::Invalid(format!(
                "{name}: 固件拒绝启动（status={status}，可能上一项仍在执行）"
            )));
        }

        self.wait_until_idle(item).await?;

        let result = self.get_result().await?;
        if result.item != item {
            return Err(Gh3220Error::Invalid(format!(
                "{name}: 结果归属错位（期望 item={item}，实际 {})",
                result.item
            )));
        }
        if result.values.is_empty() {
            return Err(Gh3220Error::Invalid(format!("{name}: 固件未返回数值")));
        }

        tracing::info!(
            item,
            name,
            n = result.values.len(),
            values = ?result.values,
            "[gh3220 mpt] 测项完成"
        );
        Ok(result)
    }
}

/// 进/退产测的 RAII 守卫
///
/// 用途：即使产测中途 `return Err`，也会尽力把芯片从产测模式拉回来 ——
/// 否则用户业务（HR/SpO2）会一直不工作，而现场很难归因。
///
/// 因为 `Drop` 不能 await，这里只能用同步方式投递；`Gh3220Manager` 提供了
/// 非阻塞的 [`Gh3220Manager::send_only_now`] 用于这种「最后一搏」的场景。
pub struct MptGuard<'a> {
    manager: &'a Gh3220Manager,
    exited: bool,
}

impl<'a> MptGuard<'a> {
    /// 进入产测并返回守卫
    pub async fn enter(manager: &'a Gh3220Manager) -> Result<Self, Gh3220Error> {
        MptSession::new(manager).enter().await?;
        Ok(Self {
            manager,
            exited: false,
        })
    }

    /// 显式退出（正常路径）
    pub async fn exit(mut self) -> Result<(), Gh3220Error> {
        self.exited = true;
        MptSession::new(self.manager).exit().await
    }
}

impl Drop for MptGuard<'_> {
    fn drop(&mut self) {
        if !self.exited {
            tracing::warn!("[gh3220 mpt] 未显式退出，Drop 时补救");
            self.manager.send_only_now(
                command::WORK_MODE,
                vec![mpt::WORK_MODE_EXIT],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_result_detection() {
        assert!(MptResult {
            item: mpt::item::NONE,
            values: vec![],
        }
        .is_empty());
        assert!(MptResult {
            item: 2,
            values: vec![],
        }
        .is_empty());
        assert!(!MptResult {
            item: 2,
            values: vec![40, 35, 37, 43],
        }
        .is_empty());
    }

    #[test]
    fn result_maps_to_config_name() {
        let r = MptResult {
            item: mpt::item::PPG_NOISE,
            values: vec![1],
        };
        assert_eq!(r.item_name(), Some("ppg_noise"));
    }

    /// 固件自报时长必须覆盖 SKIP+MAX 所需帧数
    /// 噪声：100(SKIP)+100(MAX)=200 帧 @100Hz = 2.0s，固件设 3.0s
    /// CTR：20+100=120 帧 @100Hz = 1.2s，固件设 1.5s
    #[test]
    fn firmware_duration_covers_required_frames() {
        let noise = mpt::sampling_duration_ms(mpt::item::BASE_NOISE).unwrap();
        assert!(noise >= 2_000, "噪声时长应覆盖 200 帧 @100Hz = 2.0s，实际 {noise}ms");

        let ctr = mpt::sampling_duration_ms(mpt::item::LPCTR).unwrap();
        assert!(ctr >= 1_200, "CTR 时长应覆盖 120 帧 @100Hz = 1.2s，实际 {ctr}ms");

        // 瞬时项不等待
        assert_eq!(mpt::sampling_duration_ms(mpt::item::CHIP_INIT), Some(0));
    }
}
