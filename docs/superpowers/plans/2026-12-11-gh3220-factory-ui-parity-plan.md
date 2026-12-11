# GH3220 产测页对齐 GH3036 · 前端零差异计划

| 项 | 内容 |
|---|---|
| 文档状态 | **全部四个阶段已完成** |
| 日期 | 2026-12-11 |
| 目标 | 产测页在 GH3036 / GH3220 之间**操作体验完全一致**：用户感觉不到芯片差异 |
| 约束 | 不改变两芯片的**产测执行逻辑**（GH3220 走 MPT，GH3036 走 FS/FG） |
| 前置 | `2026-12-11-gh3220-mpt-alignment-and-config-plan.md`（后端 MPT 已对齐） |

## 实施进度

| 阶段 | 状态 | 说明 |
|---|---|---|
| 1 结果模型 | ✅ 已完成 | 结果面板新增逐通道判定（「阈值条件」「判定」列），两芯片共用；后端 `Gh3220FactoryResult.evaluation` 返回 `TestEvaluationResult[]` |
| 2 共享视图层 | ✅ 已完成 | 新增 `FactoryTestView` + `factoryAdapter.ts`；两页各收敛为 10 行；`console.log` 已清理 |
| 3 交互对齐 | ✅ 已完成 | 环境切换统一 Modal（遮罩不可关、确认文案一致）；状态标签/进度条由 `FACTORY_STATUS_COLOR`、`progressStatus()` 单一来源决定 |
| 4 同步机制 | ✅ 已完成 | 后端发布 `gh3220:factory_test_progress`；前端事件驱动，轮询降级为兜底 |

**落地文件**

| 文件 | 作用 |
|---|---|
| `components/device/parts/factoryAdapter.ts` | 适配器接口、状态映射、进度条规则（单一来源） |
| `components/device/parts/FactoryTestView.tsx` | 共享布局：配置卡片 → 运行卡片 → 结果面板 → 环境切换 Modal |
| `pages/Gh3220/useGh3220FactoryAdapter.ts` | GH3220 适配器（事件驱动 + API 调用，无 JSX） |
| `pages/Gh3036/useGh3036FactoryAdapter.ts` | GH3036 适配器（复用 `gh3036Store`，无 JSX） |
| `components/device/parts/FactoryTestView.test.ts` | **架构守护**：扫描源码，禁止视图层出现芯片判断 / 直接依赖 api、stores |

**阶段 4 细节**

| 项 | 实现 |
|---|---|
| 事件主题 | `gh3220:factory_test_progress`（与 GH3036 的 `gh3036:factory_test_progress` 对称） |
| 发布时机 | `Gh3220FactoryDriver::set_state()` 每次状态变化都推一次（含 status / current_step / progress / message） |
| 前端消费 | `onTopic` 订阅；收到终态后拉一次结果并停掉轮询 |
| 兜底 | 轮询保留：页面挂载时同步一次；事件万一丢失也不会卡在旧状态 |

---

## 0. 一句话结论

两个产测页现在是**两套独立实现**（GH3036 423 行 / GH3220 530 行），布局、状态来源、
环境切换交互、结果展示方式都不同。要"无感"，必须把它们收敛成
**一个共享视图层 + 两份薄适配器**，差异只允许存在于「怎么跑」的后端调用里。

---

## 1. 现状对比（逐项）

### 1.1 结构差异

| 维度 | GH3036（`pages/Gh3036/FactoryTestTab.tsx`） | GH3220（`pages/Gh3220/FactoryTestTab.tsx`） | 差异性质 |
|---|---|---|---|
| 布局容器 | `Row/Col` 三段式卡片 | `Space direction=vertical` 堆叠 | **视觉不一致** |
| 第一步 | 「测试配置目录」卡片 + 4 个 ini 状态标签 | 「测项配置」YAML 选择 + 可选目录 | **操作模型不同** |
| 开始前条件 | `configValidation.is_valid` | `validating` + `report.errors` + 模式已知 | 判断口径不同 |
| 进度展示 | `Progress` + `message` | `Progress` + `Tag(status)` + `currentStep` + `message` | **信息密度不同** |
| 环境切换 | **`Modal` 弹窗**（遮罩不可点关闭） | 页面内 `Alert` + 按钮 | **交互模型不同** |
| 结果展示 | 自建 `Card + Descriptions + Collapse（逐通道表格）` | 共享 `FactoryResultPanel`（步骤列表 + notes） | **完全不同的呈现** |
| 结果数据源 | `evaluationResult.test_results[].channel_results` | `result.steps[]` + `measurements` | 数据结构不同 |
| 状态来源 | `gh3036Store.factoryTest`（事件驱动 + 订阅） | 组件内 `useState` + 500ms 轮询 | **同步机制不同** |
| 结果加载 | `status` 变化触发 `loadEvaluationResult()` | `factoryTestStart` 返回值 + `getResult()` | 刷新时机不同 |
| 测试项名称 | `t('factory.test_<name>')` | 直接展示 `step` 字符串 | 文案来源不同 |

### 1.2 已存在但未被利用的共享件

| 共享件 | 现状 | 能否复用 |
|---|---|---|
| `FactoryResultPanel` | 两芯片都在用，但 GH3036 页自己又写了一套 | **应统一到它** |
| `factory/plan.rs` 的 `FACTORY_TEST_ITEMS` | 后端已有统一 6 项 | 可作为测项顺序单一来源 |
| `FactoryTab.tsx` 分派 | 已按 `profile.id` 分派 | 保持 |

### 1.3 后端能力差异（必须由适配层吸收）

| 能力 | GH3036 | GH3220 | 处理 |
|---|---|---|---|
| 配置输入 | 目录（内含 YAML + ini） | YAML 文件 +（mcu 时无）目录 | 适配层表达为「配置卡片」，字段随芯片变化 |
| 配置校验返回 | `ConfigValidationResult`（4 个 ini 路径 + errors） | `Gh3220ValidateReport`（resolved_files + errors） | 归一成同一视图模型 |
| 逐通道判定明细 | `evaluationResult.test_results[]` | 仅 `measurements`（判定在 `steps` 里汇总） | **需后端补 `evaluation` 字段** |
| 环境切换等待 | 事件 `factory.env_switch` | 轮询 `status` | 适配层统一成回调 |
| UID | eFuse 两段 16 字节 | MPT 16×u16（前 3 个有值） | `FactoryResultPanel` 已支持两种格式 |

---

## 2. 目标架构

```mermaid
flowchart TB
    subgraph Page["共享视图层（新）· FactoryTestView"]
        A["① 配置卡片<br/>chip 适配器提供字段"]
        B["② 运行卡片<br/>状态标签 + Progress + 按钮"]
        C["③ 环境切换 Modal<br/>（与 GH3036 一致）"]
        D["④ 结果面板<br/>FactoryResultPanel + 逐通道表格"]
    end
    subgraph Adapter["芯片适配器（两套，薄）"]
        E[Gh3036FactoryAdapter]
        F[Gh3220FactoryAdapter]
    end
    subgraph Backend
        G[gh3036Store.factoryTest]
        H[gh3220_store/factory]
    end
    A --> E
    A --> F
    B --> E
    B --> F
    C --> E
    C --> F
    D --> E
    D --> F
    E --> G
    F --> H
```

**核心约束**：`FactoryTestView` 里**不允许出现 `if (chip === 'gh3220')`**。
芯片差异只能通过适配器接口表达，否则又会回到两套实现。

### 2.1 适配器接口（草案）

```ts
/** 产测页需要的全部能力；两芯片各实现一份 */
export interface FactoryTestAdapter {
  /** 芯片标识，仅用于 i18n 文案前缀（不用于分支逻辑） */
  readonly chipId: 'gh3036' | 'gh3220';

  /** 配置卡片：字段由芯片决定（目录 / YAML / 目录+YAML） */
  readonly configFields: ConfigFieldSpec[];

  /** 读取配置校验状态（归一后的视图模型） */
  readonly validation: FactoryValidationView | null;
  readonly validating: boolean;

  /** 运行态 */
  readonly status: FactoryStatus;
  readonly progress: number;
  readonly message: string;
  readonly currentStep: string;
  readonly running: boolean;

  /** 结果（归一后的视图模型，两芯片同构） */
  readonly result: FactoryResultView | null;

  /** 动作 */
  selectConfig(): Promise<void>;
  validate(): Promise<void>;
  start(): Promise<void>;
  stop(): Promise<void>;
  confirmEnvironmentSwitch(): Promise<void>;
  refresh(): Promise<void>;
}
```

`FactoryResultView` 直接复用现有 `FactoryResultModel` 并补一个可选字段：

```ts
export interface FactoryResultModel {
  // ...既有字段
  /** 逐通道判定明细：GH3036 来自 evaluationResult，GH3220 由后端或前端推导 */
  channels?: Record<MeasureKey, ChannelEvaluationView[]>;
}
```

---

## 3. 分阶段实施

### 阶段 1：先归一「结果模型」（风险最低，见效最快）

| ID | 改动 | 落点 | 验收 |
|---|---|---|---|
| **1.1** | 定义 `FactoryResultModel.channels`，保留旧字段 | `FactoryResultPanel.tsx` | 类型检查通过 |
| **1.2** | `FactoryResultPanel` 在 `channels` 存在时渲染逐通道表格（复用 GH3036 页的列定义） | 同上 | 快照/组件测试 |
| **1.3** | GH3036 页改为使用 `FactoryResultPanel`（删除自建 `renderResultAndEvaluation`） | `pages/Gh3036/FactoryTestTab.tsx` | 视觉回归：与改前一致 |
| **1.4** | GH3220 侧补齐 `channels`：由后端在 `Gh3220FactoryResult` 里返回逐通道判定 | 后端 `factory.rs`（复用 `evaluate_measurements` 的结果） | 单测 |

> 这一步结束后，**结果展示两芯片已经一致**，且不需要动执行逻辑。

### 阶段 2：抽出共享视图层

| ID | 改动 | 落点 | 验收 |
|---|---|---|---|
| **2.1** | 新建 `components/device/parts/FactoryTestView.tsx`：布局（Row/Col）、运行卡片、环境切换 Modal | 新文件 | 组件测试 |
| **2.2** | 定义 `FactoryTestAdapter` + `ConfigFieldSpec` 类型 | 新文件 `factoryAdapter.ts` | 类型检查 |
| **2.3** | `Gh3036FactoryAdapter`：包装 `gh3036Store.factoryTest` | 新文件 | 单测（纯映射） |
| **2.4** | `Gh3220FactoryAdapter`：包装 GH3220 的轮询状态 | 新文件 | 单测 |
| **2.5** | 两个 `FactoryTestTab` 收敛成 10 行左右：`<FactoryTestView adapter={...}/>` | 两个页面 | 两页视觉一致 |

### 阶段 3：对齐交互细节

| ID | 改动 | 说明 |
|---|---|---|
| **3.1** | 环境切换统一为 **Modal**（遮罩不可关闭，`okText=确认已切换`，`cancelText=取消`） | GH3220 现在是页内 Alert；改 Modal 后与 GH3036 一致 |
| **3.2** | 状态标签统一 6 态 + 同一套配色 | `idle/running/waiting/completed/failed/stopped` |
| **3.3** | 进度条 `status` 规则统一：`failed→exception`、`completed→success`、其余 `active` | GH3220 现在还有 `waiting` 特殊处理，改为 Modal 后不需要 |
| **3.4** | 取消/中止的文案与按钮位置统一 | 两页同一位置 |
| **3.5** | 测项名称统一走 i18n `factory.test_<step>` | GH3220 目前直接显示英文 step |

### 阶段 4：同步机制对齐（可选，收益中等）

| ID | 改动 | 说明 |
|---|---|---|
| **4.1** | GH3220 由轮询改为事件驱动（后端已发布 `GH3220_FACTORY_*` 事件） | 减少 500ms 轮询，状态更跟手 |
| **4.2** | 若暂不做事件，至少把轮询间隔与 GH3036 的刷新时机对齐，并在停表状态下不发请求 | 低风险替代 |

### 阶段 5：配置卡片的芯片差异（唯一允许的差异）

| 芯片 | 配置卡片内容 |
|---|---|
| GH3036 | 「测试配置目录」+ 4 个 ini 状态标签（保持现状） |
| GH3220 `mcu` | 「测项配置（YAML）」+ 提示「mcu 模式无需 ini」 |
| GH3220 `app` | 「测项配置（YAML）」+「测试配置目录」+ 4 个 ini 状态标签 |

由 `ConfigFieldSpec[]` 驱动渲染，**不用 if 分支**。

---

## 4. 验收标准

### 4.1 视觉与交互（人工）

| # | 检查 | 期望 |
|---|---|---|
| V1 | 两页首屏结构 | 都是 `Row/Col` 三段卡片，顺序一致 |
| V2 | 运行卡片 | 同一位置：状态标签、Progress、Start/Stop |
| V3 | 环境切换 | 都是 Modal，遮罩不可关，文案一致 |
| V4 | 结果面板 | 都是「总判定 + 基本信息 + 逐通道折叠表」 |
| V5 | 失败态 | Progress 变红、状态标签一致 |

### 4.2 自动化

| 类型 | 用例 |
|---|---|
| 组件测试 | `FactoryTestView` 在两种 adapter 下渲染出相同 DOM 结构（除配置区） |
| 组件测试 | 环境切换状态 → 弹出 Modal |
| 单测 | 两个 adapter 的 `FactoryResultView` 映射结果同构 |
| 冒烟 | `mcu` + 无 ini 时 GH3220 能点「启动」 |

---

## 5. 风险与对策

| ID | 风险 | 对策 |
|---|---|---|
| R1 | 重构 GH3036 页引入回归 | 阶段 1 先只换结果面板，逐页切换、每次全量测试 |
| R2 | 两芯片状态语义差异被强行抹平 | 适配器只做**映射**，不做语义合并；`status` 枚举保持后端原值 |
| R3 | GH3220 `evaluation` 缺逐通道明细 | 阶段 1.4 补后端；若后端暂不可改，前端用 `measurements` 推导（标 TODO） |
| R4 | 轮询改事件引入时序 bug | 阶段 4 单独做，保留轮询开关可回退 |

---

## 6. 建议执行顺序

```mermaid
gantt
    title 产测页对齐（前端零差异）
    dateFormat YYYY-MM-DD
    axisFormat %m-%d
    section 阶段1 结果模型
    1.1-1.4 统一结果面板      :a1, 2026-12-12, 1d
    section 阶段2 视图层
    2.1-2.5 抽出共享视图      :a2, after a1, 2d
    section 阶段3 细节
    3.1-3.5 Modal/标签/文案   :a3, after a2, 1d
    section 阶段4 同步
    4.1-4.2 事件驱动（可选）  :a4, after a3, 1d
```

**最小可用**：完成阶段 1 + 2 即可达到「结构一致」；阶段 3 达到「交互一致」；
阶段 4 是体验增强，可延后。

---

## 7. 待确认

| # | 问题 | 建议默认 |
|:--:|---|---|
| Q1 | GH3036 页面里那段 `console.log` 调试输出是否一并清理？ | 清理 |
| Q2 | GH3220 `app` 模式的 ini 目录卡片，是否复用 GH3036 的 4 标签样式？ | 复用 |
| Q3 | 是否同意阶段 4（事件驱动）延后？ | 延后 |
| Q4 | 结果面板的逐通道表格是否显示「阈值条件」列（GH3036 现在有）？ | 两芯片都显示 |
