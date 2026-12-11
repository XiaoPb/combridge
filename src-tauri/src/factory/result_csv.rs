//! 产测结果 CSV 的表头与行构造（本轮 S2，从 `gh3036::factory_test` 上提）。
//!
//! GH3220 的产测结果 CSV 必须与 GH3036 **逐列一致**，所以表头与取值的格式化
//! 规则只能有一份实现。GH3036 侧改为转调本模块，并有用例锁定**逐字节不变**。
//!
//! 列结构（108 列）：
//!
//! ```text
//! timestamp, datetime, overall_result, error_code, device_info,
//! chip_init_status, compute_mode, uuid,
//! base_noise_0..base_noise_3,
//! 对 i in 0..32: ppg_noise_i, lpctr_i, lplctr_i
//! ```
//!
//! 注意 `ppg_noise / lpctr / lplctr` 是**交错**排列的（不是三段），改动会破坏
//! 产线下游脚本，模块内有用例锁定。

use crate::factory::measurement::{ChannelMeasurement, FactoryComputeMode};

/// `base_noise` 的列数（GH3036 用 4 通道）
pub const BASE_NOISE_CHANNELS: usize = 4;
/// `ppg_noise / lpctr / lplctr` 的列数
pub const WIDE_CHANNELS: usize = 32;

/// 一个测试项的测量列集合
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FactoryResultColumns {
    pub chip_init_status: u16,
    pub uuid: Vec<u8>,
    pub compute_mode: FactoryComputeMode,
    pub base_noise: Vec<ChannelMeasurement>,
    pub ppg_noise: Vec<ChannelMeasurement>,
    pub lpctr: Vec<ChannelMeasurement>,
    pub lplctr: Vec<ChannelMeasurement>,
}

/// `compute_mode=mcu` 时的诊断列（追加在既有列之后，不改变 GH3036 布局）
///
/// 这些字段回答的是产线最常问的三个问题：**固件给没给**（`n`）、
/// **通信花了多久**（`polls` / `sampling_ms`）、**失败在哪一环**（`mpt_error`）。
/// 之前这些信息只在日志里，事后无法追溯。
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MptDiagnostics {
    /// 各测项的固件返回通道数，形如 `base_noise=4;ppg_noise=24`
    pub counts: String,
    /// 首个失败的判定码（`RESULT_COUNT_MISMATCH` 等），全部成功时为空
    pub error_code: String,
    /// 采样阶段累计耗时（毫秒）
    pub sampling_ms: u64,
}

/// 生成表头
pub fn headers() -> Vec<String> {
    let mut headers: Vec<String> = vec![
        "timestamp".to_string(),
        "datetime".to_string(),
        "overall_result".to_string(),
        "error_code".to_string(),
        "device_info".to_string(),
        "chip_init_status".to_string(),
        "compute_mode".to_string(),
        "uuid".to_string(),
    ];

    for i in 0..BASE_NOISE_CHANNELS {
        headers.push(format!("base_noise_{i}"));
    }

    for i in 0..WIDE_CHANNELS {
        headers.push(format!("ppg_noise_{i}"));
        headers.push(format!("lpctr_{i}"));
        headers.push(format!("lplctr_{i}"));
    }

    headers
}

/// MPT 诊断列的表头（追加在 [`headers()`] 之后）
pub fn mpt_headers() -> [&'static str; 3] {
    ["mpt_counts", "mpt_error", "mpt_sampling_ms"]
}

/// 生成数据行（列顺序必须与 [`headers`] 对齐）
#[allow(clippy::too_many_arguments)]
pub fn build_row(
    timestamp: u64,
    overall_result: &str,
    error_code: &str,
    device_info: &str,
    columns: &FactoryResultColumns,
) -> Vec<String> {
    let datetime = chrono::DateTime::from_timestamp_millis(timestamp as i64)
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default();

    let uuid_str = columns
        .uuid
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join("");

    let base_noise = pad_channels(&columns.base_noise, BASE_NOISE_CHANNELS);
    let ppg_noise = pad_channels(&columns.ppg_noise, WIDE_CHANNELS);
    let lpctr = pad_channels(&columns.lpctr, WIDE_CHANNELS);
    let lplctr = pad_channels(&columns.lplctr, WIDE_CHANNELS);

    let mut row = vec![
        timestamp.to_string(),
        datetime,
        overall_result.to_string(),
        error_code.to_string(),
        device_info.to_string(),
        columns.chip_init_status.to_string(),
        columns.compute_mode.as_str().to_string(),
        uuid_str,
    ];

    row.extend(base_noise);

    for i in 0..WIDE_CHANNELS {
        row.push(ppg_noise[i].clone());
        row.push(lpctr[i].clone());
        row.push(lplctr[i].clone());
    }

    row
}

/// 在既有行末尾追加 MPT 诊断列（与 [`mpt_headers()`] 对齐）。
///
/// 单独成函数而不是塞进 [`build_row`]：GH3036 的 CSV 布局必须保持 108 列不变，
/// 只有调用方明确要诊断时才追加。
pub fn append_mpt_columns(
    mut row: Vec<String>,
    diagnostics: Option<&MptDiagnostics>,
) -> Vec<String> {
    match diagnostics {
        None => row,
        Some(diag) => {
            row.push(diag.counts.clone());
            row.push(diag.error_code.clone());
            row.push(if diag.sampling_ms == 0 {
                String::new()
            } else {
                diag.sampling_ms.to_string()
            });
            row
        }
    }
}

/// 补齐到 `max_count` 列，缺失写空串
pub fn pad_channels(data: &[ChannelMeasurement], max_count: usize) -> Vec<String> {
    let mut result: Vec<String> = data.iter().map(csv_measurement).collect();
    while result.len() < max_count {
        result.push(String::new());
    }
    result
}

/// 单个测量的 CSV 文本：优先有限的计算值，其次原始值，都没有写空串
pub fn csv_measurement(measurement: &ChannelMeasurement) -> String {
    measurement
        .computed_value
        .filter(|value| value.is_finite())
        .map(|value| value.to_string())
        .or_else(|| measurement.device_value.map(|value| value.to_string()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表头必须与改动前 GH3036 的输出逐项一致（108 列，交错排列）
    #[test]
    fn headers_match_gh3036_layout_exactly() {
        let headers = headers();
        assert_eq!(headers.len(), 8 + 4 + 32 * 3);
        assert_eq!(
            &headers[..8],
            [
                "timestamp",
                "datetime",
                "overall_result",
                "error_code",
                "device_info",
                "chip_init_status",
                "compute_mode",
                "uuid"
            ]
            .map(String::from)
            .as_slice()
        );
        assert_eq!(headers[8], "base_noise_0");
        assert_eq!(headers[11], "base_noise_3");
        // 交错：ppg_noise_0, lpctr_0, lplctr_0, ppg_noise_1, ...
        assert_eq!(headers[12], "ppg_noise_0");
        assert_eq!(headers[13], "lpctr_0");
        assert_eq!(headers[14], "lplctr_0");
        assert_eq!(headers[15], "ppg_noise_1");
        assert_eq!(headers.last().unwrap(), "lplctr_31");
    }

    #[test]
    fn row_length_matches_header_length() {
        let columns = FactoryResultColumns::default();
        let row = build_row(1700000000000, "PASS", "", "dev", &columns);
        assert_eq!(row.len(), headers().len());
    }

    #[test]
    fn measurement_prefers_computed_then_device_then_empty() {
        let computed = ChannelMeasurement {
            computed_value: Some(12.5),
            device_value: Some(7),
        };
        assert_eq!(csv_measurement(&computed), "12.5");

        assert_eq!(csv_measurement(&ChannelMeasurement::from_device(7)), "7");
        assert_eq!(csv_measurement(&ChannelMeasurement::failed()), "");

        // 非有限值不算有效计算值，退回原始值
        let nan = ChannelMeasurement {
            computed_value: Some(f64::NAN),
            device_value: Some(7),
        };
        assert_eq!(csv_measurement(&nan), "7");

        let inf_only = ChannelMeasurement {
            computed_value: Some(f64::INFINITY),
            device_value: None,
        };
        assert_eq!(csv_measurement(&inf_only), "");
    }

    #[test]
    fn pad_preserves_existing_and_fills_tail() {
        let data = vec![
            ChannelMeasurement::from_device(1),
            ChannelMeasurement::from_device(2),
        ];
        let padded = pad_channels(&data, 4);
        assert_eq!(padded, vec!["1", "2", "", ""]);

        // 超长数据不截断（与既有行为一致）
        let long = vec![ChannelMeasurement::failed(); 6];
        assert_eq!(pad_channels(&long, 4).len(), 6);
    }

    #[test]
    fn row_values_land_in_documented_columns() {
        let mut columns = FactoryResultColumns::default();
        columns.chip_init_status = 1;
        columns.compute_mode = FactoryComputeMode::Mcu;
        columns.uuid = vec![0xAB, 0xCD];
        columns.base_noise = vec![ChannelMeasurement::from_device(10)];
        columns.ppg_noise = vec![ChannelMeasurement::from_device(20)];
        columns.lpctr = vec![ChannelMeasurement::from_device(30)];
        columns.lplctr = vec![ChannelMeasurement::from_device(40)];

        let row = build_row(1700000000000, "FAIL", "E1", "dev-x", &columns);
        assert_eq!(row[0], "1700000000000");
        assert_eq!(row[2], "FAIL");
        assert_eq!(row[3], "E1");
        assert_eq!(row[4], "dev-x");
        assert_eq!(row[5], "1");
        assert_eq!(row[6], "mcu");
        assert_eq!(row[7], "ABCD");
        assert_eq!(row[8], "10");
        assert_eq!(row[9], "");
        assert_eq!(row[12], "20");
        assert_eq!(row[13], "30");
        assert_eq!(row[14], "40");
        assert_eq!(row[15], "");
    }

    #[test]
    fn datetime_is_formatted_like_gh3036() {
        // 与改动前的 chrono 格式化一致
        let row = build_row(
            1700000000123,
            "PASS",
            "",
            "",
            &FactoryResultColumns::default(),
        );
        assert_eq!(row[1].len(), 19, "YYYY-MM-DD HH:MM:SS");
    }
}
