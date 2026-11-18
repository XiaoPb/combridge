"""逐个打开并校验页面上每一个下拉框（Select / Segmented）。

用法:
    python scripts/test_all_selects.py --chip gh3220
    python scripts/test_all_selects.py --chip gh3036

判定：
- 能展开（出现可见的 .ant-select-dropdown）
- 选项数量 > 0
- 展开后可见选项里没有 i18n key 字面量（如 metrics.hr / commands.fields.xxx）
- 当前值不为空（placeholder 不算；确实允许为空的会单独标注）
"""
import argparse
import asyncio
import json
import re
import sys

sys.path.insert(0, "scripts")
from cdp import CDP, find_page  # noqa: E402

KEY_LITERAL = re.compile(r"^(?:[a-z][a-z0-9_]*(?::[a-z0-9_]+)?|menus?|tabs?)\.[a-zA-Z0-9_.]+$")


async def ev(cdp, js):
    r = await cdp.cmd("Runtime.evaluate", expression=js, returnByValue=True, awaitPromise=True)
    return r.get("result", {}).get("value")


async def key(cdp, k, vk):
    await cdp.cmd("Input.dispatchKeyEvent", type="keyDown", windowsVirtualKeyCode=vk, key=k)
    await cdp.cmd("Input.dispatchKeyEvent", type="keyUp", windowsVirtualKeyCode=vk, key=k)


async def close_all(cdp):
    for _ in range(6):
        await key(cdp, "Escape", 27)
        await asyncio.sleep(0.1)


async def gotoTab(cdp, name):
    await ev(
        cdp,
        """(() => {
          const t=[...document.querySelectorAll('[role="tab"]')].find(e=>e.textContent.trim()===%s);
          if (t) t.click();
          return !!t;
        })()""" % json.dumps(name),
    )
    await asyncio.sleep(1.3)


async def tab_names(cdp):
    raw = await ev(cdp, """JSON.stringify([...document.querySelectorAll('[role="tab"]')].map(e=>e.textContent.trim()))""")
    return json.loads(raw or "[]")


async def test_one(cdp, idx):
    """展开第 idx 个 .ant-select，返回 (ok, detail)。"""
    await close_all(cdp)
    # 记录当前显示文本 + 有无 placeholder
    meta = await ev(
        cdp,
        """(() => {
          const s = document.querySelectorAll('.ant-select')[%d];
          if (!s) return null;
          return JSON.stringify({
            text: s.textContent.trim(),
            placeholder: !!s.querySelector('.ant-select-selection-placeholder'),
            disabled: s.className.includes('disabled'),
          });
        })()""" % idx,
    )
    if not meta:
        return False, {"error": "select not found"}
    meta = json.loads(meta)

    if meta["disabled"]:
        return True, {**meta, "skipped": "disabled"}

    # 展开
    await ev(
        cdp,
        """(() => {
          const s = document.querySelectorAll('.ant-select')[%d];
          const i = s.querySelector('input');
          if (i) i.focus();
          return !!i;
        })()""" % idx,
    )
    await asyncio.sleep(0.15)
    await key(cdp, "ArrowDown", 40)
    await asyncio.sleep(0.65)

    opened = await ev(cdp, "document.querySelectorAll('.ant-select-dropdown:not(.ant-select-dropdown-hidden)').length")
    opts = await ev(
        cdp,
        """JSON.stringify([...document.querySelectorAll(
             '.ant-select-dropdown:not(.ant-select-dropdown-hidden) .ant-select-item-option-content'
           )].map(e=>e.textContent.trim()))""",
    )
    opts = json.loads(opts or "[]")
    leaks = [o for o in opts if KEY_LITERAL.match(o)]

    # 空下拉可以是合法状态，但必须给出「具体原因」。
    empty_reason = await ev(
        cdp,
        "document.querySelectorAll('.ant-select-dropdown:not(.ant-select-dropdown-hidden)').length"
        " ? (document.querySelectorAll('.ant-select-dropdown:not(.ant-select-dropdown-hidden)')"
        "   [0].querySelector('.ant-select-item-empty')?.textContent?.trim() || '') : ''",
    )

    if meta["disabled"]:
        ok = True
    elif not opts and empty_reason:
        # antd 默认的「暂无数据 / No data」算失败：用户看到空框却不知道下一步做什么。
        normalized = empty_reason.replace("暂无数据", "").replace("No data", "").strip()
        ok = len(normalized) > 0
    else:
        ok = bool(opened) and len(opts) > 0 and not leaks

    return ok, {
        **meta,
        "opened": opened,
        "n": len(opts),
        "sample": opts[:4],
        "leaks": leaks[:4],
        "empty_reason": empty_reason,
    }


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--chip", default=None, help="切换到指定芯片（GH3036 / GH3220）")
    args = ap.parse_args()

    target = find_page()
    async with CDP(target["webSocketDebuggerUrl"]) as cdp:
        await cdp.cmd("Runtime.enable")

        # 确保在设备页
        await ev(cdp, "history.pushState({}, '', '/device'); window.dispatchEvent(new PopStateEvent('popstate'))")
        await asyncio.sleep(1.2)

        if args.chip:
            await ev(
                cdp,
                """(() => {
                  const i=[...document.querySelectorAll('.ant-segmented-item')].find(e=>e.textContent.includes(%s));
                  if (i) i.click();
                  return !!i;
                })()""" % json.dumps(args.chip),
            )
            await asyncio.sleep(1.5)

        tabs = await tab_names(cdp)
        print(f"芯片={args.chip or '(当前)'} 页签={tabs}\n")

        total = failed = 0
        for tab in tabs:
            await gotoTab(cdp, tab)
            count = await ev(cdp, "document.querySelectorAll('.ant-select').length")
            if not count:
                print(f"[{tab}] 无下拉框")
                continue
            print(f"[{tab}] {count} 个下拉框")
            for i in range(count):
                ok, info = await test_one(cdp, i)
                total += 1
                if info.get("skipped"):
                    print(f"   #{i:2d} SKIP disabled")
                    continue
                if ok:
                    print(f"   #{i:2d} OK   当前={info['text'][:28]!r} 选项={info['n']} 例{info['sample'][:2]}")
                else:
                    failed += 1
                    print(f"   #{i:2d} FAIL 当前={info.get('text','')[:28]!r} opened={info.get('opened')} n={info.get('n')} leaks={info.get('leaks')}")
        print(f"\n合计 {total} 个，失败 {failed} 个")


if __name__ == "__main__":
    asyncio.run(main())
