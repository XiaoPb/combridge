//! 命令层：请求构造与响应解析（payload 布局见文档第 4 章）

use crate::command;
use crate::error::FrameError;
use crate::frame::Frame;
use crate::mpt;

#[derive(Debug, Clone)]
pub struct Request {
    pub cmd: u8,
    pub payload: Vec<u8>,
}

impl Request {
    pub fn new(cmd: u8, payload: Vec<u8>) -> Self {
        Self { cmd, payload }
    }

    pub fn frame(&self) -> Frame {
        Frame::new(self.cmd, self.payload.clone())
    }

    // ---- 0x19 / 0xA0 / 0x25 ----
    pub fn get_version(ver_type: u8) -> Self {
        Self::new(command::GET_VER, vec![ver_type])
    }
    pub fn get_max_len() -> Self {
        // 设备外层凑帧器拒绝 LEN==0（见 gh_demo_protocol.c 的 WAIT_LEN 分支），
        // 因此无参命令统一补一个占位字节。
        Self::new(command::GET_MAX_LEN, vec![0])
    }
    pub fn get_opened_func() -> Self {
        Self::new(command::GET_OPENED_FUNC, vec![0])
    }

    // ---- 0x10 / 0x0C / 0x1C ----
    pub fn work_mode(mode: u8, func_mask: u32) -> Self {
        let mut p = vec![mode];
        p.extend_from_slice(&func_mask.to_le_bytes());
        Self::new(command::WORK_MODE, p)
    }
    pub fn start_ctrl(start: bool, mode: u8, slot_en: u8, func_mask: u32) -> Self {
        // 设备语义：0 = 启动，1 = 停止（UPROTOCOL_START_SAMPLING = 0）
        let mut p = vec![if start { 0 } else { 1 }, mode, slot_en];
        p.extend_from_slice(&func_mask.to_le_bytes());
        Self::new(command::START_CTRL, p)
    }
    pub fn switch_slot_func(slot: u8, extra: u8, func_mask: u32, on: bool) -> Self {
        let mut p = vec![slot, extra];
        p.extend_from_slice(&func_mask.to_le_bytes());
        p.push(if on { 0 } else { 1 }); // 0 = 开，1 = 关
        Self::new(command::SWITCH_SLOT_FUNC, p)
    }

    // ---- 0x03 ----
    pub fn reg_read(addr: u16, count: u8) -> Self {
        let mut p = vec![0u8, count];
        p.extend_from_slice(&addr.to_be_bytes());
        Self::new(command::REG_RW, p)
    }
    pub fn reg_write(addr: u16, values: &[u16]) -> Self {
        let mut p = vec![1u8, values.len() as u8];
        p.extend_from_slice(&addr.to_be_bytes());
        for v in values {
            p.extend_from_slice(&v.to_be_bytes());
        }
        Self::new(command::REG_RW, p)
    }

    // ---- 0xA1 ----
    pub fn load_reg_list(regs: &[(u16, u16)]) -> Self {
        let mut p = Vec::with_capacity(regs.len() * 4);
        for (a, v) in regs {
            p.extend_from_slice(&a.to_le_bytes());
            p.extend_from_slice(&v.to_le_bytes());
        }
        Self::new(command::LOAD_REG_LIST, p)
    }

    // ---- 0x17 / 0xA2 / 0x12 / 0x13 / 0x1A / 0x05 ----
    pub fn chip_ctrl(ctrl: u8) -> Self {
        Self::new(command::CHIP_CTRL, vec![ctrl])
    }
    pub fn debug_status(kind: u8) -> Self {
        Self::new(command::DEBUG_STATUS, vec![kind])
    }
    pub fn fifo_thr(thr: u16) -> Self {
        Self::new(
            command::FIFO_THR_CONFIG,
            vec![(thr >> 8) as u8, thr as u8],
        )
    }
    pub fn report_event_set(mask: u16) -> Self {
        Self::new(
            command::REPORT_EVENT_SET,
            vec![(mask >> 8) as u8, mask as u8],
        )
    }
    pub fn conn_status() -> Self {
        Self::new(command::GET_CONN_STATUS, vec![0])
    }
    pub fn package_test(data: &[u8]) -> Self {
        let mut p = vec![data.len() as u8];
        p.extend_from_slice(data);
        Self::new(command::PACKAGE_TEST, p)
    }

    // ---- 产测（MPT）-----------------------------------------------------

    /// `0x10` 进/退产测：payload **只有 1 字节** work_mode
    ///
    /// 固件 `gh3220_protocol_user.c` 只读 `payload[0]` 判断是否等于
    /// `UPROTOCOL_CMD_MPT_MODE - UPROTOCOL_CMD_EVK_MODE`，不解析后续字节。
    /// 因此这里做成独立构造函数，避免误用 5 字节的 [`Self::work_mode`]。
    pub fn mpt_work_mode(work_mode: u8) -> Self {
        Self::new(command::WORK_MODE, vec![work_mode])
    }

    /// `0x80` 启动单项：payload `[item]`
    pub fn mpt_set_item(item: u8) -> Self {
        Self::new(mpt::SET_ITEM, vec![item])
    }

    /// `0x81` 读最近一项结果
    ///
    /// **必须带 1 字节占位**：固件帧解码器 `gh3220_frame.c` 会丢弃
    /// `payload_len == 0` 的帧（`if (byte == 0U || ...) reset`），
    /// 而文档写的是零 payload —— 按文档发**收不到任何回包**。
    /// 实测 `AA 11 81 00 <crc>` 无响应，`AA 11 81 01 00 <crc>` 正常返回。
    pub fn mpt_get_result() -> Self {
        Self::new(mpt::GET_RESULT, vec![0])
    }

    /// `0x82` 提前停止当前项（同样需要占位字节）
    pub fn mpt_stop_item() -> Self {
        Self::new(mpt::STOP_ITEM, vec![0])
    }

    /// `0x83` 查询状态（同样需要占位字节）
    pub fn mpt_get_status() -> Self {
        Self::new(mpt::GET_STATUS, vec![0])
    }
}

// ---------------------------------------------------------------------------
// 响应解析
// ---------------------------------------------------------------------------

fn need(payload: &[u8], n: usize, cmd: u8) -> Result<(), FrameError> {
    if payload.len() < n {
        return Err(FrameError::UnexpectedLength {
            cmd,
            len: payload.len(),
        });
    }
    Ok(())
}

/// 单字节状态：0 成功 / 1 失败 / 0xFF 空实现
pub fn parse_status(payload: &[u8]) -> Result<u8, FrameError> {
    need(payload, 1, 0)?;
    Ok(payload[0])
}

/// 0x19 响应：[0]=type [1]=len [2..]=字符串
pub fn parse_version(payload: &[u8]) -> Result<(u8, String), FrameError> {
    need(payload, 2, command::GET_VER)?;
    let ty = payload[0];
    let n = payload[1] as usize;
    let end = (2 + n).min(payload.len());
    Ok((ty, String::from_utf8_lossy(&payload[2..end]).to_string()))
}

/// 0xA0 响应：[0]=max len
pub fn parse_max_len(payload: &[u8]) -> Result<u8, FrameError> {
    need(payload, 1, command::GET_MAX_LEN)?;
    Ok(payload[0])
}

/// 0x25 响应：[0]=max len [1..4]=func mask（大端）
pub fn parse_opened_func(payload: &[u8]) -> Result<(u8, u32), FrameError> {
    need(payload, 5, command::GET_OPENED_FUNC)?;
    Ok((
        payload[0],
        u32::from_be_bytes([payload[1], payload[2], payload[3], payload[4]]),
    ))
}

/// 0x03 读响应：[0..3] 头 + cnt 个 16bit（大端）
pub fn parse_reg_values(payload: &[u8]) -> Result<Vec<u16>, FrameError> {
    need(payload, 4, command::REG_RW)?;
    let cnt = payload[1] as usize;
    let end = 4 + cnt * 2;
    need(payload, end, command::REG_RW)?;
    Ok(payload[4..end]
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect())
}

/// 0xA2 响应：[0]=type [1]=bytes [2..5]=data
pub fn parse_debug(payload: &[u8]) -> Result<(u8, u8, [u8; 4]), FrameError> {
    need(payload, 6, command::DEBUG_STATUS)?;
    Ok((
        payload[0],
        payload[1],
        [payload[2], payload[3], payload[4], payload[5]],
    ))
}

// ---- 产测（MPT）响应 ----------------------------------------------------

/// `0x81` / `0x05` 响应：`[item][n][n×u16 LE]`
///
/// `item = 0xFF` 表示固件尚无结果（此时 `n` 一般为 0）。
///
/// 注意：这里的数值是**小端**，与 `0x03 REG_RW` 响应的大端不同，
/// 不要复用 [`parse_reg_values`]。
pub fn parse_mpt_result(payload: &[u8]) -> Result<(u8, Vec<u16>), FrameError> {
    need(payload, 2, mpt::GET_RESULT)?;
    let item = payload[0];
    let count = payload[1] as usize;
    let end = 2 + count * 2;
    if payload.len() < end {
        return Err(FrameError::UnexpectedLength {
            cmd: mpt::GET_RESULT,
            len: payload.len(),
        });
    }
    let values = payload[2..end]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Ok((item, values))
}

/// `0x83` 响应：`[item][running]`；`item = 0xFF` 表示尚无结果
pub fn parse_mpt_status(payload: &[u8]) -> Result<(u8, bool), FrameError> {
    need(payload, 2, mpt::GET_STATUS)?;
    Ok((payload[0], payload[1] != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_mode_payload() {
        let r = Request::work_mode(0, 0x0000_0006);
        assert_eq!(r.payload, vec![0x00, 0x06, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn start_ctrl_payload() {
        let r = Request::start_ctrl(true, 0, 0, 0x2);
        assert_eq!(r.payload, vec![0, 0, 0, 0x02, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn reg_write_payload() {
        let r = Request::reg_write(0x0000, &[0x1234, 0xABCD]);
        assert_eq!(r.payload, vec![1, 2, 0x00, 0x00, 0x12, 0x34, 0xAB, 0xCD]);
    }

    #[test]
    fn reg_read_parse() {
        let p = [0u8, 2, 0, 0, 0x12, 0x34, 0xAB, 0xCD];
        assert_eq!(parse_reg_values(&p).unwrap(), vec![0x1234, 0xABCD]);
    }

    // ---- 产测（MPT）-----------------------------------------------------

    #[test]
    fn mpt_request_payloads_match_firmware() {
        // 0x10 只带 1 字节 work_mode（不是 5 字节的 SDK 格式）
        assert_eq!(Request::mpt_work_mode(mpt::WORK_MODE_ENTER).payload, vec![0x07]);
        assert_eq!(Request::mpt_work_mode(mpt::WORK_MODE_EXIT).payload, vec![0x03]);
        assert_eq!(Request::mpt_work_mode(0x07).cmd, command::WORK_MODE);

        // 0x80 带 1 字节 item
        let set = Request::mpt_set_item(mpt::item::PPG_NOISE);
        assert_eq!(set.cmd, 0x80);
        assert_eq!(set.payload, vec![3]);

        // 0x81 / 0x82 / 0x83 必须带 1 字节占位：
        // 固件 gh3220_frame.c 丢弃 payload_len==0 的帧（真机实测确认），
        // 按文档发零 payload 会收不到任何回包。
        assert_eq!(Request::mpt_get_result().cmd, 0x81);
        assert_eq!(Request::mpt_get_result().payload, vec![0]);
        assert_eq!(Request::mpt_stop_item().cmd, 0x82);
        assert_eq!(Request::mpt_stop_item().payload, vec![0]);
        assert_eq!(Request::mpt_get_status().cmd, 0x83);
        assert_eq!(Request::mpt_get_status().payload, vec![0]);
    }

    /// work_mode 常量与固件枚举的数学关系：0x02 + w == MPT_MODE(0x09)
    #[test]
    fn mpt_work_mode_enter_derives_from_firmware_enum() {
        const UPROTOCOL_CMD_EVK_MODE: u8 = 0x02;
        const UPROTOCOL_CMD_MPT_MODE: u8 = 0x09;
        assert_eq!(
            UPROTOCOL_CMD_EVK_MODE + mpt::WORK_MODE_ENTER,
            UPROTOCOL_CMD_MPT_MODE,
            "固件用 0x02 + w 与 0x09 比较，w 必须等于 0x07"
        );
        // 退出值不能恰好也等于进入值
        assert_ne!(
            UPROTOCOL_CMD_EVK_MODE + mpt::WORK_MODE_EXIT,
            UPROTOCOL_CMD_MPT_MODE,
            "退出值必须使 0x02 + w != 0x09"
        );
        assert_eq!(mpt::WORK_MODE_EXIT, 0x03, "与厂商工具一致用 APP_MODE");
    }

    #[test]
    fn mpt_result_parses_little_endian() {
        // 文档示例：item0, 1 个值, 值 = 1
        let p = [0u8, 1, 0x01, 0x00];
        assert_eq!(parse_mpt_result(&p).unwrap(), (0, vec![1]));

        // 实测参考值：uid product H=769, L=513, chip=18
        let mut p = vec![1u8, 3];
        for v in [769u16, 513, 18] {
            p.extend_from_slice(&v.to_le_bytes());
        }
        let (item, vals) = parse_mpt_result(&p).unwrap();
        assert_eq!(item, 1);
        assert_eq!(vals, vec![769, 513, 18]);
    }

    /// 小端与 0x03 的大端不同，必须区分（回归防护）
    #[test]
    fn mpt_result_is_little_endian_not_big() {
        let p = [2u8, 1, 0x28, 0x00]; // 0x0028 = 40，文档里 base_noise 的典型值
        let (_, vals) = parse_mpt_result(&p).unwrap();
        assert_eq!(vals, vec![40]);
        // 若误按大端解析会得到 0x2800 = 10240
        assert_ne!(vals[0], 0x2800);
    }

    #[test]
    fn mpt_empty_result_reports_no_item() {
        let p = [mpt::item::NONE, 0];
        assert_eq!(parse_mpt_result(&p).unwrap(), (0xFF, vec![]));
    }

    #[test]
    fn mpt_result_rejects_truncated_payload() {
        // 声明 4 个值但只给了 1 个
        let p = [2u8, 4, 0x01, 0x00];
        assert!(parse_mpt_result(&p).is_err());
        // 连 item/n 都不够
        assert!(parse_mpt_result(&[0u8]).is_err());
    }

    #[test]
    fn mpt_status_parses() {
        assert_eq!(parse_mpt_status(&[2, 1]).unwrap(), (2, true));
        assert_eq!(parse_mpt_status(&[mpt::item::NONE, 0]).unwrap(), (0xFF, false));
        assert!(parse_mpt_status(&[2]).is_err());
    }

    #[test]
    fn mpt_item_names_round_trip() {
        for name in ["chip_init", "chip_uid", "base_noise", "ppg_noise", "lpctr", "lplctr"] {
            let item = mpt::item_for_name(name).expect(name);
            assert_eq!(mpt::item_name(item), Some(name));
        }
        assert_eq!(mpt::item_for_name("unknown"), None);
        assert_eq!(mpt::item_name(0x42), None);
    }

    /// 采样时长来自固件文档：噪声 3.0s（SKIP100+MAX100 @100Hz = 2.0s 留余量），
    /// CTR 1.5s（20+100 = 1.2s 留余量）
    #[test]
    fn mpt_sampling_durations_match_firmware_doc() {
        assert_eq!(mpt::sampling_duration_ms(mpt::item::CHIP_INIT), Some(0));
        assert_eq!(mpt::sampling_duration_ms(mpt::item::CHIP_UID), Some(0));
        assert_eq!(mpt::sampling_duration_ms(mpt::item::BASE_NOISE), Some(3_000));
        assert_eq!(mpt::sampling_duration_ms(mpt::item::PPG_NOISE), Some(3_000));
        assert_eq!(mpt::sampling_duration_ms(mpt::item::LPCTR), Some(1_500));
        assert_eq!(mpt::sampling_duration_ms(mpt::item::LPLCTR), Some(1_500));
        assert_eq!(mpt::sampling_duration_ms(9), None);
    }

    #[test]
    fn version_parse() {
        let mut p = vec![0x01, 5];
        p.extend_from_slice(b"1.0.0");
        assert_eq!(parse_version(&p).unwrap(), (1, "1.0.0".to_string()));
    }
}
