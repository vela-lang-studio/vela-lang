# 从 Vela 迁移到 Xeno

当前语言名为 Xeno，命令名为 `xeno`。旧 Git 提交、上游仓库地址、版权主体和历史测量原件保持原样。下列步骤适用于更名前的项目，已有的普通程序语法无需修改。

1. 在新版本仓库中运行 `cargo build --locked --release`，用 `target/release/xeno --version` 确认使用了预期的种子。
2. 将每个包和本地版本库的 `Vela.toml`、`Vela.lock` 改为 `Xeno.toml`、`Xeno.lock`，将 `src/`、`tests/` 和独立文件中的 `.vela` 后缀改为 `.xeno`。已有同名文件时先核对内容。构建输出也会保护新旧文件名，防止用 `-o` 覆盖迁移中的清单、锁或源码。包名、函数名和公开 C 符号由用户定义，无须全局替换。
3. 使用 `xeno tree --locked --offline` 和 `xeno build --locked --offline` 检验迁移。锁格式仍为 1，版本库摘要取清单与源码的实际内容。仅改文件名时保留锁内容。若同时改了内容，先审查变化再显式更新锁。
4. 把构建脚本中的 `VELA`、`VELA_CACHE_DIR` 改为 `XENO`、`XENO_CACHE_DIR`。默认项目输出目录为 `.xeno/`，默认用户缓存为 `$XDG_CACHE_HOME/xeno` 或 `$HOME/.cache/xeno`。旧缓存不会自动载入。新旧工具产生的缓存应使用不同目录。

## 跨语言产物

- 重新生成原生头文件、对象和所有依赖内部运行时的代码。内部 C 名称的保留前缀改为 `xeno_rt_`，公开的 `extern "C"` 函数仍用声明中的符号。内存中链接的编译片段也应重建。
- Wasm 宿主从 `xeno` 模块提供 `read` 和 `write`，诊断全局为 `xeno.fault`，自定义节为 `xeno.errors`。重建并同时更新宿主。
- [自举包流](bootstrap-modules.md)以 `#!xeno-project-v1` 和换行开始，计数、长度和依赖索引的含义不变。旧编译器只会识别旧协议头，先升级编译器再切换打包工具。
- [证明目标文件](certificates.md)的源码节改为 `.xeno.source`。用同一份源码和手写证明重新生成并复核对象，不能只给旧对象改后缀。旧版本导出的独立 Lean 文件可保留原命名空间重放。精化结论始终对应具体的指令字节。

## 跨版本重建证据

在 Linux x86-64 上，以 `6912f47` 为旧基线、`9c99e8d` 为新基线。把旧版 `examples/offline` 复制到空目录，只改文件名，`xeno run --locked --offline` 输出 `42`，锁文件与旧版逐字节相同。

分别用新种子构造两版第一代，再从各自打包的编译器源码生成第二代。令旧二代读取新源码得到过渡代，之后仅用新源码重建两次。所有原生编译器进程都用 `PATH=/nonexistent` 运行。直接原生过渡代、后两轮和独立新二代一致。旧 C 发射器生成的第一份过渡代码仍引用旧运行时符号，编译该份时须提供旧的 `src/native/runtime.h`。自过渡代输出起使用新头文件。用 `cc -std=c11 -O3 -I目录 -x c -` 从标准输入编译，两轮 C 源码和程序均与独立新二代相同。

| 独立新二代 | 字节数 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 140,203 | `7b41e82f0fbc8099e6beff03e31550673ce8632b6f0ecc1136c036afaba3ed0b` |
| C 源码 | 427,503 | `1e9a91bf87b9f9e66c85ed620780c03aaa3b94439f3fbf931e34a12f7ef61c8f` |
| GCC 15.2 的 C 发射器 | 134,888 | `efde8031d0a1832746766dcb453cb3870ec9586ddeddfab0918c785b08c3f295` |

这些摘要只适用于上表基线和指定工具。当前版本可用 [C 路径](bootstrap.md)与[直接原生路径](bootstrap-native.md)的脚本重建。
