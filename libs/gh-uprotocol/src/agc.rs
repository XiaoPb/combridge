//! `punFrameAgcInfo` 位段解码（计划 G4-S1）。
//!
//! `Record::agc[i]` 原样承载设备上报的 `punFrameAgcInfo[i]`（`chnl × 4B`，
//! 见 `docs/protocols/gh3220/uprotocol-reference.md` 5.2 节与 9.4 节）。
//! 每个 u32 的位域（**依据厂商《工具使用指南》「调光信息各个参数对应」**）：
//!
//! ```text
//! [3:0]    Gain        TIA 增益档，查表得增益电阻 (kΩ)
//! [5:4]    Bg cancel   BG 抵消档
//! [7:6]    Res         保留
//! [15:8]   Drv0        驱动 0 原始值 (0..=255)
//! [23:16]  Drv1        驱动 1 原始值 (0..=255)
//! [31:24]  Res         保留
//! ```
//!
//! 实际电流：`DRV(0/1) 电流 / 255 × 200 mA`。
//!
//! 本模块**只做解码**，不改变任何字节布局，可被 CSV、波形、产测共同复用。

/// 驱动满量程电流（mA）：`Drv = 255` 时对应 200 mA
///
/// 出处：厂商《(GH)M3x2x_EVK 工具使用指南》——「实际电流 = DRV(0/1) 电流 /
/// 255 * 200mA」。
///
/// 注意：UProtocol 的 `Record` **不携带**驱动满量程编码字段。GH3220 产测里
/// 若要按真实 mA 判定，需在卡控 YAML 显式配置 `compute.led_current_ma`
/// （GH3220 的 `choose_led_current` 优先用配置值）。
pub const DRV_FULL_SCALE_MA: f32 = 200.0;

/// 各增益档对应的 TIA 增益电阻（kΩ）
///
/// 出处：厂商《(GH)M3x2x_EVK 工具使用指南》「RXX_TIA_GAIN 对应的增益电阻」表，
/// 逐项一致（0→10、1→25、2→50、3→75、4→100、5→250、6→500、7→750、8→1000、
/// 9→1250、10→1500、11→1750、12→2000）。
///
/// 档位**不是等比**（0→4 步进 25，4→5 跳到 250，6 以后步进 250），
/// 必须查表，不能按公式推算。13..=15 未定义，`tia_gain_kohm()` 返回 `None`。
const TIA_GAIN_KOHM: [u16; 13] = [10, 25, 50, 75, 100, 250, 500, 750, 1000, 1250, 1500, 1750, 2000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgcInfo {
    /// [3:0] 增益档（0..=12 有效）
    pub gain: u8,
    /// [5:4] BG 抵消
    pub bg_cancel: u8,
    /// [7:6] 保留低位
    pub res_lo: u8,
    /// [15:8] Drv0 原始值
    pub drv0_raw: u8,
    /// [23:16] Drv1 原始值
    pub drv1_raw: u8,
    /// [31:24] 保留高位
    pub res_hi: u8,
}

impl AgcInfo {
    /// 从设备上报的 u32 解出各字段
    pub fn parse(word: u32) -> Self {
        Self {
            gain: (word & 0x0F) as u8,
            bg_cancel: ((word >> 4) & 0x03) as u8,
            res_lo: ((word >> 6) & 0x03) as u8,
            drv0_raw: ((word >> 8) & 0xFF) as u8,
            drv1_raw: ((word >> 16) & 0xFF) as u8,
            res_hi: ((word >> 24) & 0xFF) as u8,
        }
    }

    /// 增益电阻（kΩ）；增益档 ≥ 13 时返回 `None`（不猜）
    pub fn tia_gain_kohm(&self) -> Option<u16> {
        TIA_GAIN_KOHM.get(self.gain as usize).copied()
    }

    /// Drv0 实际电流（mA）= `raw / 255 × 200`
    pub fn drv0_ma(&self) -> f32 {
        drv_raw_to_ma(self.drv0_raw)
    }

    /// Drv1 实际电流（mA）
    pub fn drv1_ma(&self) -> f32 {
        drv_raw_to_ma(self.drv1_raw)
    }

    /// 两路驱动电流之和（mA）—— 产测里的「总出光电流」
    pub fn drv_sum_ma(&self) -> f32 {
        self.drv0_ma() + self.drv1_ma()
    }
}

/// 原始 Drv 值换算成 mA
pub fn drv_raw_to_ma(raw: u8) -> f32 {
    raw as f32 / 255.0 * DRV_FULL_SCALE_MA
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 由各字段拼出一个 u32（便于构造用例）
    fn word(gain: u8, bg: u8, res_lo: u8, drv0: u8, drv1: u8, res_hi: u8) -> u32 {
        (res_hi as u32) << 24
            | (drv1 as u32) << 16
            | (drv0 as u32) << 8
            | (res_lo as u32) << 6
            | (bg as u32) << 4
            | gain as u32
    }

    #[test]
    fn parse_bitfields() {
        let info = AgcInfo::parse(word(3, 1, 2, 0x12, 0xA5, 0x7F));
        assert_eq!(info.gain, 3);
        assert_eq!(info.bg_cancel, 1);
        assert_eq!(info.res_lo, 2);
        assert_eq!(info.drv0_raw, 0x12);
        assert_eq!(info.drv1_raw, 0xA5);
        assert_eq!(info.res_hi, 0x7F);
    }

    /// 手工按位计算的一组值（不是用被测函数反推的）
    #[test]
    fn parse_raw_word_by_hand() {
        // 0x00A5_0073
        //   0x73 = 0111_0011 → Gain=3, Bg cancel=3(bit5:4=11), Res=1(bit7:6=01)
        //   0x00 = Drv0
        //   0xA5 = Drv1
        //   0x00 = Res_hi
        let info = AgcInfo::parse(0x00A5_0073);
        assert_eq!(info.gain, 0x3);
        assert_eq!(info.bg_cancel, 0x3);
        assert_eq!(info.res_lo, 0x1);
        assert_eq!(info.drv0_raw, 0x00);
        assert_eq!(info.drv1_raw, 0xA5);
        assert_eq!(info.res_hi, 0x00);
    }

    #[test]
    fn drv_full_scale() {
        assert_eq!(drv_raw_to_ma(0), 0.0);
        assert!((drv_raw_to_ma(255) - 200.0).abs() < 1e-6);
        assert!((drv_raw_to_ma(128) - 100.392).abs() < 0.01);
    }

    #[test]
    fn gain_table_all_13() {
        let expected = [10, 25, 50, 75, 100, 250, 500, 750, 1000, 1250, 1500, 1750, 2000];
        for (gain, kohm) in expected.iter().enumerate() {
            let info = AgcInfo::parse(word(gain as u8, 0, 0, 0, 0, 0));
            assert_eq!(info.tia_gain_kohm(), Some(*kohm), "gain={gain}");
        }
    }

    /// 与厂商《工具使用指南》「RXX_TIA_GAIN 对应的增益电阻」表逐项对照。
    ///
    /// 这张表**不是等比数列**（100→250 是跳变），必须原样硬编码；
    /// 若有人「优化」成公式，这个测试会失败。
    #[test]
    fn gain_table_matches_vendor_reference() {
        // 出处逐行抄录，独立于被测常量，避免同义反复
        const VENDOR_DOC: [(u8, u16); 13] = [
            (0, 10),
            (1, 25),
            (2, 50),
            (3, 75),
            (4, 100),
            (5, 250),
            (6, 500),
            (7, 750),
            (8, 1000),
            (9, 1250),
            (10, 1500),
            (11, 1750),
            (12, 2000),
        ];
        assert_eq!(VENDOR_DOC.len(), TIA_GAIN_KOHM.len());
        for (gain, kohm) in VENDOR_DOC {
            assert_eq!(
                TIA_GAIN_KOHM[gain as usize], kohm,
                "gain={gain} 与厂商文档不一致"
            );
        }
    }

    /// 文档写明「实际电流 = DRV(0/1) 电流 / 255 * 200mA」
    #[test]
    fn drv_current_matches_vendor_formula() {
        // 逐点验算 drv/255*200，而不是反过来用被测函数推期望值
        for raw in [0u8, 1, 51, 102, 153, 204, 255] {
            let expected = raw as f64 / 255.0 * 200.0;
            let actual = drv_raw_to_ma(raw) as f64;
            assert!(
                (actual - expected).abs() < 0.01,
                "raw={raw}: 期望 {expected}, 实际 {actual}"
            );
        }
        assert!((drv_raw_to_ma(255) - 200.0).abs() < 1e-6, "满量程应为 200mA");
    }

    #[test]
    fn gain_undefined_is_none() {
        for gain in [13u8, 14, 15] {
            let info = AgcInfo::parse(word(gain, 0, 0, 0, 0, 0));
            assert_eq!(info.tia_gain_kohm(), None, "gain={gain} 不应给出猜测值");
        }
    }

    #[test]
    fn drv_monotonic() {
        let mut last = -1.0f32;
        for raw in [0u8, 1, 32, 64, 128, 200, 254, 255] {
            let current = drv_raw_to_ma(raw);
            assert!(current > last, "raw={raw} 应递增");
            last = current;
        }
    }

    #[test]
    fn drv_currents_are_independent() {
        let info = AgcInfo::parse(word(8, 0, 0, 255, 0, 0));
        assert!((info.drv0_ma() - 200.0).abs() < 1e-6);
        assert_eq!(info.drv1_ma(), 0.0);
        assert!((info.drv_sum_ma() - 200.0).abs() < 1e-6);

        let both = AgcInfo::parse(word(8, 0, 0, 255, 255, 0));
        assert!((both.drv_sum_ma() - 400.0).abs() < 1e-5);
    }
}
