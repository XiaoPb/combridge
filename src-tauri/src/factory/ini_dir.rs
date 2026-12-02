//! 测试配置目录解析（本轮 S4）。
//!
//! GH3036 与 GH3220 都从 `config_dir` 里按测项名找对应的芯片配置文件。
//! 实际文件的命名不统一（参考 `app_cardiff_a/config/`）：
//!
//! ```text
//! Base_Noise_TEST1_100Hz_1212.ini
//! PPG_Noise_TEST1_100Hz_1212.ini
//! LPCTR_TEST1_100Hz_1212.ini
//! LPLCTR_TEST1_100Hz_1212.ini
//! ```
//!
//! 因此匹配分三级，**顺序固定**（先精确、后模糊），命中多个时报歧义而不是
//! 随便挑一个 —— 挑错配置文件会往芯片里写错误的寄存器值：
//!
//! 1. 规范化后的精确文件名：`<test>.ini` / `<test>.bin` / `<test>.hex` …
//! 2. 忽略分隔符后包含测项名：`base_noise` 命中 `Base_Noise_xxx.ini`
//! 3. 忽略分隔符后命中别名：`base_noise` 的别名 `basenoise`
//!
//! `lplctr` 与 `lpctr` 是**包含关系**，必须整词比对（`LPLCTR_...` 不能命中
//! `lpctr`），否则 LPLCTR 测试会读到 LPCTR 的配置。

use std::fmt;
use std::path::{Path, PathBuf};

/// 目录解析错误
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IniDirError {
    /// 目录不存在或不是目录
    DirMissing(String),
    /// 该测项没有匹配到文件
    NotFound { test: String, dir: String },
    /// 匹配到多个候选，无法决定
    Ambiguous {
        test: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for IniDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DirMissing(dir) => write!(f, "测试配置目录不存在: {dir}"),
            Self::NotFound { test, dir } => {
                write!(f, "在 {dir} 中找不到 {test} 的配置文件")
            }
            Self::Ambiguous { test, candidates } => write!(
                f,
                "{test} 匹配到多个配置文件，请只保留一个: {}",
                candidates.join(", ")
            ),
        }
    }
}

impl std::error::Error for IniDirError {}

/// 支持的配置文件扩展名（按优先级）
const SUPPORTED_EXTS: [&str; 4] = ["ini", "bin", "hex", "cfg"];

/// 测项别名（规范化形式）
fn aliases(test: &str) -> &'static [&'static str] {
    match test {
        "base_noise" => &["basenoise"],
        "ppg_noise" => &["ppgnoise"],
        "lpctr" => &["lpctr"],
        "lplctr" => &["lplctr"],
        "chip_init" => &["chipinit"],
        "chip_uid" => &["chipuid", "uuid"],
        _ => &[],
    }
}

/// 归一化：小写 + 去掉分隔符
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// 在目录里为某个测项找配置文件
pub fn resolve_test_config(dir: &Path, test: &str) -> Result<PathBuf, IniDirError> {
    if !dir.is_dir() {
        return Err(IniDirError::DirMissing(dir.display().to_string()));
    }

    let entries = std::fs::read_dir(dir)
        .map_err(|_| IniDirError::DirMissing(dir.display().to_string()))?;

    let mut candidates: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !SUPPORTED_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
            continue;
        }
        candidates.push(path);
    }

    let target = normalize(test);
    let alias_list = aliases(test);

    // 第 1 级：规范化后的文件名精确等于测项名
    let exact: Vec<PathBuf> = candidates
        .iter()
        .filter(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|stem| normalize(stem) == target)
        })
        .cloned()
        .collect();
    if let Some(found) = pick_one(test, exact)? {
        return Ok(found);
    }

    // 第 2/3 级：文件名归一化后「整词」包含测项名或其别名
    let mut needles: Vec<String> = vec![target.clone()];
    needles.extend(alias_list.iter().map(|a| normalize(a)));

    let fuzzy: Vec<PathBuf> = candidates
        .iter()
        .filter(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|stem| {
                    let hay = normalize(stem);
                    needles.iter().any(|needle| contains_word(&hay, needle))
                })
        })
        .cloned()
        .collect();
    if let Some(found) = pick_one(test, fuzzy)? {
        return Ok(found);
    }

    Err(IniDirError::NotFound {
        test: test.to_string(),
        dir: dir.display().to_string(),
    })
}

/// 归一化字符串里是否**整词**包含 `needle`
///
/// 归一化去掉了分隔符，所以「整词」退化为：`needle` 出现的位置两侧不能紧邻
/// 数字以外的字母序列构成另一个已知测项名。实现上直接排除已知的更长测项名，
/// 这样 `lpctr` 不会命中 `lplctr`。
fn contains_word(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    // `lpctr` 是 `lplctr` 的子串：若整个 hay 只由 lplctr 类词构成，则 needle=lpctr
    // 不应命中。判断方式：把 hay 中所有更长的已知测项名先剔除，剩下的再找 needle。
    const LONGER: [&str; 1] = ["lplctr"];
    let mut residue = hay.to_string();
    for longer in LONGER {
        if longer.len() > needle.len() && longer.contains(needle) && needle != longer {
            residue = residue.replace(longer, "\u{0}");
        }
    }
    residue.contains(needle)
}

fn pick_one(test: &str, mut found: Vec<PathBuf>) -> Result<Option<PathBuf>, IniDirError> {
    // 同一 stem 配多个扩展名（base_noise.ini + base_noise.bin）时按 SUPPORTED_EXTS
    // 声明的优先级取第一个，而不是报歧义 —— 厂商目录里 `.ini`/`.cfg` 并存很常见。
    found.sort_by_key(|p| {
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let rank = SUPPORTED_EXTS
            .iter()
            .position(|e| *e == ext)
            .unwrap_or(SUPPORTED_EXTS.len());
        (rank, p.clone())
    });
    // 去掉同一 stem 的重复（不同扩展名），只保留优先级最高的那个
    let mut unique: Vec<PathBuf> = Vec::new();
    for path in found {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let already = unique.iter().any(|existing| {
            existing
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                == Some(stem.clone())
        });
        if !already {
            unique.push(path);
        }
    }

    match unique.len() {
        0 => Ok(None),
        1 => Ok(unique.pop()),
        _ => Err(IniDirError::Ambiguous {
            test: test.to_string(),
            candidates: unique
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用临时目录模拟真实配置目录（真实 ini 不入库）
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "combridge-ini-dir-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("创建临时目录失败");
            Self(path)
        }

        fn touch(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, b"[InitInfo]\n").expect("写文件失败");
            path
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// 真实参考目录的 4 个文件名（不含文件内容）
    fn real_names(dir: &TempDir) {
        dir.touch("Base_Noise_TEST1_100Hz_1212.ini");
        dir.touch("PPG_Noise_TEST1_100Hz_1212.ini");
        dir.touch("LPCTR_TEST1_100Hz_1212.ini");
        dir.touch("LPLCTR_TEST1_100Hz_1212.ini");
    }

    #[test]
    fn resolves_real_reference_filenames() {
        let dir = TempDir::new("real");
        real_names(&dir);

        for (test, expected) in [
            ("base_noise", "Base_Noise_TEST1_100Hz_1212.ini"),
            ("ppg_noise", "PPG_Noise_TEST1_100Hz_1212.ini"),
            ("lpctr", "LPCTR_TEST1_100Hz_1212.ini"),
            ("lplctr", "LPLCTR_TEST1_100Hz_1212.ini"),
        ] {
            let found = resolve_test_config(dir.path(), test).expect("应能找到");
            assert_eq!(
                found.file_name().unwrap().to_str().unwrap(),
                expected,
                "{test} 匹配错误"
            );
        }
    }

    /// 关键防错：lpctr 不能命中 LPLCTR 的文件
    #[test]
    fn lpctr_does_not_match_lplctr_file() {
        let dir = TempDir::new("lplctr-only");
        dir.touch("LPLCTR_TEST1_100Hz_1212.ini");

        let err = resolve_test_config(dir.path(), "lpctr").unwrap_err();
        assert!(matches!(err, IniDirError::NotFound { .. }), "{err}");

        // 反过来 LPLCTR 能正常命中
        assert!(resolve_test_config(dir.path(), "lplctr").is_ok());
    }

    #[test]
    fn prefers_exact_name_over_fuzzy() {
        let dir = TempDir::new("exact");
        dir.touch("base_noise.ini");
        dir.touch("Base_Noise_TEST1_100Hz_1212.ini");

        let found = resolve_test_config(dir.path(), "base_noise").unwrap();
        assert_eq!(found.file_name().unwrap(), "base_noise.ini");
    }

    #[test]
    fn ambiguous_candidates_are_reported_not_guessed() {
        let dir = TempDir::new("ambiguous");
        dir.touch("Base_Noise_A.ini");
        dir.touch("Base_Noise_B.ini");

        let err = resolve_test_config(dir.path(), "base_noise").unwrap_err();
        match err {
            IniDirError::Ambiguous { candidates, .. } => assert_eq!(candidates.len(), 2),
            other => panic!("应报歧义，实际: {other}"),
        }
    }

    /// 同一 stem 的多个扩展名按 SUPPORTED_EXTS 优先级取，不报歧义
    #[test]
    fn same_stem_prefers_declared_extension_priority() {
        let dir = TempDir::new("ext-priority");
        dir.touch("base_noise.cfg");
        dir.touch("base_noise.ini");
        dir.touch("base_noise.bin");

        let found = resolve_test_config(dir.path(), "base_noise").unwrap();
        assert_eq!(
            found.extension().unwrap(),
            "ini",
            "SUPPORTED_EXTS 声明 ini 优先，应取 .ini 而不是报歧义"
        );
    }

    #[test]
    fn missing_dir_and_missing_file_are_distinct_errors() {
        let err = resolve_test_config(Path::new("Z:/definitely/not/here"), "base_noise")
            .unwrap_err();
        assert!(matches!(err, IniDirError::DirMissing(_)));

        let dir = TempDir::new("empty");
        let err = resolve_test_config(dir.path(), "base_noise").unwrap_err();
        assert!(matches!(err, IniDirError::NotFound { .. }));
    }

    #[test]
    fn ignores_unsupported_extensions_and_directories() {
        let dir = TempDir::new("ext");
        dir.touch("Base_Noise.ini");
        dir.touch("Base_Noise.txt");
        dir.touch("Base_Noise.json");
        std::fs::create_dir_all(dir.path().join("Base_Noise_dir")).unwrap();

        let found = resolve_test_config(dir.path(), "base_noise").unwrap();
        assert_eq!(found.file_name().unwrap(), "Base_Noise.ini");
    }

    #[test]
    fn normalization_ignores_case_and_separators() {
        assert_eq!(normalize("Base_Noise-A"), "basenoisea");
        assert_eq!(normalize("base noise"), "basenoise");
    }

    #[test]
    fn alias_resolves_when_stem_uses_alternate_spelling() {
        let dir = TempDir::new("alias");
        dir.touch("basenoise_test.ini");
        let found = resolve_test_config(dir.path(), "base_noise").unwrap();
        assert_eq!(found.file_name().unwrap(), "basenoise_test.ini");
    }
}
