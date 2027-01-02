# 自举项目测试的发现与预检

[项目层](../bootstrap/project/tests.xeno)将每个 `tests/*.xeno` 文件作为一个独立应用。每个文件声明自己的 `fn main()`。对库、应用及双入口工程的选择与[项目测试](project-tests.md)一致。测试返回整数会打印该值，断言失败或运行时陷阱会中止执行。

## 一次读取，逐个成帧

调用者在项目目录锁内准备好 `Xeno.lock`，再调用 `project_tests(&root)`。项目层复用[锁定加载器](bootstrap-project.md)核对清单、锁、直接依赖和已锁定的来源摘要。它先按文件名字节升序读取测试目录的直接成员，排除无文件名的 `.xeno` 和其他扩展名。缺少目录或没有测试会报错。目录无法读取、文件不是普通文件、符号链接和无效 UTF-8 也会报错。

- 只有应用时，测试入口取代应用入口，可引用直接依赖。应用源码不进入测试帧。
- 含根库时，测试额外看到根库的公开声明。存在应用入口不影响选择根库。根库传递依赖的私有关系不变。
- 合成入口包先尝试 `xeno_test`。若与已加载的包重名，追加下划线直到不重名。所有测试共享同一份依赖和根库快照。第一项测试改写磁盘上的库或后续测试源，下一次加载才会读到改动。

`project_test_count`、`project_test_library` 和 `project_test_path` 分别提供测试数、是否包含根库和第几项测试的完整路径区间。`project_test_base` 表示测试文件起始的源码字节偏移，计入每个前置模块后的一个分隔字节。`project_test_bundle` 按下标重新构造普通应用帧，复用[标准模块输入](bootstrap-modules.md)的可见性检查。检查与执行均从同一计划取帧。

## 预检与执行

[解释器测试夹具](../tests/bootstrap_project_tests/run.xeno)先对每个帧调用 `check_test`。所有帧通过后才从第一项起调用 `run_test`。各项都没有命令行参数，标准输入直接返回 EOF。运行时重新编译已保存的帧，避免长期持有每项测试的解释器指令。该预检不证明断言、终止性或宿主行为。

[原生批处理](../bootstrap/cli/toolchain/test_native.xeno)先将每个测试编译为应用目标文件，再用[自举链接器](bootstrap-linker.md)分别静态链接。调用 `driver_test_binaries(&plan, &mut offsets)` 时传空偏移表。返回的映像字节串按测试顺序拼接，偏移表从零开始，末项等于总长度。使用 `driver_test_binary(&images, &offsets, i)` 复制第 `i` 个映像。全部链接成功前调用者拿不到可执行结果。该步骤不写盘，内存开销包含全部映像。

原生测试复用普通目标文件的声明表。遇到 C ABI 导入先报告外部依赖，只有导出时提示可采用解释器。正常应用和库构建仍按原来的 C ABI 授权执行。批处理不负责子进程启动、命令行选项、证明或 JIT 调度。

## 复验与范围

在 Linux x86-64 的仓库根目录执行以下命令。构建与临时目录沿用当前环境。跨代测试依赖可用的 C 编译器和 GNU binutils。

```sh
cargo test --release --locked --offline --test bootstrap_project_tests --test bootstrap_project_native
CC=clang cargo test --release --locked --offline --test bootstrap_project_tests both_second
```

[项目夹具](../tests/bootstrap_project_tests.rs)覆盖 13 项，包括在两条二代路径上加载[离线项目](../examples/offline)，检查依赖源码被修改时的摘要错误。它还复现了后续测试编译失败时首项不得执行，以及首项改写文件后当次执行保持原快照。[原生夹具](../tests/bootstrap_project_native.rs)另有 3 项，检验导入与导出诊断的优先级和源码字节位置，并将两个实际链接结果写到独立临时目录执行，核对输出字节和项目文件。这里的结果只覆盖计划、解释执行及原生批处理。
