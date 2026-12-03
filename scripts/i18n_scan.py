"""扫描前端代码里引用的 i18n key，并与 zh-CN 资源比对，找出缺失项。

判定规则（宽松，避免误报）：
- `t('ns:key')`  → 只在 ns 内查
- `t('key')`、`labelKey: 'key'` → 任意 ns 命中即算存在
- 模板字符串 `t(`...${...}`)` → 记为动态，单独列出供人工复核
"""

import io
import json
import os
import re

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "src")
LOCALES = os.path.join(ROOT, "src", "locales", "zh-CN")

T_CALL = re.compile(r"""\bt\(\s*['"]([A-Za-z0-9_:.\-]+)['"]""")
FIELD_KEY = re.compile(
    r"""\b(?:labelKey|titleKey|descriptionKey|nameKey)\s*:\s*['"]([A-Za-z0-9_.\-]+)['"]"""
)
DYNAMIC = re.compile(r"""\bt\(\s*`[^`]*\$\{""")


def flatten(obj, prefix=""):
    if not isinstance(obj, dict):
        return [prefix] if prefix else []
    out = []
    for key, value in obj.items():
        out.extend(flatten(value, f"{prefix}.{key}" if prefix else key))
    return out


def load():
    flat = {}
    for name in sorted(os.listdir(LOCALES)):
        if name.endswith(".json"):
            with io.open(os.path.join(LOCALES, name), encoding="utf-8") as fh:
                flat[name[:-5]] = set(flatten(json.load(fh)))
    return flat


def main():
    flat = load()
    everything = set()
    for values in flat.values():
        everything |= values

    missing = {}
    dynamic_sites = []
    total_keys = 0

    for dirpath, _dirs, files in os.walk(SRC):
        rel_dir = os.path.relpath(dirpath, ROOT)
        if rel_dir.startswith("src\\locales") or rel_dir == "src\\locales":
            continue
        for filename in files:
            if not filename.endswith((".ts", ".tsx")) or ".test." in filename:
                continue
            path = os.path.join(dirpath, filename)
            rel = os.path.relpath(path, ROOT)
            with io.open(path, encoding="utf-8") as fh:
                lines = fh.read().splitlines()

            for lineno, line in enumerate(lines, start=1):
                if DYNAMIC.search(line):
                    dynamic_sites.append(f"{rel}:{lineno}")
                for key in T_CALL.findall(line) + FIELD_KEY.findall(line):
                    if "/" in key or " " in key:
                        continue
                    total_keys += 1
                    if ":" in key:
                        ns, _, rest = key.partition(":")
                        ok = rest in flat.get(ns, set())
                    else:
                        ok = key in everything
                    if not ok:
                        missing.setdefault(key, []).append(f"{rel}:{lineno}")

    print(f"扫描到字面量 key 引用: {total_keys}")
    print(f"缺失 key: {len(missing)}")
    for key, sites in sorted(missing.items()):
        print(f"  ✗ {key}")
        for site in sites[:3]:
            print(f"      {site}")
    print(f"\n动态拼接 key 调用点: {len(dynamic_sites)}（需人工复核）")
    for site in dynamic_sites[:25]:
        print(f"  · {site}")


if __name__ == "__main__":
    main()
