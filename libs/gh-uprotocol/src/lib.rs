//! GH3220 UProtocol host-side codec.
//!
//! 只做字节 <-> 结构体，不做任何 I/O。
//! 协议规范见 `docs/gh3220_uprotocol_reference.md`。

pub mod agc;
pub mod cmd;
pub mod crc8;
pub mod data;
pub mod error;
pub mod event;
pub mod frame;

pub use agc::{AgcInfo, DRV_FULL_SCALE_MA};
pub use data::{DataDecoder, PacketHeader, Record};
pub use error::{DataError, FrameError};
pub use frame::{Frame, FrameDecoder, MAX_PAYLOAD};

/// 协议命令号
pub mod command {
    pub const REG_RW: u8 = 0x03;
    pub const PACKAGE_TEST: u8 = 0x05;
    pub const NEW_STRUCT_RAWDATA: u8 = 0x0B;
    pub const START_CTRL: u8 = 0x0C;
    pub const WORK_MODE: u8 = 0x10;
    pub const FIFO_THR_CONFIG: u8 = 0x12;
    pub const REPORT_EVENT_SET: u8 = 0x13;
    pub const ECG_CLASSIFICATION: u8 = 0x14;
    pub const CHIP_EVENT_REPORT: u8 = 0x16;
    pub const CHIP_CTRL: u8 = 0x17;
    pub const GET_VER: u8 = 0x19;
    pub const GET_CONN_STATUS: u8 = 0x1A;
    pub const SWITCH_SLOT_FUNC: u8 = 0x1C;
    pub const GET_OPENED_FUNC: u8 = 0x25;
    pub const SET_ECG_CASCADE: u8 = 0x26;
    pub const BP_DATA_TRANS: u8 = 0x2B;
    pub const FUNCTION_INFO_UPDATE: u8 = 0x2C;
    pub const GET_MAX_LEN: u8 = 0xA0;
    pub const LOAD_REG_LIST: u8 = 0xA1;
    pub const DEBUG_STATUS: u8 = 0xA2;
}

/// 产测（MPT）命令号
///
/// 从 `0x80` 起，避开 SDK 已用的 `0x00..=0x2C` 与 `0xA0..=0xA2`。
/// 固件侧定义见 `app_cardiff_a/src/gh3220_mpt.h`。
///
/// **这些命令只在固件进入产测模式后才被应用层应答**；未进入时它们会落到
/// SDK 的正常处理路径。进/退产测用 [`mpt::WORK_MODE_ENTER`] /
/// [`mpt::WORK_MODE_EXIT`] 经 `WORK_MODE`(0x10) 切换。
pub mod mpt {
    /// `[item:u8]` → `[status:u8]`，启动单项，0=成功
    pub const SET_ITEM: u8 = 0x80;
    /// → `[item][n][n×u16 LE]`，读最近一项结果；`item=0xFF` 表示尚无结果
    pub const GET_RESULT: u8 = 0x81;
    /// → `[status:u8]`，提前停止当前项
    pub const STOP_ITEM: u8 = 0x82;
    /// → `[item][running]`，查询当前状态
    pub const GET_STATUS: u8 = 0x83;

    /// 产测测项编号（固件 `factory` 模块的 6 项，顺序固定）
    pub mod item {
        pub const CHIP_INIT: u8 = 0;
        pub const CHIP_UID: u8 = 1;
        pub const BASE_NOISE: u8 = 2;
        pub const PPG_NOISE: u8 = 3;
        pub const LPCTR: u8 = 4;
        pub const LPLCTR: u8 = 5;
        /// 固件用它表示「尚无结果」
        pub const NONE: u8 = 0xFF;
    }

    /// `WORK_MODE` 命令的 payload[0]：进入产测
    ///
    /// 推导：固件 `gh3220_mpt_work_mode_set(w)` 计算 `UPROTOCOL_CMD_EVK_MODE(0x02) + w`
    /// 并判断是否等于 `UPROTOCOL_CMD_MPT_MODE(0x09)`，因此 `w = 0x09 - 0x02 = 0x07`。
    pub const WORK_MODE_ENTER: u8 = 0x07;

    /// `WORK_MODE` 命令的 payload[0]：退出产测
    ///
    /// 任何 `≠ 0x07` 的值都会退出；用 `0x03`（APP_MODE）与厂商工具保持一致。
    pub const WORK_MODE_EXIT: u8 = 0x03;

    /// 固件各测项的自采样时长（毫秒），用于宿主等待——固件自己计时
    pub fn sampling_duration_ms(item: u8) -> Option<u64> {
        match item {
            item::CHIP_INIT | item::CHIP_UID => Some(0),
            item::BASE_NOISE | item::PPG_NOISE => Some(3_000),
            item::LPCTR | item::LPLCTR => Some(1_500),
            _ => None,
        }
    }

    /// 测项对应的卡控配置测项名（`chip_init` / `chip_uid` 等）
    pub fn item_name(item: u8) -> Option<&'static str> {
        match item {
            item::CHIP_INIT => Some("chip_init"),
            item::CHIP_UID => Some("chip_uid"),
            item::BASE_NOISE => Some("base_noise"),
            item::PPG_NOISE => Some("ppg_noise"),
            item::LPCTR => Some("lpctr"),
            item::LPLCTR => Some("lplctr"),
            _ => None,
        }
    }

    /// 卡控配置测项名 → 固件测项编号
    pub fn item_for_name(name: &str) -> Option<u8> {
        match name {
            "chip_init" => Some(item::CHIP_INIT),
            "chip_uid" => Some(item::CHIP_UID),
            "base_noise" => Some(item::BASE_NOISE),
            "ppg_noise" => Some(item::PPG_NOISE),
            "lpctr" => Some(item::LPCTR),
            "lplctr" => Some(item::LPLCTR),
            _ => None,
        }
    }
}

/// 版本类型（`0x19` 命令的 payload[0]）
pub mod ver_type {
    pub const FW: u8 = 0x01;
    pub const DEMO: u8 = 0x0A;
    pub const VIRTUAL_REG: u8 = 0x0B;
    pub const BOOTLOADER: u8 = 0x0C;
    pub const PROTOCOL: u8 = 0x0E;
    pub const FUNC_SUPPORT: u8 = 0x0F;
    pub const DRV: u8 = 0x10;
    pub const CHIP: u8 = 0x11;
    pub const ALGO: u8 = 0x12;
}

/// 芯片控制类型（`0x17` 命令的 payload[0]）
pub mod chip_ctrl {
    pub const HARD_RESET: u8 = 0x5A;
    pub const RX_RESET: u8 = 0x5B;
    pub const SOFT_RESET: u8 = 0xC2;
    pub const WAKEUP: u8 = 0xC3;
    pub const SLEEP: u8 = 0xC4;
}
