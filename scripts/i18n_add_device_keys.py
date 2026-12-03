"""补充统一设备页新增的 i18n key（幂等，可重复运行）。"""
import io
import json
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOCALES = os.path.join(ROOT, "src", "locales")

# 两语言共用的新增 key：ns -> 路径列表 -> dict
NEW_KEYS = {
    "gh3220": {
        "zh": {
            "tabs": {"factory": "产测", "threshold": "产测配置生成"},
            "monitor": {
                "startCapture": "开始采样",
                "stopCapture": "停止采样",
                "streamStalledTitle": "设备已停止发送数据",
                "streamStalledDesc": "波形已定格，但连接仍在。可能是设备端测量被自动停止或采样管线异常，请检查设备后重新开始采样。",
                "algoResults": "算法结果 (ALGO_RESULT)",
                "algoIndex": "索引",
                "algoMeaning": "含义",
                "algoValue": "值",
                "algoUnit": "单位",
                "algoIgnored": "忽略",
                "noAlgoData": "尚无算法结果，开始采样后显示",
                "confidence": "置信度",
                "functionOff": "未开启",
                "notConnected": "设备未连接，请先在配置页连接",
                "hr": "心率",
                "spo2": "血氧",
                "hrv": "HRV",
                "adt": "佩戴检测",
                "snr": "SNR",
                "rValue": "R 值",
                "rriCount": "RRI 数量",
                "adtDefault": "默认",
                "adtWorn": "佩戴中",
                "adtOff": "已脱落",
                "adtNotAlive": "非活体",
            },
            "metrics": {
                "hr": "心率 (HBA)",
                "spo2": "血氧",
                "hrv": "心率变异性",
                "adt": "佩戴检测",
                "snr": "信噪比",
                "rValue": "R 值",
                "rriCount": "RRI 数量",
                "adtDefault": "默认",
                "adtWorn": "佩戴中",
                "adtOff": "已脱落",
                "adtNotAlive": "非活体",
            },
            "factory": {
                "placeholderTitle": "{{chip}} 产测功能尚未接入",
                "placeholderHint": "页面位置已预留；接入后本页无需改动结构即可使用。",
                "prerequisites": "接入所需的前置条件",
                "prereqThreshold": "卡控配置",
                "prereqRegisters": "寄存器配置文件",
                "prereqDir": "产测工作目录",
            },
            "debug": {
                "sections": {"raw": "调试信息"},
                "initialized": "已初始化",
                "running": "采集中",
                "yes": "是",
                "no": "否",
                "txChannel": "发送通道",
                "rxChannel": "接收通道",
                "rpcKeys": "RPC 键",
                "workMode": "工作模式",
                "selectedFunctions": "已选功能",
            },
            "switchChip": "切换芯片",
            "tabsLabel": "设备页签",
        },
        "en": {
            "tabs": {"factory": "Factory Test", "threshold": "Factory Config Generator"},
            "monitor": {
                "startCapture": "Start capture",
                "stopCapture": "Stop capture",
                "streamStalledTitle": "Device stopped sending data",
                "streamStalledDesc": "The waveform is frozen but the link is still up. Measurement may have been stopped on the device or the sampling pipeline stalled; check the device and start again.",
                "algoResults": "Algorithm results (ALGO_RESULT)",
                "algoIndex": "Index",
                "algoMeaning": "Meaning",
                "algoValue": "Value",
                "algoUnit": "Unit",
                "algoIgnored": "Ignored",
                "noAlgoData": "No algorithm results yet; start capture to see them",
                "confidence": "Confidence",
                "functionOff": "Not enabled",
                "notConnected": "Device not connected; connect it on the Config tab first",
                "hr": "Heart rate",
                "spo2": "SpO2",
                "hrv": "HRV",
                "adt": "Wear detection",
                "snr": "SNR",
                "rValue": "R value",
                "rriCount": "RRI count",
                "adtDefault": "Default",
                "adtWorn": "Worn",
                "adtOff": "Off",
                "adtNotAlive": "Not alive",
            },
            "metrics": {
                "hr": "Heart rate (HBA)",
                "spo2": "SpO2",
                "hrv": "Heart rate variability",
                "adt": "Wear detection",
                "snr": "SNR",
                "rValue": "R value",
                "rriCount": "RRI count",
                "adtDefault": "Default",
                "adtWorn": "Worn",
                "adtOff": "Off",
                "adtNotAlive": "Not alive",
            },
            "factory": {
                "placeholderTitle": "Factory test is not wired up for {{chip}} yet",
                "placeholderHint": "The tab is reserved; connecting it needs no structural change.",
                "prerequisites": "Prerequisites",
                "prereqThreshold": "Limit config",
                "prereqRegisters": "Register config files",
                "prereqDir": "Factory working directory",
            },
            "debug": {
                "sections": {"raw": "Debug info"},
                "initialized": "Initialized",
                "running": "Capturing",
                "yes": "Yes",
                "no": "No",
                "txChannel": "TX channel",
                "rxChannel": "RX channel",
                "rpcKeys": "RPC keys",
                "workMode": "Work mode",
                "selectedFunctions": "Selected functions",
            },
            "switchChip": "Switch chip",
            "tabsLabel": "Device tabs",
        },
    },
    "gh3036": {
        "zh": {
            "tabs": {"debug": "调试"},
            "monitor": {
                "notConnected": "设备未连接，请先在配置页连接",
                "confidence": "置信度",
                "functionOff": "未开启",
                "hr": "心率",
                "spo2": "血氧",
                "hrv": "心率变异性",
                "adt": "佩戴检测",
                "hrSnr": "SNR",
                "spo2RValue": "R 值",
                "hrvRriCount": "RRI 数量",
                "adtDefault": "默认",
                "adtWorn": "佩戴中",
                "adtOff": "已脱落",
                "adtNotAlive": "非活体",
                "streamStalledTitle": "设备已停止发送数据",
                "streamStalledDesc": "波形已定格，但连接仍在。可能是设备端测量被自动停止或采样管线异常，请检查设备后重新开始采样。",
                "hrvConfidence0": "不可信",
                "hrvConfidence25": "较低",
                "hrvConfidence75": "较高",
                "hrvConfidence100": "可信",
            },
        },
        "en": {
            "tabs": {"debug": "Debug"},
            "monitor": {
                "notConnected": "Device not connected; connect it on the Config tab first",
                "confidence": "Confidence",
                "functionOff": "Not enabled",
                "hr": "Heart rate",
                "spo2": "SpO2",
                "hrv": "Heart rate variability",
                "adt": "Wear detection",
                "hrSnr": "SNR",
                "spo2RValue": "R value",
                "hrvRriCount": "RRI count",
                "adtDefault": "Default",
                "adtWorn": "Worn",
                "adtOff": "Off",
                "adtNotAlive": "Not alive",
                "streamStalledTitle": "Device stopped sending data",
                "streamStalledDesc": "The waveform is frozen but the link is still up. Measurement may have been stopped on the device or the sampling pipeline stalled; check the device and start again.",
                "hrvConfidence0": "Unreliable",
                "hrvConfidence25": "Low",
                "hrvConfidence75": "High",
                "hrvConfidence100": "Reliable",
            },
        },
    },
    "sidebar": {
        "zh": {"menu": {"device": "设备"}},
        "en": {"menu": {"device": "Device"}},
    },
    "home": {
        "zh": {
            "modules": {
                "device": {
                    "name": "设备",
                    "description": "GH3036 / GH3220 芯片调试与产测",
                    "tabs": {
                        "config": "配置",
                        "monitor": "监控",
                        "version": "版本",
                        "factory": "产测",
                        "threshold": "产测配置",
                        "debug": "调试",
                    },
                }
            }
        },
        "en": {
            "modules": {
                "device": {
                    "name": "Device",
                    "description": "GH3036 / GH3220 chip debugging and factory test",
                    "tabs": {
                        "config": "Config",
                        "monitor": "Monitor",
                        "version": "Version",
                        "factory": "Factory Test",
                        "threshold": "Factory Config",
                        "debug": "Debug",
                    },
                }
            }
        },
    },
    "common": {
        "zh": {"common": {"notConnected": "设备未连接", "configure": "配置", "noData": "暂无数据"}},
        "en": {"common": {"notConnected": "Device not connected", "configure": "Configure", "noData": "No data"}},
    },
}


def deep_merge(target, patch):
    for key, value in patch.items():
        if isinstance(value, dict) and isinstance(target.get(key), dict):
            deep_merge(target[key], value)
        else:
            target[key] = value
    return target


def main():
    for ns, langs in NEW_KEYS.items():
        for lang_code, patch in langs.items():
            lang = "zh-CN" if lang_code == "zh" else "en-US"
            path = os.path.join(LOCALES, lang, f"{ns}.json")
            if not os.path.exists(path):
                print(f"skip missing {path}")
                continue
            with io.open(path, encoding="utf-8") as fh:
                data = json.load(fh)
            deep_merge(data, patch)
            with io.open(path, "w", encoding="utf-8", newline="\n") as fh:
                json.dump(data, fh, ensure_ascii=False, indent=2)
                fh.write("\n")
            print(f"updated {lang}/{ns}.json")


if __name__ == "__main__":
    main()
