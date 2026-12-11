# GH3220 产测对齐（参考 Python 脚本）+ 功能位补全 · 完整实施计划

| 项 | 内容 |
|---|---|
| 文档状态 | **待审阅（Draft for review）· 已按 2026-12-11 评审意见修订 v2** |
| 日期 | 2026-12-11 |
| 范围 | ① GH3220 `mcu` 模式**单个测项**的通信时序对齐参考脚本；② 功能位补全到固件实际的 20 位 |
| 不改变 | GH3036 行为与结果 CSV 既有 108 列；**不新增任何页面**；测项之间的编排逻辑（环境切换弹窗 / fail_action / Cleanup）保持应用原样 |
| 依据 | `.superpowers/mpt_ble_tools/*`、`gh3x2x_function.h`、现有代码 |

---

## 0. 评审结论吸收（v1 → v2 的关键变更）

评审意见与本文档的对应处理：

| # | 评审意见 | 对计划的影响 |
|:--:|---|---|
| 1 | **阈值按应用文档的来**；Python 脚本那组值是**非正常环境下测的，仅作通路测试** | ❌ 删除 v1 的 `mcu_enforce_threshold` 开关与"默认不判阈值"；✅ YAML 阈值直接生效，`compute.app_value` 可单独覆盖 mcu 判定值 |
| 2 | **不新增页面**，保持当前页面不变，只在 mcu 模式内部把流程改对 | ❌ 删除 v1 的阶段 D（配置页重构 8 个切片）与 B11（调试页 MPT 面板） |
| 3 | 只照搬**单个测项**流程；测项之间保持应用原样；**LPLCTR 前需要弹窗** | ✅ 新增「保留 vs 照搬」边界表（§3.2）；ENVIRONMENT_SWITCH 弹窗位置与语义不变 |
| 4 | mcu 模式**默认不需要下发 ini 寄存器数组** | ✅ 现状已如此，但补"物理隔离"的实现与测试（mcu 分支永不触碰 `config_dir`） |

> 补充说明（第 3 条）：现状 `plan_steps`（`factory/plan.rs:121-148`）把 `EnvironmentSwitch` 放在
> `Lpctr` 之后、`Lplctr` 之前 —— 这正是"LPLCTR 之前弹窗"。本计划**保持不动**，
> 只确保 mcu 模式下该等待点照常生效、照常可取消、照常超时判失败。

---

## 1. 背景与依据

### 1.1 参考脚本的定位（重要）

`.superpowers/mpt_ble_tools/` 是**通路验证脚本**：

- 判定口径只有两项：通道数等于 `{0:1, 1:16, 2:4, 3:24, 4:24, 5:24}`、`crc_bad == 0`；
- **不做数值阈值判定**；
- 它记录的数值（BASE_NOISE 16296、LPLCTR n=0 等）是在**非正常测试环境**下取得的，
  **不能作为卡控依据**，只能说明"这条通路能不能通"。

因此本计划**只借鉴它的单个测项通信时序**，不借鉴它的判定口径与数值。

| 文件 | 借用的部分 |
|---|---|
| `mpt_regress.py` | `run_item()` 的三段时序、超时常量、`(0xFF,0)` 空闲判定 |
| `mpt_frames.py` | `0x82` 占位字节、小端结果解析 |
| `mpt_event_scenarios.py` | `early-stop`（`0x82` 后空窗口）与 `busy-reject` 的预期行为 |

### 1.2 参考脚本单测项时序（`run_item` 摘录）

```mermaid
sequenceDiagram
    autonumber
    participant H as Host
    participant D as GH3220 固件
    H->>D: 0x80 01 <item>  (SET_ITEM, 10s)
    D-->>H: [status]  0=已启动
    Note over H: t_start = now（ACK 后开始计时）
    loop 每 100ms，上限 max(12s, sampling+5s)
        H->>D: 0x83 01 00  (GET_STATUS, 1s)
        D-->>H: [item][running]
        Note over H: 仅 (0xFF,0) 结束；其它情况继续等
    end
    loop 每 100ms，上限 8s
        H->>D: 0x81 01 00  (GET_RESULT, 1s)
        D-->>H: [item][n][n×u16 LE]
        Note over H: item 匹配且 n==契约 才算拿到
    end
```

关键常量：`REQUEST_TIMEOUT=1.0s`、`POLL_INTERVAL=0.1s`、`COMPLETE_MARGIN=5000ms`、
`IDLE_WAIT_MAX=12s`、`RESULT_POLL_MAX=8000ms`、`SET_ITEM_TIMEOUT=10s`、`WORK_MODE_TIMEOUT=2s`、
进入后 `300ms`、退出后 `200ms`。

### 1.3 MPT 协议事实（固件 + 真机确认）

| 命令 | 请求 payload | 响应 | 备注 |
|---|---|---|---|
| `0x10` WORK_MODE | `[0x07]` 进 / `[0x03]` 退 | `[status]` | **必须 1 字节**（固件只读 `payload[0]`） |
| `0x80` SET_ITEM | `[item 0..5]` | `[status]`：`0`=成功，`1`=忙/拒绝 | ACK 在 app_thread 真正启动后发出 |
| `0x81` GET_RESULT | `[0x00]` **占位必需** | `[item][n][n×u16 LE]` | `item=0xFF` 表示尚无结果 |
| `0x82` STOP_ITEM | `[0x00]` **占位必需** | `[status]` | 提前停止并发布本项空窗口 |
| `0x83` GET_STATUS | `[0x00]` **占位必需** | `[item][running]` | **只有 `(0xFF,0)` 代表本项结束** |

`len == 0` 的帧被 `gh3220_frame.c` 直接丢弃并 reset（真机实测，文档与实现不符）。

### 1.4 固件功能位定义（`gh3x2x_function.h` 摘录）

`GH3X2X_FUNC_OFFSET_MAX = 20` → bit `0..19`：ADT/HR/HRV/HSM/FPBP/PWA/SPO2/ECG/PWTT/
SOFT_ADT_GREEN/BT/RESP/AF/**TEST1**/**TEST2**/SOFT_ADT_IR/**RS0**/**RS1**/**RS2**/LEAD_DET。

`RS0/RS1/RS2` 在头文件里只有 `/**<16 */` 这类空注释，**无语义说明** → UI 标注「固件保留位」，不猜名称。

---

## 2. 现状评估（As-Is）

### 2.1 mcu 模式单测项现状

```mermaid
flowchart TD
    A["run_measurement_mcu(item)"] --> B["0x80 SET_ITEM<br/>超时 6s"]
    B --> C["0x83 轮询<br/>窗口 = sampling + 1.2s"]
    C --> D["0x81 读结果<br/>最多 2s，n 必须严格等于契约"]
    D -->|"n 不符"| E["Gh3220Error::Protocol<br/>『结果数量应为 N，实际 M』"]
    E --> F["步骤失败 → error_code"]
```

问题点（逐条对照脚本）：

| # | 项 | 脚本 | 应用现状（行号） | 后果 |
|:--:|---|---|---|---|
| 1 | `0x82` payload | `[0x00]` | **空 `Vec::new()`**（`mpt.rs:146`） | 固件丢弃，中止/清理从未生效 |
| 2 | `0x82` 恢复识别 | — | 要求 `payload.is_empty()`（`session.rs:61-66`） | 与 #1 耦合，须同改 |
| 3 | `0x83` 窗口 | `max(12s, sampling+5s)` | `sampling + 1.2s`（`mpt.rs:22`） | 固件慢一点就超时 |
| 4 | 结果轮询 | 8s | 2s（`mpt.rs:24`） | 结果晚到即失败 |
| 5 | `0x80` 超时 | 10s | 6s（`mpt.rs:23`） | BLE 慢时误失败 |
| 6 | 单次查询超时 | 1s | 2s（`mpt.rs:25`） | 轮询次数被挤压 |
| 7 | 进入后 settle | 300ms | 无 | 首条 `0x80` 易超时 |
| 8 | 退出后 settle | 200ms | 无 | 紧接着的操作可能撞状态切换 |
| 9 | `0x83` 遇其它 item | 继续等 | **立即判协议错**（`mpt.rs:269-273`） | 复用通道时误判 |
| 10 | 失败后清理 | 立即 `0x82` | 仅 `cancel` 时（`mpt.rs:338`） | 固件卡在采样 |
| 11 | `n` 不符 | 判该测项未拿到 | 协议错，且**信息不区分**"固件没给"与"包坏了" | 排障困难 |
| 12 | `0x81` 回 `0xFF,n>0` | 接受 | 判「含多余字节」（`mpt.rs:179-181`） | 与脚本不兼容 |

### 2.2 现状中**做对**、本计划必须保留的部分

| 项 | 现状 | 结论 |
|---|---|---|
| mcu 不读 ini | `run_measurement` 在 mcu 分支**提前 return**（`factory.rs:931-935`），不触碰 `config_dir` | ✅ 保持，并补测试锁定 |
| LPLCTR 前弹窗 | `plan_steps` 固定 `Lpctr → EnvironmentSwitch → Lplctr`（`factory/plan.rs:121-148`） | ✅ 位置与语义不变 |
| 等待点可取消/超时 | `run_environment_switch` 600s 超时、可 stop（`factory.rs:878-901`） | ✅ 保持，仅补独立错误码 |
| 测项间 fail_action | `stop` / `continue` 语义（`factory.rs:498-521`） | ✅ 保持 |
| Cleanup | mcu 走 `0x10 01 03`，app 走 STOP+软复位 | ✅ 保持 |
| 通道数以固件为准 | 不一致只记 note（`factory.rs:1068-1077`） | ✅ 保持 |
| 结果结构/CSV 布局 | 与 GH3036 逐列一致 | ✅ 保持（仅末尾追加 MPT 诊断列） |

### 2.3 功能位缺口（本次重点）

三处实现逐位对照（`GH3X2X_FUNC_OFFSET_MAX = 20`）：

| id | 宏 | mask | `GH3220_FUNCTION_LIST`<br/>`gh3220Functions.ts:47-63` | `function_name()`<br/>`types.rs:19-38` | `GH3220_FUNCTION_NAMES`<br/>`gh3220.functionNames.ts:14-30` | `function_bit()`<br/>`factory.rs:1206-1225` |
|:--:|---|---|:--:|:--:|:--:|:--:|
| 0–12 | ADT … AF | `0x00001`…`0x01000` | ✅ | ✅ | ✅ | ✅ |
| **13** | **`TEST1`** | **`0x02000`** | ❌ | ❌ | ❌ | ❌ |
| **14** | **`TEST2`** | **`0x04000`** | ❌ | ❌ | ❌ | ❌ |
| 15 | `SOFT_ADT_IR` | `0x08000` | ✅ | ✅ | ✅ | ✅ |
| **16** | **`RS0`** | **`0x10000`** | ❌ | ❌ | ❌ | ❌ |
| **17** | **`RS1`** | **`0x20000`** | ❌ | ❌ | ❌ | ❌ |
| **18** | **`RS2`** | **`0x40000`** | ❌ | ❌ | ❌ | ❌ |
| 19 | `LEAD_DET` | `0x80000` | ✅ | ✅ | ✅ | ✅ |

**已存在的 bug（不只是缺失）**

1. `GH3220_FUNCTION_BIT_ALIASES` 有 `test1: 13` / `test2: 14`（`gh3220Functions.ts:81-82`），
   但 `GH3220_FUNCTION_LIST` 无对应条目 → `formatFunctionMaskNames(0x6000)` 输出 `0x6000` 兜底，
   **语义名丢失**：文本能解析，UI 显示不出来。
2. `function_bit()` 的 `other => 1u32 << (other % 32)`（`factory.rs:1223`）对 13/14/16/17/18
   碰巧算对，但无显式条目、无测试守护，且 id ≥ 32 会回绕。
3. `GH3220_FUNCTION_NAMES` 缺 5 项 → 这些功能出数据时 CSV 落到 `FUNC13/` 目录，风格不一致。

> `TEST1`/`TEST2` 是产测采样时 `health_start_event_send(TEST1/TEST2)` 对应的功能位。
> 配置页看不到它们，用户无法在「功能组合启动」里单独拉起这两个硬件测试模式观察波形。

---

## 3. 目标设计（To-Be）

### 3.1 mcu 模式单测项目标流程（只对齐这一段）

```mermaid
flowchart TD
    S["run_measurement_mcu(test_name)"] --> S0{"cancel?"}
    S0 -->|是| SC["CANCELLED（不补停）"]
    S0 -->|否| B1["0x80 01 item<br/>超时 10s"]

    B1 -->|status != 0| F1["SET_ITEM_REJECTED"]
    B1 -->|超时| F2["SET_ITEM_TIMEOUT<br/>状态未知→补 0x82"]
    B1 -->|status == 0| T1["t_start = now"]

    T1 --> ID
    subgraph ID ["wait_idle：每 100ms，上限 max(12s, sampling+5s)"]
      direction TB
      I1["0x83 01 00<br/>1s 超时"] --> I2{"(0xFF, 0)?"}
      I2 -->|是| I4["空闲确认"]
      I2 -->|"其它 item"| I5["warn 后继续"]
      I2 -->|"本项仍 running"| I1
      I5 --> I1
    end

    I2 -->|deadline| F3["IDLE_TIMEOUT → 补 0x82"]
    I4 --> RQ
    subgraph RQ ["wait_result：每 100ms，上限 8s"]
      direction TB
      R1["0x81 01 00<br/>1s 超时"] --> R2{"item?"}
      R2 -->|"0xFF"| R1
      R2 -->|"其它 item"| F5["RESULT_ITEM_MISMATCH"]
      R2 -->|"本项"| R3{"n 符合契约?"}
      R3 -->|否| F6["RESULT_COUNT_MISMATCH<br/>记录实际 n"]
      R3 -->|是| R4["values"]
    end
    R2 -->|deadline| F4["RESULT_UNPUBLISHED → 补 0x82"]

    R4 --> M["固件 u16 → ChannelMeasurement::from_device<br/>通道数以固件为准"]
    M --> NOTE["与 YAML channels 不符 → 记 note（保持现状）"]
    NOTE --> RET["返回步骤结果 → 交给 app 同一套编排"]

    F1 --> RET
    F2 --> RET
    F3 --> RET
    F4 --> RET
    F5 --> RET
    F6 --> RET
    SC --> RET
```

**返回之后**的编排（`run()` 主循环）**完全不变**：`fail_action`、环境切换弹窗、Cleanup、
结果汇总、CSV 落盘都沿用 `factory.rs:437-546` 的现有逻辑。

### 3.2 保留 vs 照搬（边界表）

| 环节 | 参考脚本 | 本计划 | 理由 |
|---|---|---|---|
| `0x80` 超时/ACK 判定 | 10s，`status==0` | **照搬** | 单个测项的通信契约 |
| `0x83` 空判定 | `(0xFF,0)` | **照搬** | 唯一可靠的结束信号 |
| `0x83` 窗口 | `max(12s, sampling+5s)` | **照搬** | 紧 1.2s 必然误超时 |
| `0x83` 遇其它 item | 继续等 | **照搬** | 设备可能残留上一项状态 |
| `0x81` 轮询 | 100ms × 8s | **照搬** | 结果可能晚于 idle |
| `n` 不符处理 | 判该测项未拿到 | **照搬判定语义**，但错误码细化为 `RESULT_COUNT_MISMATCH` | 排障需要区分 |
| 失败后 `0x82` | 立即停 | **照搬**（仅在本项已启动时） | 不清掉会污染下一项 |
| 通道数 | 以固件为准 | **保持现状**（已一致） | — |
| 数值判定 | 不判 | **保持应用**：按应用文档的 YAML 阈值判定 | 评审意见 1 |
| 测项之间顺序 | 0→5 顺序跑 | **保持应用** `plan_steps`（含 EnvironmentSwitch 弹窗） | 评审意见 3 |
| LPLCTR 前弹窗 | 无 | **保持应用**（`Lpctr → EnvironmentSwitch → Lplctr`） | 评审意见 3 |
| 一项失败后 | `break` 整轮结束 | **保持应用** `fail_action`（`stop`/`continue`） | 生产需要完整记录 |
| 进/退产测 | 每轮 enter/exit | **保持应用**（mcu 才 enter，Cleanup 才 exit） | 与 app 模式对称 |
| 结果落盘 | JSON | **保持应用** CSV（末尾追加诊断列） | 不新增产物 |
| UI | 无 | **不新增页面** | 评审意见 2 |

### 3.3 mcu 模式与 ini 的物理隔离（评审意见 4）

```mermaid
flowchart LR
    A["run_measurement(test, config, config_dir)"] --> B{"compute_mode"}
    B -->|"app"| C["resolve ini → 0xA1 下发 → 0x0C"]
    B -->|"mcu"| D["直接 return run_measurement_mcu()"]
    D --> E["永不读取 config_dir / ini"]
    E --> F["0x80 由固件按内置表索引 2..5 选寄存器"]
```

现状已满足（`factory.rs:931-935`），本计划只做两件事：

1. **把它变成显式契约**：在 `run_measurement` 与 `run()` 的注释中写明"mcu 模式不得触碰 `config_dir`"；
2. **加测试锁定**：传入一个**不存在**的 `config_dir` 跑 mcu 路径，断言不产生任何文件读取错误、
   且结果正常（mcu 模式下 `validate()` 也不再要求 ini）。

同时保留一个**可选逃生口**：`mcu_disable_ini` 恒为真，不提供开关
（避免出现"mcu 却又下发 ini"的混合状态，那种状态固件行为未定义）。

---

## 4. 实施切片

### 阶段 A：功能位补全（前置，零协议风险）

| ID | 文件:行 | 改动 | 验收 |
|---|---|---|---|
| **A1** | `src/constants/gh3220Functions.ts:47-63` | 新增 `test1(13,0x02000)`、`test2(14,0x04000)`、`rs0(16,0x10000)`、`rs1(17,0x20000)`、`rs2(18,0x40000)`，`sdkMacro` 逐字抄头文件 | 表长 20，`mask === 1<<id` |
| **A2** | `src-tauri/src/gh3220/types.rs:19-38` | `function_name()` 补 `TEST1/TEST2/RS0/RS1/RS2` | 前后端一致性单测 |
| **A3** | `src/devices/catalog/gh3220.functionNames.ts:14-30` | 镜像补同 5 条 | `gh3220FunctionNames.test.ts` |
| **A4** | `src-tauri/src/gh3220/factory.rs:1206-1225` | `function_bit()` 补 5 条；`other` 改 `1u32 << other`（去 `% 32`） | 单测：20 个 id == `1u32<<id` |
| **A5** | `src/constants/gh3220Functions.ts:72-93` | 别名补 `rs0/rs1/rs2`（`test1/test2` 已有） | `test1,test2` → `0x6000` |
| **A6** | `src/constants/gh3220Functions.test.ts` | `formatFunctionMaskNames(0x6000)` 含 TEST1/TEST2 | vitest |
| **A7** | `src/locales/{zh-CN,en-US}/gh3220.json` | 5 个功能名（RS 标注「保留位」） | 文案检查 |
| **A8** | `src/devices/catalog/gh3220.metrics.ts` | TEST1/TEST2 分组；RS 显式注释「无指标」 | 单测/manual |

### 阶段 B：MPT 通信层对齐

| ID | 文件:行 | 改动 | 验收 |
|---|---|---|---|
| **B1** | `src-tauri/src/gh3220/mpt.rs:144-152` | `stop_item` 改用 `cmd::Request::mpt_stop_item()`（`[0x00]`） | 帧 == `AA 11 82 01 00 xx` |
| **B2** | `src-tauri/src/gh3220/session.rs:61-66` | `is_mpt_recovery`：`STOP_ITEM` 认 `[0x00]` 或 `[]`；`WORK_MODE` 只认 `payload == [0x03]` | abandoned 时 `0x82` 仍可发；5 字节被拒 |
| **B3** | `src-tauri/src/gh3220/mpt.rs:20-25` | 常量对齐：`1s / 5s / 12s / 8s / 10s / 2s / 300ms / 200ms` | 常量单测 |
| **B4** | `src-tauri/src/gh3220/mpt.rs:84-99` | `enter/exit` 后 settle（可取消） | ENTER → ≥300ms → SET_ITEM |
| **B5** | `src-tauri/src/gh3220/mpt.rs:266-279` | `wait_idle` 遇其它 item：warn 后继续 | 先回旧 item、后回 `(0xFF,0)` → 成功 |
| **B6** | `src-tauri/src/gh3220/mpt.rs:171-194` | `get_result` 拆两层：`parse_mpt_result`（严格字节解析）+ `validate_contract`（数量/归属校验，返回结构化错误） | `0xFF,n>0` 可解析；`n` 不符可区分 |
| **B7** | `src-tauri/src/gh3220/mpt.rs:338-343` | 补救 `0x82` 条件改为「本项已成功 `SET_ITEM`」 | `0x83` 超时后出现 `0x82` |

> **B1 + B2 必须同一提交**：发送端与识别端耦合，拆开会导致恢复路径全断。

### 阶段 C：mcu 单测项流程重写（核心）

| ID | 文件:行 | 改动 | 验收 |
|---|---|---|---|
| **C1** | `src-tauri/src/gh3220/mpt.rs:304-351` | `run_and_collect` 拆三段：`SET_ITEM` → `wait_idle` → `wait_result`，deadline 独立 | 三段超时互不干扰 |
| **C2** | `src-tauri/src/gh3220/factory.rs:1052-1107` | 按 §3.1 输出判定码：`SET_ITEM_REJECTED` / `SET_ITEM_TIMEOUT` / `IDLE_TIMEOUT` / `RESULT_UNPUBLISHED` / `RESULT_ITEM_MISMATCH` / `RESULT_COUNT_MISMATCH`；记录 `n`、`polls`、`sampling_ms` | 单测覆盖 6 种 |
| **C3** | `src-tauri/src/gh3220/factory.rs:920-935` | 显式注释「mcu 不触碰 `config_dir`」；`validate()` 在 mcu 下不要求 ini（现状已如此，补注释与测试） | 传不存在目录跑 mcu 成功 |
| **C4** | `src-tauri/src/gh3220/factory.rs:759-859` | CHIP_INIT/UID 在 settle 之后执行；UID 全 0 重试 1 次保留 | 单测 |
| **C5** | `src-tauri/src/factory/result_csv.rs:38-108` | 末尾追加 4 列：`mpt_item`、`mpt_n`、`mpt_polls`、`mpt_sampling_ms` | GH3036 既有 108 列不变 |

### 阶段 D：编排层小修（**不新增页面、不改顺序**）

| ID | 文件:行 | 改动 |
|---|---|---|
| **D1** | `src-tauri/src/gh3220/factory.rs:886-901` | 环境切换超时独立错误码 `ENVIRONMENT_SWITCH_TIMEOUT`；弹窗位置与 600s 不变 |
| **D2** | `src-tauri/src/gh3220/factory.rs:464,484` | 中止归因看错误内容（区分「用户中止」与「步骤失败」） |
| **D3** | `src/pages/Gh3220/FactoryTestTab.tsx:476` | `Alert title=` → `message=`（当前标题不渲染，LPLCTR 前只剩裸按钮） |
| **D4** | `src/pages/Gh3220/FactoryTestTab.tsx:306-313` | 步骤行附加 MPT 诊断（`n` / 轮询次数），不新增页面、不新增卡片 |

---

## 5. 测试计划

### 5.1 Rust 单测（复用 `mpt_tests.rs` 的 loopback 固件桩）

| 用例 | 断言 |
|---|---|
| `stop_item_uses_placeholder_payload` | 链路帧 == `AA 11 82 01 00 <crc>` |
| `stop_recovery_recognized_by_session` | abandoned 非空时 `0x82`+`[0]` 仍可发 |
| `work_mode_recovery_rejects_5_byte` | `[03,00,00,00,00]` 被拒 |
| `idle_other_item_is_tolerated` | 先回旧 item、后回 `(0xFF,0)` → 成功 |
| `idle_timeout_triggers_stop` | `0x83` 无响应 → 出现 `0x82` |
| `count_mismatch_reports_actual_n` | `n != 契约` → `RESULT_COUNT_MISMATCH` 且含实际值 |
| `none_item_with_count_is_accepted` | `0xFF,n=4` 可解析，交由契约判定 |
| `enter_settle_before_set_item` | ENTER → ≥300ms → SET_ITEM |
| `function_bit_covers_20_offsets` | 20 个 id == `1u32<<id` |
| `mcu_ignores_missing_config_dir` | `config_dir=` 不存在路径仍成功，且无文件读取失败 |
| `threshold_still_applied_in_mcu` | mcu 取值超阈值 → 步骤成功但 `overall_result=FAIL` |
| `environment_switch_still_between_lpctr_and_lplctr` | `plan_steps` 顺序断言 |

### 5.2 前端 vitest

| 用例 | 断言 |
|---|---|
| 功能位表 | `length === 20`，`mask === 1<<id` |
| 掩码预览 | `formatFunctionMaskNames(0x6000)` 含 TEST1/TEST2，不含 `0x6000` |
| 保留位 | RS0-2 标注「固件保留位」 |
| 前后端名称表 | 自动一致性断言通过 |
| 既有断言同步 | `gh3220CommandSchema.test.ts` 中 22 条目录断言**不变**（本计划不加命令） |

### 5.3 真机验证

| 步骤 | 期望 |
|---|---|
| `python mpt_regress.py --rounds 3` | 仅作**通路对照**：每项 `n` 与 CRC 情况记录基线 |
| 应用 mcu 一轮（完整环境） | 每项 `n` 与基线一致；数值按应用 YAML 阈值判定 |
| LPLCTR 前 | 弹窗出现、可确认/可中止、超时 600s 判 `ENVIRONMENT_SWITCH_TIMEOUT` |
| 中止行为 | 停在当前项，日志可见 `0x82` 帧，设备可恢复 |
| 无 ini 目录启动 mcu | 正常跑完（不下发任何 `0xA1`） |

---

## 6. 执行顺序与排期

```mermaid
gantt
    title GH3220 对齐实施顺序（人日）
    dateFormat  YYYY-MM-DD
    axisFormat  %m-%d
    section A 功能位
    A1-A8 前后端 20 位功能位      :a1, 2026-12-11, 1d
    section B 通信层
    B1-B2 0x82 与恢复判定（同 PR） :b1, after a1, 0.5d
    B3-B7 时序/取数/清理          :b2, after b1, 1.5d
    section C mcu 重写
    C1-C2 三段流程与判定码        :c1, after b2, 1.5d
    C3-C5 隔离/CHIP 项/CSV 列     :c2, after c1, 1d
    section D 编排小修
    D1-D4 超时码/归因/UI          :d1, after c2, 0.5d
```

合计约 **7 人日**（v1 的 12 人日因砍掉配置页重构与 MPT 新面板而下降）。

---

## 7. 风险登记

| ID | 风险 | 概率 | 影响 | 缓解 |
|---|---|:--:|:--:|---|
| R1 | `0x82` 占位字节与旧固件不兼容 | 中 | 中止失效 | 先发 `[0x00]`；2s 无 ACK 且仍 running 时回退 `[]`，每连接只探测一次 |
| R2 | `abandoned` 放松后迟到 ACK 误配 | 中 | 结果错 | 只对同一 cmd 置位；`WORK_MODE` 仍严格只认 `[0x03]` |
| R3 | 单次查询超时从 2s 降到 1s，BLE 慢时轮询更密 | 中 | 查询失败率上升 | `0x83/0x81` 失败按"本轮跳过、下轮重试"处理，不直接判该测项失败 |
| R4 | 阈值按应用文档后，若固件输出口径确实不同 | 中 | 该测项判 FAIL | 这是**期望行为**（评审意见 1）；诊断列（`mpt_n`/`mpt_values`）可快速定位 |
| R5 | 功能位扩到 20 项影响历史配置 | 低 | 误改配置 | 持久化结构不变；新增位默认不选中 |
| R6 | `RS0-2` 语义未知 | — | 名称误导 | 标注「固件保留位（用途未公开）」 |
| R7 | 结果 CSV 追加列影响下游解析 | 低 | 报表错位 | 追加末尾；GH3036 既有 108 列不变 |

---

## 8. 验收清单（Definition of Done）

**功能位**

- [ ] `GH3220_FUNCTION_LIST` 20 项，`mask === 1<<id`
- [ ] 前后端名称表逐项一致
- [ ] `function_bit()` 覆盖 20 个 id 且无回绕
- [ ] `formatFunctionMaskNames(0x6000)` 输出 TEST1/TEST2

**mcu 单测项**

- [ ] 三段时序（SET_ITEM / wait_idle / wait_result）与常量对齐脚本
- [ ] `0x82` 实际下发带占位字节；超时/失败路径会尝试 `0x82`
- [ ] `n` 不符显示为 `RESULT_COUNT_MISMATCH` 并带实际值
- [ ] `0x83` 遇其它 item 不判错
- [ ] **完全不读写 ini / `config_dir`**

**编排（保持不变）**

- [ ] LPLCTR 前弹窗位置与语义不变，超时/中止有独立错误码
- [ ] `fail_action` 语义不变
- [ ] Cleanup 行为不变（mcu `0x10 01 03`）
- [ ] 阈值仍按应用 YAML 判定

**工程**

- [ ] `npx tsc --noEmit`、`cargo clippy`、`cargo fmt`、`cargo test`、`vitest` 全绿
- [ ] 前端命令目录仍是 22 条（本计划不新增命令）

---

## 9. 待确认事项

| # | 问题 | 建议默认 |
|:--:|---|---|
| Q1 | `RS0/RS1/RS2` 是否允许用户勾选下发？ | 允许，标注保留位 |
| Q2 | 结果 CSV 追加 4 列是否可接受（GH3036 不变）？ | 接受 |
| Q3 | `0x83` 单次查询失败是否按"跳过本轮重试"处理？ | 是 |
| Q4 | mcu 模式是否需要在 UI 上提示"不使用 ini"？ | 在产测页 `notes` 里保持现有说明即可 |

---

## 10. 附录

### A. 常量对照表

| 常量 | 脚本 | 应用现值 | 目标 | 切片 |
|---|---|---|---|---|
| `WORK_MODE_TIMEOUT_MS` | 2000 | 2000 | 2000 | — |
| `SET_ITEM_TIMEOUT_MS` | 10000 | 6000 | 10000 | B3 |
| `REQUEST_TIMEOUT_MS` | 1000 | 2000 | 1000 | B3 |
| `COMPLETE_MARGIN_MS` | 5000 | 1200 | 5000 | B3 |
| `IDLE_WAIT_MAX_MS` | 12000 | — | 12000 | B3 |
| `RESULT_POLL_MAX_MS` | 8000 | 2000 | 8000 | B3 |
| `POLL_INTERVAL_MS` | 100 | 100 | 100 | — |
| enter settle | 300 | 0 | 300 | B4 |
| exit settle | 200 | 0 | 200 | B4 |

### B. 术语

| 术语 | 含义 |
|---|---|
| MPT | 固件内置 6 项产测（`0x80..0x83`） |
| app 模式 | 宿主解析 ini → `0xA1` 下发 → 收 `0x0B` 自行统计 |
| mcu 模式 | 固件按内置寄存器表（索引 2..5）采样并计算，宿主只读 `0x81` |
| 契约通道数 | `{0:1, 1:16, 2:4, 3:24, 4:24, 5:24}` |
| 判定码 | §3.1 中的错误标识，写入步骤 message 与日志 |

### C. 相关文档

- `docs/superpowers/plans/2026-12-03-gh3220-mcu-mpt-plan.md`
- `docs/superpowers/plans/2026-12-03-gh3220-mpt-verification-report.md`（**数值仅通路参考，不作卡控依据**）
- `docs/architecture/backend/gh3220-module.md`
- `.superpowers/mpt_ble_tools/README_WINDOWS.md`
