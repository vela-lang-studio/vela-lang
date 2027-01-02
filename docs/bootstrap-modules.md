# 自举编译器的多包输入

本文以更名后的 Xeno 基线 `9c99e8d` 为准。示例和命令使用当前文件名及项目头。文末保留更名前 `78a72c8` 的历史实测值，仅用于复核该提交，重新打包 Xeno 后哈希会变化。

[共享前端](../bootstrap/frontend)的 `compile_source(input: Vec<i64>)` 接受单个源文件或已经解析依赖的应用项目。两个发射器都直接检查各包的源文件和调用关系。项目加载器负责读取清单与锁文件、解析版本、验证校验和并传入字节流。这个接口自身不读取文件，也不信任流中的包名和依赖序号。

## 传入原始源码

输入以 `#!xeno-project-v1` 和换行开始，第二行是包数。每个包先写一行元数据，再写原始源码和一个额外的换行。元数据依次为包名、源码字节数、直接依赖数和每条直接依赖的从零开始的序号。数字为非负十进制，字段之间恰好一个空格，分隔换行是 LF。无依赖时计数后立即换行。

包按依赖顺序排列。每条边只能指向较早的包，包名和同一包中的依赖边均不可重复。内建与标准模块名保留。最后一个包提供应用入口，前面的库不能定义 `main`。源码本身的结尾换行算入长度，分隔换行另计。最后一个分隔换行之后不得再有字节。

以下命令在仓库根目录将[离线项目](../examples/offline/Xeno.toml)的三份原样源码按已知的依赖顺序交给已有的两个二代编译器。`NATIVE2` 和 `EMIT_C2` 应指向各自的可执行文件。两个应用都应输出 `42`。

```sh
set -eu
work=$(mktemp -d)
emit_package_source() {
    printf '%s %d %s\n' "$1" "$(wc -c <"$2")" "$3"
    cat "$2"
    printf '\n'
}
{
    printf '#!xeno-project-v1\n3\n'
    emit_package_source units examples/offline/vendor/units/1.2.0/src/lib.xeno 0
    emit_package_source scale examples/offline/scale/src/lib.xeno '1 0'
    emit_package_source answer examples/offline/src/main.xeno '2 1 0'
} > "$work/input"
PATH=/nonexistent "$NATIVE2" < "$work/input" > "$work/app"
chmod +x "$work/app"
PATH=/nonexistent "$EMIT_C2" < "$work/input" > "$work/app.c"
"${CC:-cc}" -std=c11 -O3 -Isrc/backends/c "$work/app.c" -o "$work/from-c"
PATH=/nonexistent "$work/app"
PATH=/nonexistent "$work/from-c"
```

## 名字与位置

- 包名和依赖表独立于源码。按包顺序为每个文件保留结束位置，下一包的起点为前一包起点加源码字节数再加一。用户源码与运行时错误都使用这一坐标，项目格式错误使用原始输入坐标。内部结束标记不能作为源码字节传入。
- 未限定的名字只在本包解析。使用包名限定的调用须来自直接依赖并指向公开函数。各包可以有同名的私有助手，未被调用的项目函数也会进行检查。标准模块仍按需装入，其位置从最后一个用户文件的结束位置之后计算。
- 架构复查时把元数据、源码和函数签名分开定位。包索引表保存在布局表之前，发射器只依赖已经解析好的签名。项目头大小及包名变化都不会移动用户源码中的字节偏移。文件末尾的注释、未闭合字符串和未闭合代码块不能越过文件边界。

## 复现命令与历史记录

在 Linux x86-64 上，更名前的提交 `78a72c8` 用 GCC 15.2.0 与 Clang 21.1.8 各通过以下 37 项测试，二代与三代、直接与交叉重建的对应产物逐字节一致。

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test project_driver --test project_libraries
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

[多包测试](../tests/bootstrap/modules.rs)通过种子的公开项目接口取得对照结果，覆盖离线示例、私有助手、标准模块、未声明的传递依赖、库入口、未使用函数、UTF-8 位置与格式错误。另在本地尝试上述 301 字节输入的全部 301 个真前缀，两条路径都拒绝并报告相同的位置。把二代源码临时改成在调用接口前向包正文写入 `-1` 或 `256`，两条路径均在对应源码字节报错。

从 `29a10a6` 重建时，将 `scripts/bootstrap-native-source.py` 和带 `--c` 选项的打包结果分别交给旧版直接二代和旧版 C 发射器二代，两条旧二代原先都在第 0 字节拒绝项目头。去掉临时种子后，旧二代直接编译新源码，过渡代起即可编译离线应用与七个单文件示例。过渡代、随后两轮重建及独立种子构建的二代产物在同一工具链内逐字节一致。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 140,203 | `8302f5093bfdce002ccaa7458135a3bd2d573ead9a6d9f53ceb30defe010b82a` |
| C 源码 | 427,503 | `dc68afc7402805be4bf1910a68dfe59722a4b20399d5b5bc483dfbeec165372c` |
| GCC 编译的 C 发射器 | 134,888 | `3ae66861611112fb65ab37a323398ed6a8f0824017ab6233ce48496e168b9b9d` |
| Clang 编译的 C 发射器 | 154,384 | `10ced60cc543631ed5568ef78ddf2b128a2103b6eb03aeef71664c9d6e57b80f` |

最早的项目流只构建应用。当前[原生驱动](bootstrap-driver.md)还支持 `#!xeno-library-v1`，其余字段与应用流相同，根库也不能声明 `main`。库的检查不要求导出，构建原生对象需要图中有 C 导出。后续版本已实现[跨包按值结构体](bootstrap-package-records.md)。入口检查与签名扫描先于函数体检查，多处错误的首报次序可能与种子不同。清单解析、文件系统、锁文件更新、证明器及其他目标平台不在此接口内。固定点与差分测试不能证明编译器的一般正确性。
