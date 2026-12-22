# OpenWrt 硬件目录

[English](README.md) | **简体中文**

使用 Rust CLI 从 OpenWrt 官方硬件列表（`toh.json`）、版本清单（`.versions.json`）与源码仓库提取活跃设备数据，并注入 `template.html` 发布到 GitHub Pages。

在线站点：https://ericclose.github.io/openwrt-devices（由 GitHub Actions 在每周一 UTC 00:00 自动构建更新）。

## 构建流程

- **`openwrt-devices sync`**：通过 `ureq` 拉取 `downloads.openwrt.org/.versions.json` 与 `openwrt.org/toh.json`，动态确定当前维护的版本下限，并调用系统 `git` 浅克隆 `openwrt/openwrt`（活跃稳定分支与 `main`）及 `openwrt/firmware_qca-wireless`。
- **`openwrt-devices build`**：以 `toh.json` 的 74 个标准字段为主，使用 `rayon` 并行解析 OpenWrt 源码中的 `Makefile`、`DTS` 设备树、`02_network` 配置和 Qualcomm BDF 校准文件，生成 `openwrt_devices.json`。自动过滤已停止维护的旧设备，并补充源码中存在但尚未录入 ToH 的活跃设备。
- **`openwrt-devices export`**：将 `openwrt_devices.json` 注入 `template.html` 生成单文件 `openwrt_devices.html`（默认英语与暗色主题，支持亮/暗切换、中英文切换与移动端布局）。

## 页面功能

- 支持按 Wi-Fi 世代、SoC 平台、以太网速率、OpenWrt 版本、内存容量、厂商与关键词组合筛选。
- 支持将当前筛选结果导出为 CSV 或 JSON。
- 点击任意设备可查看规格概览、固件下载链接、可检索的 74 项 ToH 参数表及原始 JSON 数据。

## 目录结构

```text
openwrt-devices/
├── .github/workflows/deploy-pages.yml  # 每周一 UTC 00:00 构建并部署到 GitHub Pages
├── Cargo.toml                          # Rust 工程配置与依赖声明
├── src/
│   ├── main.rs                         # CLI 入口（sync / build / export / all）
│   ├── sync.rs                         # 同步上游仓库、versions.json 与 toh.json
│   ├── catalog.rs                      # 并行解析源码与 ToH 合并构建
│   └── export.rs                       # 生成单文件 HTML 页面
├── template.html                       # 静态页面模板（默认英语、暗色主题）
├── tests/properties.rs                 # 属性测试与数据不变量校验
├── GLOSSARY.md                         # 领域术语表
└── docs/adr/                           # 架构决策记录
```

## 本地构建与测试

```bash
# 同步官方数据源并构建 JSON 与 HTML
cargo run --release -- all

# 使用本地缓存重新构建
cargo run --release -- all --skip-sync

# 仅检查上游仓库与缓存状态
cargo run --release -- sync --check-only

# 运行属性与不变量测试
cargo test --release
```
