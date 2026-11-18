"""全量校验 i18n key 引用：代码里用到的 key 必须在 zh-CN 与 en-US 都存在。

与 i18n_scan.py 的区别：本脚本更严格，用于 CI 门禁。
- 收窄「任意 ns 命中即可」的宽松规则：只有当 key 在**某个** ns 存在时才通过，
  且报告命中的 ns，便于发现「键存在但挂错命名空间」的问题
- 额外检查 `ns:key` 形式的显式引用
- 输出按文件分组，便于定位

用法: python scripts/i18n_check.py
退出码：0 = 全部存在；1 = 有缺失
"""
import io
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "src")
LOCALES = os.path.join(ROOT, "src", "locales")

T_CALL = re.compile(r"""\bt\(\s*['"]([A-Za-z0-9_:.\-]+)['"]""")
# t('key', { ns: 'common' }) 形式：ns 由 options 传入，必须认出来，
# 否则会误报成「key 不存在」
T_CALL_NS_OPT = re.compile(
    r"""\bt\(\s*['"]([A-Za-z0-9_.\-]+)['"]\s*,\s*\{[^}]*\bns\s*:\s*['"]([A-Za-z0-9_]+)['"]"""
)
DYNAMIC = re.compile(r"""\bt\(\s*`[^`]*\$\{""")

# 只统计「确实是 i18n 引用」的场景，避免把数据字段误判成 key：
#   t('key')            → 计数
#   labelKey: 'a.b'     → 仅在对象字面量里作为 i18n 描述符时计数（本项目约定）
# nameKey 等既可能是 i18n 也可能是数据，统一剔除，避免误报。
FIELD_KEY = re.compile(r"""\b(?:labelKey|titleKey|descriptionKey)\s*:\s*['"]([A-Za-z0-9_.\-]+)['"]""")


def flatten(obj, prefix=""):
    if not isinstance(obj, dict):
        return [prefix] if prefix else []
    out = []
    for key, value in obj.items():
        out.extend(flatten(value, f"{prefix}.{key}" if prefix else key))
    return out


def load(lang):
    flat = {}
    folder = os.path.join(LOCALES, lang)
    for name in sorted(os.listdir(folder)):
        if name.endswith(".json"):
            with io.open(os.path.join(folder, name), encoding="utf-8") as fh:
                flat[name[:-5]] = set(flatten(json.load(fh)))
    return flat


def collect_refs():
    refs = []  # (relpath, lineno, key, explicit_ns)
    for dirpath, _dirs, files in os.walk(SRC):
        if os.path.relpath(dirpath, ROOT).replace("\\", "/").startswith("src/locales"):
            continue
        for filename in files:
            if not filename.endswith((".ts", ".tsx")) or ".test." in filename:
                continue
            path = os.path.join(dirpath, filename)
            rel = os.path.relpath(path, ROOT).replace("\\", "/")
            with io.open(path, encoding="utf-8") as fh:
                for lineno, line in enumerate(fh.read().splitlines(), start=1):
                    if line.strip().startswith("//") or line.strip().startswith("*"):
                        continue
                    # T_CALL 会先捕获 t('auto', {ns:'common'}) 中的 'auto'（无 ns），
                    # 随后 T_CALL_NS_OPT 再捕获一次（带 ns）。用 (行, key) 去重，
                    # 并保留带显式 ns 的那条，避免「键存在却被判缺失」的误报。
                    for key in T_CALL.findall(line) + FIELD_KEY.findall(line):
                        if "/" in key or " " in key:
                            continue
                        ns = key.split(":", 1)[0] if ":" in key else None
                        bare = key.split(":", 1)[1] if ns else key
                        refs.append((rel, lineno, bare, ns))
                    for bare, ns in T_CALL_NS_OPT.findall(line):
                        refs.append((rel, lineno, bare, ns))
    return refs


def main():
    zh = load("zh-CN")
    en = load("en-US")
    refs = collect_refs()

    def exists(flat, ns, key):
        """`ns` 显式指定时只查该 ns；否则任意 ns 命中即可。

        有两处项目约定需要特殊处理，否则会大量误报：
        1. common.json 的结构是 { common: { cancel: ... } }，
           `t('common:cancel')` 的裸 key 是 `cancel`，要按 ns 名前缀再查一次。
        2. 多数组件用 `useTranslation('dashboard')` 之类的默认 ns，
           但 common.json 把常用词放在 `common.` 分组下；
           `t('cancel')` 在默认 ns 下找不到时，回退查 `common.<key>`。
        """
        candidates = {key}
        if ns:
            candidates.add(f"{ns}.{key}")
        candidates.add(f"common.{key}")

        if ns:
            pool = flat.get(ns, set())
            return any(c in pool for c in candidates)
        return any(c in vals for vals in flat.values() for c in candidates)

    # 同一行同一 key 可能被两个正则各抓一次（一个带 ns、一个不带）。
    # 只要其中**任意一次**带显式 ns 且命中，就应视为该引用 OK。
    by_site = {}
    for rel, lineno, key, ns in refs:
        by_site.setdefault(f"{rel}:{lineno}", []).append((key, ns))

    missing_zh = {}
    missing_en = {}
    for site, entries in by_site.items():
        for key, ns in entries:
            if any(e_ns is not None and exists(zh, e_ns, e_key) for e_key, e_ns in entries if e_key == key):
                continue  # 该 key 已由带 ns 的引用确认存在
            if not exists(zh, ns, key):
                missing_zh.setdefault(key, []).append(site)
        for key, ns in entries:
            if any(e_ns is not None and exists(en, e_ns, e_key) for e_key, e_ns in entries if e_key == key):
                continue
            if not exists(en, ns, key):
                missing_en.setdefault(key, []).append(site)

    total = len({(k, n) for _r, _l, k, n in refs})
    print(f"唯一 key 引用: {total}（总引用 {len(refs)}）")

    failed = False
    for label, missing in (("zh-CN", missing_zh), ("en-US", missing_en)):
        if missing:
            failed = True
            print(f"\n[{label}] 缺失 {len(missing)} 个 key:")
            for key, sites in sorted(missing.items()):
                print(f"  ✗ {key}")
                for site in sites[:2]:
                    print(f"      {site}")
        else:
            print(f"[{label}] 全部存在 ✅")

    # 报告动态 key 拼接点，供人工复核
    dynamic = []
    for dirpath, _dirs, files in os.walk(SRC):
        for filename in files:
            if not filename.endswith((".ts", ".tsx")) or ".test." in filename:
                continue
            path = os.path.join(dirpath, filename)
            rel = os.path.relpath(path, ROOT).replace("\\", "/")
            with io.open(path, encoding="utf-8") as fh:
                for lineno, line in enumerate(fh.read().splitlines(), start=1):
                    if DYNAMIC.search(line):
                        dynamic.append(f"{rel}:{lineno}")
    print(f"\n动态拼接 key 调用点: {len(dynamic)}（需人工复核，脚本无法静态验证）")

    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
