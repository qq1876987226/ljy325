# 隐墨

透明窗口写作应用（Windows）。窗口背景可一键隐藏、文字透明度可调节，正文以 AES-256-GCM 加密后存入 SQLite。

包名 / 标识：`yinmo` / `com.yinmo.app`

## 功能

- 透明无边框置顶窗口
- `F12` 一键背景显隐
- `Ctrl + 滚轮` 调节文字透明度
- 纯文本写作 + 字数：本章 / 今日增量 / 日目标
- 多章节管理（新建、双击改名、删除）
- 正文 AES-256-GCM 加密存储（SQLite 单文件）
- 自动保存（停顿 600ms，切章/关窗/托盘退出前强制保存）
- 近 7 天码字增量、TXT 导出、Git 云同步（仅快进推送）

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

应用数据目录（Windows）：`%APPDATA%\com.yinmo.app\`

- `novel.db` — 加密后的正文与设置
> 注意：`key.bin` 已加入 .gitignore，切勿提交到仓库，否则加密形同虚设。

## 说明

- 关闭窗口会隐藏到托盘（双击托盘图标或菜单「显示」可再打开；托盘「退出」才会真正退出）
- Git 同步只向远程做快进推送，适合空仓库备份；远程若有别人提交需先自行处理

后续迭代：设定集。
