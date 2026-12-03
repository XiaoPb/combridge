"""在真实 UI 上验证设备页：芯片切换 + 页签切换 + i18n 字面量泄漏。

用法: python scripts/verify_device_ui.py
"""
import asyncio
import json
import sys

sys.path.insert(0, "scripts")
from cdp import CDP, find_page  # noqa: E402


async def ev(cdp, js):
    res = await cdp.cmd("Runtime.evaluate", expression=js, returnByValue=True, awaitPromise=True)
    return res.get("result", {}).get("value")


async def main():
    target = find_page()
    async with CDP(target["webSocketDebuggerUrl"]) as cdp:
        await cdp.cmd("Runtime.enable")

        # 1) 进入设备页
        await ev(cdp, "location.hash=''; history.pushState({}, '', '/device'); window.dispatchEvent(new PopStateEvent('popstate'))")
        await asyncio.sleep(1.5)
        print("URL:", await ev(cdp, "location.href"))

        # 2) 读取标题栏：芯片切换器 + 页签
        state = await ev(cdp, """(() => {
          const tabs = [...document.querySelectorAll('[role="tab"]')].map(el => ({
            text: el.textContent.trim(), selected: el.getAttribute('aria-selected')
          }));
          const chips = [...document.querySelectorAll('.ant-segmented-item')].map(el => el.textContent.trim());
          return JSON.stringify({chips, tabs, contentLen: document.body.innerText.length});
        })()""")
        print("初始:", state)

        # 3) 切到 GH3220
        await ev(cdp, """(() => {
          const items = [...document.querySelectorAll('.ant-segmented-item')];
          const t = items.find(el => el.textContent.includes('GH3220'));
          if (t) t.querySelector('label,div') ? t.querySelector('label,div').click() : t.click();
          return !!t;
        })()""")
        await asyncio.sleep(1.2)
        print("切 GH3220 后 URL:", await ev(cdp, "location.href"))
        print("切 GH3220 后:", await ev(cdp, """(() => {
          const tabs = [...document.querySelectorAll('[role="tab"]')].map(el => ({
            text: el.textContent.trim(), selected: el.getAttribute('aria-selected')
          }));
          return JSON.stringify({tabs});
        })()"""))

        # 4) 逐个点页签，记录内容首段是否变化
        for label in ["监控", "版本", "配置", "产测", "调试"]:
            clicked = await ev(cdp, f"""(() => {{
              const tabs = [...document.querySelectorAll('[role="tab"]')];
              const t = tabs.find(el => el.textContent.includes({json.dumps(label)}));
              if (!t) return false;
              t.click();
              return true;
            }})()""")
            await asyncio.sleep(0.9)
            active = await ev(cdp, """(() => {
              const t = [...document.querySelectorAll('[role="tab"]')].find(el => el.getAttribute('aria-selected') === 'true');
              const cards = [...document.querySelectorAll('.ant-card-head-title')].map(e=>e.textContent.trim()).slice(0,3);
              return JSON.stringify({active: t ? t.textContent.trim() : null, cards});
            })()""")
            print(f"  点[{label}] clicked={clicked} -> {active}")

        # 5) 检查可见文本里是否残留 i18n key 字面量
        leaks = await ev(cdp, r"""(() => {
          const txt = document.body.innerText;
          const re = /\b(modules|tabs|monitor|metrics|debug|factory|version|channel|config|commands)\.[a-zA-Z0-9_]+(\.[a-zA-Z0-9_]+)?/g;
          const hits = [...new Set(txt.match(re) || [])];
          return JSON.stringify(hits.slice(0, 20));
        })()""")
        print("疑似 key 泄漏:", leaks)

        await cdp.cmd("Page.enable")
        shot = await cdp.cmd("Page.captureScreenshot", format="png")
        import base64
        with open("scripts/_device_ui.png", "wb") as fh:
            fh.write(base64.b64decode(shot["data"]))
        print("screenshot -> scripts/_device_ui.png")


if __name__ == "__main__":
    asyncio.run(main())
