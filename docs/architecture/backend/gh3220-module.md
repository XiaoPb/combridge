# GH3220 协议模块

## 概述

GH3220 模块提供 UProtocol 的主机侧实现：BLE 连接、命令下发、数据流解码、事件 ACK、CSV 落盘与统计。
编解码与业务逻辑分离：

- `libs/gh-uprotocol/`：纯字节编解码，无 I/O，可独立测试与复用。
- `src-tauri/src/gh3220/`：传输、会话、管理器、CSV。

协议规范见 [`docs/protocols/gh3220/uprotocol-reference.md`](../../protocols/gh3220/uprotocol-reference.md)，
移植来源见 `libs/gh-uprotocol/UPSTREAM.md`。

## 模块结构

```
src-tauri/src/gh3220/
├── mod.rs               模块导出、Gh3220ManagerRef
├── types.rs             DTO、配置、错误、十六进制解析
├── link.rs              BLE / TCP 调试链路，BLE 分片写
├── session.rs           命令串行化与响应关联
├── manager.rs           生命周期、解码任务、ACK、采集、统计、产测 sink 接线
├── csv_writer.rs        按功能分文件、文件序号、变宽换新文件
├── factory_collector.rs 窗口统计采集（保留供非产测统计）
├── factory_frames.rs    产测原始帧采集 → CollectedFrames（喂 GH3036 算法）
└── factory.rs           产测驱动（6 测项固定流程，对齐 GH3036）

src-tauri/src/factory/    芯片无关的产测通用层（两芯片共用）
├── measurement.rs       ChannelMeasurement / FactoryComputeMode
├── threshold.rs         阈值算子与通道判定
├── plan.rs              FactoryStep 与步骤编排（含环境切换）
├── result_csv.rs        结果 CSV 表头与行（108 列，与产线脚本契约）
├── ini.rs               厂商功能配置工具 ini 解析与寄存器流解码
└── ini_dir.rs           按测项名在 config 目录里找配置文件
```

## 数据流

```
BLE 通知 → BleManager 发布 ble:data
  → Gh3220Manager（过滤 address + notify UUID）
  → FrameDecoder
      ├─ 0x0B：DataDecoder → 批量 → gh3220:data → 前端 / CSV / 产测采集器
      ├─ 0x16：事件解析 → 自动 ACK → gh3220:event
      └─ 其他：匹配 pending 请求

前端 invoke → commands/gh3220.rs → Manager → Session → Link
```

## BLE 约束

真机 GATT：

| 项 | UUID |
|---|---|
| Service | `0000190e-0000-1000-8000-00805f9b34fb` |
| 写特征 | `00000004-0000-1000-8000-00805f9b34fb` |
| 通知特征 | `00000003-0000-1000-8000-00805f9b34fb` |

实现时必须遵守：

1. 连接后先 `discover_services` / `discover_characteristics`，再订阅；`connect` 不会填充特征缓存。
2. 写特征按 `mtu - 3` 分片，整帧持有写锁；默认回退 20 字节。
3. 订阅前检查 `get_subscriptions`，避免重复订阅导致同一数据多次投递。
4. **订阅返回不代表 CCCD 已生效**：必须等首条通知（最长 1.5s）再下发命令，否则设备的第一条响应会在订阅生效前到达而丢失。
5. 仅支持 Native 模式；AT 模式的 notify/写语义不同。
6. 命令默认超时 2s：真机持续上报时，BLE 通知会挤占命令响应，800ms 在 Rust/BlueZ 链路上会偶发超时。

## 会话与解码

- 协议响应无序列号，命令必须串行：`Session` 用异步锁 + 单 pending + 800ms 默认超时。
- 解码任务独占 `FrameDecoder` / `DataDecoder`；EventBus 回调只负责把字节推进 mpsc。
- `0x16` 事件必须 ACK，失败只告警，不阻塞数据。
- 每功能首帧可能出现畸形 `0x2C` 包，重同步丢弃属预期，不报错。
- 通道数按掩码 popcount；可在采集配置中覆盖。

## 波形

采集期间每个 `function_id` 会自动创建波形缓冲 `gh3220:func<N>`（列为 `raw0..rawN`），
每批记录追加一行。采集页的“波形 funcN”按钮会跳转到波形页并选中对应缓冲。
采集开始时清理旧的 `gh3220:*` 缓冲，避免上一轮数据混入。

## MCP

`combridge_gh3220` 覆盖状态/版本/连接/采样控制/寄存器/采集/原始帧；
写操作走标准档确认门，错误映射为 `GH3220_*` 工具错误码。设备为单会话，
GUI 已连接时 MCP 的 `connect` 会失败，需先断开 GUI。

## 事件主题

| 主题 | 载荷 |
|---|---|
| `gh3220:status` | `{ status }` |
| `gh3220:data` | `{ seq, records, dropped }`，60ms / 100 条批量 |
| `gh3220:event` | `{ eventId, reportId, acked, tsMs }` |
| `gh3220:stats` | 解码统计，约 1s 一次 |
| `gh3220:error` | CSV 写失败等必须让用户看见的错误 |
| `gh3220:stream:stalled` | 5s 无数据的看门狗状态 |

> 前端订阅由 `ChipProfile.eventSubscription` + `useChipEventSubscription`
> 在设备页挂载期建立、卸载期释放（计划 G0-S1）。

## CSV

**目录（与 GH3036 共用一份配置，见 `Preferences.csv`）**

```
<output_dir>/<功能名>/gh3220_<功能名>_<YYYYMMDD-HHmmss>_<文件序号>.csv
```

- 子目录 = 功能名（`HR` / `SPO2` / `SOFT_ADT_GREEN` …，来自 `types::function_name`）
- 第 4 段是**文件序号**：writer 生命周期内递增，**同秒二次采集与数据变宽都换新序号**
  （与 GH3036 语义一致；不再使用 `_partN`）
- 已存在的同名文件不会被追加/覆盖：`ensure_open` 用 `create_new` + 顺延序号
- 目录为空字符串 → 拒绝并上报错误（不再静默回落到默认目录）

**内容**

- 第 1 行：JSON 信息行（应用/版本/功能/设备名/地址）
- 第 2 行：列名；可选字段（cap/temp/flags/slot）固定列，缺失填 0 或空
- 空闲超过 `idle_close_secs` 关闭句柄，下次写入重新建文件（不追加旧文件）

**开关与时机**

- 写盘闸门：`capture.active && capture.csv_enabled`
- 监控页 `capture_start` 与**配置页 `start()`** 都会进入采集运行时
  （决策 D4：设备出数据就记账，与 GH3036 一致）
- 两个芯片的 CSV 目录**只配置一次**；「是否写 CSV」按芯片独立

**产测结果**

```
<output_dir>/factory/factory_gh3220_<project>_<YYYY-MM-DD>.csv
```

## 产测（`gh3220/factory*.rs`）

**GH3220 的产测内容与格式与 GH3036 完全一致**（同一套步骤、同一套结果结构、
同一套结果 CSV 列）。两芯片共用 `crate::factory` 通用层。

### 步骤序列（两芯片一致）

```
Idle → Prepare → ChipInit → Uuid → BaseNoise → PpgNoise → Lpctr
     → EnvironmentSwitch（等待人工换环境）→ Lplctr → Cleanup → Completed
```

- `chip_init`：读设备信息/版本/已开启功能，`chip_init_status=1` 表示成功
- `uuid`：GH3036 读 eFuse；**GH3220 暂不支持，值为空且不参与 PASS/FAIL**
- 4 个测量测项：`base_noise` / `ppg_noise` / `lpctr` / `lplctr`
- `EnvironmentSwitch`：噪声测试（暗环境）与 CTR 测试（反射面）之间的人工等待点；
  若 `lplctr` 关闭或前面没有噪声测试则自动跳过

### 测量测项的执行

```
1. 按测项名在 config_dir 里找 ini
   base_noise → Base_Noise_*.ini    ppg_noise → PPG_Noise_*.ini
   lpctr      → LPCTR_*.ini         lplctr    → LPLCTR_*.ini
2. 解析 ini → [*register-table] 的 (addr, value)
3. 经 0xA1 LOAD_REG_LIST 分批下发
4. WORK_MODE → START
5. 采集窗口（compute.timeout_ms，默认 10s）
6. STOP
7. 用 GH3036 同一套算法计算（calculate_app_measurements, chip="gh3220"）
```

**配置目录匹配规则**（`factory/ini_dir.rs`）：精确名 → 归一化整词 → 别名；
`lpctr` **不会**误命中 `LPLCTR_*.ini`。命中多个时报歧义而不是随便挑一个。

### 结果 CSV（与 GH3036 逐列一致）

```
<output_dir>/factory/factory_gh3220_<project>_<YYYY-MM-DD>.csv
```

列（108 列）：

```
timestamp, datetime, overall_result, error_code, device_info,
chip_init_status, compute_mode, uuid,
base_noise_0..3,
对 i in 0..32: ppg_noise_i, lpctr_i, lplctr_i
```

> `ppg_noise / lpctr / lplctr` 是**交错**排列，改动会破坏产线下游脚本。

### 计算模式

| 模式 | GH3036 | GH3220 |
|---|---|---|
| `app`（宿主侧算） | 支持 | 支持 |
| `mcu`（芯片侧算，`FS/FG`） | 支持 | **占位**，明确报 `Unsupported`，不伪造数据 |

### 占位项（按决策显式标注，结果 `notes` 里列出）

| 项 | 现状 |
|---|---|
| 测试模式命令（`FS/FG` 等价物） | 用「重新下发该测项的 ini」替代 |
| `mcu` 计算模式 | 返回 `Unsupported`，`compute_mode` 记为 `app` |
| CHIP UID | 列与测项保留，值空，不参与判定 |

### 与 GH3036 的差异

- GH3220 **无硬件噪声模式**（GH3036 的 TEST1/TEST2）：噪声数据来自 0x0B 数据帧的
  `raw[]`，由宿主按同一套算法计算
- GH3220 的 CTR 需要 IPD；若芯片未上报 IPD，`calculate_ipd_na` 自动回退到
  raw + `gain_k` 换算
- 芯片配置来源是厂商「功能配置工具」导出的 ini（只下发 `[*register-table]`；
  `[driver-config]` / `[virtual-register]` 是紧凑编码，实测与 table 不同源，
  **仅解码做参考、不参与下发**）

### AGC 调光信息（`punFrameAgcInfo`）

`record.agc[i]` 的位域（见 `libs/gh-uprotocol/src/agc.rs`）：

```
[3:0] Gain → 查 13 档 TIA 增益电阻表（10..2000 kΩ）
[5:4] Bg cancel · [7:6] Res
[15:8] Drv0 · [23:16] Drv1 · [31:24] Res
实际电流 = DRV / 255 × 200 mA
```

产测里 `agc[i]` 的 Drv0/Drv1 被喂给 `CollectedFrames.led_drv0/1`，
由 `calculate_ctr_na_per_ma` 折算成 CTR。

### 配置与命令

- 卡控/阈值：`config/factory/factory_config_GH3220.yaml`（仓库根，与 GH3036 同结构）。
  该目录作为 tauri 资源随包发布，安装后位于 `<exe>/_up_/config/factory/`；
  运行时按 `<exe>/config/factory` → `<exe>/_up_/config/factory` 的顺序查找，两者都支持。
- 芯片配置：厂商 ini（**不入库**），放在产测页选择的「测试配置目录」
- 命令：`gh3220_factory_test_{validate_config,start,stop,continue,status,get_result}`、`gh3220_parse_ini`
- MCP：`combridge_gh3220_factory_test`（validate/status/result 只读；
  start/continue/stop 走确认门）

## 配置

`Preferences`（两芯片共用 CSV 目录）：

```yaml
csv:                          # 计划 G1-S5 / 决策 D6
  outputDir: "...\data"
  idleCloseSecs: 10
  enabledGh3036: true
  enabledGh3220: true
gh3220:
  csv:                        # 旧字段，仅作迁移来源 + 一版兼容
    enabled: true
    outputDir: ...
  capture:
    channelsOverride: null
    autoStop: false
  debugTcp:
    enabled: false
    address: 127.0.0.1:9000
```

启动时会把两套旧目录**一次性合并**成 `csv.outputDir`（幂等；两侧不同时取 GH3036 并写回）。

调试 TCP 只允许回环地址，且仅在开发构建的调试页签可见。

## 已知设备行为

- `WORK_MODE` 是 `START` 的前置条件。
- 真机 STOP 后通常需要复位才能再次 START。
- `wakeup` 会清空 WORK_MODE。
- `GET_OPENED_FUNC` 不能用于判断当前采样状态。
- 设备 `MAX_CONN=1`，重连前需断开旧连接。

## 测试

- `cargo test --manifest-path libs/gh-uprotocol/Cargo.toml`：协议编解码 17 项。
- `src-tauri` 单测：分片边界、TCP 回环校验、CSV 变宽、寄存器表解析。
- 调试联调：`uprotocol-sim --listen 127.0.0.1:9000` + 开发构建的调试页签。
