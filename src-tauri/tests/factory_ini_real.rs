//! 用真实厂商 ini 与测试配置目录验收解析与测项匹配（S4）。
//!
//! **夹具已入库**（`tests/fixtures/gh3220_config/`，4 份厂商功能配置工具导出的
//! ini），因此这些测试在 CI 里**默认就会跑真实样本**，不是只在设了环境变量时才跑。
//!
//! 环境变量可用于临时验证别处的配置目录：
//!
//! ```text
//! GH3220_INI_DIR="E:/.../app_cardiff_a/config"   覆盖配置目录
//! GH3220_INI_SAMPLE="E:/.../Base_Noise.ini"      覆盖单文件样本
//! ```
//!
//! 夹具来自 `gh3038q_v3.3.0/l-evk-t2-gh3220/app_cardiff_a/config`，
//! 已确认不含需要脱敏的信息（`ProductName=Public`）。

use std::path::{Path, PathBuf};

use combridge_rust_lib::factory::ini::GhIniConfig;
use combridge_rust_lib::factory::ini_dir::{resolve_test_config, IniDirError};

/// 仓库内夹具目录
fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/gh3220_config")
}

/// 配置目录：环境变量优先，否则用夹具
fn config_dir() -> PathBuf {
    std::env::var("GH3220_INI_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| fixture_dir())
}

fn sample_file() -> PathBuf {
    std::env::var("GH3220_INI_SAMPLE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| fixture_dir().join("Base_Noise_TEST1_100Hz_1212.ini"))
}

/// 夹具必须在库里，否则这些测试就白跑了
#[test]
fn fixtures_are_present() {
    let dir = fixture_dir();
    assert!(dir.is_dir(), "夹具目录缺失: {}", dir.display());
    for name in [
        "Base_Noise_TEST1_100Hz_1212.ini",
        "PPG_Noise_TEST1_100Hz_1212.ini",
        "LPCTR_TEST1_100Hz_1212.ini",
        "LPLCTR_TEST1_100Hz_1212.ini",
    ] {
        let path = dir.join(name);
        assert!(path.is_file(), "夹具缺失: {}", path.display());
        let size = std::fs::metadata(&path).expect("metadata").len();
        assert!(size > 10_000, "{name} 大小异常({size}B)，可能不是真实样本");
    }
}

#[test]
fn real_ini_parses_and_cross_checks() {
    let path = sample_file();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读取样本 ini 失败 {}: {e}", path.display()));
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
    assert!(errors.is_empty(), "交叉校验未通过: {errors:?}");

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
///
/// 断言的是**具体条数**，任何解析回归都会让它变红。
#[test]
fn real_config_dir_resolves_all_four_tests() {
    let dir = config_dir();

    // (测项, 期望文件名, 期望可下发条数)
    let expected = [
        ("base_noise", "Base_Noise_TEST1_100Hz_1212.ini", 48),
        ("ppg_noise", "PPG_Noise_TEST1_100Hz_1212.ini", 107),
        ("lpctr", "LPCTR_TEST1_100Hz_1212.ini", 96),
        ("lplctr", "LPLCTR_TEST1_100Hz_1212.ini", 90),
    ];

    for (test, filename, expected_regs) in expected {
        let path = resolve_test_config(&dir, test)
            .unwrap_or_else(|e| panic!("{test} 解析失败: {e}"));
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            filename,
            "{test} 匹配到了错误的文件"
        );

        let text = std::fs::read_to_string(&path).expect("读取失败");
        let cfg = GhIniConfig::parse(&text).unwrap_or_else(|e| panic!("{test} 解析失败: {e}"));
        let cross = cfg.cross_check();
        assert!(cross.is_empty(), "{test} 交叉校验未通过: {cross:?}");

        // 每份配置都必须标注是 GH3220 的（防止误用别的芯片的配置）
        assert_eq!(
            cfg.init_info.get("SensorType").map(String::as_str),
            Some("GH3220"),
            "{test} 的 SensorType 不是 GH3220"
        );

        let regs = cfg
            .to_reg_list(&[combridge_rust_lib::factory::ini::IniRegSource::RegisterTables])
            .expect("应有可下发寄存器");
        assert_eq!(
            regs.len(),
            expected_regs,
            "{test} 可下发条数变化（{} → {}），解析逻辑可能回归",
            expected_regs,
            regs.len()
        );
        eprintln!("{test}: {} → 可下发 {} 条", path.display(), regs.len());
    }
}

/// `lpctr` 绝不能命中 `LPLCTR` 的文件（否则 LPLCTR 测试会读到 LPCTR 的配置）。
#[test]
fn lpctr_never_resolves_to_lplctr_file() {
    let dir = config_dir();
    let lpctr = resolve_test_config(&dir, "lpctr").expect("lpctr 应能找到配置");
    let name = lpctr
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_ascii_lowercase();
    assert!(!name.contains("lplctr"), "lpctr 错误地匹配到了 {name}");

    // 只放 LPLCTR 文件的目录里找 lpctr 必须是 NotFound
    let only_lplctr = std::env::temp_dir().join(format!(
        "combridge-only-lplctr-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&only_lplctr);
    std::fs::create_dir_all(&only_lplctr).unwrap();
    std::fs::write(
        only_lplctr.join("LPLCTR_TEST1_100Hz_1212.ini"),
        b"[InitInfo]\n",
    )
    .unwrap();

    let err = resolve_test_config(&only_lplctr, "lpctr").unwrap_err();
    assert!(matches!(err, IniDirError::NotFound { .. }), "{err}");
    let _ = std::fs::remove_dir_all(&only_lplctr);
}

/// 4 份配置之间的关键寄存器差异，用于确认「切换测项 = 换 ini」的设计成立。
///
/// 若厂商重新导出配置导致这些地址变化，这里会提示需要复核产测逻辑。
#[test]
fn four_configs_differ_in_expected_registers() {
    let dir = config_dir();
    let load = |test: &str| -> Vec<(u16, u16)> {
        let path = resolve_test_config(&dir, test).expect("resolve");
        let text = std::fs::read_to_string(&path).expect("read");
        GhIniConfig::parse(&text)
            .expect("parse")
            .to_reg_list(&[combridge_rust_lib::factory::ini::IniRegSource::RegisterTables])
            .expect("reg list")
    };

    let base = load("base_noise");
    let ppg = load("ppg_noise");
    let lpctr = load("lpctr");
    let lplctr = load("lplctr");

    let value_of = |regs: &[(u16, u16)], addr: u16| -> Option<u16> {
        regs.iter().find(|(a, _)| *a == addr).map(|(_, v)| *v)
    };

    // 0x21BA 是通道数配置：底噪是 2 通道，其余三份是 24 通道
    assert_eq!(value_of(&base, 0x21BA), Some(0x0004), "底噪通道数");
    assert_eq!(value_of(&ppg, 0x21BA), Some(0x0018), "PPG 通道数");
    assert_eq!(value_of(&lpctr, 0x21BA), Some(0x0018), "LPCTR 通道数");
    assert_eq!(value_of(&lplctr, 0x21BA), Some(0x0018), "LPLCTR 通道数");

    // 0x1006 每份各不相同（每份配置的标识字）
    let ids = [
        value_of(&base, 0x1006),
        value_of(&ppg, 0x1006),
        value_of(&lpctr, 0x1006),
        value_of(&lplctr, 0x1006),
    ];
    let unique: std::collections::HashSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), 4, "四份配置的 0x1006 应各不相同: {ids:?}");

    // 底噪配置缺少 PPG/CTR 才有的通道使能扩展（0x21C0 起）
    assert_eq!(value_of(&base, 0x21C0), None, "底噪不应有 0x21C0");
    assert!(value_of(&ppg, 0x21C0).is_some(), "PPG 应有 0x21C0");
}
