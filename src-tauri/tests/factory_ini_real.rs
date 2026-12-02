//! 用真实厂商 ini 验收 ini 解析器（计划 G3-S6）。
//!
//! 样本不入库（含产品识别信息），通过环境变量传入：
//!
//! ```text
//! GH3220_INI_SAMPLE="E:/.../HR_SPO2_NADT_ADT_V4300.ini" cargo test --lib factory::ini_real
//! ```
//!
//! 未设置变量时整组跳过（CI 默认不跑）。

use combridge_rust_lib::factory::ini::GhIniConfig;

fn sample_path() -> Option<String> {
    std::env::var("GH3220_INI_SAMPLE").ok()
}

#[test]
fn real_ini_parses_and_cross_checks() {
    let Some(path) = sample_path() else {
        eprintln!("跳过：未设置 GH3220_INI_SAMPLE");
        return;
    };
    let text = std::fs::read_to_string(&path).expect("读取样本 ini 失败");
    let cfg = GhIniConfig::parse(&text).expect("真实 ini 应能解析");

    // 产品识别信息必须能拿到
    assert!(!cfg.init_info.is_empty(), "InitInfo 为空");
    eprintln!("产品信息: {}", cfg.product_summary());

    // 两个可直接下发的寄存器表都要有内容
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

    // 解码出来的压缩表示也要有内容
    eprintln!(
        "解码: driver-config={:?} 条 / virtual-register={:?} 条",
        cfg.driver_config.as_ref().map(|r| r.len()),
        cfg.virtual_registers.as_ref().map(|r| r.len())
    );

    // 交叉校验：table 节必须齐全且条数与声明一致
    let errors = cfg.cross_check();
    if !errors.is_empty() {
        for err in &errors {
            eprintln!("[cross-check] {err}");
        }
        panic!("交叉校验未通过（共 {} 条）", errors.len());
    }

    // 紧凑节仅供参考：打印而不是参与下发
    for line in cfg.compact_stream_summary() {
        eprintln!("紧凑节: {line}");
    }

    // 下发列表不应为空，且只能来自 table 节
    let regs = cfg
        .to_reg_list(&[combridge_rust_lib::factory::ini::IniRegSource::RegisterTables])
        .expect("应能生成寄存器下发列表");
    assert!(!regs.is_empty());
    assert_eq!(regs.len(), drv.regs.len() + algo.regs.len(), "下发内容应等于两个 table 之和");
    eprintln!("可下发寄存器 {} 条，首条 {:?}", regs.len(), regs.first());

    // 被跳过的节要有原因（apk-config 等）
    for (section, reason) in &cfg.skipped {
        eprintln!("跳过 [{section}]: {reason}");
    }
    for warning in &cfg.warnings {
        eprintln!("告警: {warning}");
    }
}
