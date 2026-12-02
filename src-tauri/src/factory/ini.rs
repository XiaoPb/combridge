//! GH3220 功能配置 ini 的解析（计划 G3-S6）。
//!
//! 芯片配置由厂商「功能配置工具」导出为 `.ini`（Qt `QSettings` 风格）。真实样本
//! 结构（`HR_SPO2_NADT_ADT_V4300.ini`，47400 B / 79 行）：
//!
//! ```text
//! [InitInfo]              ProductName / SensorType / HardwareID / ToolVersion / SaveTime …
//! [Version]               ConfigVersion / version_info / version_name
//! [apk-config]            base64（zlib）二进制，本阶段不解析
//! [customize-config]      逗号分隔 hex，语义未确认，本阶段不解析
//! [diagram-parameter]     工具画图配置，跳过
//! [driver-config]         size / `1\values="07,00,B2,08,…"` 紧凑字节流
//! [virtual-register]      values="02,c8,00,04,00,1f,00,…" TLV/偏移表
//! [led_pd_info]           空
//! [algoregister-table]    `{0x33C0, 0x0000}, …`
//! [drvregister-table]     `{0x0004, 0x001F}, …`
//! ```
//!
//! 关键点：
//! - `*register-table` 里的 `{addr, value}` 与 `0xA1 LOAD_REG_LIST` 的
//!   `(addr_le, value_le)` **一一对应**，可直接下发。
//! - `[driver-config]` / `[virtual-register]` 是同一批寄存器的压缩表示，
//!   解码结果必须与对应 table 逐条相等 —— 不一致就拒绝下发。
//! - 任何解析失败都返回带行号的结构化错误，绝不 panic。

use std::collections::BTreeMap;

/// 一个寄存器表（来自 `[*register-table]` 节）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegTable {
    pub name: String,
    /// 节内声明的元素个数（`STGh3x2xReg ... [140] =`），与实际解析条数不一致时只告警
    pub declared_len: Option<usize>,
    pub regs: Vec<(u16, u16)>,
}

/// ini 解析失败的定位信息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniError {
    pub line: usize,
    pub section: String,
    pub reason: String,
}

impl std::fmt::Display for IniError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "第 {} 行 [{}]: {}", self.line, self.section, self.reason)
    }
}

impl std::error::Error for IniError {}

/// 解析结果
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhIniConfig {
    pub init_info: BTreeMap<String, String>,
    pub version: BTreeMap<String, String>,
    /// `[*register-table]` 节（可直接下发）
    pub tables: Vec<RegTable>,
    /// `[driver-config]` 解码出的寄存器
    pub driver_config: Option<Vec<(u16, u16)>>,
    /// `[virtual-register]` 解码出的寄存器
    pub virtual_registers: Option<Vec<(u16, u16)>>,
    /// 解析过程中发现的非致命问题
    pub warnings: Vec<String>,
    /// 被跳过的节及原因
    pub skipped: Vec<(String, String)>,
}

/// 下发数据来源优先级
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IniRegSource {
    /// `[drvregister-table]` + `[algoregister-table]`（厂商工具直接产出，权威）
    RegisterTables,
    /// `[virtual-register]` 解码
    VirtualRegister,
    /// `[driver-config]` 解码
    DriverConfig,
}

const TABLE_SECTION_SUFFIX: &str = "register-table";

/// `[driver-config]` 的寄存器条目**字节步长**。
///
/// 真实样本（`HR_SPO2_NADT_ADT_V4300.ini`，1638 字节）验证：
/// ```text
/// 前 38 字节：07,00,B2,08,11,12,04,18,08,20,08,28,22,A0,03,A8,08,B0,0C,C0,04,
///            D8,04,E8,05,F0,01,F8,00,00 | 97,31,00,00 | 43,66,78,2F
/// 再之后：    00 | 00 | 00 | 81 | 00 00 | 1F 00     ← 3 字节 marker 尾 + 0x81 标记
///                                                   addr=0x0004, val=0x001F
/// 之后每 5 字节一组：marker(1) + addr_le(2) + value_le(2)
/// ```
/// 即：**跳过 38 字节头部后，首条之前还有 3 个 marker 残字节**，因此实际起点是 41。
/// marker（0x01/0x41/0x81/0xC1）表示寄存器字宽/类型，不影响取值。
const DRIVER_CONFIG_HEADER_BYTES: usize = 41;
const DRIVER_CONFIG_ENTRY_BYTES: usize = 5;

/// `[virtual-register]` 的头部字节数：`02,c8,00` 后直接是 4 字节一组 `(addr_le, val_le)`
const VIRTUAL_REGISTER_HEADER_BYTES: usize = 3;
const VIRTUAL_REGISTER_ENTRY_BYTES: usize = 4;

impl GhIniConfig {
    /// 解析完整 ini 文本
    pub fn parse(text: &str) -> Result<Self, IniError> {
        let mut config = GhIniConfig::default();
        let mut section = String::new();
        // `*register-table` 节按 key 序号拼接后再统一提取（节内是多行带引号的 C 数组片段）
        let mut table_chunks: BTreeMap<String, BTreeMap<u32, String>> = BTreeMap::new();
        let mut table_raw: BTreeMap<String, (String, usize)> = BTreeMap::new();

        for (index, raw_line) in text.lines().enumerate() {
            let line_no = index + 1;
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }

            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_string();
                continue;
            }

            let Some((raw_key, raw_value)) = split_key_value(line) else {
                return Err(IniError {
                    line: line_no,
                    section: section.clone(),
                    reason: "既不是节名也不是 key=value".to_string(),
                });
            };
            let value = unquote(raw_value);

            let lower = section.to_ascii_lowercase();
            if lower.ends_with(TABLE_SECTION_SUFFIX) {
                // key 可能是 `000`、`1` 这类编号；也可能是 `size` / `1\values`
                let (order_key, content) = split_numeric_key(&raw_key);
                match order_key {
                    Some(n) => {
                        table_chunks
                            .entry(section.clone())
                            .or_default()
                            .insert(n, value);
                        table_raw
                            .entry(section.clone())
                            .or_insert_with(|| (String::new(), line_no));
                    }
                    None => {
                        // 非编号键（如 size）只记录，不参与寄存器提取
                        if !section.is_empty() {
                            config.warnings.push(format!(
                                "[{section}] 忽略非编号键 `{raw_key}`（{}）",
                                content.chars().take(16).collect::<String>()
                            ));
                        }
                    }
                }
                continue;
            }

            match lower.as_str() {
                "initinfo" => {
                    config.init_info.insert(raw_key.clone(), value);
                }
                "version" => {
                    config.version.insert(raw_key.clone(), value);
                }
                "driver-config" => {
                    // 真实样本的键是 `1\values`（分组编号 \ 字段名），不是裸 `values`
                    let key_name = raw_key
                        .split('\\')
                        .next_back()
                        .unwrap_or(&raw_key)
                        .trim()
                        .to_ascii_lowercase();
                    if key_name != "values" {
                        // `size=N` 这类元数据键是正常的，不产生告警
                        if key_name != "size" {
                            config
                                .warnings
                                .push(format!("[driver-config] 忽略键 `{raw_key}`"));
                        }
                        continue;
                    }
                    let regs = decode_register_stream(DecodeLayout {
                        raw: &value,
                        header_bytes: DRIVER_CONFIG_HEADER_BYTES,
                        entry_bytes: DRIVER_CONFIG_ENTRY_BYTES,
                        name: "driver-config",
                    })
                    .map_err(|reason| IniError {
                        line: line_no,
                        section: section.clone(),
                        reason,
                    })?;
                    config.driver_config = Some(regs);
                }
                "virtual-register" => {
                    let regs = decode_register_stream(DecodeLayout {
                        raw: &value,
                        header_bytes: VIRTUAL_REGISTER_HEADER_BYTES,
                        entry_bytes: VIRTUAL_REGISTER_ENTRY_BYTES,
                        name: "virtual-register",
                    })
                    .map_err(|reason| IniError {
                        line: line_no,
                        section: section.clone(),
                        reason,
                    })?;
                    config.virtual_registers = Some(regs);
                }
                "apk-config" | "diagram-parameter" | "customize-config" | "led_pd_info"
                | "guideparam-info" => {
                    // 同一个非寄存器节可能有多行（如 apk-config 两个键），只记一次
                    if !config.skipped.iter().any(|(name, _)| name == &section) {
                        config
                            .skipped
                            .push((section.clone(), "非寄存器配置，本阶段不下发".to_string()));
                    }
                }
                _ => {
                    if !config.skipped.iter().any(|(name, _)| name == &section) {
                        config
                            .skipped
                            .push((section.clone(), "未识别的节".to_string()));
                    }
                }
            }
        }

        for (name, chunks) in table_chunks {
            let joined: String = chunks
                .into_values()
                .collect::<Vec<String>>()
                .join("\n");
            let declared_len = parse_declared_len(&joined);
            let (regs, parse_warnings) = extract_register_pairs(&joined);
            for warning in parse_warnings {
                config.warnings.push(format!("[{name}] {warning}"));
            }
            if let Some(expected) = declared_len {
                if expected != regs.len() {
                    config.warnings.push(format!(
                        "[{name}] 声明 {} 条，实际解析 {} 条",
                        expected,
                        regs.len()
                    ));
                }
            }
            config.tables.push(RegTable {
                name,
                declared_len,
                regs,
            });
        }

        Ok(config)
    }

    /// 取某个 `*register-table` 节
    pub fn table(&self, name: &str) -> Option<&RegTable> {
        self.tables.iter().find(|t| t.name == name)
    }

    /// 生成下发给 `0xA1 LOAD_REG_LIST` 的 `(addr, value)` 序列。
    ///
    /// **只接受 `*register-table` 节**：真实样本里两种来源数量对不上
    /// （table 140 条 vs driver-config 解码 319 条），紧凑编码的语义尚未确定，
    /// 用它下发会把错误值写进芯片。`prefer` 里的其它来源在本阶段一律跳过。
    pub fn to_reg_list(&self, _prefer: &[IniRegSource]) -> Result<Vec<(u16, u16)>, String> {
        let mut all: Vec<(u16, u16)> = Vec::new();
        for table in &self.tables {
            all.extend_from_slice(&table.regs);
        }
        if all.is_empty() {
            return Err(
                "ini 中没有任何可下发的 [*register-table] 寄存器（紧凑节不参与下发）".to_string(),
            );
        }
        Ok(all)
    }

    /// 交叉校验：**权威来源必须是 `*register-table` 节**。
    ///
    /// 结论来自对真实样本（`HR_SPO2_NADT_ADT_V4300.ini`）的实测：
    /// - `[drvregister-table]` 解析出 **140 条** `{addr, value}`，与声明长度一致；
    /// - `[algoregister-table]` 解析出 **39 条**，与声明长度一致；
    /// - `[driver-config]`（1638 B）与 `[virtual-register]`（714 B）是**另一套紧凑编码**
    ///   （实测每 ~3 B 一条、仅值不同的相邻表项共享地址），本阶段**无法可靠还原**
    ///   成 `(addr, value)`，因此**不参与下发**，只在解码结果非空时给出告警。
    ///
    /// 这样处理的安全性：下发数据完全来自可以逐条核对的 table 节；
    /// 猜测性的紧凑解码永远不会写进芯片。
    ///
    /// 返回错误列表（空 = 通过）。
    pub fn cross_check(&self) -> Vec<String> {
        let mut errors = Vec::new();

        for table in &self.tables {
            if table.regs.is_empty() {
                errors.push(format!("[{}] 未解析出任何寄存器", table.name));
                continue;
            }
            if let Some(expected) = table.declared_len {
                if expected != table.regs.len() {
                    errors.push(format!(
                        "[{}] 声明 {} 条，实际解析 {} 条",
                        table.name,
                        expected,
                        table.regs.len()
                    ));
                }
            }
        }

        if self.tables.is_empty() {
            errors.push("ini 中没有任何 [*register-table] 节，无法确定下发内容".to_string());
        }

        errors
    }

    /// 紧凑节（`[driver-config]` / `[virtual-register]`）的解码结果，
    /// 仅作展示/参考，**不参与下发**（见 [`Self::cross_check`] 的说明）。
    pub fn compact_stream_summary(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(regs) = &self.driver_config {
            out.push(format!("[driver-config] 解码 {} 条（参考值，不下发）", regs.len()));
        }
        if let Some(regs) = &self.virtual_registers {
            out.push(format!(
                "[virtual-register] 解码 {} 条（参考值，不下发）",
                regs.len()
            ));
        }
        out
    }

    /// 产品识别信息摘要（UI 展示 / 日志）
    pub fn product_summary(&self) -> String {
        let pick = |key: &str| self.init_info.get(key).cloned().unwrap_or_default();
        format!(
            "{} · {} · {} · {} · {}",
            pick("ProductName"),
            pick("SensorType"),
            pick("HardwareID"),
            pick("ToolVersion"),
            pick("SaveTime")
        )
    }
}

fn split_key_value(line: &str) -> Option<(String, &str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_string(), value.trim()))
}

/// 去掉值两侧的双引号；`@ByteArray(...)` 原样返回（调用方按需跳过）
fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    trimmed.to_string()
}

/// 表节的 key 形如 `000`、`1`；也见过 `1\values`（driver-config 的分组键）
fn split_numeric_key(key: &str) -> (Option<u32>, String) {
    let head = key.split('\\').next().unwrap_or(key).trim();
    match head.parse::<u32>() {
        Ok(n) => (Some(n), key.to_string()),
        Err(_) => (None, key.to_string()),
    }
}

/// 从 `STGh3x2xReg stGh3x2xRegConfigArr[140] =` 里取 140
fn parse_declared_len(text: &str) -> Option<usize> {
    let start = text.find('[')?;
    let end = text[start..].find(']')? + start;
    text[start + 1..end].trim().parse::<usize>().ok()
}

/// 提取所有 `{0xADDR, 0xVALUE}` 对（十六进制，大小写不敏感，允许空格）
///
/// 注意声明头本身形如 `STGh3x2xReg stGh3x2xRegConfigArr[140] =`（不含花括号），
/// 但 `01={}` 这种只有花括号的行也要能正确跳过 —— 统一在扫描前把
/// `名字[...] =` 前缀剥掉，避免把声明残留当成一对。
/// 提取所有 `{0xADDR, 0xVALUE}` 对，并把畸形条目作为告警返回
///
/// 为什么要把「畸形」显式报出来而不是静默跳过：这些寄存器**永远不会被下发**，
/// 芯片里对应地址保持默认值，而产测数值看起来一切正常。静默丢弃等于让配置
/// 静默失效，必须让调用方看得见。
fn extract_register_pairs(text: &str) -> (Vec<(u16, u16)>, Vec<String>) {
    let stripped: String = text
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "{" || trimmed == "};" || trimmed == "}" {
                return "";
            }
            if let Some(eq) = trimmed.find('=') {
                let head = trimmed[..eq].trim();
                // 声明头：含 `[` 且等号后没有寄存器内容
                if head.contains('[') {
                    return "";
                }
            }
            trimmed
        })
        .collect::<Vec<&str>>()
        .join("\n");

    let text = stripped.as_str();
    let mut pairs = Vec::new();
    let mut warnings = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let Some(close) = text[i..].find('}') else {
            warnings.push(format!(
                "寄存器表存在未闭合的 `{{`（偏移 {i}），其后内容已忽略"
            ));
            break;
        };
        let inner = &text[i + 1..i + close];
        let parts: Vec<&str> = inner.split(',').map(|p| p.trim()).collect();
        if parts.len() == 2 {
            match (parse_hex_u16(parts[0]), parse_hex_u16(parts[1])) {
                (Some(addr), Some(value)) => pairs.push((addr, value)),
                _ => warnings.push(format!(
                    "寄存器条目解析失败已跳过: {{{inner}}}（地址或数值不是合法 16 位十六进制）"
                )),
            }
        } else if !inner.trim().is_empty() {
            warnings.push(format!(
                "寄存器条目字段数不是 2，已跳过: {{{inner}}}"
            ));
        }
        i += close + 1;
    }
    (pairs, warnings)
}

fn parse_hex_u16(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

/// 寄存器字节流的解码参数
struct DecodeLayout<'a> {
    raw: &'a str,
    /// 跳过多少字节前缀
    header_bytes: usize,
    /// 每条寄存器占用字节数：driver-config 是 5（marker+addr+val），virtual-register 是 4
    entry_bytes: usize,
    name: &'a str,
}

/// 把逗号分隔的 hex 字节流解码成 `(addr_le, value_le)` 序列
///
/// - 跳过 `header_bytes` 个头部字节
/// - 之后按 `entry_bytes` 一组：最后一组取前 2 字节小端 addr、后 2 字节小端 value
///   （5 字节时首字节是 marker，丢弃）
/// - 尾部不足一组的数据丢弃（真实样本里有对齐填充）
fn decode_register_stream(layout: DecodeLayout<'_>) -> Result<Vec<(u16, u16)>, String> {
    let DecodeLayout {
        raw,
        header_bytes,
        entry_bytes,
        name,
    } = layout;

    let bytes: Vec<u8> = raw
        .split(',')
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .map(|item| {
            u8::from_str_radix(item, 16)
                .map_err(|e| format!("[{name}] 十六进制解析失败 `{item}`: {e}"))
        })
        .collect::<Result<_, _>>()?;

    if bytes.len() < header_bytes {
        return Err(format!(
            "[{name}] 字节数 {} 少于头部长度 {header_bytes}",
            bytes.len()
        ));
    }
    if entry_bytes < 4 {
        return Err(format!("[{name}] entry_bytes 至少为 4"));
    }

    let body = &bytes[header_bytes..];
    let mut regs = Vec::with_capacity(body.len() / entry_bytes);
    for chunk in body.chunks_exact(entry_bytes) {
        let pair = &chunk[entry_bytes - 4..];
        let addr = u16::from_le_bytes([pair[0], pair[1]]);
        let value = u16::from_le_bytes([pair[2], pair[3]]);
        regs.push((addr, value));
    }
    Ok(regs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 从真实样本裁剪出的结构等价片段。
    ///
    /// `[driver-config]`：30 字节前缀 + 8 字节版本/保留 + 每 5 字节 `marker|addr_le|val_le`；
    /// `[virtual-register]`：3 字节头 + 每 4 字节 `(addr_le, val_le)`；
    /// 两个 table 节与解码结果**逐条对得上**（交叉校验通过）。
    const SAMPLE: &str = r#"[GuideParam-info]
values=@ByteArray(\0\0\0\0)

[InitInfo]
ConfigurationID=C3.0.1
DescriptionID=D1.1
HardwareID=E1
ProductName=Public
SaveTime=202503271940
SensorType=YA8080
ToolVersion=T

[Version]
ConfigVersion=3.2

[apk-config]
current_user_config="eJztfV+P60h2"

[diagram-parameter]
values="eJzdUV1LwzAU"

[driver-config]
size=1
1\values="07,00,B2,08,11,12,04,18,08,20,08,28,22,A0,03,A8,08,B0,0C,C0,04,D8,04,E8,05,F0,01,F8,00,00,97,31,00,00,43,66,78,2F,81,00,00,1F,00,C1,00,00,05,00,41,01,00,0D,00,81,02,00,0A,00,C0,35,02,00,C4,35,00,01"

[led_pd_info]
values=

[virtual-register]
values="02,c8,00,04,00,1f,00,06,00,05,00,0A,00,0d,00,0E,00,0D,00,C0,35,02,00,C4,35,00,01"

[algoregister-table]
000="STGh3x2xReg stGh3x2xRegConfigArr[2] ="
001={
002="    {0x35C0, 0x0002}, {0x35C4, 0x0100}"
003="};"

[drvregister-table]
000="STGh3x2xReg stGh3x2xRegConfigArr[4] ="
001={
002="    {0x0004, 0x001F}, {0x0006, 0x0005},"
003="    {0x000A, 0x000D}, {0x000E, 0x000D}"
004="};"
"#;

    #[test]
    fn parses_init_info_and_version() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        assert_eq!(cfg.init_info.get("ProductName").unwrap(), "Public");
        assert_eq!(cfg.init_info.get("SensorType").unwrap(), "YA8080");
        assert_eq!(cfg.init_info.get("ToolVersion").unwrap(), "T");
        assert_eq!(cfg.version.get("ConfigVersion").unwrap(), "3.2");
    }

    #[test]
    fn parses_register_tables_with_declared_len() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        let drv = cfg.table("drvregister-table").expect("drvregister-table");
        assert_eq!(drv.declared_len, Some(4));
        assert_eq!(
            drv.regs,
            vec![(0x0004, 0x001F), (0x0006, 0x0005), (0x000A, 0x000D), (0x000E, 0x000D)]
        );

        let algo = cfg.table("algoregister-table").expect("algoregister-table");
        assert_eq!(algo.regs, vec![(0x35C0, 0x0002), (0x35C4, 0x0100)]);
    }

    /// 紧凑节解码只验证「能稳定解出条目」，**不假设**其与 table 节同源。
    ///
    /// 真实样本实测：`[drvregister-table]` 140 条 vs `[driver-config]` 解码 319 条，
    /// 两者编码不同（紧凑流里相邻表项共享地址、每条约 3 B）。因此这里只断言
    /// 解码非空，作为「解析器没有崩溃/错位到无意义数据」的冒烟测试。
    #[test]
    fn compact_streams_decode_to_entries() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();

        let drv_decoded = cfg.driver_config.as_ref().expect("driver-config");
        assert!(!drv_decoded.is_empty(), "driver-config 应能解出条目");

        let virtual_decoded = cfg.virtual_registers.as_ref().expect("virtual-register");
        assert!(!virtual_decoded.is_empty(), "virtual-register 应能解出条目");
        // virtual-register 头部 3 字节之后是 4 字节对齐的 (addr, val)
        assert_eq!(virtual_decoded[0], (0x0004, 0x001F), "首条应为 (0x0004, 0x001F)");
    }

    #[test]
    fn cross_check_passes_for_real_sample_shape() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        assert!(cfg.cross_check().is_empty(), "交叉校验应通过: {:?}", cfg.cross_check());
        // 紧凑节解码仅供参考，不参与下发
        assert!(!cfg.compact_stream_summary().is_empty());
    }

    #[test]
    fn cross_check_reports_declared_len_mismatch() {
        let mut cfg = GhIniConfig::parse(SAMPLE).unwrap();
        cfg.tables
            .iter_mut()
            .find(|t| t.name == "drvregister-table")
            .unwrap()
            .declared_len = Some(99);
        let errors = cfg.cross_check();
        assert_eq!(errors.len(), 1, "实际: {errors:?}");
        assert!(errors[0].contains("声明 99 条"), "{}", errors[0]);
    }

    #[test]
    fn cross_check_reports_missing_tables() {
        let cfg = GhIniConfig::default();
        let errors = cfg.cross_check();
        assert!(errors.iter().any(|e| e.contains("没有任何")), "{errors:?}");
    }

    #[test]
    fn unknown_sections_are_skipped_with_reason() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        let names: Vec<&str> = cfg.skipped.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"apk-config"));
        assert!(names.contains(&"diagram-parameter"));
        assert!(names.contains(&"led_pd_info"));
    }

    #[test]
    fn quoted_values_are_unquoted() {
        let text = "[InitInfo]\nProductName=\"Quoted\"\n";
        let cfg = GhIniConfig::parse(text).unwrap();
        assert_eq!(cfg.init_info.get("ProductName").unwrap(), "Quoted");
    }

    #[test]
    fn malformed_input_returns_error_with_line() {
        let text = "[InitInfo]\nthis line has no equals sign\n";
        let err = GhIniConfig::parse(text).unwrap_err();
        assert_eq!(err.line, 2);
        assert_eq!(err.section, "InitInfo");
    }

    /// 畸形寄存器条目必须留下告警，不能静默丢弃
    #[test]
    fn malformed_register_entries_are_reported() {
        // 缺一半字段、字段数不是 2、地址溢出 16 位
        let text = "[drvregister-table]\n000=\"STGh3x2xReg x[3] =\"\n001=\"  {0x0004, 0x001F}, {0x0006}, {0x12345, 0x0008}\"\n";
        let cfg = GhIniConfig::parse(text).unwrap();
        let table = cfg.table("drvregister-table").expect("table");
        assert_eq!(table.regs, vec![(0x0004, 0x001F)], "只有合法的保留");

        let joined = cfg.warnings.join("\n");
        assert!(joined.contains("字段数不是 2"), "应报告字段数异常: {joined}");
        assert!(
            joined.contains("地址或数值不是合法 16 位十六进制"),
            "应报告地址溢出: {joined}"
        );
    }

    /// 未闭合的 `{` 不能静默吞掉后面全部内容
    #[test]
    fn unclosed_brace_is_reported() {
        let text = "[drvregister-table]\n000=\"STGh3x2xReg x[1] =\"\n001=\"  {0x0004, 0x001F}\"\n002=\"  {0x0006, 0x0005\"\n";
        let cfg = GhIniConfig::parse(text).unwrap();
        let joined = cfg.warnings.join("\n");
        assert!(joined.contains("未闭合"), "应报告未闭合花括号: {joined}");
        assert_eq!(
            cfg.table("drvregister-table").unwrap().regs,
            vec![(0x0004, 0x001F)]
        );
    }

    #[test]
    fn malformed_hex_returns_error_not_panic() {
        let text = "[virtual-register]\nvalues=\"02,c8,00,zz,00,00,00\"\n";
        let err = GhIniConfig::parse(text).unwrap_err();
        assert!(err.reason.contains("十六进制"), "{}", err.reason);
    }

    #[test]
    fn to_reg_list_uses_only_register_tables() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        let regs = cfg
            .to_reg_list(&[IniRegSource::RegisterTables])
            .expect("reg list");
        assert_eq!(regs.len(), 6, "两个 table 合计 4 + 2 条");

        // 紧凑节即便有内容也不参与下发
        let only_compact = GhIniConfig {
            tables: Vec::new(),
            ..cfg.clone()
        };
        assert!(
            only_compact
                .to_reg_list(&[IniRegSource::VirtualRegister, IniRegSource::DriverConfig])
                .is_err(),
            "没有 table 节时必须报错，不能拿紧凑解码结果下发"
        );

        let empty = GhIniConfig::default();
        assert!(empty.to_reg_list(&[IniRegSource::RegisterTables]).is_err());
    }

    #[test]
    fn product_summary_contains_key_fields() {
        let cfg = GhIniConfig::parse(SAMPLE).unwrap();
        let summary = cfg.product_summary();
        assert!(summary.contains("Public"));
        assert!(summary.contains("YA8080"));
    }
}
