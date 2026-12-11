//! 用仓库内的产测卡控配置验收解析与格式对齐（S6）。
//!
//! 关键断言：GH3220 与 GH3036 的 YAML **字段结构一致**——同一套
//! `FactoryThresholdConfig` 反序列化，同一组测项名。

use combridge_rust_lib::factory::measurement::FactoryComputeMode;
use combridge_rust_lib::factory::plan::FACTORY_TEST_ITEMS;
use combridge_rust_lib::factory::result_csv;
use combridge_rust_lib::gh3036::threshold_config::FactoryThresholdConfig;

fn config_path(name: &str) -> std::path::PathBuf {
    // 源文件在仓库根 `config/factory/`（src-tauri/config 是运行期目录，已 gitignore），
    // 由 tauri.conf.json 映射到安装后的 `<exe>/config/factory/`
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("config/factory")
        .join(name)
}

fn load(name: &str) -> FactoryThresholdConfig {
    let text = std::fs::read_to_string(config_path(name))
        .unwrap_or_else(|e| panic!("读取 {name} 失败: {e}"));
    FactoryThresholdConfig::from_yaml(&text).unwrap_or_else(|e| panic!("{name} 解析失败: {e}"))
}

#[test]
fn gh3220_config_parses_with_gh3036_schema() {
    let config = load("factory_config_GH3220.yaml");
    assert_eq!(config.project, "GH3220");
    assert_eq!(config.chip.as_deref(), Some("gh3220"));
    assert!(config.validate().is_ok(), "{:?}", config.validate());

    // 6 个测项全部存在且启用（与 GH3036 同名同序）
    let tests = &config.tests;
    assert!(tests.chip_init.as_ref().is_some_and(|t| t.enabled));
    assert!(tests.chip_uid.as_ref().is_some_and(|t| t.enabled));
    assert!(tests.base_noise.as_ref().is_some_and(|t| t.enabled));
    assert!(tests.ppg_noise.as_ref().is_some_and(|t| t.enabled));
    assert!(tests.lpctr.as_ref().is_some_and(|t| t.enabled));
    assert!(tests.lplctr.as_ref().is_some_and(|t| t.enabled));
}

/// 两份配置的**字段集合**必须一致：否则「格式和 GH3036 保持一致」就是假话。
#[test]
fn both_chips_expose_the_same_test_item_fields() {
    let gh3036 = load("factory_config_GH3036.yaml");
    let gh3220 = load("factory_config_GH3220.yaml");

    #[derive(Debug, PartialEq)]
    struct Shape {
        enabled: bool,
        mode: Option<u8>,
        unit: Option<String>,
        has_compute: bool,
        has_global_threshold: bool,
        has_channel_rules: bool,
    }

    fn shape(
        item: Option<&combridge_rust_lib::gh3036::threshold_config::TestItemConfig>,
    ) -> Option<Shape> {
        // 只锁**结构**，不比对具体数值：
        // - `channels` 是芯片实测通道数（GH3036 8 通道 vs GH3220 底噪 4 通道）
        // - `channel_rule_count` 取决于各芯片的通道分组（4 通道 1 组 vs 8 通道 2 组）
        item.map(|i| Shape {
            enabled: i.enabled,
            mode: i.mode,
            unit: i.unit.clone(),
            has_compute: i.compute.is_some(),
            has_global_threshold: i.global_threshold.is_some(),
            has_channel_rules: i.channel_rules.as_ref().is_some_and(|r| !r.is_empty()),
        })
    }

    assert_eq!(
        shape(gh3036.tests.chip_init.as_ref()),
        shape(gh3220.tests.chip_init.as_ref()),
        "chip_init 字段应一致"
    );
    assert_eq!(
        shape(gh3036.tests.chip_uid.as_ref()),
        shape(gh3220.tests.chip_uid.as_ref()),
        "chip_uid 字段应一致"
    );
    assert_eq!(
        shape(gh3036.tests.base_noise.as_ref()),
        shape(gh3220.tests.base_noise.as_ref()),
        "base_noise 字段应一致"
    );
    assert_eq!(
        shape(gh3036.tests.ppg_noise.as_ref()),
        shape(gh3220.tests.ppg_noise.as_ref()),
        "ppg_noise 字段应一致"
    );
    assert_eq!(
        shape(gh3036.tests.lpctr.as_ref()),
        shape(gh3220.tests.lpctr.as_ref()),
        "lpctr 字段应一致"
    );
    assert_eq!(
        shape(gh3036.tests.lplctr.as_ref()),
        shape(gh3220.tests.lplctr.as_ref()),
        "lplctr 字段应一致"
    );
}

#[test]
fn gh3220_compute_blocks_are_fully_specified() {
    let config = load("factory_config_GH3220.yaml");

    for item in [
        config.tests.base_noise.as_ref(),
        config.tests.ppg_noise.as_ref(),
        config.tests.lpctr.as_ref(),
        config.tests.lplctr.as_ref(),
    ] {
        let compute = item.and_then(|i| i.compute.as_ref()).expect("测量测项必须有 compute");
        assert!(compute.sample_rate_hz.is_some());
        assert!(compute.min_number.is_some());
        // 采样时长**必须留空**：窗口由代码按测项决定
        // （噪声 3.0s + 余量 / CTR 1.5s，与固件 MPT 口径一致）。
        // 在这里写死 timeout_ms 会把内置窗口覆盖掉。
        assert!(
            compute.timeout_ms.is_none(),
            "compute.timeout_ms 不应写死，采样窗口由代码决定"
        );
    }
}

/// GH3220 结果 CSV 与 GH3036 必须同列（同表头）
#[test]
fn result_csv_layout_is_shared() {
    let headers = result_csv::headers();
    assert_eq!(headers.len(), 8 + 4 + 96);
    assert_eq!(headers[8], "base_noise_0");
    assert_eq!(headers[12], "ppg_noise_0");
    assert_eq!(headers[13], "lpctr_0");
    assert_eq!(headers[14], "lplctr_0");

    // 默认 compute_mode 是 app（mcu 未实现）
    assert_eq!(FactoryComputeMode::default(), FactoryComputeMode::App);
}

#[test]
fn test_item_names_match_the_shared_constant() {
    let config = load("factory_config_GH3220.yaml");
    let enabled: Vec<&str> = [
        ("chip_init", config.tests.chip_init.as_ref()),
        ("chip_uid", config.tests.chip_uid.as_ref()),
        ("base_noise", config.tests.base_noise.as_ref()),
        ("ppg_noise", config.tests.ppg_noise.as_ref()),
        ("lpctr", config.tests.lpctr.as_ref()),
        ("lplctr", config.tests.lplctr.as_ref()),
    ]
    .into_iter()
    .filter(|(_, item)| item.is_some_and(|i| i.enabled))
    .map(|(name, _)| name)
    .collect();

    assert_eq!(enabled, FACTORY_TEST_ITEMS.to_vec());
}
