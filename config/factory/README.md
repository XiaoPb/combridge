# 产测配置目录

本目录存放**测项与阈值**配置（`factory_config_<芯片>.yaml`），由本仓库维护。

## 两类文件

| 文件 | 来源 | 是否入库 | 说明 |
|---|---|---|---|
| `factory_config_GH3036.yaml` | 本仓库 | ✅ | GH3036 的 6 个固定测项 |
| `factory_config_GH3220.yaml` | 本仓库 | ✅ | GH3220 的 6 个固定测项（**与 GH3036 同结构**） |
| 厂商功能配置工具导出的 `*.ini` | 厂商工具 | ❌ **不入库** | 含产品/传感器识别信息；放在产测页选择的「测试配置目录」里 |

## 两芯片的产测一致（2026-12 对齐）

| 维度 | 两者是否一致 |
|---|---|
| 测项集合 | ✅ `chip_init` / `chip_uid` / `base_noise` / `ppg_noise` / `lpctr` / `lplctr` |
| 步骤序列 | ✅ `Prepare→ChipInit→Uuid→BaseNoise→PpgNoise→Lpctr→EnvironmentSwitch→Lplctr→Cleanup` |
| YAML 字段 | ✅ 同一套 `FactoryThresholdConfig` |
| 结果结构 | ✅ 同一套 `ChannelMeasurement` / `compute_mode` / `chip_init_status` / `uuid` |
| 结果 CSV 列 | ✅ 108 列，交错排列，同一份 `factory/result_csv.rs` |
| 计算模式 | GH3036 支持 `mcu`+`app`；**GH3220 只有 `app`**（`mcu` 占位） |
| CHIP UID | GH3036 读 eFuse；**GH3220 值为空且不参与判定** |
| 芯片配置 | GH3036 用 `<mode>.ini`；GH3220 用厂商功能配置 ini（按测项名匹配） |

## GH3220 的测试配置目录

每个测量测项对应一份厂商 ini，放在**同一个目录**里，产测页选一次即可：

```
测试配置目录/
├── Base_Noise_TEST1_100Hz_1212.ini   → base_noise
├── PPG_Noise_TEST1_100Hz_1212.ini    → ppg_noise
├── LPCTR_TEST1_100Hz_1212.ini        → lpctr
└── LPLCTR_TEST1_100Hz_1212.ini       → lplctr
```

匹配规则（`factory/ini_dir.rs`）：

1. 归一化后**精确等于**测项名（`base_noise.ini`）
2. 归一化后**整词包含**测项名（`Base_Noise_xxx.ini`，忽略大小写与下划线）
3. 别名（`basenoise`、`ppgnoise` 等）

> `lpctr` **不会**误命中 `LPLCTR_*.ini`（整词剥离）。命中多个时报歧义而不是随便挑。

ini 里只下发 `[*register-table]` 的 `{0xADDR, 0xVALUE}`；
`[driver-config]` / `[virtual-register]` 是紧凑编码，实测与 table 不同源
（319 vs 140 条），**仅解码做参考、不参与下发**。

## 产测结果落盘

```
<CSV 输出根目录>/factory/factory_<chip>_<project>_<YYYY-MM-DD>.csv
```

- 两芯片 **共用** CSV 输出根目录（设备页「CSV 保存」配置一次）
- 文件名带芯片段，避免两芯片同名 project 写进同一文件
- **两芯片的 CSV 列完全一致**（产线下游脚本可复用）

## 阈值填写

`factory_config_GH3220.yaml` 里的阈值是**占位值**，已用 `TODO(spec)` 标注，
请由硬件/算法同事按实际规格替换后再用于产线。

## GH3220 的占位项

| 项 | 现状 |
|---|---|
| 测试模式命令（GH3036 的 `FS/FG` 等价物） | 用「重新下发该测项的 ini」替代 |
| `mcu` 计算模式 | 返回 `Unsupported`，`compute_mode` 记为 `app` |
| CHIP UID | 列与测项保留，值空，不参与判定 |

这些都会在产测结果的 `notes` 字段与 UI 里显式标注，不会被误当成已实现。
