"""在真实 WebView2 里验证标题栏页签在不同窗口宽度下都可见、可点击。

jsdom 没有排版引擎，flex 收缩/溢出裁剪只有真实浏览器能验证，
因此本脚本作为 `DeviceTitleTabs.test.ts` 的补充。

用法:
    python scripts/verify_tabbar.py
    python scripts/verify_tabbar.py --chip GH3036

判定：把每个页签 scrollIntoView 后，用 elementFromPoint 检查它中心点
是否真的命中自己（而不是被 .title-bar-right 等元素盖住）。
"""
import argparse
import asyncio
import json
import sys

sys.path.insert(0, "scripts")
from cdp import CDP, find_page  # noqa: E402

WIDTHS = [1280, 1100, 1035, 900, 820, 800]

PROBE = """(() => {
  const win = innerWidth;
  const cont = document.querySelector('[role="tablist"]');
  if (!cont) return JSON.stringify({win, error: 'no tablist'});
  const tabs = [...cont.querySelectorAll('[role="tab"]')];
  const unreachable = [];
  for (const el of tabs) {
    el.scrollIntoView({block: 'nearest', inline: 'nearest'});
    const r = el.getBoundingClientRect();
    const cx = r.x + r.width / 2;
    const hit = (cx > 0 && cx < win)
      ? document.elementFromPoint(cx, r.y + r.height / 2)
      : null;
    if (!(hit && (el === hit || el.contains(hit)))) unreachable.push(el.textContent.trim());
  }
  return JSON.stringify({
    win,
    tabs: tabs.length,
    tablistW: Math.round(cont.getBoundingClientRect().width),
    scrollable: cont.scrollWidth > cont.clientWidth + 1,
    unreachable,
  });
})()"""


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--chip", default="GH3220")
    args = ap.parse_args()

    target = find_page()
    failed = 0
    async with CDP(target["webSocketDebuggerUrl"]) as cdp:
        await cdp.cmd("Runtime.enable")
        await cdp.cmd("Page.enable")
        await cdp.cmd(
            "Runtime.evaluate",
            expression="(() => { history.pushState({}, '', '/device?chip=gh3220');"
            " window.dispatchEvent(new PopStateEvent('popstate')); })()",
        )
        await asyncio.sleep(2)

        # 切到指定芯片
        await cdp.cmd(
            "Runtime.evaluate",
            expression=(
                "(() => { const i=[...document.querySelectorAll('.ant-segmented-item')]"
                f".find(e=>e.textContent.includes({json.dumps(args.chip)})); if(i) i.click(); }})()"
            ),
        )
        await asyncio.sleep(1.5)

        for width in WIDTHS:
            await cdp.cmd(
                "Emulation.setDeviceMetricsOverride",
                width=width,
                height=700,
                deviceScaleFactor=1,
                mobile=False,
            )
            await asyncio.sleep(0.9)
            result = await cdp.cmd(
                "Runtime.evaluate", expression=PROBE, returnByValue=True, awaitPromise=True
            )
            data = json.loads(result.get("result", {}).get("value") or "{}")
            bad = data.get("unreachable", [])
            if bad:
                failed += 1
            print(
                ("OK   " if not bad else "FAIL ")
                + f"win={data.get('win'):4d} tabs={data.get('tabs')} "
                f"tablistW={data.get('tablistW')} scroll={data.get('scrollable')} "
                f"unreachable={bad}"
            )

    print(f"\n失败宽度数: {failed}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
