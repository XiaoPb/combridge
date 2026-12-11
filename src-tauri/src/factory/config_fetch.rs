//! 产测配置的运行时获取。
//!
//! 背景：卡控 YAML 需要随包分发，但把仓库根目录的文件塞进 tauri 资源需要
//! `../` 越级路径，打包落点（`_up_/config/factory/`）与运行期查找路径不一致，
//! 很容易出现「本地能跑、装完找不到」。
//!
//! 改用更直接的方式：配置保留在仓库里（`config/factory/*.yaml`），
//! 应用在需要时**按需下载**到本机配置目录，本地有则直接复用。
//!
//! 下载策略：
//! 1. 本地 `<exe>/config/factory/<name>` 已存在 → 直接用（用户可以自行替换）
//! 2. 否则按 `sources` 顺序尝试下载（默认 raw.githubusercontent，可换镜像）
//! 3. 下载内容必须能解析成合法 YAML 才落盘，避免把错误页当配置存下来
//! 4. 全部失败 → 返回明确错误，由上层提示用户手动放置文件

use std::path::{Path, PathBuf};

/// 仓库公开地址（raw 直链；`master` 分支）
const DEFAULT_SOURCES: [&str; 2] = [
    "https://raw.githubusercontent.com/XiaoPb/combridge/master",
    // 国内网络常用镜像；raw.githubusercontent 被墙时兜底
    "https://cdn.jsdelivr.net/gh/XiaoPb/combridge@master",
];

/// 允许下载的配置文件（白名单，避免任意路径拼接）
pub const DOWNLOADABLE_CONFIGS: [&str; 2] = [
    "factory_config_GH3220.yaml",
    "factory_config_GH3036.yaml",
];

#[derive(Debug, Clone)]
pub struct FactoryConfigFetcher {
    client: reqwest::Client,
    /// 下载源前缀，按顺序尝试
    sources: Vec<String>,
}

impl Default for FactoryConfigFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl FactoryConfigFetcher {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .user_agent(format!("ComBridge/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            sources: DEFAULT_SOURCES.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// 覆盖下载源（测试/私有部署用）
    pub fn with_sources(mut self, sources: Vec<String>) -> Self {
        if !sources.is_empty() {
            self.sources = sources;
        }
        self
    }

    /// 目标目录：`<exe>/config/factory`
    pub fn target_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .map(|d| d.join("config").join("factory"))
            .unwrap_or_else(|| PathBuf::from("config/factory"))
    }

    /// 确保某个配置文件在本地可用，返回其绝对路径。
    ///
    /// 已存在则直接返回，不发起网络请求。
    pub async fn ensure(&self, name: &str) -> Result<PathBuf, String> {
        if !DOWNLOADABLE_CONFIGS.contains(&name) {
            return Err(format!("不允许下载的配置: {name}"));
        }
        let dir = Self::target_dir();
        let path = dir.join(name);
        if path.is_file() {
            return Ok(path);
        }

        let mut last_error = String::from("没有可用的下载源");
        for base in &self.sources {
            let url = format!("{base}/config/factory/{name}");
            match self.download(&url, name).await {
                Ok(text) => {
                    tokio::fs::create_dir_all(&dir)
                        .await
                        .map_err(|e| format!("创建目录失败 {}: {e}", dir.display()))?;
                    // 先写临时文件再改名，避免中断留下半截文件被下次误用
                    let tmp = dir.join(format!("{name}.download"));
                    tokio::fs::write(&tmp, text.as_bytes())
                        .await
                        .map_err(|e| format!("写入失败 {}: {e}", tmp.display()))?;
                    tokio::fs::rename(&tmp, &path)
                        .await
                        .map_err(|e| format!("保存失败 {}: {e}", path.display()))?;
                    tracing::info!(%url, path = %path.display(), "已下载产测配置");
                    return Ok(path);
                }
                Err(error) => {
                    tracing::warn!(%url, %error, "下载产测配置失败，尝试下一个源");
                    last_error = format!("{url}: {error}");
                }
            }
        }
        Err(format!(
            "下载 {name} 失败（{last_error}）。请手动把该文件放到 {}",
            dir.display()
        ))
    }

    async fn download(&self, url: &str, name: &str) -> Result<String, String> {
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("请求失败: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        let text = response.text().await.map_err(|e| format!("读取响应失败: {e}"))?;
        // 只接受能解析成合法产测配置的内容：GitHub 的 404 页面/代理错误页都是 HTML，
        // 直接落盘会让用户拿到一个「看起来存在、其实不可用」的文件。
        validate_config_text(&text, name)?;
        Ok(text)
    }
}

/// 校验下载到的文本确实是一份可用的产测配置。
pub fn validate_config_text(text: &str, name: &str) -> Result<(), String> {
    let config = crate::gh3036::threshold_config::FactoryThresholdConfig::from_yaml(text)
        .map_err(|e| format!("{name} 不是合法配置: {e}"))?;
    if config.project.trim().is_empty() {
        return Err(format!("{name} 缺少 project 字段"));
    }
    Ok(())
}

/// 本地是否已有该配置
pub fn local_config_path(name: &str) -> PathBuf {
    FactoryConfigFetcher::target_dir().join(name)
}

/// 配置文件是否已在本地就绪
pub fn is_config_available(name: &str) -> bool {
    Path::new(&local_config_path(name)).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_rejects_arbitrary_names() {
        assert!(DOWNLOADABLE_CONFIGS.contains(&"factory_config_GH3220.yaml"));
        assert!(!DOWNLOADABLE_CONFIGS.contains(&"../evil.yaml"));
    }

    #[test]
    fn valid_yaml_passes_validation() {
        let text = "project: GH3220\nversion: '1.0'\ntests: {}\n";
        assert!(validate_config_text(text, "x.yaml").is_ok());
    }

    /// HTML 错误页不能被当成配置保存下来（下载最常见的坑）
    #[test]
    fn html_error_page_is_rejected() {
        let html = "<!DOCTYPE html><html><body>404: Not Found</body></html>";
        let err = validate_config_text(html, "factory_config_GH3220.yaml").unwrap_err();
        assert!(err.contains("不是合法配置"), "{err}");
    }

    #[test]
    fn missing_project_is_rejected() {
        let text = "version: '1.0'\ntests: {}\n";
        let err = validate_config_text(text, "x.yaml").unwrap_err();
        assert!(err.contains("project"), "{err}");
    }

    /// 仓库里实际发布的配置必须能通过下载后的同一套校验。
    ///
    /// 这条测试把「仓库里的文件」与「下载后能用的内容」绑在一起：
    /// 如果 YAML 被改坏，运行时下载的校验也会失败，这里会先一步报出来。
    #[test]
    fn repository_config_passes_download_validation() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("config")
            .join("factory");
        for name in DOWNLOADABLE_CONFIGS {
            let path = root.join(name);
            assert!(path.is_file(), "仓库缺少可下载配置: {}", path.display());
            let text = std::fs::read_to_string(&path).unwrap();
            validate_config_text(&text, name)
                .unwrap_or_else(|e| panic!("{name} 无法通过下载校验: {e}"));
        }
    }

    /// 下载落盘路径不应指向被 gitignore 的运行期目录之外的地方
    #[test]
    fn target_dir_is_under_exe_config() {
        let dir = FactoryConfigFetcher::target_dir();
        assert!(
            dir.ends_with(std::path::Path::new("config").join("factory")),
            "配置应落在 <exe>/config/factory，实际 {}",
            dir.display()
        );
    }
}
