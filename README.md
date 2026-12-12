# asitop in Rust

[English](./Doc/README_EN.md)

面向 Apple Silicon Mac 的终端监控工具，基于 [asitop](https://github.com/tlkh/asitop) 的设计，用 Rust 和 Ratatui 实现。可查看 CPU 核心组及单核负载、GPU、ANE 功耗、内存、交换空间、网络和磁盘速率。

## 运行

在 macOS 上安装稳定版 Rust，在项目根目录执行以下命令。读取硬件计数器需要管理员权限，构建和测试可使用普通账户。

```bash
cargo build --locked --release
sudo ./target/release/asitop_in_rust --show-cores
```

也可以用 `cargo install --locked --path .` 安装。按 `q`、`Esc` 或 `Ctrl+C` 退出。

| 参数 | 默认值 | 作用 |
| --- | --- | --- |
| `--interval` | 2 | 采样间隔，单位秒，范围 1 到 2147483 |
| `--avg` | 30 | 功耗平均窗口，单位秒，范围 1 到 86400 |
| `--show-cores` | 关闭 | 在总览下显示单核负载，空间充足时同时显示频率和条形图 |
| `--max-count` | 0 | 每收到指定数量的样本后重启采集进程，0 关闭定期重启 |
| `--power-reference` | 按芯片系列估算 | 用逗号分隔的 CPU、GPU、ANE 参考功耗，单位瓦，例如 `40,35,8` |
| `--color` | 2 | 0 到 8 分别为黑、红、绿、黄、蓝、品红、青、白、浅品红 |

## 读数与布局

- 核心分组来自 `powermetrics`，同类集群合并。各组按有效单核负载取平均，缺少单核数据时才回退到集群读数。不同机型和系统版本提供的字段可能不同。
- 功耗优先使用样本的 `elapsed_ns`，缺失时用相邻时间戳差，首条用配置间隔。平均值按窗口内实际覆盖的时长加权，峰值覆盖本次会话。曲线最多保留 120 个点。
- `ref.` 表示相对参考功耗的比例。默认 CPU/GPU/ANE 参考值依次为基础款 25/25/8 W、Pro 45/45/8 W、Max 100/100/16 W、Ultra 150/150/16 W。这些是显示用估值，ANE 百分比不表示计算单元利用率。总功耗仅合计 CPU、GPU 和 ANE。
- 推荐从 80×24 开始。终端缩放时立即重排，空间不足会显示隐藏核心数。窗口小于 54×18 时仅显示摘要。
- 采集进程通过管道传输以 NUL 分隔的 plist，单条最多 1 MiB，队列最多两条。启动失败直接报告原因。运行中超过两倍采样间隔且至少 5 秒无数据，或子进程退出、记录损坏，界面会提示数据已过期，最多连续重试 3 次。

## 开发与验证

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --release benchmark -- --ignored --nocapture
```

[采集进程](src/sampler.rs)、[样本解析](src/powermetrics.rs)、[功耗统计](src/power.rs)、[应用状态](src/app.rs) 和 [终端布局](src/ui.rs) 分开维护。离线基准使用 [模拟样本](tests/fixtures/sample.plist) 回放 2 万次，测量解析和统计耗时，不包含真实硬件采集、终端输出或长期内存测试。

## 历史截图

以下是早期版本的预览和内存对比，当前布局及资源占用可能不同。

![默认视图](./IMG/IMG1.png)
![单核视图](./IMG/IMG2.png)
![早期 Rust 版本](./IMG/MEMRUST.png)
![原版 Python](./IMG/MEMPYTHON.png)
