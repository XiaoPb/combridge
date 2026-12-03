use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, RwLock,
};

use bluest::{Adapter, Device, DeviceId};
use futures::StreamExt;
use tokio::sync::Notify;
use tracing::{info, warn};

use super::super::ble_traits::BleDevice;
use super::gatt_client::{DisconnectCallback, GattClient};
use crate::error::{ComBridgeError, LockResultExt, Result};
use crate::service::event_bus::topics;
use crate::service::event_bus::{BleConnectionEvent, EventBus};

type ScannedDeviceMap = HashMap<DeviceId, (Arc<Device>, Option<i16>)>;
type SharedScannedDevices = Arc<RwLock<ScannedDeviceMap>>;

pub struct BleAdapter {
    adapter: Arc<Adapter>,
    scanned_devices: SharedScannedDevices,
    clients: Arc<RwLock<HashMap<String, Arc<GattClient>>>>,
    scan_cancelled: Arc<AtomicBool>,
    scan_notify: Arc<Notify>,
    event_bus: Option<Arc<EventBus>>,
}

#[derive(Clone)]
struct BleAdapterHandles {
    scanned_devices: SharedScannedDevices,
    clients: Arc<RwLock<HashMap<String, Arc<GattClient>>>>,
    event_bus: Option<Arc<EventBus>>,
}

impl BleAdapterHandles {
    fn cleanup_passive_disconnect(&self, address: &str) {
        {
            let mut clients = self.clients.write().unwrap_or_else(|e| e.into_inner());
            clients.remove(address);
        }
        {
            let mut devices = self
                .scanned_devices
                .write()
                .unwrap_or_else(|e| e.into_inner());
            devices.retain(|id, _| id.to_string() != address);
        }
        if let Some(event_bus) = &self.event_bus {
            let event = BleConnectionEvent::new(address, None);
            event_bus.publish_typed(topics::BLE_DISCONNECTED, &event);
        }
        info!("BLE设备被动断开并清理适配器状态: {}", address);
    }
}

impl BleAdapter {
    pub async fn new() -> Result<Self> {
        Self::with_event_bus(None).await
    }

    pub async fn with_event_bus(event_bus: Option<Arc<EventBus>>) -> Result<Self> {
        info!("初始化蓝牙适配器");

        let adapter = Adapter::default()
            .await
            .map_err(|e| ComBridgeError::ble(format!("无法获取蓝牙适配器: {e}")))?;

        info!("蓝牙适配器初始化成功");
        Ok(Self {
            adapter: Arc::new(adapter),
            scanned_devices: Arc::new(RwLock::new(HashMap::new())),
            clients: Arc::new(RwLock::new(HashMap::new())),
            scan_cancelled: Arc::new(AtomicBool::new(false)),
            scan_notify: Arc::new(Notify::new()),
            event_bus,
        })
    }

    fn clone_handles(&self) -> BleAdapterHandles {
        BleAdapterHandles {
            scanned_devices: self.scanned_devices.clone(),
            clients: self.clients.clone(),
            event_bus: self.event_bus.clone(),
        }
    }

    pub fn is_available(&self) -> bool {
        true
    }

    pub async fn power_on(&self) -> Result<()> {
        info!("等待蓝牙适配器可用");
        self.adapter
            .wait_available()
            .await
            .map_err(|e| ComBridgeError::ble(format!("适配器不可用: {}", e)))?;
        info!("蓝牙适配器已就绪");
        Ok(())
    }

    pub async fn start_scan(&self) -> Result<()> {
        info!("开始扫描BLE设备");

        self.scanned_devices
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.scan_cancelled.store(false, Ordering::SeqCst);

        let adapter = self.adapter.clone();
        let scanned_devices = self.scanned_devices.clone();
        let scan_cancelled = self.scan_cancelled.clone();

        info!("启动BLE扫描任务...");

        tokio::spawn(async move {
            match adapter.scan(&[]).await {
                Ok(mut scan) => {
                    info!("BLE扫描已开始，等待设备发现...");
                    while let Some(discovered) = scan.next().await {
                        if scan_cancelled.load(Ordering::SeqCst) {
                            info!("扫描被取消");
                            break;
                        }
                        let device = discovered.device;
                        let device_id = device.id();
                        let name = device.name().ok();
                        let rssi = discovered.rssi;

                        info!("发现BLE设备: {:?} RSSI: {:?}", name, rssi);

                        let mut devices_guard =
                            scanned_devices.write().unwrap_or_else(|e| e.into_inner());
                        devices_guard.insert(device_id, (Arc::new(device), rssi));
                    }
                    info!("BLE扫描任务结束");
                }
                Err(e) => {
                    info!("BLE扫描失败: {}", e);
                }
            }
        });

        tokio::time::sleep(std::time::Duration::from_millis(100)).await;

        info!("BLE扫描任务已启动");
        Ok(())
    }

    pub async fn wait_for_scan_finish(&self, duration_ms: u64) {
        let duration = std::time::Duration::from_millis(duration_ms);
        tokio::select! {
            _ = tokio::time::sleep(duration) => {}
            _ = self.scan_notify.notified() => {}
        }
    }

    pub async fn stop_scan(&self) -> Result<()> {
        info!("停止扫描BLE设备");
        self.scan_cancelled.store(true, Ordering::SeqCst);
        self.scan_notify.notify_waiters();
        info!("已发送扫描取消信号");
        Ok(())
    }

    pub async fn get_scanned_devices(&self) -> Result<Vec<BleDevice>> {
        let devices = self.scanned_devices.read().lock_err("BLE扫描设备")?;
        let result: Vec<BleDevice> = devices
            .iter()
            .map(|(id, (device, rssi))| BleDevice {
                address: id.to_string(),
                name: device.name().ok(),
                rssi: *rssi,
                is_connectable: true,
            })
            .collect();

        info!("返回 {} 个扫描到的设备", result.len());
        Ok(result)
    }

    fn get_device(&self, device_id: &str) -> Option<Arc<Device>> {
        let devices = self
            .scanned_devices
            .read()
            .unwrap_or_else(|e| e.into_inner());
        devices
            .iter()
            .find(|(id, _)| id.to_string() == device_id)
            .map(|(_, (device, _))| device.clone())
    }

    pub fn get_device_name(&self, address: &str) -> Option<String> {
        self.get_device(address).and_then(|d| d.name().ok())
    }

    pub fn get_or_create_client(&self, address: &str) -> Arc<GattClient> {
        let mut clients = self.clients.write().unwrap_or_else(|e| e.into_inner());
        clients
            .entry(address.to_string())
            .or_insert_with(|| Arc::new(GattClient::new(address)))
            .clone()
    }

    pub fn get_ready_client(&self, address: &str) -> Result<Arc<GattClient>> {
        let client = self.get_or_create_client(address);
        if !client.has_device()? {
            if let Some(device) = self.get_device(address) {
                client.set_device(device, self.adapter.clone())?;
            }
        }
        Ok(client)
    }

    pub fn get_client(&self, address: &str) -> Option<Arc<GattClient>> {
        let clients = self.clients.read().unwrap_or_else(|e| e.into_inner());
        clients.get(address).cloned()
    }

    pub fn remove_client(&self, address: &str) {
        let mut clients = self.clients.write().unwrap_or_else(|e| e.into_inner());
        clients.remove(address);
    }

    pub fn list_clients(&self) -> Vec<(String, Arc<GattClient>)> {
        let clients = self.clients.read().unwrap_or_else(|e| e.into_inner());
        clients
            .iter()
            .map(|(addr, client)| (addr.clone(), client.clone()))
            .collect()
    }

    pub fn clear_scanned_device(&self, address: &str) {
        let mut devices = self
            .scanned_devices
            .write()
            .unwrap_or_else(|e| e.into_inner());
        devices.retain(|id, _| id.to_string() != address);
        info!("已清理扫描缓存: {}", address);
    }

    pub async fn connect_device(&self, address: &str) -> Result<Arc<GattClient>> {
        if let Some(client) = self.get_client(address) {
            if client.is_connected()? {
                if !client.has_device()? {
                    if let Some(device) = self.get_device(address) {
                        client.set_device(device, self.adapter.clone())?;
                    }
                }
                info!("设备已连接，复用现有连接: {}", address);
                return Ok(client);
            }
        }

        let device = match self.get_device(address) {
            Some(device) => device,
            None => {
                // 扫描缓存里没有：可能是伪断连后设备仍处于"已连接"状态而停止广播，
                // 这种情况下广播扫描永远找不到它。改从系统已连接设备列表里找回，
                // 免去用户必须复位器件才能重新连接的麻烦。
                info!(
                    "扫描缓存中未找到 {}，尝试从系统已连接设备中找回",
                    address
                );
                let recovered = match self.adapter.connected_devices().await {
                    Ok(devices) => devices
                        .into_iter()
                        .find(|device| device.id().to_string() == address),
                    Err(e) => {
                        warn!("获取系统已连接设备列表失败: {}", e);
                        None
                    }
                };
                let Some(device) = recovered else {
                    return Err(ComBridgeError::ble(format!("设备未找到: {}", address)));
                };
                let device = Arc::new(device);
                info!("已从系统已连接设备中找回: {}", address);
                // 放入扫描缓存，保证后续服务/特征发现流程能正常取到设备
                self.scanned_devices
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(device.id(), (device.clone(), None));
                device
            }
        };

        let client = self.get_or_create_client(address);
        client.set_device(device, self.adapter.clone())?;
        client.connect().await?;

        let adapter_for_callback = self.clone_handles();
        let client_clone = client.clone();
        let callback: DisconnectCallback = Arc::new(move |addr: &str| {
            // 关键顺序：先释放底层 GATT 连接，再清理本地状态。
            // 只丢本地句柄时，Windows 的 WinRT GattSession 可能仍持有连接，
            // 设备会一直认为"已连接"而停止广播，用户只能复位器件才能重新发现。
            client_clone.spawn_release_connection();
            client_clone.reset_state();
            adapter_for_callback.cleanup_passive_disconnect(addr);
        });
        client.set_disconnect_callback(callback);

        Ok(client)
    }
}
