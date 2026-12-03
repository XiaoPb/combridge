# GH3220 本地产测契约对齐与清理计划

## 目标与边界
保留当前 feature HEAD 上十个未提交文件的本地产测功能意图，以用户提供的已合并固件最终契约为规格。仅修改上位机 GH3220 和相关前端显示/测试，不改固件、SDK、通用 factory 或寄存器表。不合并 PR。

## 实施顺序与验收
1. MPT 请求与结果：WORK_MODE/SET/STOP 严格校验 ACK；移除静默探测和泄漏；等待使用绝对期限并检查取消；即时项无固定两秒等待；结果必须匹配当前测项与完整数量。验证：MPT 回归测试（拒绝、空 ACK、超时、取消、旧结果、数量）。
2. 生命周期与会话：进入状态保持到退出成功，退出失败保留兜底；每轮绑定连接会话，断连关闭 pending，旧 ACK/结果不能进入新轮；清理过时 protocol_work/无帧归因。验证：Session/factory 失败和重连回归。
3. 前端：保留 MCU 免 ini 功能，清理误导文案，UID 使用显式格式；保护异步验证/结果归属。验证：Vitest 相关组件/API 测试。
4. 综合验证与独立审查：cargo test、相关 Rust 格式检查，npm test、npx tsc --noEmit、npm run build；独立审查完整 diff 后处理有效问题，重跑受影响检查。
5. 提交推送和 PR：中文 conventional commits，base=feat/device-unified-ui；确认 PR 仅含本次修改，报告 hash、URL、验证限制，暂不合并。

## 项目与命令
Rust/Tauri 后端位于 src-tauri/src/gh3220，测试遵循现有 #[cfg(test)] 模式。React/TypeScript 前端使用 Vitest。沿用现有 Rust/TS 风格，不添加依赖。
后端：cd src-tauri && /home/xiaopb/.cargo/bin/cargo test
前端：npm test；npx tsc --noEmit；npm run build

## 风险与策略
UProtocol 响应无请求序号：超时后不能把迟到同命令响应认作新请求，必须关闭有歧义的会话；每轮固定会话，禁止跨重连继续。
没有授权外硬件操作：本次软件回归不能替代与清理后默认固件的真机十轮验证。

## 完成记录
- 原始基线：507afd8；相对 origin/master 领先 47 个提交；原十个未提交文件均保留功能意图。
- 后端提交：3dd8e21；前端提交：bb81013。
- PR：https://github.com/XiaoPb/combridge/pull/3；head=fix/gh3220-local-factory，base=feat/device-unified-ui，暂不合并。
- 原始 cargo test：462 个单元测试和 10 个集成测试通过。
- 最终 cargo test：484 个单元测试和 10 个集成测试通过，已有真机 BLE 测试 1 项 ignored；GH3220 定向 75 项通过。
- npm test：43 文件、380 测试通过；npx tsc --noEmit、npm run build 通过。
- cargo clippy --tests、GH3220 模块及新增 Rust 测试的 rustfmt --check、git diff --check 通过。Clippy 仍有其他既有代码警告。
- 独立审查发现退出补救后台发送可能打断下一轮、目录与 YAML 对话框交错可能安装旧校验报告；均补回归、修复并复审关闭。无未决阻断发现。
- 最终契约要求结果数量依次为 1/16/4/24/24/24；采样 n=0 表示统计窗口未完成，不能仅据此断言没有帧或硬件故障。ACK 表示生命周期操作完成，不再额外探测静默行为。
- 由于协议响应无序号，未确认请求会隔离相应 CMD，并仅允许协调的 STOP/EXIT 恢复；未确认退出只尽力发送，不宣称恢复成功，重试前应断开重连。
- 未进行真机、清理后默认固件重新烧录十轮验证或真实 Tauri 窗口人工验证；未验证完整 Tauri 安装包构建。回归对端为本机回环 TCP，前端组件使用 happy-dom。
