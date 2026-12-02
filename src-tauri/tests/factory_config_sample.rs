//! 用真实产测配置验收 YAML 解析（计划 G4-S5）。
//!
//! 直接读取仓库内的 `config/factory/factory_config_GH3220.yaml`，
//! 保证示例配置始终能被解析并校验通过。

use combridge_rust_lib::gh3220::factory::Gh3220FactoryConfig;

fn config_path() -> std::path::PathBuf {
    // 测试工作目录是 src-tauri，配置在仓库根的 config/factory
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("config/factory/factory_config_GH3220.yaml")
}

#[test]
fn sample_config_parses_and_validates() {
    let text = std::fs::read_to_string(config_path()).expect("读取示例配置失败");
    let config = Gh3220FactoryConfig::from_yaml(&text).expect("示例配置应能解析");

    assert_eq!(config.project, "GH3220");
    assert!(!config.tests.is_empty(), "示例配置应至少有一个测项");

    let errors = config.validate();
    assert!(errors.is_empty(), "示例配置校验失败: {errors:?}");

    // 至少覆盖关键测项类型
    let kinds: Vec<&str> = config.tests.iter().map(|t| t.kind.as_str()).collect();
    for expected in ["device_info", "opened_func", "algo_direct", "raw_statistic", "agc_statistic"] {
        assert!(kinds.contains(&expected), "示例配置缺少 {expected} 测项");
    }

    // 功能位：HR(id=1) → 0x0002，且不包含 SPO2(0x0040)
    let mask = config.func_mask();
    assert_eq!(mask & 0x0002, 0x0002, "应包含 HR 功能位");
    assert_eq!(mask & 0x0040, 0, "不应包含 SPO2 功能位");
}
