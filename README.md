# syswatch

透明窗口写作应用（Windows MVP）。窗口背景可一键隐藏、文字透明度可调节，正文以 AES-256-GCM 加密后存入 SQLite。

## 功能（MVP）

- 透明无边框置顶窗口
- `F12` 一键背景显隐
- `Ctrl + 滚轮` 调节文字透明度
- 纯文本写作 + 实时字数统计（当前 / 目标）
- 正文 AES-256-GCM 加密存储（SQLite 单文件）
- 自动保存（输入停顿 600ms）

## 技术栈

- 前端：原生 HTML / CSS / JS（零 npm 依赖）
- 后端：Tauri v2 + Rust
- 存储：SQLite（rusqlite bundled）+ AES-256-GCM

## 环境要求

- Node.js 18+
- Rust stable（MSVC 工具链）
- Visual Studio 2022 Build Tools（C++ 工作负载，提供 link.exe）

## 运行

```powershell
cd src-tauri
cargo tauri dev
```

## 数据位置

应用数据目录（Windows）：`%APPDATA%\com.syswatch.app\`

- `novel.db` — 加密后的正文与设置
- `key.bin` — AES 密钥（首次运行自动生成）

> 注意：`key.bin` 已加入 .gitignore，切勿提交到仓库，否则加密形同虚设。

## 说明

当前为 MVP，仅支持单章节。章节树、设定集、云同步（内嵌 git）、TXT 导出为后续迭代。
