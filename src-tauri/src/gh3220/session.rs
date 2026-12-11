//! 命令会话：UProtocol 响应没有序列号，只能串行请求。

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gh_uprotocol::{command, mpt, Frame};
use tokio::sync::oneshot;

use super::link::Gh3220Link;
use super::types::{Gh3220Error, DEFAULT_COMMAND_TIMEOUT_MS};

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

struct Pending {
    cmd: u8,
    tx: oneshot::Sender<Frame>,
}

#[derive(Default)]
struct ResponseState {
    pending: Option<Pending>,
    /// 已发送但没有确认的请求不能重用 CMD，否则迟到 ACK 会被误认。
    abandoned: HashSet<u8>,
}

pub struct Session {
    link: Arc<Gh3220Link>,
    responses: Mutex<ResponseState>,
    queue: tokio::sync::Mutex<()>,
    closed: AtomicBool,
}

/// future 被取消或超时时，也必须移除 pending 并隔离该命令的迟到响应。
struct PendingGuard<'a> {
    session: &'a Session,
    cmd: u8,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        let mut responses = self
            .session
            .responses
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if responses
            .pending
            .as_ref()
            .is_some_and(|p| p.cmd == self.cmd)
        {
            responses.pending = None;
            responses.abandoned.insert(self.cmd);
        }
    }
}

/// MPT 恢复命令：即使存在未确认请求，也允许发出。
///
/// 这两条命令的目的**就是**把设备从"上一轮没做完"的状态里拉回来，
/// 所以它们必须绕过 `abandoned` 闸门，否则中止路径永远断在这里。
///
/// 载荷判定必须严格：
/// - `0x82 STOP_ITEM` 接受 `[0x00]`（固件要求的占位字节）与 `[]`（旧实现的探测回退），
///   其它长度一律拒绝；
/// - `0x10 WORK_MODE` **只**接受 `[WORK_MODE_EXIT]`。5 字节的 SDK 格式
///   `[mode, func_mask(4B)]` 首字节也可能是 `0x03`，但它会顺带改功能位，绝不能在
///   恢复路径里放行（那是全仓库影响面最大的命令）。
fn is_mpt_recovery(cmd: u8, payload: &[u8]) -> bool {
    (cmd == mpt::STOP_ITEM && (payload.is_empty() || payload == [0x00]))
        || (cmd == command::WORK_MODE && payload == [mpt::WORK_MODE_EXIT])
}

impl Session {
    pub fn new(link: Arc<Gh3220Link>) -> Self {
        Self {
            link,
            responses: Mutex::new(ResponseState::default()),
            queue: tokio::sync::Mutex::new(()),
            closed: AtomicBool::new(false),
        }
    }

    pub fn link(&self) -> &Arc<Gh3220Link> {
        &self.link
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub async fn request(&self, cmd: u8, payload: Vec<u8>) -> Result<Frame, Gh3220Error> {
        self.request_with_timeout(
            cmd,
            payload,
            Duration::from_millis(DEFAULT_COMMAND_TIMEOUT_MS),
        )
        .await
    }

    /// 排队、发送和接收共用同一超时，不能在等到队列后重新计时。
    pub async fn request_with_timeout(
        &self,
        cmd: u8,
        payload: Vec<u8>,
        timeout: Duration,
    ) -> Result<Frame, Gh3220Error> {
        let operation = async {
            let _queue = self.queue.lock().await;
            let (tx, rx) = oneshot::channel();
            {
                let mut responses = self.responses.lock().unwrap_or_else(|e| e.into_inner());
                if self.is_closed() {
                    return Err(Gh3220Error::Disconnected);
                }
                if responses.abandoned.contains(&cmd)
                    || (!responses.abandoned.is_empty() && !is_mpt_recovery(cmd, &payload))
                {
                    return Err(Gh3220Error::Protocol(
                        "此前请求未获确认，响应归属不确定；请断开并重新连接".to_string(),
                    ));
                }
                if responses.pending.is_some() {
                    return Err(Gh3220Error::Busy);
                }
                responses.pending = Some(Pending { cmd, tx });
            }
            let _pending = PendingGuard { session: self, cmd };
            let frame = Frame::new(cmd, payload);
            tracing::debug!(
                "[GH3220] request cmd=0x{cmd:02X} len={}",
                frame.payload.len()
            );
            self.link.send_frame(&frame).await?;
            rx.await.map_err(|_| Gh3220Error::Disconnected)
        };
        tokio::time::timeout(timeout, operation)
            .await
            .map_err(|_| Gh3220Error::Timeout { cmd })?
    }

    /// 单向恢复没有 ACK 等待者，后续不能再用相同 CMD 接收响应。
    /// 在投递异步补救前调用，避免补救 ACK 被下一次 ENTER 误收。
    pub(super) fn quarantine_command(&self, cmd: u8) {
        let mut responses = self.responses.lock().unwrap_or_else(|e| e.into_inner());
        if responses.pending.as_ref().is_some_and(|p| p.cmd == cmd) {
            responses.pending = None;
        }
        responses.abandoned.insert(cmd);
    }

    /// 单向发送供事件 ACK、原始命令与退出补救使用；不代表操作已获确认。
    pub async fn send(&self, frame: &Frame) -> Result<(), Gh3220Error> {
        if is_mpt_recovery(frame.cmd, &frame.payload) {
            self.quarantine_command(frame.cmd);
        }
        if self.is_closed() {
            return Err(Gh3220Error::Disconnected);
        }
        {
            let responses = self.responses.lock().unwrap_or_else(|e| e.into_inner());
            if !responses.abandoned.is_empty()
                && !is_mpt_recovery(frame.cmd, &frame.payload)
                && !(frame.cmd == command::CHIP_EVENT_REPORT && frame.payload.len() == 1)
            {
                return Err(Gh3220Error::Protocol(
                    "此前请求未获确认，请重新连接".to_string(),
                ));
            }
        }
        self.link.send_frame(frame).await
    }

    pub fn dispatch(&self, frame: Frame) -> bool {
        let mut responses = self.responses.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_closed()
            || !responses
                .pending
                .as_ref()
                .is_some_and(|p| p.cmd == frame.cmd)
        {
            return false;
        }
        if let Some(p) = responses.pending.take() {
            let _ = p.tx.send(frame);
        }
        true
    }

    /// 断连清除等待者。旧会话始终保持关闭，重连必须创建新的 Session。
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pending = None;
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    /// 0x82 必须带占位字节（真机固件丢弃 `len==0` 帧），旧写法 `[]` 保留兼容。
    #[test]
    fn stop_item_recovery_accepts_placeholder_and_legacy_empty() {
        assert!(is_mpt_recovery(mpt::STOP_ITEM, &[0x00]));
        assert!(is_mpt_recovery(mpt::STOP_ITEM, &[]));
        // 其它载荷不是 STOP_ITEM 的合法形态
        assert!(!is_mpt_recovery(mpt::STOP_ITEM, &[0x00, 0x00]));
        assert!(!is_mpt_recovery(mpt::STOP_ITEM, &[0x01]));
    }

    /// 退产测只认 1 字节 `[0x03]`：5 字节 SDK 格式首字节同为 0x03，
    /// 但它会连带改写功能位，绝不能在恢复闸门里放行。
    #[test]
    fn work_mode_recovery_only_accepts_single_byte_exit() {
        assert!(is_mpt_recovery(command::WORK_MODE, &[mpt::WORK_MODE_EXIT]));
        assert!(!is_mpt_recovery(
            command::WORK_MODE,
            &[mpt::WORK_MODE_EXIT, 0x00, 0x00, 0x00, 0x00]
        ));
        // 进产测（0x07）不是恢复命令
        assert!(!is_mpt_recovery(
            command::WORK_MODE,
            &[mpt::WORK_MODE_ENTER]
        ));
    }

    /// 普通命令不能被当作恢复命令放行
    #[test]
    fn regular_commands_are_not_recovery() {
        assert!(!is_mpt_recovery(mpt::GET_RESULT, &[0x00]));
        assert!(!is_mpt_recovery(mpt::GET_STATUS, &[0x00]));
        assert!(!is_mpt_recovery(mpt::SET_ITEM, &[0x02]));
    }
}
