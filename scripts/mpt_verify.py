#!/usr/bin/env python3
"""GH3220 MCU 产测（MPT）验证脚本。

依据固件文档 `app_cardiff_a/docs/MPT_FACTORY_TEST.md`：
  TX: AA 11 10 01 07 C4          进产测
  TX: AA 11 80 01 <item> <crc>   启动单项
  TX: AA 11 81 00 <crc>          读结果
  TX: AA 11 10 01 03 D8          退产测

用法: python mpt_verify.py [--items 0,1,2] [--addr AA:BB:...]
"""
import argparse
import asyncio
import sys

from bleak import BleakClient, BleakScanner

DEVICE_NAME = "GH3220_Nordic"
# Goodix 数据服务：写 0x20000004 / 通知 0x20000003
# 注意：README 写的是 00000004-... 与 00000003-...
CHR_WRITE = "00000004-0000-1000-8000-00805f9b34fb"
CHR_NOTIFY = "00000003-0000-1000-8000-00805f9b34fb"

ENTER = bytes([0xAA, 0x11, 0x10, 0x01, 0x07, 0xC4])
EXIT = bytes([0xAA, 0x11, 0x10, 0x01, 0x03, 0xD8])

ITEM_NAMES = {
    0: "CHIP_INIT",
    1: "CHIP_UID",
    2: "BASE_NOISE",
    3: "PPG_NOISE",
    4: "LPCTR",
    5: "LPLCTR",
}
# 固件自报采样时长（秒）
ITEM_DURATION = {0: 0, 1: 0, 2: 3.0, 3: 3.0, 4: 1.5, 5: 1.5}


def crc8(data: bytes) -> int:
    """与固件一致的 CRC8：poly=0x07, **init=0xFF**, 无反射, 无 xorout。

    固件 `gh3220_mpt_platform.c::mpt_crc8()` 用查表法，初值 0xFF：
        uint8_t crc = 0xFF;
        while (n--) crc = crc8_tab[crc ^ *d++];

    已用设备实回帧验证：AA 11 80 01 00 -> 0x78；
    与文档 AA 11 10 01 07 -> 0xC4、AA 11 10 01 03 -> 0xD8 一致。
    """
    crc = 0xFF
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xFF if crc & 0x80 else (crc << 1) & 0xFF
    return crc


def build_frame(cmd: int, payload: bytes = b"") -> bytes:
    """AA 11 <cmd> <len> <payload> <crc8>

    CRC 覆盖范围：AA 11 cmd len payload（与固件 PacketFormat 一致）。
    """
    body = bytes([0xAA, 0x11, cmd, len(payload)]) + payload
    return body + bytes([crc8(body)])


class MptClient:
    def __init__(self, client: BleakClient):
        self.client = client
        self.buffer = bytearray()
        self.frames: asyncio.Queue = asyncio.Queue()

    def on_notify(self, _handle, data: bytearray):
        self.buffer.extend(data)
        # 拆帧：AA 11 <cmd> <len> <payload> <crc>
        while len(self.buffer) >= 5:
            if self.buffer[0] != 0xAA or self.buffer[1] != 0x11:
                self.buffer.pop(0)
                continue
            length = self.buffer[3]
            total = 4 + length + 1
            if len(self.buffer) < total:
                return  # 等更多数据
            frame = bytes(self.buffer[:total])
            del self.buffer[:total]
            crc_ok = frame[-1] == crc8(frame[:-1])
            self.frames.put_nowait((frame, crc_ok))

    async def send(self, frame: bytes, expect_reply: bool, timeout: float = 2.0,
                   want_cmd: int = None):
        """发送并等待**指定命令码**的回包。
        设备在产测模式下仍会推 0x0B 业务数据帧，必须按 cmd 过滤，
        否则会把数据帧误当成回包。
        """
        target = want_cmd if want_cmd is not None else frame[2]
        # 清掉陈旧帧
        while not self.frames.empty():
            self.frames.get_nowait()
        await self.client.write_gatt_char(CHR_WRITE, frame, response=False)
        if not expect_reply:
            return None
        deadline = asyncio.get_event_loop().time() + timeout
        while True:
            remain = deadline - asyncio.get_event_loop().time()
            if remain <= 0:
                return None
            try:
                reply, crc_ok = await asyncio.wait_for(self.frames.get(), remain)
            except asyncio.TimeoutError:
                return None
            if reply[2] != target:
                continue  # 业务数据帧，跳过
            if not crc_ok:
                print(f"  ! 回包 CRC 校验失败: {reply.hex(' ').upper()}")
            return reply

    async def get_status(self):
        reply = await self.send(build_frame(0x83), expect_reply=True, timeout=2.0, want_cmd=0x83)
        if reply is None or len(reply) < 7:
            return None
        return reply[4], reply[5]

    async def run_item(self, item: int):
        print(f"\n--- item {item} ({ITEM_NAMES.get(item, '?')}) ---")

        # 1) 启动
        reply = await self.send(build_frame(0x80, bytes([item])), expect_reply=True, want_cmd=0x80)
        if reply is None:
            print("  ! 启动无回包")
            return None
        status = reply[4]
        print(f"  SET_ITEM -> status={status}")
        if status != 0:
            print("  ! 固件拒绝启动（上一项可能仍在执行）")
            return None

        # 2) 等固件自采样
        duration = ITEM_DURATION.get(item, 0)
        if duration > 0:
            print(f"  等待采样 {duration}s ...")
            await asyncio.sleep(duration + 0.3)

        # 3) 轮询状态直到 running=0（瞬时项也要等，否则下一项会被拒绝 status=1）
        idle = False
        for _ in range(50):
            st = await self.get_status()
            if st is None:
                print("  ! 状态查询无回包，跳过轮询")
                break
            _cur_item, running = st
            if not running:
                idle = True
                break
            await asyncio.sleep(0.1)
        if not idle:
            print("  ! 轮询超时，上一项可能仍在运行")

        # 4) 读结果
        reply = await self.send(build_frame(0x81), expect_reply=True, want_cmd=0x81)
        if reply is None:
            print("  ! 结果无回包")
            return None

        payload = reply[4:-1]
        if len(payload) < 2:
            print(f"  ! 结果 payload 过短: {payload.hex(' ')}")
            return None
        r_item, n = payload[0], payload[1]
        values = [
            int.from_bytes(payload[2 + i * 2 : 4 + i * 2], "little") for i in range(n)
        ]
        if len(values) < n:
            print(f"  ! 结果被截断（声明 {n} 个，实际 {len(values)}）")

        print(f"  item={r_item} n={n}")
        print(f"  values={values}")
        return r_item, values


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--items", default="0,1,2")
    ap.add_argument("--addr", default=None)
    ap.add_argument("--scan-timeout", type=float, default=12.0)
    args = ap.parse_args()

    items = [int(x) for x in args.items.split(",") if x.strip()]

    addr = args.addr
    if not addr:
        print(f"扫描 {DEVICE_NAME} ...")
        device = await BleakScanner.find_device_by_name(
            DEVICE_NAME, timeout=args.scan_timeout
        )
        if device is None:
            print(f"! 未找到 {DEVICE_NAME}")
            return 1
        addr = device.address
        print(f"找到 {device.name} @ {addr}")

    async with BleakClient(addr, timeout=20.0) as client:
        print(f"已连接，MTU/服务发现中 ...")
        mpt = MptClient(client)
        await client.start_notify(CHR_NOTIFY, mpt.on_notify)
        print("已订阅通知")

        print("\n=== 进入产测模式 ===")
        await mpt.send(ENTER, expect_reply=False)
        await asyncio.sleep(0.3)

        results = {}
        try:
            for item in items:
                r = await mpt.run_item(item)
                if r:
                    results[item] = r
        finally:
            print("\n=== 退出产测模式 ===")
            await mpt.send(EXIT, expect_reply=False)
            await asyncio.sleep(0.2)
            try:
                await client.stop_notify(CHR_NOTIFY)
            except Exception:
                pass

        print("\n==== 汇总 ====")
        for item, (r_item, values) in sorted(results.items()):
            print(f"  item {item} ({ITEM_NAMES.get(item, '?')}) n={len(values)}: {values}")

        # 与文档实测参考值对照
        checks = {
            0: "应返回 [1]（SDK 初始化成功）",
            1: f"应为 16 个值，前 3 个是 product H/L + chip id（文档参考 769/513/18）",
            2: "应为 4 个通道，量级约 40µV",
        }
        print("\n==== 期望 ====")
        for item, hint in checks.items():
            if item in results:
                print(f"  item {item}: {hint}")

        return 0 if results else 2


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
