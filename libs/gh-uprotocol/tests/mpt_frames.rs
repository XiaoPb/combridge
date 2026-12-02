//! 验证 MPT 命令的帧编码与固件文档一致。
//!
//! 文档给出的参考帧（`MPT_FACTORY_TEST.md` 4.2 节）：
//!
//! ```text
//! TX: AA 11 10 01 07 C4          # 进产测
//! TX: AA 11 80 01 00 <crc>       # 启动 CHIP_INIT
//! TX: AA 11 81 00 <crc>          # 读结果
//! TX: AA 11 10 01 03 D8          # 退产测
//! ```
//!
//! 这组测试把「文档里能算出来的字节」逐条钉死，任何帧格式回归都会立刻失败。

use gh_uprotocol::cmd;
use gh_uprotocol::{mpt, Frame};

fn hex(frame: &Frame) -> String {
    frame
        .encode()
        .expect("应能编码")
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 文档明确给出 CRC 的两帧：进产测 `... 07 C4`、退产测 `... 03 D8`
#[test]
fn work_mode_frames_match_documented_bytes() {
    let enter = cmd::Request::mpt_work_mode(mpt::WORK_MODE_ENTER);
    let frame = Frame::new(enter.cmd, enter.payload);
    assert_eq!(
        hex(&frame),
        "AA 11 10 01 07 C4",
        "进产测帧与文档不一致（应为 AA 11 10 01 07 C4）"
    );

    let exit = cmd::Request::mpt_work_mode(mpt::WORK_MODE_EXIT);
    let frame = Frame::new(exit.cmd, exit.payload);
    assert_eq!(
        hex(&frame),
        "AA 11 10 01 03 D8",
        "退产测帧与文档不一致（应为 AA 11 10 01 03 D8）"
    );
}

/// `0x80` 启动单项：`AA 11 80 01 <item> <crc>`
#[test]
fn set_item_frame_layout() {
    for item in 0u8..=5 {
        let req = cmd::Request::mpt_set_item(item);
        let frame = Frame::new(req.cmd, req.payload);
        let bytes = frame.encode().expect("应能编码");
        assert_eq!(bytes.len(), 6, "MPT 帧应为 6 字节");
        assert_eq!(&bytes[0..2], &[0xAA, 0x11], "帧头");
        assert_eq!(bytes[2], 0x80, "命令码");
        assert_eq!(bytes[3], 0x01, "payload 长度 = 1");
        assert_eq!(bytes[4], item, "测项编号");
    }
}

/// `0x81`/`0x82`/`0x83` 必须带 1 字节占位：`AA 11 <cmd> 01 00 <crc>`
///
/// 固件 `gh3220_frame.c` 丢弃 `payload_len == 0` 的帧，真机实测：
/// `AA 11 81 00 <crc>` 无任何回包，`AA 11 81 01 00 <crc>` 正常返回。
#[test]
fn no_payload_commands_need_placeholder_byte() {
    for (req, expected_cmd) in [
        (cmd::Request::mpt_get_result(), 0x81u8),
        (cmd::Request::mpt_stop_item(), 0x82),
        (cmd::Request::mpt_get_status(), 0x83),
    ] {
        let frame = Frame::new(req.cmd, req.payload);
        let bytes = frame.encode().expect("应能编码");
        assert_eq!(bytes.len(), 6, "带占位字节时帧长 6");
        assert_eq!(bytes[2], expected_cmd);
        assert_eq!(bytes[3], 0x01, "payload 长度必须是 1，不能是 0");
        assert_eq!(bytes[4], 0x00, "占位字节内容固件不看");
    }
}

/// 文档示例的回包：`AA 11 81 04 00 01 01 00 <crc>`（item0，1 个值，值=1）
#[test]
fn documented_result_reply_parses() {
    // 按文档字节手工构造（CRC 由固件算，这里验证 payload 解析）
    let payload = [0x00u8, 0x01, 0x01, 0x00];
    let (item, values) = gh_uprotocol::cmd::parse_mpt_result(&payload).unwrap();
    assert_eq!(item, 0);
    assert_eq!(values, vec![1]);
}

/// 完整解码一条设备回帧（含帧头与 CRC）
#[test]
fn decode_full_reply_frame() {
    // AA 11 81 04 00 01 01 00 <crc> —— CRC 用协议自身的算法算，避免硬编码
    let payload = vec![0x00u8, 0x01, 0x01, 0x00];
    let frame = Frame::new(0x81, payload);
    let bytes = frame.encode().expect("应能编码");
    let decoded = Frame::decode(&bytes).expect("应能解码自己编的帧");
    assert_eq!(decoded.cmd, 0x81);
    let (item, values) = gh_uprotocol::cmd::parse_mpt_result(&decoded.payload).unwrap();
    assert_eq!((item, values), (0, vec![1]));
}

/// work_mode 的 1 字节格式与 SDK 的 5 字节格式必须区分开
///
/// 固件 MPT 只读 payload[0]，但用 5 字节格式会让固件收到多余字节。
/// 这两个构造函数不能混用。
#[test]
fn mpt_work_mode_differs_from_sdk_work_mode() {
    let mpt_req = cmd::Request::mpt_work_mode(mpt::WORK_MODE_ENTER);
    let sdk_req = cmd::Request::work_mode(2, 0x0000_0001);
    assert_eq!(mpt_req.payload, vec![0x07], "MPT 只用 1 字节");
    assert_eq!(sdk_req.payload.len(), 5, "SDK 格式是 5 字节");
    assert_ne!(mpt_req.payload, sdk_req.payload);
}
