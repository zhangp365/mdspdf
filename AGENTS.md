
# 方案要求
    方案使用中文
    写清晰易懂，高可读方案

# 代码架构
    优先使用 Newtype。
    避免不必要的 Arc，优先通过数据结构设计减少共享所有权。
    在线程之间共享数据时，优先考虑 Channel。
    使用 Trait 和类型系统表达抽象。
    避免在高频循环中进行不必要的堆内存分配。

# git
    git commit 用英文

# CI

- Rust 改动提交前，用 `rust-toolchain.toml` 固定的工具链执行 `cargo fmt --all -- --check`。严格 Clippy 要跑两遍。用 `cargo clippy --locked --workspace --all-targets -- -D warnings` 检查默认配置，再在 `--` 前加 
