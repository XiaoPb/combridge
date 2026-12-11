//! GH3220 会话管理器。
//!
//! 负责：连接生命周期、命令串行化、数据解码、事件 ACK、批量上报、CSV 落盘与统计。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gh_uprotocol::cmd::{self, Request};
use gh_uprotocol::{chip_ctrl, command, event, ver_type, DataDecoder, Frame, FrameDecoder};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::commands::waveform::WaveformManager;
use crate::device::ble::BleManagerRef;
use crate::service::event_bus::{topics, BleConnectionEvent, BleDataEvent, EventBus};
use crate::waveform::WaveformBufferConfig;

use super::csv_writer::CsvWriter;
use super::link::Gh3220Link;
use super::session::Session;
use super::types::{
    function_name, status_text, Gh3220CaptureConfig, Gh3220CaptureStatus, Gh3220CsvConfig,
    Gh3220DataEvent, Gh3220DebugStatus, Gh3220DeviceInfo, Gh3220Error, Gh3220ErrorEvent,
    Gh3220EventPayload, Gh3220LinkConfig, Gh3220LinkKind, Gh3220Record, Gh3220State, Gh3220Stats,
    Gh3220Status, Gh3220StatusEvent, DATA_BATCH_INTERVAL_MS, DATA_BATCH_MAX_RECORDS,
    MAX_CSV_IDLE_CLOSE_SECS, NOTIFY_UUID,
};

const STATS_PUBLISH_INTERVAL: Duration = Duration::from_secs(1);
/// 帧流看门狗阈值：与 GH3036 的 5s 保持一致（计划 §5.2）
const STREAM_STALL_TIMEOUT: Duration = Duration::from_secs(5);
const REG_LIST_BATCH: usize = 50;

struct Runtime {
    state: Gh3220State,
    kind: Option<Gh3220LinkKind>,
    address: Option<String>,
    name: Option<String>,
    error: Option<String>,
    chunk_size: usize,
    notify_uuid: String,
    link: Option<Arc<Gh3220Link>>,
}

impl Default for Runtime {
    fn default() -> Self {
        Self {
            state: Gh3220State::Disconnected,
            kind: None,
            address: None,
            name: None,
            error: None,
            chunk_size: 0,
            notify_uuid: NOTIFY_UUID.to_string(),
            link: None,
        }
    }
}

#[derive(Default)]
struct CaptureRuntime {
    active: bool,
    started_at_ms: u64,
    records: u64,
    csv_enabled: bool,
    channels_override: Option<usize>,
    func_mask: u32,
    auto_stop: bool,
    files: Vec<String>,
    writers: HashMap<u8, CsvWriter>,
}

/// 产测原始帧接收器（S5）：把 `Gh3220Record` 收集成 `CollectedFrames`，
/// 供 GH3036 同一套算法（`calculate_app_measurements`）计算。
///
/// 这是产测侧**唯一**的数据注入点：GH3220 的产测驱动在采集窗口期间挂上它，
/// 结束后摘掉。
pub type FactoryFrameSink = Arc<Mutex<Option<super::factory_frames::FrameCollector>>>;

/// 产测采集窗口结束前，把解码任务里尚未满批的记录立即投递给 sink。
///
/// 解码任务按批（`DATA_BATCH_MAX_RECORDS`）处理记录，窗口结束时通常还剩几十条
/// 没凑满一批；直接摘 sink 会让这些帧永远丢失，恰好影响噪声算法对帧数的要求。
/// 这里给解码任务装一个小钩子，采集方在收尾时调用它。
pub type PendingFlushHook = Arc<tokio::sync::Notify>;

pub struct Gh3220Manager {
    ble_manager: BleManagerRef,
    event_bus: Arc<EventBus>,
    /// 与 GUI/MCP 共用的波形缓冲；None 时不写波形
    waveform: Option<Arc<WaveformManager>>,
    runtime: Mutex<Runtime>,
    session: Mutex<Option<Arc<Session>>>,
    ingress: Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>,
    decoder_task: Mutex<Option<JoinHandle<()>>>,
    capture: Mutex<CaptureRuntime>,
    stats: Mutex<Gh3220Stats>,
    csv_config: Mutex<Gh3220CsvConfig>,
    debug_tcp_enabled: AtomicBool,
    subscribed: AtomicBool,
    connect_lock: tokio::sync::Mutex<()>,
    batch_seq: AtomicU64,
    reset_stats: AtomicBool,
    /// 产测原始帧接收器（S5）
    factory_frames: Mutex<Option<FactoryFrameSink>>,
    /// 请求解码任务立即冲刷未满批的记录（产测窗口收尾用）
    pending_flush: Arc<tokio::sync::Notify>,
    self_weak: Mutex<Option<Weak<Self>>>,
}

impl Gh3220Manager {
    pub fn new(
        ble_manager: BleManagerRef,
        event_bus: Arc<EventBus>,
        waveform: Option<Arc<WaveformManager>>,
    ) -> Self {
        Self {
            ble_manager,
            event_bus,
            waveform,
            runtime: Mutex::new(Runtime::default()),
            session: Mutex::new(None),
            ingress: Mutex::new(None),
            decoder_task: Mutex::new(None),
            capture: Mutex::new(CaptureRuntime::default()),
            stats: Mutex::new(Gh3220Stats::default()),
            csv_config: Mutex::new(Gh3220CsvConfig::default()),
            debug_tcp_enabled: AtomicBool::new(false),
            subscribed: AtomicBool::new(false),
            connect_lock: tokio::sync::Mutex::new(()),
            batch_seq: AtomicU64::new(0),
            reset_stats: AtomicBool::new(false),
            factory_frames: Mutex::new(None),
            pending_flush: Arc::new(tokio::sync::Notify::new()),
            self_weak: Mutex::new(None),
        }
    }

    /// 只在启动期调用一次；重复调用会被忽略。
    pub fn start_event_bridge(self: &Arc<Self>) {
        *self.lock(&self.self_weak) = Some(Arc::downgrade(self));
        if self.subscribed.swap(true, Ordering::SeqCst) {
            return;
        }

        let weak = Arc::downgrade(self);
        self.event_bus.subscribe_msgpack::<BleDataEvent, _>(
            topics::BLE_DATA,
            move |_topic, event| {
                if let Some(mgr) = weak.upgrade() {
                    mgr.on_ble_data(event);
                }
            },
        );

        let weak = Arc::downgrade(self);
        self.event_bus.subscribe_json::<BleConnectionEvent, _>(
            topics::BLE_DISCONNECTED,
            move |_t, e| {
                if let Some(mgr) = weak.upgrade() {
                    mgr.on_ble_disconnected(&e.address);
                }
            },
        );

        let weak = Arc::downgrade(self);
        self.event_bus.subscribe_json::<BleConnectionEvent, _>(
            topics::BLE_CONNECTED,
            move |_t, e| {
                if let Some(mgr) = weak.upgrade() {
                    mgr.on_ble_connected(&e.address, e.name.clone());
                }
            },
        );
    }

    /// 更新 CSV 配置。
    ///
    /// 若输出目录发生变化，会关闭已有 writer（下次写入按新目录重建），
    /// 与 GH3036 的 `manager.rs:362-385` 行为对齐 —— 否则采集进行中改目录不生效。
    ///
    /// 计划 G1-S3：目录非法（空白串）时**保留旧配置**并返回错误，
    /// 由命令层转给前端提示，不再静默回落到默认目录。
    pub fn set_csv_config(&self, config: Gh3220CsvConfig) -> Result<(), Gh3220Error> {
        let idle = normalize_idle_close(config.idle_close_secs);
        let output_dir = normalize_output_dir(&config.output_dir)?;
        let mut current = self.lock(&self.csv_config);
        let dir_changed = current.output_dir != output_dir;
        let was_enabled = current.enabled;
        *current = Gh3220CsvConfig {
            enabled: config.enabled,
            output_dir,
            idle_close_secs: idle,
            info_row: config.info_row,
        };
        drop(current);

        if dir_changed || (was_enabled && !config.enabled) {
            let mut capture = self.lock(&self.capture);
            for writer in capture.writers.values_mut() {
                writer.close();
            }
            capture.writers.clear();
            // 已写出的历史文件保留在 capture.files 里供界面回显，不清空
        }
        Ok(())
    }

    pub fn csv_config(&self) -> Gh3220CsvConfig {
        self.lock(&self.csv_config).clone()
    }

    /// 事件总线句柄（产测进度等需要主动推送的模块使用）
    pub fn event_bus(&self) -> &Arc<EventBus> {
        &self.event_bus
    }

    /// 设置/清除产测原始帧接收器（S5）
    pub fn set_factory_frame_sink(&self, sink: Option<FactoryFrameSink>) {
        *self.lock(&self.factory_frames) = sink;
    }

    /// 直接下发一份寄存器表（产测用，计划 G4-S3）。
    ///
    /// 与 `load_reg_list(&str)`（读文件）区分开：产测的寄存器来自 ini 解析结果，
    /// 不落中间文件。按 `REG_LIST_BATCH` 分批，避开单帧 244 B 上限。
    pub async fn load_reg_list_entries(&self, regs: Vec<(u16, u16)>) -> Result<u8, Gh3220Error> {
        self.load_reg_list_batches(&regs).await
    }

    pub fn set_debug_tcp_enabled(&self, enabled: bool) {
        self.debug_tcp_enabled.store(enabled, Ordering::SeqCst);
    }

    pub fn status(&self) -> Gh3220Status {
        let runtime = self.lock(&self.runtime);
        let capture = self.lock(&self.capture);
        Gh3220Status {
            state: runtime.state,
            link: runtime.kind,
            address: runtime.address.clone(),
            name: runtime.name.clone(),
            error: runtime.error.clone(),
            capturing: capture.active,
            chunk_size: runtime.chunk_size,
        }
    }

    pub fn stats(&self) -> Gh3220Stats {
        self.lock(&self.stats).clone()
    }

    pub fn clear_stats(&self) {
        *self.lock(&self.stats) = Gh3220Stats::default();
        self.reset_stats.store(true, Ordering::SeqCst);
    }

    pub fn capture_status(&self) -> Gh3220CaptureStatus {
        let capture = self.lock(&self.capture);
        Gh3220CaptureStatus {
            active: capture.active,
            started_at_ms: capture.started_at_ms,
            records: capture.records,
            csv_enabled: capture.csv_enabled,
            files: capture.files.clone(),
            channels_override: capture.channels_override,
        }
    }

    // ------------------------------------------------------------------
    // 连接生命周期
    // ------------------------------------------------------------------

    pub async fn connect(
        self: &Arc<Self>,
        config: Gh3220LinkConfig,
    ) -> Result<Gh3220Status, Gh3220Error> {
        let _guard = self.connect_lock.lock().await;

        {
            let runtime = self.lock(&self.runtime);
            if runtime.state != Gh3220State::Disconnected {
                return Err(Gh3220Error::Invalid(
                    "已有活动连接，请先断开再连接".to_string(),
                ));
            }
        }

        {
            let mut runtime = self.lock(&self.runtime);
            runtime.state = Gh3220State::Connecting;
            runtime.error = None;
        }
        self.publish_status();

        match self.do_connect(config).await {
            Ok(status) => {
                info!(
                    "[GH3220] 连接成功: {:?} chunk={}",
                    status.address, status.chunk_size
                );
                self.publish_status();
                Ok(status)
            }
            Err(e) => {
                warn!("[GH3220] 连接失败: {}", e);
                {
                    let mut runtime = self.lock(&self.runtime);
                    *runtime = Runtime::default();
                    runtime.error = Some(e.to_string());
                }
                self.publish_status();
                Err(e)
            }
        }
    }

    async fn do_connect(
        self: &Arc<Self>,
        config: Gh3220LinkConfig,
    ) -> Result<Gh3220Status, Gh3220Error> {
        let tcp_enabled = self.debug_tcp_enabled.load(Ordering::SeqCst);
        let conn = Gh3220Link::connect(&config, self.ble_manager.clone(), tcp_enabled).await?;
        let link = Arc::new(conn.link);
        let session = Arc::new(Session::new(link.clone()));
        let notify_uuid = config
            .notify_uuid
            .clone()
            .unwrap_or_else(|| NOTIFY_UUID.to_string());

        let (tx, rx) = mpsc::unbounded_channel();
        if let Some(mut link_rx) = conn.rx {
            let forward = tx.clone();
            tokio::spawn(async move {
                while let Some(bytes) = link_rx.recv().await {
                    if forward.send(bytes).is_err() {
                        break;
                    }
                }
            });
        }

        *self.lock(&self.session) = Some(session.clone());
        *self.lock(&self.ingress) = Some(tx);
        {
            let mut runtime = self.lock(&self.runtime);
            runtime.state = Gh3220State::Ready;
            runtime.kind = Some(link.kind());
            runtime.address = Some(config.address.trim().to_string());
            runtime.name = conn.name;
            runtime.error = None;
            runtime.chunk_size = link.chunk_size();
            runtime.notify_uuid = notify_uuid;
            runtime.link = Some(link);
        }
        *self.lock(&self.stats) = Gh3220Stats::default();
        self.reset_stats.store(false, Ordering::SeqCst);

        let mgr = Arc::clone(self);
        let handle = tokio::spawn(async move {
            mgr.decode_loop(rx, session).await;
        });
        *self.lock(&self.decoder_task) = Some(handle);

        Ok(self.status())
    }

    pub async fn disconnect(&self) -> Result<(), Gh3220Error> {
        let _guard = self.connect_lock.lock().await;
        self.teardown(true).await;
        self.publish_status();
        Ok(())
    }

    async fn teardown(&self, actively: bool) {
        if let Some(session) = self.lock(&self.session).take() {
            session.close();
        }
        if let Some(tx) = self.lock(&self.ingress).take() {
            drop(tx);
        }
        if let Some(handle) = self.lock(&self.decoder_task).take() {
            handle.abort();
        }

        self.finish_capture(false).await;

        let link = {
            let mut runtime = self.lock(&self.runtime);
            let link = runtime.link.take();
            *runtime = Runtime::default();
            link
        };
        if actively {
            if let Some(link) = link {
                link.close().await;
            }
        }
    }

    fn on_ble_data(&self, event: BleDataEvent) {
        let (kind, address, notify_uuid) = {
            let runtime = self.lock(&self.runtime);
            (
                runtime.kind,
                runtime.address.clone(),
                runtime.notify_uuid.clone(),
            )
        };

        if kind != Some(Gh3220LinkKind::Ble) {
            return;
        }
        let Some(address) = address else {
            return;
        };
        if !event.address.eq_ignore_ascii_case(&address)
            || !event.characteristic_uuid.eq_ignore_ascii_case(&notify_uuid)
        {
            return;
        }

        let sender = self.lock(&self.ingress).clone();
        if let Some(tx) = sender {
            let _ = tx.send(event.data);
        }
    }

    fn on_ble_disconnected(&self, address: &str) {
        let matched = {
            let runtime = self.lock(&self.runtime);
            runtime
                .address
                .as_ref()
                .is_some_and(|a| a.eq_ignore_ascii_case(address))
                && runtime.kind == Some(Gh3220LinkKind::Ble)
        };
        if !matched {
            return;
        }

        info!("[GH3220] 链路断开: {}", address);
        let weak = self.lock(&self.self_weak).clone();
        tokio::spawn(async move {
            if let Some(weak) = weak {
                if let Some(mgr) = weak.upgrade() {
                    let _guard = mgr.connect_lock.lock().await;
                    mgr.teardown(false).await;
                    mgr.publish_status();
                }
            }
        });
    }

    fn on_ble_connected(&self, address: &str, name: Option<String>) {
        let mut runtime = self.lock(&self.runtime);
        if runtime
            .address
            .as_ref()
            .is_some_and(|a| a.eq_ignore_ascii_case(address))
        {
            runtime.name = name;
        }
    }

    // ------------------------------------------------------------------
    // 命令
    // ------------------------------------------------------------------

    fn session(&self) -> Result<Arc<Session>, Gh3220Error> {
        self.lock(&self.session)
            .clone()
            .ok_or(Gh3220Error::NotConnected)
    }

    async fn request_code(&self, req: Request) -> Result<u8, Gh3220Error> {
        let session = self.session()?;
        let resp = session.request(req.cmd, req.payload).await?;
        Ok(cmd::parse_status(&resp.payload)?)
    }

    pub async fn set_work_mode(&self, mode: u8, func_mask: u32) -> Result<u8, Gh3220Error> {
        self.request_code(Request::work_mode(mode, func_mask)).await
    }

    pub async fn start(&self, func_mask: u32, slot_en: u8) -> Result<u8, Gh3220Error> {
        let code = self
            .request_code(Request::start_ctrl(true, 0, slot_en, func_mask))
            .await?;
        // 计划 G0-S2：设备已开始出数据 → 进入采集运行时，否则 write_csv 的
        // `capture.active` 闸门会静默丢弃全部记录（配置页启动时曾一条 CSV 都不写）。
        if code == 0 {
            self.enter_capture(func_mask, None, None, false);
            self.publish_status();
        }
        Ok(code)
    }

    pub async fn stop(&self, func_mask: u32) -> Result<u8, Gh3220Error> {
        let code = self
            .request_code(Request::start_ctrl(false, 0, 0, func_mask))
            .await?;
        // 与 start() 对称：设备停止后退出采集运行时（不重复下发 STOP）
        self.finish_capture(false).await;
        self.publish_status();
        Ok(code)
    }

    pub async fn switch_slot_func(
        &self,
        slot: u8,
        extra: u8,
        func_mask: u32,
        on: bool,
    ) -> Result<u8, Gh3220Error> {
        self.request_code(Request::switch_slot_func(slot, extra, func_mask, on))
            .await
    }

    pub async fn reg_read(&self, addr: u16, count: u8) -> Result<Vec<u16>, Gh3220Error> {
        let session = self.session()?;
        let resp = session
            .request(command::REG_RW, Request::reg_read(addr, count).payload)
            .await?;
        Ok(cmd::parse_reg_values(&resp.payload)?)
    }

    pub async fn reg_write(&self, addr: u16, values: &[u16]) -> Result<(), Gh3220Error> {
        if values.is_empty() {
            return Err(Gh3220Error::Invalid("寄存器值不能为空".to_string()));
        }
        let session = self.session()?;
        session
            .request(command::REG_RW, Request::reg_write(addr, values).payload)
            .await?;
        Ok(())
    }

    pub async fn load_reg_list(&self, file_path: &str) -> Result<u8, Gh3220Error> {
        let regs = parse_reg_list_file(Path::new(file_path))?;
        if regs.is_empty() {
            return Err(Gh3220Error::Invalid("寄存器表为空".to_string()));
        }
        self.load_reg_list_batches(&regs).await
    }

    /// 分批下发寄存器（供 `load_reg_list` 与产测共用）
    async fn load_reg_list_batches(&self, regs: &[(u16, u16)]) -> Result<u8, Gh3220Error> {
        if regs.is_empty() {
            return Err(Gh3220Error::Invalid("寄存器表为空".to_string()));
        }
        let session = self.session()?;
        let mut last = 0u8;
        for batch in regs.chunks(REG_LIST_BATCH) {
            let req = Request::load_reg_list(batch);
            let resp = session
                .request_with_timeout(req.cmd, req.payload, Duration::from_millis(1500))
                .await?;
            last = cmd::parse_status(&resp.payload)?;
            if last != 0 {
                break;
            }
        }
        Ok(last)
    }

    pub async fn chip_ctrl(&self, action: &str) -> Result<u8, Gh3220Error> {
        let ty = match action.to_ascii_lowercase().as_str() {
            "wakeup" => chip_ctrl::WAKEUP,
            "sleep" => chip_ctrl::SLEEP,
            "soft-reset" | "soft_reset" => chip_ctrl::SOFT_RESET,
            "hard-reset" | "hard_reset" => chip_ctrl::HARD_RESET,
            "rx-reset" | "rx_reset" => chip_ctrl::RX_RESET,
            other => return Err(Gh3220Error::Invalid(format!("未知芯片控制动作: {other}"))),
        };
        self.request_code(Request::chip_ctrl(ty)).await
    }

    pub async fn set_fifo_thr(&self, value: u16) -> Result<u8, Gh3220Error> {
        self.request_code(Request::fifo_thr(value)).await
    }

    pub async fn set_report_event(&self, mask: u16) -> Result<u8, Gh3220Error> {
        self.request_code(Request::report_event_set(mask)).await
    }

    pub async fn debug_status(&self, kind: &str) -> Result<Gh3220DebugStatus, Gh3220Error> {
        let ty = match kind.to_ascii_lowercase().as_str() {
            "int" => 0x00,
            "rst" => 0x01,
            "spcs" => 0x02,
            "spdo" => 0x03,
            "conn" => 0x04,
            "status" => 0x10,
            other => parse_u16(other).map(|v| v as u8)?,
        };
        let session = self.session()?;
        let resp = session.request(command::DEBUG_STATUS, vec![ty]).await?;
        let (kind, bytes, data) = cmd::parse_debug(&resp.payload)?;
        Ok(Gh3220DebugStatus { kind, bytes, data })
    }

    pub async fn package_test(&self, hex: &str) -> Result<Vec<u8>, Gh3220Error> {
        let data = super::types::parse_hex(hex)?;
        let session = self.session()?;
        let req = Request::package_test(&data);
        let resp = session.request(req.cmd, req.payload).await?;
        Ok(resp.payload)
    }

    pub async fn send_raw(&self, hex: &str) -> Result<(), Gh3220Error> {
        let bytes = super::types::parse_hex(hex)?;
        let frame = Frame::decode(&bytes)?;
        self.session()?.send(&frame).await
    }

    /// 固定本轮产测所属的连接；重连后旧轮次仍只访问旧会话。
    pub(super) fn mpt_session(&self) -> Result<Arc<Session>, Gh3220Error> {
        self.session()
    }

    /// 单向发送：只发不等待响应，供无需确认的原始命令使用。
    /// MPT WORK_MODE 必须使用请求/响应语义校验生命周期 ACK。
    pub async fn send_only(&self, cmd: u8, payload: Vec<u8>) -> Result<(), Gh3220Error> {
        let frame = Frame::new(cmd, payload);
        self.session()?.send(&frame).await
    }

    /// 非阻塞的单向发送（同步上下文用，如 `Drop`）
    ///
    /// 只在当前有 tokio 运行时时才真正投递；否则只记一条告警 ——
    /// 宁可不发，也不能在 Drop 里 panic。
    pub fn send_only_now(&self, cmd: u8, payload: Vec<u8>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                cmd,
                "[gh3220] 无 tokio 运行时，跳过单向发送（可能是 Drop 期间）"
            );
            return;
        };
        let Ok(session) = self.session() else {
            tracing::warn!(cmd, "[gh3220] 未连接，跳过单向发送");
            return;
        };
        handle.spawn(async move {
            let frame = Frame::new(cmd, payload);
            if let Err(e) = session.send(&frame).await {
                tracing::warn!(cmd, error = %e, "[gh3220] 单向发送失败");
            }
        });
    }

    /// MPT 命令：发送并返回原始响应 payload
    ///
    /// 与 [`Self::request_code`] 的区别：MPT 的回包不是单个状态字节，
    /// 需要把整段 payload 交给各自的解析器。
    pub async fn mpt_request(&self, cmd: u8, payload: Vec<u8>) -> Result<Vec<u8>, Gh3220Error> {
        let session = self.session()?;
        let resp = session.request(cmd, payload).await?;
        Ok(resp.payload)
    }

    /// MPT 命令（自定义超时）
    ///
    /// `SET_ITEM` 在 app_thread 完成配置/启动后确认；STOP 与 WORK_MODE
    /// 也等待各自生命周期完成，因此调用方可按操作选择期限。
    pub async fn mpt_request_with_timeout(
        &self,
        cmd: u8,
        payload: Vec<u8>,
        timeout: std::time::Duration,
    ) -> Result<Vec<u8>, Gh3220Error> {
        let session = self.session()?;
        let resp = session.request_with_timeout(cmd, payload, timeout).await?;
        Ok(resp.payload)
    }

    /// 单读某一类版本（计划 G2-S2）。
    ///
    /// 版本页的「单项刷新」用它，避免为了读一项而重复 `device_info()` 的
    /// 4 次版本读取 + MAX_LEN + OPENED_FUNC + CONN_STATUS 共 7 条命令。
    pub async fn read_version(&self, ver_type: u8) -> Result<String, Gh3220Error> {
        let session = self.session()?;
        let resp = session.request(command::GET_VER, vec![ver_type]).await?;
        let (_, text) = cmd::parse_version(&resp.payload)?;
        Ok(text)
    }

    pub async fn device_info(&self) -> Result<Gh3220DeviceInfo, Gh3220Error> {
        let session = self.session()?;

        let mut versions = [String::new(), String::new(), String::new(), String::new()];
        for (idx, ty) in [
            ver_type::FW,
            ver_type::PROTOCOL,
            ver_type::CHIP,
            ver_type::DRV,
        ]
        .into_iter()
        .enumerate()
        {
            let resp = session.request(command::GET_VER, vec![ty]).await?;
            let (_, text) = cmd::parse_version(&resp.payload)?;
            versions[idx] = text;
        }

        let resp = session
            .request(command::GET_MAX_LEN, Request::get_max_len().payload)
            .await?;
        let max_len = cmd::parse_max_len(&resp.payload)?;

        let resp = session
            .request(command::GET_OPENED_FUNC, Request::get_opened_func().payload)
            .await?;
        let (_, opened_func) = cmd::parse_opened_func(&resp.payload)?;

        let resp = session
            .request(command::GET_CONN_STATUS, Request::conn_status().payload)
            .await?;
        let link_code = cmd::parse_status(&resp.payload)?;

        let [fw_version, protocol_version, chip_version, driver_version] = versions;

        Ok(Gh3220DeviceInfo {
            fw_version,
            protocol_version,
            chip_version,
            driver_version,
            max_len,
            opened_func,
            link_ok: link_code == 0,
        })
    }

    // ------------------------------------------------------------------
    // 采集与 CSV
    // ------------------------------------------------------------------

    pub async fn capture_start(&self, config: Gh3220CaptureConfig) -> Result<(), Gh3220Error> {
        {
            let capture = self.lock(&self.capture);
            if capture.active {
                return Err(Gh3220Error::Invalid("采集已在进行中".to_string()));
            }
        }
        let _session = self.session()?;
        if config.auto_start {
            if config.func_mask == 0 {
                return Err(Gh3220Error::Invalid(
                    "自动启动需要提供功能位 func_mask".to_string(),
                ));
            }
            let code = self
                .request_code(Request::work_mode(config.mode, config.func_mask))
                .await?;
            if code != 0 {
                return Err(Gh3220Error::Status { code });
            }
            let code = self
                .request_code(Request::start_ctrl(
                    true,
                    0,
                    config.slot_en,
                    config.func_mask,
                ))
                .await?;
            if code != 0 {
                return Err(Gh3220Error::Status { code });
            }
        }

        let csv_enabled = config
            .csv_enabled
            .unwrap_or_else(|| self.csv_config().enabled);

        self.reset_waveform_buffers();
        self.enter_capture(
            config.func_mask,
            config.channels_override,
            Some(csv_enabled),
            config.auto_stop,
        );
        self.publish_status();
        Ok(())
    }

    /// 进入采集运行时（计划 G0-S2）。
    ///
    /// 与 GH3036 一致：**只要设备开始出数据，就应该记账**。除了监控页的
    /// `capture_start()`，配置页/调试页的 `start()` 成功也要走这里，否则
    /// `write_csv()` 的第一道闸门（`capture.active`）会把数据全部丢掉。
    ///
    /// 幂等：已 active 时只更新功能位/通道覆盖/auto_stop，**不清空 writers**
    /// （避免把正在写的文件提前关掉，导致列宽表头混用）。
    fn enter_capture(
        &self,
        func_mask: u32,
        channels_override: Option<usize>,
        csv_enabled: Option<bool>,
        auto_stop: bool,
    ) {
        let csv_switch = csv_enabled.unwrap_or_else(|| self.csv_config().enabled);
        let mut capture = self.lock(&self.capture);
        if capture.active {
            capture.func_mask = func_mask;
            capture.channels_override = channels_override;
            capture.auto_stop = auto_stop;
            return;
        }
        *capture = CaptureRuntime {
            active: true,
            started_at_ms: now_ms(),
            records: 0,
            csv_enabled: csv_switch,
            channels_override,
            func_mask,
            auto_stop,
            files: Vec::new(),
            writers: HashMap::new(),
        };
        drop(capture);

        let mut runtime = self.lock(&self.runtime);
        runtime.state = Gh3220State::Capturing;
    }

    /// 退出采集运行时：flush + 关闭全部 writer，状态回落到 `Ready`。
    fn leave_capture(&self) {
        let mut capture = self.lock(&self.capture);
        for writer in capture.writers.values_mut() {
            let _ = writer.flush();
            writer.close();
        }
        capture.writers.clear();
        capture.active = false;
        drop(capture);

        let mut runtime = self.lock(&self.runtime);
        if runtime.state == Gh3220State::Capturing {
            runtime.state = Gh3220State::Ready;
        }
    }

    pub async fn capture_stop(&self) -> Result<(), Gh3220Error> {
        let (auto_stop, func_mask) = {
            let capture = self.lock(&self.capture);
            (capture.auto_stop, capture.func_mask)
        };

        self.finish_capture(auto_stop).await;

        if auto_stop && func_mask != 0 {
            let _ = self
                .request_code(Request::start_ctrl(false, 0, 0, func_mask))
                .await;
        }

        self.publish_status();
        Ok(())
    }

    async fn finish_capture(&self, _send_stop: bool) {
        self.leave_capture();
    }

    // ------------------------------------------------------------------
    // 解码任务
    // ------------------------------------------------------------------

    async fn decode_loop(
        self: Arc<Self>,
        mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
        session: Arc<Session>,
    ) {
        let mut frame_decoder = FrameDecoder::new();
        let mut data_decoder = DataDecoder::new();
        let mut batch: Vec<Gh3220Record> = Vec::new();
        let mut ticker = tokio::time::interval(Duration::from_millis(DATA_BATCH_INTERVAL_MS));
        let mut last_stats = Instant::now();
        // 帧流看门狗（对齐 GH3036 的 5s 阈值）：计划 §5.2 / W3
        let mut last_data_at = Instant::now();
        let mut stalled = false;

        loop {
            tokio::select! {
                maybe = rx.recv() => {
                    let Some(bytes) = maybe else {
                        break;
                    };
                    let frames = frame_decoder.push(&bytes);
                    self.sync_frame_stats(&frame_decoder);

                    for frame in frames {
                        if frame.cmd != command::NEW_STRUCT_RAWDATA {
                            debug!("[GH3220] rx cmd=0x{:02X} len={}", frame.cmd, frame.payload.len());
                        }
                        match frame.cmd {
                            command::NEW_STRUCT_RAWDATA => {
                                last_data_at = Instant::now();
                                data_decoder.chnl_override = self.lock(&self.capture).channels_override;
                                match data_decoder.feed(&frame.payload) {
                                    Ok(records) => {
                                        let ts = now_ms();
                                        for rec in records {
                                            batch.push(Gh3220Record::from_record(&rec, ts));
                                        }
                                        self.sync_data_stats(&data_decoder);
                                        if batch.len() >= DATA_BATCH_MAX_RECORDS {
                                            self.flush_batch(&mut batch);
                                        }
                                    }
                                    Err(e) => {
                                        debug!("[GH3220] 数据包解码失败: {}", e);
                                        self.sync_data_stats(&data_decoder);
                                    }
                                }
                            }
                            command::CHIP_EVENT_REPORT => {
                                if let Some((event_id, report_id)) = event::parse(&frame.payload) {
                                    let acked = session.send(&event::ack(report_id)).await.is_ok();
                                    let payload = Gh3220EventPayload {
                                        event_id,
                                        report_id,
                                        acked,
                                        ts_ms: now_ms(),
                                    };
                                    self.event_bus.publish_msgpack(topics::GH3220_EVENT, &payload);
                                }
                            }
                            _ => {
                                let cmd = frame.cmd;
                                if !session.dispatch(frame) {
                                    debug!("[GH3220] 丢弃未知响应 cmd=0x{cmd:02X}");
                                }
                            }
                        }
                    }
                }
                _ = self.pending_flush.notified() => {
                    // 产测窗口收尾：把不足一批的记录立刻交给 sink，
                    // 否则末尾几十帧会被丢在 batch 里（见 drain_pending_factory_frames）
                    if !batch.is_empty() {
                        self.flush_batch(&mut batch);
                    }
                }
                _ = ticker.tick() => {
                    if self.reset_stats.swap(false, Ordering::SeqCst) {
                        frame_decoder.stats = gh_uprotocol::frame::DecoderStats::default();
                        data_decoder.stats = gh_uprotocol::data::DataStats::default();
                        *self.lock(&self.stats) = Gh3220Stats::default();
                    }
                    if !batch.is_empty() {
                        self.flush_batch(&mut batch);
                    }

                    // 采集期间超过阈值没有 0x0B 数据 → 置 stalled；恢复时清掉。
                    // 只在状态翻转时发布，避免周期性刷事件。
                    let capturing = self.lock(&self.capture).active;
                    let now_stalled = capturing && last_data_at.elapsed() >= STREAM_STALL_TIMEOUT;
                    if now_stalled != stalled {
                        stalled = now_stalled;
                        let payload = serde_json::json!({ "stalled": stalled });
                        self.event_bus
                            .publish_typed(topics::GH3220_STREAM_STALLED, &payload);
                    }

                    if last_stats.elapsed() >= STATS_PUBLISH_INTERVAL {
                        last_stats = Instant::now();
                        if self.lock(&self.runtime).state != Gh3220State::Disconnected {
                            let stats = self.stats();
                            self.event_bus.publish_msgpack(topics::GH3220_STATS, &stats);
                        }
                    }
                }
            }
        }

        if !batch.is_empty() {
            self.flush_batch(&mut batch);
        }
        {
            let mut capture = self.lock(&self.capture);
            for writer in capture.writers.values_mut() {
                let _ = writer.flush();
                writer.close();
            }
            capture.writers.clear();
            capture.active = false;
        }
    }

    /// 请求解码任务立即冲刷未满批的记录，并等待一轮调度。
    ///
    /// 产测窗口结束时调用：窗口是定时长的，末尾不足一批的帧若不冲刷，
    /// 就永远进不了采集器 —— 噪声算法恰好卡在帧数上，这会直接导致误判。
    pub async fn flush_pending_records(&self) {
        self.pending_flush.notify_one();
        // 让解码任务有机会处理通知；两轮 yield 足够（通知 → flush_batch）
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
    }

    fn flush_batch(&self, batch: &mut Vec<Gh3220Record>) {
        if batch.is_empty() {
            return;
        }
        let records = std::mem::take(batch);
        let waveform_enabled = self.lock(&self.capture).active;
        // 产测原始帧接收器（S5）：保留逐帧数组供 GH3036 同一套算法计算。
        // 不受 capture.active 限制 —— 产测自带采集窗口。
        let factory_frames = self.lock(&self.factory_frames).clone();
        for rec in &records {
            if waveform_enabled {
                self.feed_waveform(rec);
            }
            self.write_csv(rec);
            if let Some(sink) = &factory_frames {
                if let Ok(mut collector) = sink.lock() {
                    if let Some(collector) = collector.as_mut() {
                        collector.feed(rec);
                    }
                }
            }
        }
        self.flush_csv();

        let seq = self.batch_seq.fetch_add(1, Ordering::SeqCst);
        let event = Gh3220DataEvent {
            seq,
            records,
            dropped: 0,
        };
        self.event_bus.publish_msgpack(topics::GH3220_DATA, &event);
    }

    fn reset_waveform_buffers(&self) {
        let Some(waveform) = &self.waveform else {
            return;
        };
        for id in waveform.list_buffers() {
            if id.starts_with("gh3220:") {
                waveform.remove_buffer(&id);
            }
        }
    }

    fn feed_waveform(&self, rec: &Gh3220Record) {
        let Some(waveform) = &self.waveform else {
            return;
        };
        let buffer_id = format!("gh3220:func{}", rec.function_id);
        let buffer = match waveform.get_buffer(&buffer_id) {
            Ok(buffer) => buffer,
            Err(_) => {
                let columns = (0..rec.raw.len()).map(|i| format!("raw{i}")).collect();
                let config = WaveformBufferConfig {
                    capacity: 5000,
                    column_names: columns,
                };
                if waveform.create_buffer(&buffer_id, config).is_err() {
                    return;
                }
                match waveform.get_buffer(&buffer_id) {
                    Ok(buffer) => buffer,
                    Err(_) => return,
                }
            }
        };

        let columns = buffer.get_column_names().len();
        let mut row: Vec<f64> = rec.raw.iter().map(|value| *value as f64).collect();
        row.resize(columns, 0.0);
        buffer.append_row(row);
    }

    fn write_csv(&self, rec: &Gh3220Record) {
        // 先做一次「是否需要新建 writer」的判断，避免在锁内做 IO 出错后无法上报
        let need_new = {
            let capture = self.lock(&self.capture);
            !capture.writers.contains_key(&rec.function_id)
        };

        let mut csv_error: Option<String> = None;

        {
            let mut capture = self.lock(&self.capture);
            if !capture.active {
                return;
            }
            capture.records += 1;
            if !capture.csv_enabled {
                return;
            }

            if need_new && !capture.writers.contains_key(&rec.function_id) {
                let config = self.csv_config();
                let dir = PathBuf::from(&config.output_dir);
                let mut writer = CsvWriter::new(&dir, rec.function_id, config.idle_close_secs);
                if let Some(info) = self.csv_info_row(rec.function_id, &config) {
                    writer.set_info_row(info);
                }
                // 先生成路径、首次写入成功后再登记到 files，
                // 避免界面显示一个「从未真正创建」的文件。
                let path = writer.path().to_string_lossy().to_string();
                match writer.write(rec) {
                    Ok(()) => {
                        if !capture.files.contains(&path) {
                            capture.files.push(path);
                        }
                        capture.writers.insert(rec.function_id, writer);
                    }
                    Err(e) => {
                        csv_error = Some(format!("{path}: {e}"));
                    }
                }
                if let Some(message) = csv_error.clone() {
                    drop(capture);
                    self.publish_csv_error(&message);
                    return;
                }
                return;
            }

            // 已有 writer：追加一行；若因空闲关句柄失败，重新打开并上报
            if let Some(writer) = capture.writers.get_mut(&rec.function_id) {
                if let Err(e) = writer.write(rec) {
                    csv_error = Some(format!("{}: {e}", writer.path().to_string_lossy()));
                }
            }
        }

        if let Some(message) = csv_error {
            self.publish_csv_error(&message);
        }
    }

    /// 构造 CSV 首行 JSON 信息行（与 GH3036 `csv_writer.rs:187-192` 同构）
    fn csv_info_row(&self, function_id: u8, config: &Gh3220CsvConfig) -> Option<String> {
        if !config.info_row {
            return None;
        }
        let runtime = self.lock(&self.runtime);
        let info = serde_json::json!({
            "app": "ComBridge",
            "version": env!("CARGO_PKG_VERSION"),
            "chip": "GH3220",
            "function": function_name(function_id),
            "functionId": function_id,
            "deviceName": runtime.name,
            "deviceAddress": runtime.address,
            "link": runtime.kind.map(|k| format!("{k:?}")),
            "tsMs": now_ms(),
        });
        serde_json::to_string(&info).ok()
    }

    /// CSV 失败必须以事件形式让用户看见，而不是只写日志
    fn publish_csv_error(&self, message: &str) {
        warn!("[GH3220] CSV 失败: {}", message);
        let event = Gh3220ErrorEvent {
            code: "GH3220_CSV_IO".to_string(),
            message: message.to_string(),
            ts_ms: now_ms(),
        };
        self.event_bus.publish_typed(topics::GH3220_ERROR, &event);
    }

    fn flush_csv(&self) {
        let mut capture = self.lock(&self.capture);
        let mut failed: Vec<String> = Vec::new();
        for writer in capture.writers.values_mut() {
            if let Err(e) = writer.flush() {
                failed.push(format!("{}: {e}", writer.path().to_string_lossy()));
            }
        }
        drop(capture);
        if !failed.is_empty() {
            self.publish_csv_error(&failed.join("; "));
        }
    }

    fn sync_frame_stats(&self, decoder: &FrameDecoder) {
        let mut stats = self.lock(&self.stats);
        stats.frames = decoder.stats.frames;
        stats.crc_errors = decoder.stats.crc_errors;
        stats.resyncs = decoder.stats.resyncs;
        stats.bad_len = decoder.stats.bad_len;
    }

    fn sync_data_stats(&self, decoder: &DataDecoder) {
        let mut stats = self.lock(&self.stats);
        stats.packets = decoder.stats.packets;
        stats.records = decoder.stats.records;
        stats.bad_packets = decoder.stats.bad_packets;
        stats.splice_fragments = decoder.stats.splice_fragments;
        stats.splice_aborts = decoder.stats.splice_aborts;
        stats.lost_frames = decoder.stats.lost_frames;
    }

    fn publish_status(&self) {
        let event = Gh3220StatusEvent {
            status: self.status(),
        };
        self.event_bus.publish_typed(topics::GH3220_STATUS, &event);
    }

    fn lock<'a, T>(&self, mutex: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
        mutex.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn normalize_idle_close(secs: u64) -> u64 {
    if secs == 0 {
        0
    } else {
        secs.min(MAX_CSV_IDLE_CLOSE_SECS)
    }
}

/// 归一化输出目录（计划 G1-S3）。
///
/// - 空白串 → **拒绝**（`Invalid`）。旧实现回落到 `<exe>/data`，用户把目录清空后
///   数据会悄悄写到默认位置，属于「静默改变落盘位置」，与 GH3036 的显式报错不一致。
/// - 相对路径 → 展开到 `<exe 目录>/<dir>`（保留容错，并记录日志）。
/// - 绝对路径 → 原样返回。
fn normalize_output_dir(dir: &str) -> Result<String, Gh3220Error> {
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return Err(Gh3220Error::Invalid(
            "CSV 输出目录不能为空，请在通道配置里选择目录".to_string(),
        ));
    }

    if Path::new(trimmed).is_absolute() {
        return Ok(trimmed.to_string());
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()));
    match exe_dir {
        Some(base) => {
            let resolved = base.join(trimmed).to_string_lossy().to_string();
            debug!("[GH3220] CSV 相对目录 {} → {}", trimmed, resolved);
            Ok(resolved)
        }
        None => Ok(trimmed.to_string()),
    }
}

fn parse_u16(input: &str) -> Result<u16, Gh3220Error> {
    let s = input.trim();
    let value = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        s.parse::<u32>()
    }
    .map_err(|e| Gh3220Error::Invalid(format!("数值解析失败 {s}: {e}")))?;
    Ok(value as u16)
}

fn parse_reg_list_file(path: &Path) -> Result<Vec<(u16, u16)>, Gh3220Error> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Gh3220Error::Io(format!("读取 {} 失败: {e}", path.display())))?;
    let mut regs = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        // UTF-8 BOM：Windows 编辑器/脚本常带 BOM，首行会被解析成单个非法 token
        let line = raw
            .trim_start_matches('\u{feff}')
            .split('#')
            .next()
            .unwrap_or("")
            .trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split([',', ' ', '\t']).filter(|s| !s.is_empty());
        let addr = parts
            .next()
            .ok_or_else(|| Gh3220Error::Invalid(format!("第 {} 行缺少地址", line_no + 1)))?;
        let value = parts
            .next()
            .ok_or_else(|| Gh3220Error::Invalid(format!("第 {} 行缺少数值", line_no + 1)))?;
        regs.push((parse_u16(addr)?, parse_u16(value)?));
    }
    Ok(regs)
}

/// 设备状态码的可读文案（命令层直接返回 u8，前端负责展示）
pub fn status_label(code: u8) -> &'static str {
    status_text(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_close_is_normalized() {
        assert_eq!(normalize_idle_close(0), 0);
        assert_eq!(normalize_idle_close(5), 5);
        assert_eq!(normalize_idle_close(99_999), MAX_CSV_IDLE_CLOSE_SECS);
    }

    /// 跨平台已经"干净"的路径：Windows 盘符路径只在 Windows 上原样保留，
    /// Linux/macOS 上 `D:/x` 就是相对路径，会被补成绝对路径（这是预期行为）。
    fn clean_output_dir() -> String {
        if cfg!(windows) {
            "D:/ComBridge/data".to_string()
        } else {
            "/tmp/combridge/data".to_string()
        }
    }

    /// 计划 G1-S3：空白目录必须被拒绝，不能静默回落到 `<exe>/data`
    #[test]
    fn empty_output_dir_is_rejected() {
        assert!(normalize_output_dir("").is_err());
        assert!(normalize_output_dir("   ").is_err());
        assert_eq!(
            normalize_output_dir(&clean_output_dir()).unwrap(),
            clean_output_dir()
        );
    }

    #[test]
    fn set_csv_config_keeps_old_value_on_invalid_dir() {
        let mgr = test_manager();
        let valid = Gh3220CsvConfig {
            enabled: true,
            output_dir: clean_output_dir().to_string(),
            idle_close_secs: 10,
            info_row: true,
        };
        mgr.set_csv_config(valid.clone()).unwrap();
        assert_eq!(mgr.csv_config().output_dir, clean_output_dir());

        let invalid = Gh3220CsvConfig {
            output_dir: "  ".to_string(),
            ..valid
        };
        assert!(mgr.set_csv_config(invalid).is_err());
        assert_eq!(
            mgr.csv_config().output_dir,
            clean_output_dir(),
            "非法目录不能覆盖旧配置"
        );
    }

    #[test]
    fn parses_reg_list_with_comments_and_hex() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("regs.csv");
        std::fs::write(&path, "# comment\n0x0010, 0x1234\n0x0012 7\n").unwrap();
        let regs = parse_reg_list_file(&path).unwrap();
        assert_eq!(regs, vec![(0x0010, 0x1234), (0x0012, 7)]);
    }

    #[test]
    fn waveform_buffer_is_created_and_appended() {
        use crate::commands::waveform::WaveformManager;
        use crate::device::ble::BleManager;

        let bus = Arc::new(crate::service::event_bus::EventBus::new(16));
        let ble = Arc::new(BleManager::new(bus.clone()));
        let waveform = Arc::new(WaveformManager::new());
        let mgr = Gh3220Manager::new(ble, bus, Some(waveform.clone()));

        let record = Gh3220Record {
            function_id: 1,
            frame_id: 7,
            raw: vec![11, 22],
            agc: vec![],
            gs: None,
            gyro: None,
            cap: None,
            temp: None,
            flags: [0; 5],
            algo: vec![],
            ts_ms: 1,
        };
        mgr.feed_waveform(&record);

        assert_eq!(waveform.list_buffers(), vec!["gh3220:func1".to_string()]);
        let data = waveform.read_data("gh3220:func1", 10).unwrap();
        assert_eq!(data.columns, vec!["raw0".to_string(), "raw1".to_string()]);
        assert_eq!(data.rows, vec![vec![11.0, 22.0]]);
    }

    #[test]
    fn parse_u16_accepts_decimal_and_hex() {
        assert_eq!(parse_u16("0x10").unwrap(), 16);
        assert_eq!(parse_u16("16").unwrap(), 16);
        assert!(parse_u16("zz").is_err());
    }

    /// 计划 G0-S2：采集运行时状态机（不依赖 BLE/TCP 会话）
    fn test_manager() -> Gh3220Manager {
        use crate::commands::waveform::WaveformManager;
        use crate::device::ble::BleManager;

        let bus = Arc::new(crate::service::event_bus::EventBus::new(16));
        let ble = Arc::new(BleManager::new(bus.clone()));
        let waveform = Arc::new(WaveformManager::new());
        Gh3220Manager::new(ble, bus, Some(waveform))
    }

    #[test]
    fn enter_capture_sets_runtime_active() {
        let mgr = test_manager();
        assert!(!mgr.capture_status().active);

        mgr.enter_capture(0x2, Some(4), Some(true), false);

        let status = mgr.capture_status();
        assert!(status.active);
        assert!(status.csv_enabled);
        assert_eq!(status.channels_override, Some(4));
        assert_eq!(mgr.status().state, Gh3220State::Capturing);
    }

    /// 配置页 `start()` 之后再点监控页启动时不能把正在写的文件清掉
    #[test]
    fn enter_capture_is_idempotent_and_keeps_writers() {
        let mgr = test_manager();
        mgr.enter_capture(0x2, None, Some(true), false);
        let started_at = mgr.capture_status().started_at_ms;

        // 模拟「已经写了几条记录」
        {
            let mut capture = mgr.lock(&mgr.capture);
            capture.records = 42;
        }

        mgr.enter_capture(0x6, Some(8), Some(true), false);

        let status = mgr.capture_status();
        assert!(status.active);
        assert_eq!(status.records, 42, "幂等进入不能重置记录数");
        assert_eq!(status.started_at_ms, started_at, "不能重置开始时间");
        assert_eq!(status.channels_override, Some(8), "配置应被更新");
    }

    #[test]
    fn leave_capture_resets_active_and_state() {
        let mgr = test_manager();
        mgr.enter_capture(0x2, None, Some(true), false);
        assert_eq!(mgr.status().state, Gh3220State::Capturing);

        mgr.leave_capture();

        assert!(!mgr.capture_status().active);
        assert_eq!(mgr.status().state, Gh3220State::Ready);
    }

    /// 未进入采集时 `leave_capture` 不应把状态从其它值改坏
    #[test]
    fn leave_capture_without_entering_is_noop() {
        let mgr = test_manager();
        assert_eq!(mgr.status().state, Gh3220State::Disconnected);

        mgr.leave_capture();

        assert_eq!(mgr.status().state, Gh3220State::Disconnected);
    }

    /// 产测窗口收尾必须把「不足一批」的记录也交给采集器。
    ///
    /// 解码任务按 100 条一批处理；窗口结束时通常还剩几十条没凑满。
    /// 这些帧若被丢弃，噪声算法就凑不够 `skip+min` 帧，直接误判「没有有效读数」。
    #[tokio::test]
    async fn flush_pending_records_drains_partial_batch_into_factory_sink() {
        let mgr = test_manager();
        let sink: crate::gh3220::manager::FactoryFrameSink = Arc::new(Mutex::new(Some(
            crate::gh3220::factory_frames::FrameCollector::new(None),
        )));
        mgr.set_factory_frame_sink(Some(sink.clone()));

        // 造 3 条不足一批的记录，直接走 flush_batch 的通路
        let mut batch = vec![
            record(1, 1, 10),
            record(1, 2, 11),
            record(1, 3, 12),
        ];
        mgr.flush_batch(&mut batch);
        assert!(batch.is_empty(), "flush 后批次应清空");

        let frames = {
            let mut guard = sink.lock().unwrap();
            guard.take().expect("sink 应仍在").finish()
        };
        assert_eq!(
            frames.frame_cnts,
            vec![1, 2, 3],
            "不足一批的记录也必须进入采集器"
        );
    }

    fn record(function_id: u8, frame_id: u8, value: u32) -> Gh3220Record {
        Gh3220Record {
            function_id,
            frame_id,
            raw: vec![value],
            agc: vec![],
            gs: None,
            gyro: None,
            cap: None,
            temp: None,
            flags: [0; 5],
            algo: vec![],
            ts_ms: u64::from(frame_id),
        }
    }
}
