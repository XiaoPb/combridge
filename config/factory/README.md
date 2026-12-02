# 产测配置目录

本目录存放**测项与阈值**配置（`factory_config_<芯片>.yaml`），由本仓库维护。

## 两类文件

| 文件 | 来源 | 是否入库 | 说明 |
|---|---|---|---|
| `factory_config_GH3036.yaml` | 本仓库 | ✅ | GH3036 的 6 个固定测项（chip_init / chip_uid / base_noise / ppg_noise / lpctr / lplctr） |
| `factory_config_GH3220.yaml` | 本仓库 | ✅ | GH3220 的可扩展测项（9 类 `type`，见文件内注释） |
| 厂商功能配置工具导出的 `*.ini` | 厂商工具 | ❌ **不入库** | 含产品/传感器识别信息；在产测页选择后经 `0xA1 LOAD_REG_LIST` 下发 |

## GH3220 的 ini 约定

- 只解析并下发 `[*register-table]` 节（如 `[drvregister-table]`、`[algoregister-table]`）里的
  `{0xADDR, 0xVALUE}` 对。
- `[driver-config]` / `[virtual-register]` 是紧凑编码，当前**仅解码做参考，不参与下发**：
  实测其条目数与 table 节不一致（319 vs 140），语义尚未确认，避免把猜测值写进芯片。
- `[apk-config]` / `[diagram-parameter]` / `[customize-config]` / `[led_pd_info]` 等节跳过。

## 产测结果落盘

```
<CSV 输出根目录>/factory/factory_<chip>_<project>_<YYYY-MM-DD>.csv
```

- 两芯片 **共用** CSV 输出根目录（设备页「CSV 保存」里配置一次）。
- 文件名带芯片段，避免两芯片同名 project 写进同一文件。

## 阈值填写

`factory_config_GH3220.yaml` 里的阈值多为**占位值**，已用 `TODO(spec)` 标注，
请由硬件/算法同事按实际规格替换后再用于产线。
