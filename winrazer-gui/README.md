# WinRazer Desktop GUI

单文件原生桌面应用：Leptos 0.6 CSR (WASM) 前端 + Axum 本地后端 + WebView2 原生窗口，全部内嵌在一个 EXE 中。完整项目说明见仓库根目录 [README.md](../README.md)。

## 架构

```
Win32 原生窗口 (WinRazerDesktopApp, WebView2 按需创建/隐藏即释放)
   │  内嵌 Leptos UI (WASM, gzip 预压缩)
   │  REST over 127.0.0.1:8731
   ▼
Axum server  ──► MouseController ──► Windows HID (真机 / 模拟器)
   │                    │
   └── SmartPollingEngine (每秒轻量进程扫描，仅状态切换才写 HID)
```

- `ui/` — Leptos 0.6 CSR 应用（概述 / DPI / 轮询率 / 灯效 / 自定义按键 / 设置）；`ui/dist/` 为 trunk 构建产物，`server/build.rs` 编译期将其嵌入 EXE。
- `server/` — Axum REST API + 内存静态资源服务 + 原生窗口与托盘联动（`desktop.rs`、`tray.rs`、`embedded.rs`）。
- `api-types/` — 前后端共享的纯 serde DTO（可同时编译到 wasm32 与 native）。

### 灯效硬件适配

连接时通过读取亮度命令（`0x0F/0x84`）探测硬件是否带 LED：
- **有灯设备**：显示「灯效」面板与亮度信息，写入正常。
- **无灯设备**（如 DeathAdder V3 Pro）：`has_lighting=false`，GUI 自动隐藏「灯效」标签页和概览里的亮度行，灯效 API 返回 `NotSupported`，应用配置档时自动跳过灯效。

## 启动

```powershell
.\start-gui.bat              # 真机模式，构建并启动原生窗口
.\start-gui.bat --simulate   # 模拟模式（无需硬件）

# 已编译的单 EXE
WinRazer.exe                 # 显示原生窗口
WinRazer.exe --tray --no-browser   # 仅后台托盘，0 个 WebView2 进程
WinRazer.exe --simulate --port 8731
```

点窗口 `X` 隐藏到托盘并释放 WebView2；托盘双击或右键「主界面」重建并聚焦窗口；右键「退出」结束进程。默认端口 `8731`，仅绑定 `127.0.0.1`。

## REST API

| 方法 | 路径 | 说明 |
|------|------|------|
| GET | `/api/status` | 设备快照（电量/轮询/DPI/灯效/智能状态） |
| GET/PUT | `/api/settings` | 主题、后台运行、低电量提醒与智能轮询配置（开机启动统一由 WinHub 管理） |
| POST | `/api/polling` | 设置轮询率 `{hz}` |
| POST | `/api/dpi` | 写入 DPI 档位 `{stages_x, stages_y, active, levels_enabled, xy_y_saved}` |
| POST | `/api/dpi/cycle` | 切换下一档 |
| POST | `/api/lighting` | 灯效 `{effect, color, brightness}` |
| POST | `/api/brightness` | 亮度 `{percent}` |
| GET/POST/PUT/DELETE | `/api/smart-poll/*` | 智能轮询开关、空闲率、扫描配置与游戏规则 |
| POST | `/api/games/inspect` | 按路径读取 exe 名称与图标 |
| POST | `/api/games/inspect_upload` | 接收系统文件框选中的 exe 数据并读取名称与图标 |
| GET/POST | `/api/device-mode` | 读取/设置设备模式 |
| GET | `/api/profiles` | 配置档列表 |
| POST | `/api/profiles/apply` | 应用配置档 `{name}` |
| POST | `/api/refresh` | 重新读取设备 |
| GET | `/api/discover` | 枚举 HID 设备 |

所有响应统一为 `{ok, data?, error?}`。

## 构建说明

沿用 GNU 工具链方案（见 `rust-toolchain.toml`）：`stable-x86_64-pc-windows-gnu`，链接时需把 Rust sysroot 的 `self-contained` 目录加入 `LIBRARY_PATH`；`ui/Cargo.toml` 显式约束 `syn = "=2.0.119"` 且启用 `visit-mut`，以兼容 leptos_macro 0.6。

WebView2 默认参数：`--no-sandbox --disable-gpu-sandbox --use-angle=swiftshader --disable-features=Vulkan --single-process`（软件渲染适配驱动受限环境，单进程把 Chromium 合并为 2 个进程）。可用环境变量 `WINRAZER_WEBVIEW_ARGS` / `WINRAZER_WEBVIEW_PROFILE` 覆盖。
