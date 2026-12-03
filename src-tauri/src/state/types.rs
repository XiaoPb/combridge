use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

pub use crate::device::serial::serial_config::{DataBits, Parity, StopBits};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelDirection {
    Read,
    Write,
    Notify,
}

impl std::fmt::Display for ChannelDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChannelDirection::Read => write!(f, "read"),
            ChannelDirection::Write => write!(f, "write"),
            ChannelDirection::Notify => write!(f, "notify"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BufferEntry {
    pub timestamp: u64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub struct ChannelBuffer {
    pub entries: VecDeque<BufferEntry>,
    pub total_bytes: usize,
}

impl ChannelBuffer {
    pub fn add_entry(&mut self, data: &[u8], max_size: usize) {
        let timestamp = current_timestamp();
        self.entries.push_back(BufferEntry {
            timestamp,
            data: data.to_vec(),
        });
        self.total_bytes += data.len();

        while self.total_bytes > max_size {
            if let Some(removed) = self.entries.pop_front() {
                self.total_bytes -= removed.data.len();
            } else {
                break;
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    pub direction: ChannelDirection,
    pub buffer: ChannelBuffer,
    pub subscribed: bool,
}

impl Channel {
    pub fn new(id: String, direction: ChannelDirection) -> Self {
        Self {
            id,
            direction,
            buffer: ChannelBuffer::default(),
            subscribed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionParams {
    pub interval: u16,
    pub latency: u16,
    pub timeout: u16,
}

impl Default for ConnectionParams {
    fn default() -> Self {
        Self {
            interval: 30,
            latency: 0,
            timeout: 500,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialDevice {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub connectable: bool,
    pub baud_rate: u32,
    pub data_bits: DataBits,
    pub parity: Parity,
    pub stop_bits: StopBits,
    pub channels: HashMap<String, Channel>,
}

impl SerialDevice {
    pub fn new(id: String, name: String) -> Self {
        let mut channels = HashMap::new();
        channels.insert(
            "tx".to_string(),
            Channel::new("tx".to_string(), ChannelDirection::Write),
        );
        channels.insert(
            "rx".to_string(),
            Channel::new("rx".to_string(), ChannelDirection::Read),
        );

        Self {
            id,
            name,
            connected: false,
            connectable: true,
            baud_rate: 115200,
            data_bits: DataBits::Eight,
            parity: Parity::None,
            stop_bits: StopBits::One,
            channels,
        }
    }

    pub fn tx_channel(&self) -> Option<&Channel> {
        self.channels.get("tx")
    }

    pub fn rx_channel(&self) -> Option<&Channel> {
        self.channels.get("rx")
    }

    pub fn tx_channel_mut(&mut self) -> Option<&mut Channel> {
        self.channels.get_mut("tx")
    }

    pub fn rx_channel_mut(&mut self) -> Option<&mut Channel> {
        self.channels.get_mut("rx")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BleDeviceState {
    pub id: String,
    pub name: String,
    pub mac: String,
    pub connected: bool,
    pub connectable: bool,
    pub mtu: u16,
    pub connection_params: ConnectionParams,
    pub channels: HashMap<String, Channel>,
}

impl BleDeviceState {
    pub fn new(id: String, name: String, mac: String) -> Self {
        Self {
            id,
            name,
            mac,
            connected: false,
            connectable: true,
            mtu: 23,
            connection_params: ConnectionParams::default(),
            channels: HashMap::new(),
        }
    }

    pub fn add_channel(
        &mut self,
        characteristic_uuid: &str,
        direction: ChannelDirection,
    ) -> String {
        let channel_id = format!("{}_{}", characteristic_uuid, direction);
        if !self.channels.contains_key(&channel_id) {
            self.channels.insert(
                channel_id.clone(),
                Channel::new(channel_id.clone(), direction),
            );
        }
        channel_id
    }

    pub fn get_channel(&self, channel_id: &str) -> Option<&Channel> {
        self.channels.get(channel_id)
    }

    pub fn get_channel_mut(&mut self, channel_id: &str) -> Option<&mut Channel> {
        self.channels.get_mut(channel_id)
    }

    pub fn remove_channel(&mut self, channel_id: &str) -> Option<Channel> {
        self.channels.remove(channel_id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Device {
    Serial(SerialDevice),
    Ble(BleDeviceState),
}

impl Device {
    pub fn id(&self) -> &str {
        match self {
            Device::Serial(d) => &d.id,
            Device::Ble(d) => &d.id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Device::Serial(d) => &d.name,
            Device::Ble(d) => &d.name,
        }
    }

    pub fn connected(&self) -> bool {
        match self {
            Device::Serial(d) => d.connected,
            Device::Ble(d) => d.connected,
        }
    }

    pub fn connectable(&self) -> bool {
        match self {
            Device::Serial(d) => d.connectable,
            Device::Ble(d) => d.connectable,
        }
    }

    pub fn set_connected(&mut self, connected: bool) {
        match self {
            Device::Serial(d) => d.connected = connected,
            Device::Ble(d) => d.connected = connected,
        }
    }

    pub fn get_channel(&self, channel_id: &str) -> Option<&Channel> {
        match self {
            Device::Serial(d) => d.channels.get(channel_id),
            Device::Ble(d) => d.channels.get(channel_id),
        }
    }

    pub fn get_channel_mut(&mut self, channel_id: &str) -> Option<&mut Channel> {
        match self {
            Device::Serial(d) => d.channels.get_mut(channel_id),
            Device::Ble(d) => d.channels.get_mut(channel_id),
        }
    }

    pub fn channel_count(&self) -> usize {
        match self {
            Device::Serial(d) => d.channels.len(),
            Device::Ble(d) => d.channels.len(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TabState {
    pub key: String,
    pub device_id: String,
    pub channel_id: Option<String>,
    pub label: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub tabs: Vec<TabState>,
    pub active_tab_key: Option<String>,
    pub sidebar_width: Option<u32>,
    pub panel_height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub timezone: String,
    pub auto_reconnect: bool,
    pub log_level: String,
    pub max_buffer_size: usize,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            language: "zh-CN".to_string(),
            timezone: "Asia/Shanghai".to_string(),
            auto_reconnect: true,
            log_level: "info".to_string(),
            max_buffer_size: 4 * 1024 * 1024,
        }
    }
}

pub fn current_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPreferences {
    pub display_format: String,
    pub display_mode: String,
    pub send_format: String,
    pub append_newline: bool,
    pub newline_type: String,
    pub auto_scroll: bool,
}

impl Default for SerialPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl SerialPreferences {
    pub fn default_values() -> Self {
        Self {
            display_format: "text".to_string(),
            display_mode: "all".to_string(),
            send_format: "text".to_string(),
            append_newline: true,
            newline_type: "lf".to_string(),
            auto_scroll: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlePreferences {
    pub display_format: String,
    pub auto_scroll: bool,
    pub input_format: String,
    pub without_response: bool,
    pub config_collapsed: bool,
    pub gatt_collapsed: bool,
    pub panel_collapsed: bool,
}

impl Default for BlePreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl BlePreferences {
    pub fn default_values() -> Self {
        Self {
            display_format: "text".to_string(),
            auto_scroll: true,
            input_format: "text".to_string(),
            without_response: false,
            config_collapsed: false,
            gatt_collapsed: false,
            panel_collapsed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformPreferences {
    pub display_rows: u32,
    pub refresh_interval: u32,
    pub sidebar_collapsed: bool,
}

impl Default for WaveformPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl WaveformPreferences {
    pub fn default_values() -> Self {
        Self {
            display_rows: 20,
            refresh_interval: 100,
            sidebar_collapsed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3036ChannelPreferences {
    pub connection_type: String,
    pub serial_port: String,
    pub ble_device: String,
    pub tx_char: String,
    pub rx_char: String,
}

impl Default for Gh3036ChannelPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3036ChannelPreferences {
    pub fn default_values() -> Self {
        Self {
            connection_type: "serial".to_string(),
            serial_port: String::new(),
            ble_device: String::new(),
            tx_char: "00000004-0000-1000-8000-00805f9b34fb".to_string(),
            rx_char: "00000003-0000-1000-8000-00805f9b34fb".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3036CsvPreferences {    pub enabled: bool,
    pub output_dir: String,
    /// CSV 空闲关闭时长（秒），0 = 不自动关闭。旧配置文件缺该字段时回落默认值。
    #[serde(default = "default_idle_close_secs")]
    pub idle_close_secs: u64,
}

fn default_idle_close_secs() -> u64 {
    crate::gh3036::DEFAULT_CSV_IDLE_CLOSE_SECS
}

/// 两芯片共用的 CSV 输出配置（计划 G1-S5 / 用户决策 D6）。
///
/// GH3036 与 GH3220 的 CSV 文件写进**同一个根目录**，只是子目录按功能名、
/// 文件名按芯片前缀区分；因此目录与空闲关闭时长只配置一次。
/// 「是否写 CSV」的开关仍按芯片独立，避免关掉一个芯片连带关掉另一个。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedCsvPreferences {
    /// 两芯片共用的输出根目录
    pub output_dir: String,
    /// 空闲关闭时长（秒），0 = 不自动关闭
    #[serde(default = "default_idle_close_secs")]
    pub idle_close_secs: u64,
    #[serde(default = "default_true")]
    pub enabled_gh3036: bool,
    #[serde(default = "default_true")]
    pub enabled_gh3220: bool,
}

fn default_true() -> bool {
    true
}

/// 仅反序列化旧配置缺少 csv 字段时使用空目录标记；全新配置仍使用正常默认值。
fn missing_shared_csv() -> SharedCsvPreferences {
    SharedCsvPreferences {
        output_dir: String::new(),
        ..SharedCsvPreferences::default_values()
    }
}

/// 缺少旧 GH3036 字段表示它没有用户目录，不能用合成默认目录压过 GH3220。
fn missing_legacy_gh3036_csv() -> Gh3036CsvPreferences {
    Gh3036CsvPreferences {
        output_dir: String::new(),
        ..Gh3036CsvPreferences::default_values()
    }
}

impl Default for SharedCsvPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

/// 默认输出根目录：`<exe 目录>/data`（两芯片一致，不改成 app_data）
pub fn default_csv_output_dir() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()))
        .map(|exe_dir| exe_dir.join("data"))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("data"))
}

impl SharedCsvPreferences {
    pub fn default_values() -> Self {
        Self {
            output_dir: default_csv_output_dir(),
            idle_close_secs: crate::gh3036::DEFAULT_CSV_IDLE_CLOSE_SECS,
            enabled_gh3036: true,
            enabled_gh3220: true,
        }
    }

    /// 从两套旧配置迁移出共用配置（计划 G1-S5）。
    ///
    /// 规则（幂等）：
    /// 1. `csv.output_dir` 已非空 → 不动，返回 `None`
    /// 2. 仅 GH3036 有目录 → 用它的
    /// 3. 仅 GH3220 有目录 → 用它的
    /// 4. 两侧都有且不同 → 取 GH3036（先有且在用的一方），返回合并提示
    /// 5. 两侧都为空 → 用默认目录
    ///
    /// 开关按各自旧值继承。
    pub fn migrate_from_legacy(
        csv: &mut SharedCsvPreferences,
        legacy_gh3036: &Gh3036CsvPreferences,
        legacy_gh3220: &Gh3220CsvPreferences,
    ) -> Option<String> {
        if !csv.output_dir.trim().is_empty() {
            return None;
        }

        let gh3036_dir = legacy_gh3036.output_dir.trim();
        let gh3220_dir = legacy_gh3220.output_dir.trim();

        csv.enabled_gh3036 = legacy_gh3036.enabled;
        csv.enabled_gh3220 = legacy_gh3220.enabled;
        csv.idle_close_secs = if gh3036_dir.is_empty() && !gh3220_dir.is_empty() {
            legacy_gh3220.idle_close_secs
        } else {
            legacy_gh3036.idle_close_secs
        };
        if gh3036_dir.is_empty() && gh3220_dir.is_empty() {
            csv.output_dir = default_csv_output_dir();
            return None;
        }

        let (dir, notice) = if gh3036_dir.is_empty() {
            (gh3220_dir.to_string(), None)
        } else if gh3220_dir.is_empty() || gh3036_dir == gh3220_dir {
            (gh3036_dir.to_string(), None)
        } else {
            (
                gh3036_dir.to_string(),
                Some(format!(
                    "CSV 目录已合并为 {gh3036_dir}（原 GH3220 为 {gh3220_dir}）"
                )),
            )
        };

        csv.output_dir = dir;
        notice
    }

    /// GH3036 侧使用的 CSV 配置
    pub fn to_gh3036_config(&self) -> crate::gh3036::CsvConfig {
        crate::gh3036::CsvConfig {
            enabled: self.enabled_gh3036,
            output_dir: self.output_dir.clone(),
            idle_close_secs: self.idle_close_secs,
        }
    }

    /// GH3220 侧使用的 CSV 配置
    pub fn to_gh3220_config(&self) -> crate::gh3220::Gh3220CsvConfig {
        crate::gh3220::Gh3220CsvConfig {
            enabled: self.enabled_gh3220,
            output_dir: self.output_dir.clone(),
            idle_close_secs: self.idle_close_secs,
            info_row: true,
        }
    }
}

impl Default for Gh3036CsvPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3036CsvPreferences {
    pub fn default_values() -> Self {
        let output_dir = std::env::current_exe()
            .ok()
            .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()))
            .map(|exe_dir| exe_dir.join("data"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| String::from("data"));

        Self {
            enabled: true,
            output_dir,
            idle_close_secs: crate::gh3036::DEFAULT_CSV_IDLE_CLOSE_SECS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220CsvPreferences {
    pub enabled: bool,
    pub output_dir: String,
    #[serde(default = "default_gh3220_idle_close_secs")]
    pub idle_close_secs: u64,
}

fn default_gh3220_idle_close_secs() -> u64 {
    crate::gh3220::DEFAULT_CSV_IDLE_CLOSE_SECS
}

impl Default for Gh3220CsvPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3220CsvPreferences {
    pub fn default_values() -> Self {
        let output_dir = std::env::current_exe()
            .ok()
            .and_then(|exe_path| exe_path.parent().map(|p| p.to_path_buf()))
            .map(|exe_dir| exe_dir.join("data"))
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| String::from("data"));

        Self {
            enabled: true,
            output_dir,
            idle_close_secs: crate::gh3220::DEFAULT_CSV_IDLE_CLOSE_SECS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220CapturePreferences {
    pub channels_override: Option<usize>,
    pub auto_stop: bool,
}

impl Default for Gh3220CapturePreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3220CapturePreferences {
    pub fn default_values() -> Self {
        Self {
            channels_override: None,
            auto_stop: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220DebugTcpPreferences {
    pub enabled: bool,
    pub address: String,
}

impl Default for Gh3220DebugTcpPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3220DebugTcpPreferences {
    pub fn default_values() -> Self {
        Self {
            enabled: false,
            address: "127.0.0.1:9000".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh3220Preferences {
    #[serde(default = "Gh3220CsvPreferences::default_values")]
    pub csv: Gh3220CsvPreferences,
    #[serde(default = "Gh3220CapturePreferences::default_values")]
    pub capture: Gh3220CapturePreferences,
    #[serde(default = "Gh3220DebugTcpPreferences::default_values")]
    pub debug_tcp: Gh3220DebugTcpPreferences,
}

impl Default for Gh3220Preferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Gh3220Preferences {
    pub fn default_values() -> Self {
        Self {
            csv: Gh3220CsvPreferences::default_values(),
            capture: Gh3220CapturePreferences::default_values(),
            debug_tcp: Gh3220DebugTcpPreferences::default_values(),
        }
    }

    pub fn to_csv_config(&self) -> crate::gh3220::Gh3220CsvConfig {
        crate::gh3220::Gh3220CsvConfig {
            enabled: self.csv.enabled,
            output_dir: self.csv.output_dir.clone(),
            idle_close_secs: self.csv.idle_close_secs,
            info_row: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuGroupVisibility {
    pub visible: bool,
    pub tabs: BTreeMap<String, bool>,
}

impl MenuGroupVisibility {
    pub fn new(visible: bool, tabs: &[(&str, bool)]) -> Self {
        Self {
            visible,
            tabs: tabs
                .iter()
                .map(|(key, visible)| ((*key).to_string(), *visible))
                .collect(),
        }
    }
}

fn default_ota_visible() -> bool {
    true
}

fn default_ota_group() -> MenuGroupVisibility {
    MenuGroupVisibility::new(true, &[("upgrade", true), ("history", true)])
}

fn default_gh3220_group() -> MenuGroupVisibility {
    MenuGroupVisibility::new(
        true,
        &[
            ("connect", true),
            ("control", true),
            ("capture", true),
            ("events", true),
        ],
    )
}

fn default_gh3220_visible() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeMenuVisibility {
    pub connection: MenuGroupVisibility,
    pub dashboard: MenuGroupVisibility,
    pub gh3036: MenuGroupVisibility,
    #[serde(default = "default_gh3220_group")]
    pub gh3220: MenuGroupVisibility,
    #[serde(default = "default_ota_group")]
    pub ota: MenuGroupVisibility,
    pub protocol: MenuGroupVisibility,
    pub waveform: MenuGroupVisibility,
    pub system: MenuGroupVisibility,
}

impl Default for HomeMenuVisibility {
    fn default() -> Self {
        Self::default_values()
    }
}

impl HomeMenuVisibility {
    pub fn default_values() -> Self {
        Self {
            connection: MenuGroupVisibility::new(true, &[("serial", true), ("ble", true)]),
            dashboard: MenuGroupVisibility::new(
                false,
                &[
                    ("dashboard", false),
                    ("console", false),
                    ("settings", false),
                    ("jsonEditor", false),
                ],
            ),
            gh3036: MenuGroupVisibility::new(
                true,
                &[
                    ("config", true),
                    ("monitor", true),
                    ("version", true),
                    ("factory", true),
                    ("threshold", true),
                ],
            ),
            gh3220: default_gh3220_group(),
            protocol: MenuGroupVisibility::new(false, &[("editor", false), ("bind", false)]),
            waveform: MenuGroupVisibility::new(true, &[("realtime", false), ("csvLoader", true)]),
            system: MenuGroupVisibility::new(
                true,
                &[("info", false), ("logs", false), ("settings", true)],
            ),
            ota: MenuGroupVisibility::new(true, &[("upgrade", true), ("history", true)]),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarMenuVisibility {
    pub home: bool,
    pub serial: bool,
    pub ble: bool,
    pub dashboard: bool,
    pub gh3036: bool,
    #[serde(default = "default_gh3220_visible")]
    pub gh3220: bool,
    #[serde(default = "default_ota_visible")]
    pub ota: bool,
    pub protocol: bool,
    pub waveform: bool,
    pub system: bool,
}

impl Default for SidebarMenuVisibility {
    fn default() -> Self {
        Self::default_values()
    }
}

impl SidebarMenuVisibility {
    pub fn default_values() -> Self {
        Self {
            home: true,
            serial: true,
            ble: true,
            dashboard: false,
            gh3036: true,
            gh3220: true,
            ota: true,
            protocol: false,
            waveform: true,
            system: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuVisibilityPreferences {
    pub home: HomeMenuVisibility,
    pub sidebar: SidebarMenuVisibility,
}

impl Default for MenuVisibilityPreferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl MenuVisibilityPreferences {
    pub fn default_values() -> Self {
        Self {
            home: HomeMenuVisibility::default_values(),
            sidebar: SidebarMenuVisibility::default_values(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    #[serde(default = "SerialPreferences::default_values")]
    pub serial: SerialPreferences,
    #[serde(default = "BlePreferences::default_values")]
    pub ble: BlePreferences,
    #[serde(default = "WaveformPreferences::default_values")]
    pub waveform: WaveformPreferences,
    #[serde(default = "Gh3036ChannelPreferences::default_values")]
    pub gh3036_channel: Gh3036ChannelPreferences,
    /// 两芯片共用的 CSV 输出配置（计划 G1-S5）
    #[serde(default = "missing_shared_csv")]
    pub csv: SharedCsvPreferences,
    /// 旧字段：迁移来源 + 一版兼容，不再作为权威值
    #[serde(default = "missing_legacy_gh3036_csv")]
    pub gh3036_csv: Gh3036CsvPreferences,
    #[serde(default = "Gh3220Preferences::default_values")]
    pub gh3220: Gh3220Preferences,
    #[serde(default = "MenuVisibilityPreferences::default_values")]
    pub menu_visibility: MenuVisibilityPreferences,
}

impl Default for Preferences {
    fn default() -> Self {
        Self::default_values()
    }
}

impl Preferences {
    pub fn default_values() -> Self {
        Self {
            serial: SerialPreferences::default_values(),
            ble: BlePreferences::default_values(),
            waveform: WaveformPreferences::default_values(),
            gh3036_channel: Gh3036ChannelPreferences::default_values(),
            csv: SharedCsvPreferences::default_values(),
            gh3036_csv: Gh3036CsvPreferences::default_values(),
            gh3220: Gh3220Preferences::default_values(),
            menu_visibility: MenuVisibilityPreferences::default_values(),
        }
    }

    /// 把两套旧的 CSV 目录迁移为共用配置（计划 G1-S5）。
    ///
    /// 返回合并提示（两芯片旧目录不同时才有），调用方决定是否展示/写回。
    pub fn migrate_shared_csv(prefs: &mut Preferences) -> Option<String> {
        let mut csv = prefs.csv.clone();
        let notice =
            SharedCsvPreferences::migrate_from_legacy(&mut csv, &prefs.gh3036_csv, &prefs.gh3220.csv);
        prefs.csv = csv;
        notice
    }
}

#[cfg(test)]
mod tests {
    use super::{Gh3036CsvPreferences, SharedCsvPreferences};
    use crate::gh3036::DEFAULT_CSV_IDLE_CLOSE_SECS;

    fn gh3036_csv(dir: &str, enabled: bool) -> Gh3036CsvPreferences {
        Gh3036CsvPreferences {
            enabled,
            output_dir: dir.to_string(),
            idle_close_secs: DEFAULT_CSV_IDLE_CLOSE_SECS,
        }
    }

    fn gh3220_csv(dir: &str, enabled: bool) -> super::Gh3220CsvPreferences {
        super::Gh3220CsvPreferences {
            enabled,
            output_dir: dir.to_string(),
            idle_close_secs: DEFAULT_CSV_IDLE_CLOSE_SECS,
        }
    }

    fn empty_csv() -> SharedCsvPreferences {
        SharedCsvPreferences {
            output_dir: String::new(),
            idle_close_secs: 99,
            enabled_gh3036: true,
            enabled_gh3220: true,
        }
    }

    #[test]
    fn legacy_yaml_csv_preserves_existing_settings() {
        let mut prefs: super::Preferences = serde_yaml::from_str(
            "gh3036Csv:\n  enabled: false\n  outputDir: /existing/3036\n  idleCloseSecs: 42\ngh3220:\n  csv:\n    enabled: false\n    outputDir: /existing/3220\n    idleCloseSecs: 17\n",
        ).unwrap();
        super::Preferences::migrate_shared_csv(&mut prefs);
        assert_eq!(prefs.csv.output_dir, "/existing/3036");
        assert!(!prefs.csv.enabled_gh3036);
        assert!(!prefs.csv.enabled_gh3220);
        assert_eq!(prefs.csv.idle_close_secs, 42);
        let encoded = serde_yaml::to_string(&prefs).unwrap();
        let mut reloaded: super::Preferences = serde_yaml::from_str(&encoded).unwrap();
        assert!(super::Preferences::migrate_shared_csv(&mut reloaded).is_none());
        assert_eq!(reloaded.csv.output_dir, "/existing/3036");
        assert_eq!(reloaded.csv.idle_close_secs, 42);
        assert!(!reloaded.csv.enabled_gh3036);
    }

    #[test]
    fn legacy_yaml_csv_uses_only_configured_chip_timeout() {
        let mut prefs: super::Preferences = serde_yaml::from_str(
            "gh3036Csv:\n  enabled: false\n  outputDir: ''\ngh3220:\n  csv:\n    enabled: true\n    outputDir: /existing/3220\n    idleCloseSecs: 17\n",
        ).unwrap();
        super::Preferences::migrate_shared_csv(&mut prefs);
        assert_eq!(prefs.csv.output_dir, "/existing/3220");
        assert_eq!(prefs.csv.idle_close_secs, 17);
        assert!(!prefs.csv.enabled_gh3036);
        assert!(prefs.csv.enabled_gh3220);
    }

    #[test]
    fn legacy_yaml_csv_missing_gh3036_does_not_override_gh3220() {
        let mut prefs: super::Preferences = serde_yaml::from_str(
            "gh3220:\n  csv:\n    enabled: false\n    outputDir: /existing/3220-only\n    idleCloseSecs: 17\n",
        ).unwrap();
        assert!(super::Preferences::migrate_shared_csv(&mut prefs).is_none());
        assert_eq!(prefs.csv.output_dir, "/existing/3220-only");
        assert_eq!(prefs.csv.idle_close_secs, 17);
        assert!(prefs.csv.enabled_gh3036);
        assert!(!prefs.csv.enabled_gh3220);
    }

    #[test]
    fn legacy_yaml_csv_missing_both_uses_normal_defaults() {
        let mut prefs: super::Preferences = serde_yaml::from_str("{}").unwrap();
        super::Preferences::migrate_shared_csv(&mut prefs);
        let defaults = super::Preferences::default();
        assert_eq!(prefs.csv.output_dir, defaults.csv.output_dir);
        assert_eq!(prefs.csv.idle_close_secs, defaults.csv.idle_close_secs);
        assert!(prefs.csv.enabled_gh3036 && prefs.csv.enabled_gh3220);
    }

    #[test]
    fn new_preferences_keep_usable_shared_csv_defaults() {
        let prefs = super::Preferences::default();
        assert!(!prefs.csv.output_dir.is_empty());
        assert!(prefs.csv.enabled_gh3036 && prefs.csv.enabled_gh3220);
    }

    #[test]
    fn migrate_prefers_gh3036_when_both_present() {
        let mut csv = empty_csv();
        let notice = SharedCsvPreferences::migrate_from_legacy(
            &mut csv,
            &gh3036_csv("D:/a", true),
            &gh3220_csv("D:/b", false),
        );
        assert_eq!(csv.output_dir, "D:/a");
        assert!(notice.is_some(), "两侧目录不同应给出合并提示");
        assert!(csv.enabled_gh3036);
        assert!(!csv.enabled_gh3220);
    }

    #[test]
    fn migrate_from_gh3220_only() {
        let mut csv = empty_csv();
        let notice = SharedCsvPreferences::migrate_from_legacy(
            &mut csv,
            &gh3036_csv("   ", true),
            &gh3220_csv("D:/only3220", true),
        );
        assert_eq!(csv.output_dir, "D:/only3220");
        assert!(notice.is_none());
    }

    #[test]
    fn migrate_from_gh3036_only() {
        let mut csv = empty_csv();
        SharedCsvPreferences::migrate_from_legacy(
            &mut csv,
            &gh3036_csv("D:/only3036", false),
            &gh3220_csv("", true),
        );
        assert_eq!(csv.output_dir, "D:/only3036");
        assert!(!csv.enabled_gh3036);
    }

    #[test]
    fn migrate_both_empty_uses_default_dir() {
        let mut csv = empty_csv();
        SharedCsvPreferences::migrate_from_legacy(&mut csv, &gh3036_csv("", true), &gh3220_csv("", true));
        assert!(!csv.output_dir.trim().is_empty(), "空配置应回落到默认目录");
    }

    #[test]
    fn migrate_is_idempotent() {
        let mut csv = empty_csv();
        SharedCsvPreferences::migrate_from_legacy(
            &mut csv,
            &gh3036_csv("D:/a", true),
            &gh3220_csv("D:/b", true),
        );
        let migrated = csv.output_dir.clone();

        let second = SharedCsvPreferences::migrate_from_legacy(
            &mut csv,
            &gh3036_csv("D:/a", true),
            &gh3220_csv("D:/b", true),
        );
        assert!(second.is_none(), "已迁移过不应再次迁移");
        assert_eq!(csv.output_dir, migrated);
    }

    #[test]
    fn shared_csv_maps_both_chip_configs() {
        let csv = SharedCsvPreferences {
            output_dir: "D:/shared".to_string(),
            idle_close_secs: 7,
            enabled_gh3036: true,
            enabled_gh3220: false,
        };
        let gh3036 = csv.to_gh3036_config();
        let gh3220 = csv.to_gh3220_config();

        assert_eq!(gh3036.output_dir, "D:/shared");
        assert_eq!(gh3220.output_dir, "D:/shared");
        assert!(gh3036.enabled);
        assert!(!gh3220.enabled);
        assert_eq!(gh3220.idle_close_secs, 7);
    }

    #[test]
    fn legacy_csv_preferences_without_idle_close_fall_back_to_default() {
        // 旧版本 preferences.json 没有 idleCloseSecs 字段，必须能正常反序列化
        let legacy = r#"{"enabled":true,"outputDir":"D:/data"}"#;
        let prefs: Gh3036CsvPreferences = serde_json::from_str(legacy).expect("旧配置应能加载");

        assert!(prefs.enabled);
        assert_eq!(prefs.output_dir, "D:/data");
        assert_eq!(prefs.idle_close_secs, DEFAULT_CSV_IDLE_CLOSE_SECS);
        assert_eq!(prefs.idle_close_secs, 10);
    }

    #[test]
    fn csv_preferences_round_trip_keeps_idle_close() {
        let prefs = Gh3036CsvPreferences {
            enabled: false,
            output_dir: "D:/out".to_string(),
            idle_close_secs: 3,
        };
        let json = serde_json::to_string(&prefs).unwrap();
        assert!(json.contains("\"idleCloseSecs\":3"), "字段应为 camelCase");

        let back: Gh3036CsvPreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(back.idle_close_secs, 3);
    }
}
