"""ComBridge MCP 的最小客户端：扫描 BLE / 连接 / 读 GH3220 状态。"""
import json
import sys
import urllib.error
import urllib.request

ENDPOINT = "http://127.0.0.1:47821/mcp"
TOKEN = "2b4e26cacda846129b0534b15e9a30bfb6705266d34840f893d900aeab0c2a44"
SID = {}


def post(payload):
    req = urllib.request.Request(ENDPOINT, data=json.dumps(payload).encode(), method="POST")
    req.add_header("Authorization", f"Bearer {TOKEN}")
    req.add_header("Content-Type", "application/json")
    req.add_header("Accept", "application/json, text/event-stream")
    if "id" in SID:
        req.add_header("mcp-session-id", SID["id"])
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            if "mcp-session-id" in r.headers:
                SID["id"] = r.headers["mcp-session-id"]
            return r.read().decode()
    except urllib.error.HTTPError as e:
        return f"HTTP {e.code}: {e.read().decode()[:500]}"


def parse(raw):
    """从 SSE 流里取出 result / error。"""
    result = None
    for line in raw.splitlines():
        if not line.startswith("data: {"):
            continue
        try:
            j = json.loads(line[6:])
        except json.JSONDecodeError:
            continue
        if "result" in j:
            result = j["result"]
    return result


def init():
    post({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2024-11-05", "capabilities": {},
        "clientInfo": {"name": "dsh", "version": "1.0"}}})
    post({"jsonrpc": "2.0", "method": "notifications/initialized"})


def call(name, arguments):
    raw = post({"jsonrpc": "2.0", "id": 10, "method": "tools/call",
                "params": {"name": name, "arguments": arguments}})
    res = parse(raw)
    if res is None:
        return {"_raw": raw[:800]}
    if res.get("isError"):
        return {"_isError": True, "content": res.get("content")}
    # structuredContent 优先，其次 content[0].text 里的 JSON
    if "structuredContent" in res:
        return res["structuredContent"]
    for item in res.get("content", []):
        if item.get("type") == "text":
            try:
                return json.loads(item["text"])
            except json.JSONDecodeError:
                return {"text": item["text"]}
    return res


if __name__ == "__main__":
    init()
    cmd = sys.argv[1] if len(sys.argv) > 1 else "scan"
    if cmd == "scan":
        out = call("combridge_ble_scan", {"duration_ms": 8000})
        print(json.dumps(out, ensure_ascii=False, indent=2)[:6000])
    elif cmd == "status":
        print(json.dumps(call("combridge_gh3220", {"action": "status"}),
                         ensure_ascii=False, indent=2)[:4000])
    elif cmd == "devices":
        print(json.dumps(call("combridge_devices", {}), ensure_ascii=False, indent=2)[:4000])
    elif len(sys.argv) > 2:
        print(json.dumps(call(sys.argv[1], json.loads(sys.argv[2])),
                         ensure_ascii=False, indent=2)[:6000])
    else:
        print(json.dumps(call(sys.argv[1], {}), ensure_ascii=False, indent=2)[:6000])
