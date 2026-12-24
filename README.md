# WinRazer

Windows 11 上的 Razer 鼠标控制程序，移植自 [MacRazer](https://github.com/ljyxr/MacRazer)（Swift/IOKit），并仿照雷云 4 增加**游戏感知智能轮询**。目标是低开销、响应快、无内核驱动、无雷云常驻。

> 非官方项目，与 Razer Inc. 无关联，未获其授权或背书。协议实现继承 MacRazer / OpenRazer，采用 GPL-2.0-or-later。

## 运行原理

![WinRazer 运行原理图](docs/architecture.svg)

高清矢量版见 [`docs/architecture.svg`](docs/architecture.svg)：涵盖单 EXE 构建期嵌入、原生 Win32 窗口与 WebView2 按需释放、Axum 本地 REST、90B HID Feature Report 与 CRC、游戏感知智能轮询闭环，以及按设备隔离的配置与雷云官方图片同步。

## 功能

- **原生单文件桌面应用**：Leptos (WASM) 前端 + Axum 本地后端 + WebView2 原生窗口全部内嵌进一个 EXE，无地址栏、无控制台、带雷云官方图标，托盘双击/「主界面」唤起，关闭窗口隐藏到托盘，「退出」结束进程。
- **智能轮询**：空闲用设定的轮询率，命中游戏规则时自动切到该游戏的轮询率（最高 8000 Hz），游戏退出后恢复空闲值。进程名归一化匹配（自动去 `.exe`），编辑游戏规则即时保存。
- **灵敏度 / DPI**：雷云 4 风格档位表，支持「灵敏度等级」开关（关闭时硬件只保留 1 档）、点击数字编辑、上下键 ±50、X/Y 轴每档独立设置、服务端权威持久化与硬件同步防漂移。
- **设备状态与灯效**：电量与充电动画（与雷云 4 同款 SVG）、固件与序列号、有灯/无灯硬件自动探测（如 DeathAdder V3 Pro 无灯时自动隐藏灯效页）。
- **开机启动**：设置页单个开关，写 HKCU Run + 隐藏 VBS，启动后在后台运行、仅任务栏托盘显示，此时 **0 个 WebView2 进程**（约 30 MB）。
- **低内存设计**：WebView2 使用 `--single-process` 软件渲染，主界面仅 2 个 `msedgewebview2.exe`（约 238 MB）；隐藏到托盘即调用 `ICoreWebView2Controller::Close()` 释放 Chromium。
- **按设备隔离配置**：按 HID 序列号同步雷云官方设备图片与配置缓存，互不干扰。
- **命令行诊断**：`winrazer selftest`、`discover`、`--simulate` 全套模拟模式。

## 目录结构

```
winrazer/                 核心 Rust 库 + CLI
  src/protocol/           90B HID 报告、CRC、命令构造（class/id 移植自 MacRazer）
  src/transport/          Win32 SetupAPI + hid.dll 真机传输 / 内存模拟器
  src/controller.rs       MouseController 高层状态与读写
  src/smart_poll/         游戏感知轮询状态机与进程检测
  src/config.rs / device_store.rs / startup.rs / tray.rs
winrazer-gui/             单 EXE 桌面应用（Cargo workspace）
  api-types/              前后端共享 serde DTO（wasm32 + native）
  ui/                     Leptos 0.6 CSR 前端、样式与 SVG 资源；ui/dist 为 trunk 产物
  server/                 Axum REST + 内存静态资源嵌入 + Win32/WebView2 原生窗口
  start-gui.bat           一键构建与运行
reference/MacRazer        原项目参考
winrazer-hypershift-report.html   雷云 4 标准层 / Hypershift 差异分析与决策报告
```

> 全部自研源码（核心 HID 库、API DTO、桌面窗口/托盘、Axum 服务端、Leptos 前端与样式）均带逐行中文注释，便于对照协议与运行原理图阅读。

## 构建

环境：Windows 11 + Rust `stable-x86_64-pc-windows-gnu` + trunk（wasm32-unknown-unknown）。GNU 链接时需要把 Rust sysroot 的 self-contained 库加入 `LIBRARY_PATH`。

```powershell
cd winrazer-gui
.\start-gui.bat                 # 构建 UI + 后端并启动（真机）
.\start-gui.bat --simulate      # 模拟模式，无需硬件
```

手动构建单文件桌面应用：

```powershell
cd winrazer-gui\ui
trunk build --release
cd ..
$env:LIBRARY_PATH = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
cargo build --release -p winrazer-server
# 产物：winrazer-gui\target\release\winrazer-server.exe（可重命名为 WinRazer.exe）
```

`server/build.rs` 在编译期把 `ui/dist` 的文本/JS/WASM 预压缩后连同图片、`WebView2Loader.dll`、雷云图标一起嵌入 EXE，运行时无需外部 `static/` 或 `ui/dist/`。依赖系统自带 WebView2 Runtime；若目标机器 GPU 驱动受限，可用环境变量覆盖启动参数：

```powershell
$env:WINRAZER_WEBVIEW_ARGS = "--no-sandbox --disable-gpu-sandbox --use-angle=swiftshader --disable-features=Vulkan"
```

核心库诊断工具：

```powershell
cd winrazer
cargo build --release
.\target\release\winrazer.exe selftest
.\target\release\winrazer.exe discover
```

## 使用

- 默认启动：显示原生窗口；点窗口 `X` 隐藏到托盘，托盘双击或右键「主界面」恢复，右键「退出」结束。
- 后台启动：`WinRazer.exe --tray --no-browser`，仅托盘图标，不创建 WebView2 进程。
- 模拟模式：`WinRazer.exe --simulate`，端口默认 `8731`（仅绑定 `127.0.0.1`）。
- 本地服务提供 REST API（`/api/status`、`/api/settings`、`/api/dpi`、`/api/polling`、`/api/smart-poll/*` 等），响应格式 `{ok, data?, error?}`。

## 验证状态

- 真机 `Razer DeathAdder V3 Pro`（PID `0x00c1`）：HID 通信、DPI 档位与 X/Y、轮询率（classic → rate2 自动回退至 4000 Hz）、电量与充电状态、智能轮询切换与恢复均通过。
- 模拟模式：`selftest`、设置读写、DPI/轮询/灯效写入回读均通过。
- 单 EXE 桌面窗口：导航、渲染、窗口样式、托盘交互、3 轮隐藏释放/恢复重建循环均通过。

## 许可

GPL-2.0-or-later，详见 [LICENSE](LICENSE)。
