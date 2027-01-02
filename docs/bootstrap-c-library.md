# 把自举 C 后端作为 Xeno 包使用

[自举工具链项目](bootstrap-toolchain.md)把 [C 发射器](../bootstrap/backends/c)装配成路径依赖 `c`。流式兼容的库入口为 `pub fn build(input: Vec<i64>, allow_ffi: bool) -> Vec<u8>`。调用者交出一份源码或[项目帧、库帧](bootstrap-modules.md)，成功时得到完整 C11 翻译单元的字节。输出只引用运行时头文件，编译时需要 `-Isrc/backends/c`。

- `allow_ffi` 为 `false` 时，任意包里的 C 导入都会触发 `C imports require --allow-ffi`。只导出函数的库无需授权。允许导入后，外部函数实现和链接时提供的符号仍须可信。
- 库在返回前不向标准输出写入生成的 C。源码检查失败时，前端报告 `#error byte` 与原因并以非零状态终止。调用者可在返回后独占新建文件，避免错误输出或覆盖旧文件。
- [独立流式入口](../bootstrap/backends/c/stream.xeno)保留原有行为，允许 C 导入，边检查边写标准输出。后续错误可能留下部分代码，必须先检查退出状态。

## 从统一命令生成 C

[工具链](bootstrap-toolchain.md)的 `build --emit c` 使用 `c::translation_unit(input, allow_ffi)`。此入口按需嵌入 [Xeno 运行时](../bootstrap/headers)，在仓库之外用普通 C 编译命令即可编译。单文件和应用要求 `main`，项目库选择 `--lib` 或由只有库入口的项目自动选取，至少有一个 C 导出。C 导入必须显式允许。不能在生成源码时添加 `--link`，自举驱动也拒绝同时给出 `--allow-ffi` 和证明选项。

```sh
set -eu
d=$(mktemp -d)
scripts/bootstrap-toolchain.sh -o "$d/xeno"
"$d/xeno" build examples/offline --locked --total --emit c -o "$d/answer.c"
cc -std=c11 -O3 -c "$d/answer.c" -o "$d/answer.o"
cc "$d/answer.o" -o "$d/answer"
test "$("$d/answer")" = 42
"$d/xeno" build examples/ffi/use_host.xeno --emit c --allow-ffi -o "$d/ffi.c"
cc -std=c11 "$d/ffi.c" examples/ffi/host.c -o "$d/ffi"
test "$("$d/ffi")" = 42
for cc in gcc clang; do
    CC=$cc scripts/bootstrap-toolchain-c.sh "$d/xeno"
done
```

[整套重建脚本](../scripts/bootstrap-toolchain-c.sh)对同一份七包锁定项目生成原生程序和 C 文本。从 C 经 `-O0` 编译成目标文件再链接成程序，重建原生和 C 两份输出。二者分别与第一次的产物逐字节比较。`-O0` 用于降低复验开销。无需宿主 C 的开发构建路径仍然独立。

## 复验

在 Linux x86-64 仓库根目录运行。需要 [C 路径](bootstrap.md)和[工具链重建](bootstrap-toolchain.md)的宿主工具，以及 `prlimit`。下列命令使用独立临时目录中的工具链项目，将根包改成一个只接收标准输入并写出 C 源码的应用。其余包和锁定图保持原样。

```sh
set -eu
d=$(mktemp -d)
scripts/bootstrap-toolchain.sh -o "$d/xeno"
"$d/xeno" bootstrap -o "$d/tools"
cat > "$d/tools/src/main.xeno" <<'XENO'
fn main() {
    let mut input = vec::new();
    let mut b = io::read();
    while b >= 0 { vec::push(&mut input, b); b = io::read(); }
    let image = c::build(input, false);
    let path = env::arg(0);
    assert fs::create(&path, &image, false);
    return;
}
XENO
"$d/xeno" build "$d/tools" --locked --offline -o "$d/emit"
"$d/emit" "$d/count.c" < examples/count.xeno
cc -std=c11 -Isrc/backends/c "$d/count.c" -o "$d/count"
test "$("$d/count")" = 42
```

[库入口回归](../tests/bootstrap_c_library.rs)另用多包输入、允许和拒绝的 C 回调、仅导出的库、整数极值、带空字节的 UTF-8、末尾函数体类型错误与受限地址空间进行检查。

```sh
set -eu
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap_c_library
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

最后一条命令在同一个 Linux x86-64 目标上让 C 和直接 ELF 编译器互相重建。没有新增目标平台或交叉编译选项。

## 架构复查

按[编译器分包](adr/0011-compiler-packages.md)保留同一套声明、表达式、求值顺序、借用检查和 C ABI 规则。[组合清单](../bootstrap/toolchain)仅替换入口，输出方式由流式和缓冲两种实现决定。[库入口](../bootstrap/backends/c/library.xeno)将导入权限交给共享前端的 `compile_artifact`，无需启动其他编译进程。文件名、路径保护、构建模式、验证与产物发布由调用方负责。

初版缓冲把每个输出字节存入一个 `i64`。在 12 MiB 进程地址上限下，8,000 次受检累加触发分配失败。现有文本与十进制数字每槽最多保存七个字节，高位的 1 标识结束位置。独立复核还发现长字符串转义仍逐字节占槽，现已将反斜线和三位八进制数字一起写入一槽。类型声明单独记录，检查数组或切片是否已经声明时只扫描类型集合。所有表示都留在 C 后端内部。

## 证据和限制

`f0b6df3` 的七包自举项目有 1,486,014 字节 Xeno 源码。三代、独立重链和两个 C 编译器重建的原生程序均为 1,617,920 字节，SHA-256 为 `3b9af8ecef1452ebb0af21d646a05b25c06547ea6519807a47a1378257a4718c`。三种实现再次发射的完整 C 源码 SHA-256 均为 `ca6c4134ccdf30297c6987ab260748bf98a8d009f0b7b998e889cf8abed9a723`。这只说明相应路径在同一环境重建稳定。

在 `c109ebf`、Linux x86-64、GCC 15.2.0 与 Clang 21.1.8 上，独立流式编译器连续两代 C 的 SHA-256 均为 `eca4659e2d533f37c4ab4b927a93eebefdc5b49eb81013a4b38c38b7dfe4e1a2`，每套宿主工具下连续两代可执行文件相同。29 个仓库示例、两份流式编译器源码、驱动源码及一份整数极值程序的 C 文件与 `05c55d0` 逐字节一致。

另将六包工具链项目的根入口替换为调用 `c::build(input, true)` 的测试应用，提供输出路径时独占新建文件，否则写标准输出。按包名顺序写入五个依赖包，再写入根包。用自举驱动生成的测试应用读取这份 671,871 字节的项目帧，再用 GCC 和 Clang 分别从标准输入以 `-std=c11 -O1` 编译 C 并连续重建两次。三份 C 源码均为 2,419,514 字节，SHA-256 为 `84ddac16aade344004deaf34a7ecee3a4d1c12109016a5d9d3bf5d96078ec9c9`。各套宿主工具生成的连续两代可执行文件相同，均能再编译 `examples/count.xeno` 并得到输出 `42`。

以下记录同一机器上的独立进程中位数，单元格依次为耗时毫秒和峰值驻留内存 KiB。各版本轮换顺序，先预热一次，再测五次。计入进程启动、标准输入及 iSCSI 临时目录中的文件输出，逐次核对生成字节。流式入口使用标准输出重定向，库入口使用 `fs::create`。测量不含宿主 C 编译和链接，不能推断整个优化构建的耗时。

| 输入 | C 输出字节 | 流式入口 | 初版缓冲 | 紧凑缓冲 |
| --- | ---: | ---: | ---: | ---: |
| 8,000 次受检累加 | 1,366,348 | 151.09 / 512 | 73.32 / 12,004 | 67.88 / 4,924 |
| 128 KiB 字符串 | 524,610 | 192.40 / 2,304 | 47.99 / 6,452 | 44.23 / 3,712 |
| `05c55d0` 流式编译器 | 514,111 | 185.95 / 1,408 | 93.72 / 5,380 | 104.34 / 2,816 |
| 六包测试应用 | 2,419,514 | 736.58 / 10,368 | 512.27 / 24,084 | 474.73 / 11,872 |

紧凑缓冲在旧编译器源码上比初版缓冲慢，所有样本的驻留内存仍高于流式入口。地址空间上限另用 `prlimit` 核验。前两行分别在 12 MiB 上限下通过。把字符串增至 256 KiB 后，峰值驻留内存为 6,912 KiB，12 MiB 地址空间下分配失败，14 MiB 下通过。向量容量与同时存活的输入、中间结果和输出都会影响内存需求。

自举固定点和字节对照可发现重建漂移。源程序契约需另行[验证](bootstrap-verification.md)，通用 C 翻译、外部实现、宿主 C 编译和最终链接尚无端到端语义保持证明。
