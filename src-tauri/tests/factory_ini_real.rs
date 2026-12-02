//! 用真实测试配置目录验收 ini 解析与测项匹配（S4）。
//!
//! 样本不入库（厂商产物），通过环境变量传入目录：
//!
//! ```text
//! GH3220_INI_DIR="E:/.../app_cardiff_a/config" cargo test --test factory_ini_real
//! ```
//!
//! 未设置时整组跳过。

use combridge_rust_lib::factory::ini::GhIniConfig;
use combridge_rust_lib::factory::ini_dir::{resolve_test_config, IniDirError};

fn sample_dir() -> Option<std::path::PathBuf> {
    std::env::var("GH3220_INI_DIR").ok().map(std::path::PathBuf::from)
}

fn sample_file() -> Option<String> {
    std::env::var("GH3220_INI_SAMPLE").ok()
}

#[test]
fn real_ini_parses_and_cross_checks() {
    let Some(path) = sample_file() else {
        eprintln!("跳过：未设置 GH3220_INI_SAMPLE");
        return;
    };
    let text = std::fs::read_to_string(&path).expect("读取样本 ini 失败");
    let cfg = GhIniConfig::parse(&text).expect("真实 ini 应能解析");

    assert!(!cfg.init_info.is_empty(), "InitInfo 为空");
    eprintln!("产品信息: {}", cfg.product_summary());

    let drv = cfg.table("drvregister-table").expect("drvregister-table");
    let algo = cfg.table("algoregister-table").expect("algoregister-table");
    assert!(!drv.regs.is_empty(), "drvregister-table 为空");
    assert!(!algo.regs.is_empty(), "algoregister-table 为空");
    eprintln!(
        "表: drv={} 条（声明 {:?}） / algo={} 条（声明 {:?}）",
        drv.regs.len(),
        drv.declared_len,
        algo.regs.len(),
        algo.declared_len
    );

    let errors = cfg.cross_check();
    if !errors.is_empty() {
        for err in &errors {
            eprintln!("[cross-check] {err}");
        }
        panic!("交叉校验未通过（共 {} 条）", errors.len());
    }

    let regs = cfg
        .to_reg_list(&[combridge_rust_lib::factory::ini::IniRegSource::RegisterTables])
        .expect("应能生成寄存器下发列表");
    assert!(!regs.is_empty());
    assert_eq!(
        regs.len(),
        drv.regs.len() + algo.regs.len(),
        "下发内容应等于两个 table 之和"
    );
    eprintln!("可下发寄存器 {} 条", regs.len());
}

/// 4 个测项必须各自命中正确的文件，且都能解析、校验通过。
#[test]
fn real_config_dir_resolves_all_four_tests() {
    let Some(dir) = sample_dir() else {
        eprintln!("跳过：未设置 GH3220_INI_DIR");
        return;
    };

    let expected = [
        ("base_noise", "Base_Noise_TEST1_100Hz_1212.ini"),
        ("ppg_noise", "PPG_Noise_TEST1_100Hz_1212.ini"),
        ("lpctr", "LPCTR_TEST1_100Hz_1212.ini"),
        ("lplctr", "LPLCTR_TEST1_100Hz_1212.ini"),
    ];

    for (test, filename) in expected {
        let path = resolve_test_config(&dir, test)
            .unwrap_or_else(|e| panic!("{test} 解析失败: {e}"));
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            filename,
            "{test} 匹配到了错误的文件"
        );

        let text = std::fs::read_to_string(&path).expect("读取失败");
        let cfg = GhIniConfig::parse(&text).unwrap_or_else(|e| panic!("{test} 解析失败: {e}"));
        assert!(
            cfg.cross_check().is_empty(),
            "{test} 交叉校验未通过: {:?}",
            cfg.cross_check()
        );

        // 每份配置都必须标注是 GH3220 的（防止误用别的芯片的配置）
        assert_eq!(
            cfg.init_info.get("SensorType").map(String::as_str),
            Some("GH3220"),
            "{test} 的 SensorType 不是 GH3220"
        );

        let regs = cfg
            .to_reg_list(&[combridge_rust_lib::factory::ini::IniRegSource::RegisterTables])
            .expect("应有可下发寄存器");
        eprintln!("{test}: {} → 可下发 {} 条", path.display(), regs.len());
    }
}

/// `lpctr` 绝不能命中 `LPLCTR` 的文件（否则 LPLCTR 测试会读到 LPCTR 的配置）。
#[test]
fn lpctr_never_resolves_to_lplctr_file() {
    let Some(dir) = sample_dir() else {
        eprintln!("跳过：未设置 GH3220_INI_DIR");
        return;
    };
    let lpctr = resolve_test_config(&dir, "lpctr").expect("lpctr 应能找到配置");
    let name = lpctr.file_name().unwrap().to_str().unwrap().to_ascii_lowercase();
    assert!(
        !name.contains("lplctr"),
        "lpctr 错误地匹配到了 {name}"
    );

    // 只放 LPLCTR 文件的目录里找 lpctr 必须是 NotFound
    let only_lplctr = std::env::temp_dir().join(format!(
        "combridge-only-lplctr-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&only_lplctr);
    std::fs::create_dir_all(&only_lplctr).unwrap();
    std::fs::write(only_lplctr.join("LPLCTR_TEST1_100Hz_1212.ini"), b"[InitInfo]\n").unwrap();

    let err = resolve_test_config(&only_lplctr, "lpctr").unwrap_err();
    assert!(matches!(err, IniDirError::NotFound { .. }), "{err}");
    let _ = std::fs::remove_dir_all(&only_lplctr);
}
