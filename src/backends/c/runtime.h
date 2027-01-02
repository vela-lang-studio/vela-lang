#if defined(xeno_rt_files) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE 1
#endif
#include <stdint.h>
#include <stddef.h>

typedef struct {
    const unsigned char *data;
    int64_t len;
} xeno_rt_str;

struct xeno_rt_slice { const void *data; int64_t len; };
struct xeno_rt_mut_slice { void *data; int64_t len; };

#ifdef xeno_rt_freestanding
#define xeno_rt_fail(offset, reason) __builtin_trap()
#else
#include <stdio.h>
#include <stdlib.h>

static _Noreturn void xeno_rt_fail(size_t offset, const char *reason) {
    fprintf(stderr, "xeno: byte %zu: %s\n", offset, reason);
    exit(1);
}

static inline int64_t xeno_rt_read(size_t offset) {
    if (fflush(stdout) == EOF) xeno_rt_fail(offset, "output error");
    int byte = fgetc(stdin);
    if (byte == EOF && ferror(stdin)) xeno_rt_fail(offset, "input error");
    return byte == EOF ? -1 : byte;
}

static inline void xeno_rt_write(int64_t byte, size_t offset) {
    if (byte < 0 || byte > 255) xeno_rt_fail(offset, "byte out of range");
    if (fputc((int)byte, stdout) == EOF) xeno_rt_fail(offset, "output error");
}

static inline _Bool xeno_rt_write_err(int64_t byte, size_t offset) {
    if (byte < 0 || byte > 255) xeno_rt_fail(offset, "byte out of range");
    return fputc((int)byte, stderr) != EOF && fflush(stderr) != EOF;
}

static inline void xeno_rt_print_i64(int64_t n, _Bool newline, size_t offset) {
    if (printf("%lld%s", (long long)n, newline ? "\n" : "") < 0) {
        xeno_rt_fail(offset, "output error");
    }
}

static inline void xeno_rt_print_str(xeno_rt_str text, _Bool newline, size_t offset) {
    size_t size = (size_t)text.len;
    if (fwrite(text.data, 1, size, stdout) != size) xeno_rt_fail(offset, "output error");
    if (newline) xeno_rt_write('\n', offset);
}

typedef struct {
    void *data;
    size_t len, cap;
} xeno_rt_vec;

static inline xeno_rt_vec xeno_rt_take(xeno_rt_vec *slot) {
    xeno_rt_vec value = *slot;
    *slot = (xeno_rt_vec){0};
    return value;
}

static inline void xeno_rt_drop(xeno_rt_vec *slot) {
    free(xeno_rt_take(slot).data);
}

static inline int64_t xeno_rt_vec_len(const xeno_rt_vec *v) {
    return (int64_t)v->len;
}

static inline size_t xeno_rt_vec_index(const xeno_rt_vec *v, int64_t index, size_t offset) {
    if (index < 0 || (uint64_t)index >= v->len) xeno_rt_fail(offset, "vector index out of bounds");
    return (size_t)index;
}

// Called only at len == cap. Tie the allocation bound to the next write index.
static inline void xeno_rt_vec_grow(xeno_rt_vec *v, size_t width, size_t offset) {
    if (v->len > SIZE_MAX / width / 2 || v->len > INT64_MAX / 2)
        xeno_rt_fail(offset, "vector capacity overflow");
    size_t cap = v->len ? v->len * 2 : 4;
    void *data = realloc(v->data, cap * width);
    if (!data) xeno_rt_fail(offset, "vector allocation failed");
    v->data = data;
    v->cap = cap;
}

// All accesses to one allocation use the static element type of its owner.
// Keep array subscripts visible so optimizers can distinguish adjacent stores.
#define xeno_rt_vector(T, suffix) \
static inline T xeno_rt_vec_get##suffix(const xeno_rt_vec *v, int64_t i, size_t pos) { \
    size_t at = xeno_rt_vec_index(v, i, pos); \
    return (*(const T (*)[])v->data)[at]; \
} \
static inline void xeno_rt_vec_set##suffix(xeno_rt_vec *v, int64_t i, T value, size_t pos) { \
    size_t at = xeno_rt_vec_index(v, i, pos); \
    (*(T (*)[])v->data)[at] = value; \
} \
static inline T xeno_rt_vec_pop##suffix(xeno_rt_vec *v, size_t pos) { \
    if (!v->len) xeno_rt_fail(pos, "cannot pop an empty vector"); \
    return (*(T (*)[])v->data)[--v->len]; \
} \
static inline void xeno_rt_vec_push##suffix(xeno_rt_vec *v, T value, size_t pos) { \
    if (v->len == v->cap) xeno_rt_vec_grow(v, sizeof(T), pos); \
    (*(T (*)[])v->data)[v->len++] = value; \
}

xeno_rt_vector(int64_t, )
xeno_rt_vector(int8_t, _i8)
xeno_rt_vector(uint8_t, _u8)
xeno_rt_vector(int16_t, _i16)
xeno_rt_vector(uint16_t, _u16)
xeno_rt_vector(int32_t, _i32)
xeno_rt_vector(uint32_t, _u32)
xeno_rt_vector(uint64_t, _u64)
#undef xeno_rt_vector

#ifdef xeno_rt_files
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/openat2.h>
#include <sys/file.h>
#include <sys/random.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

static inline _Bool xeno_rt_path(const xeno_rt_vec *path, char name[4096]) {
    if (!path->len || path->len >= 4096) return 0;
    const unsigned char *bytes = path->data;
    for (size_t i = 0; i < path->len; ++i) {
        if (!bytes[i]) return 0;
        ((unsigned char *)name)[i] = bytes[i];
    }
    name[path->len] = 0;
    return 1;
}

static inline _Bool xeno_rt_fs_same_file(const xeno_rt_vec *left, const xeno_rt_vec *right,
                                         size_t pos) {
    (void)pos;
    char name[4096];
    struct stat a, b;
    return xeno_rt_path(left, name) && stat(name, &a) == 0 &&
           xeno_rt_path(right, name) && stat(name, &b) == 0 &&
           a.st_dev == b.st_dev && a.st_ino == b.st_ino;
}

static inline int xeno_rt_open(const char *path, int flags) {
    if (!(flags & O_PATH)) flags |= O_NOCTTY | O_NONBLOCK;
    struct open_how how = {
        .flags = (unsigned)(flags | O_CLOEXEC),
        .resolve = RESOLVE_NO_SYMLINKS
    };
    return (int)syscall(SYS_openat2, AT_FDCWD, path, &how, sizeof how);
}

static inline _Bool xeno_rt_private(const struct stat *st) {
    return st->st_uid == geteuid() && !(st->st_mode & 0022);
}

static inline _Bool xeno_rt_fs_private_dir(const xeno_rt_vec *path, size_t pos) {
    (void)pos;
    char name[4096];
    if (!xeno_rt_path(path, name)) return 0;
    int dir = xeno_rt_open(name, O_PATH | O_DIRECTORY);
    if (dir < 0) return 0;
    struct stat st;
    _Bool ok = fstat(dir, &st) == 0 && xeno_rt_private(&st);
    return close(dir) == 0 && ok;
}

static inline int xeno_rt_parent(const xeno_rt_vec *path, char name[4096], const char **entry) {
    if (!xeno_rt_path(path, name)) return -1;
    size_t leaf = path->len;
    while (leaf && name[leaf-1] != '/') --leaf;
    if (leaf == path->len) return -1;
    *entry = name + leaf;
    const char *parent = ".";
    if (leaf) {
        name[leaf-1] = 0;
        parent = leaf == 1 ? "/" : name;
    }
    return xeno_rt_open(parent, O_DIRECTORY);
}

// A program owns at most one directory lock. The descriptor never enters Xeno values.
static int xeno_rt_locked = -1;
static inline _Bool xeno_rt_fs_lock(const xeno_rt_vec *path, _Bool shared, size_t pos) {
    (void)pos;
    char name[4096];
    if (xeno_rt_locked >= 0 || !xeno_rt_path(path, name)) return 0;
    int dir = xeno_rt_open(name, O_DIRECTORY);
    if (dir < 0) return 0;
    while (flock(dir, shared ? LOCK_SH : LOCK_EX) != 0) {
        if (errno == EINTR) continue;
        close(dir);
        return 0;
    }
    xeno_rt_locked = dir;
    return 1;
}

static inline _Bool xeno_rt_fs_unlock(size_t pos) {
    (void)pos;
    int dir = xeno_rt_locked;
    if (dir < 0) return 0;
    xeno_rt_locked = -1;
    return close(dir) == 0;
}

static inline _Bool xeno_rt_fs_cwd(xeno_rt_vec *out, size_t pos) {
    char name[4096];
    if (!getcwd(name, sizeof name) || name[0] != '/') return 0;
    xeno_rt_vec v = {0};
    const unsigned char *p = (const unsigned char *)name;
    while (*p) xeno_rt_vec_push_u8(&v, *p++, pos);
    xeno_rt_drop(out);
    *out = v;
    return 1;
}

static inline _Bool xeno_rt_fs_mkdir(const xeno_rt_vec *path, size_t pos) {
    (void)pos;
    char name[4096];
    const char *entry;
    int dir = xeno_rt_parent(path, name, &entry);
    if (dir < 0) return 0;
    _Bool ok = mkdirat(dir, entry, 0700) == 0;
    close(dir);
    return ok;
}

// Write an anonymous inode first. The caller publishes it only after checking
// the original file and syncing the replacement data and permissions.
static inline int xeno_rt_stage(int dir, const xeno_rt_vec *data, unsigned mode) {
    struct open_how how = {
        .flags = O_TMPFILE | O_WRONLY | O_CLOEXEC,
        .mode = mode,
        .resolve = RESOLVE_NO_SYMLINKS
    };
    int fd = (int)syscall(SYS_openat2, dir, ".", &how, sizeof how);
    if (fd < 0) return -1;
    size_t at = 0;
    while (at < data->len) {
        ssize_t n = write(fd, (const unsigned char *)data->data + at, data->len - at);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { close(fd); return -1; }
        at += (size_t)n;
    }
    return fd;
}

static inline _Bool xeno_rt_publish(int dir, const char *entry, int fd) {
    return fsync(fd) == 0 && linkat(fd, "", dir, entry, AT_EMPTY_PATH) == 0;
}

static inline _Bool xeno_rt_create_file(int dir, const char *entry, const xeno_rt_vec *data,
                                        unsigned mode) {
    int fd = xeno_rt_stage(dir, data, mode);
    _Bool ok = fd >= 0 && xeno_rt_publish(dir, entry, fd);
    if (fd >= 0) close(fd);
    return ok;
}

static inline _Bool xeno_rt_fs_create(const xeno_rt_vec *path, const xeno_rt_vec *data,
                                      _Bool executable, size_t pos) {
    (void)pos;
    char name[4096];
    const char *entry;
    int dir = xeno_rt_parent(path, name, &entry);
    if (dir < 0) return 0;
    _Bool ok = xeno_rt_create_file(dir, entry, data, executable ? 0700 : 0600);
    close(dir);
    return ok;
}

static inline _Bool xeno_rt_contents(int old, const xeno_rt_vec *expected) {
    size_t at = 0;
    unsigned char bytes[4096];
    for (;;) {
        ssize_t n = read(old, bytes, sizeof bytes);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 || (size_t)n > expected->len - at) return 0;
        if (!n) return at == expected->len;
        for (size_t i = 0; i < (size_t)n; ++i)
            if (((const unsigned char *)expected->data)[at++] != bytes[i]) return 0;
    }
}

static inline _Bool xeno_rt_replace(int dir, const char *entry, int old,
                                    const xeno_rt_vec *expected, const xeno_rt_vec *data, unsigned mode) {
    struct stat before, current;
    while (flock(old, LOCK_EX) != 0) if (errno != EINTR) return 0;
    if (fstat(old, &before) != 0 || !S_ISREG(before.st_mode) || before.st_nlink != 1 ||
        !(before.st_mode & 0222) || (before.st_mode & 07000) ||
        (expected && (uint64_t)before.st_size != expected->len)) return 0;
    int fd = xeno_rt_stage(dir, data, mode);
    if (fd < 0) return 0;
    _Bool ok = 0;
    uint64_t seed = 0;
    char temporary[23];
    if ((!expected || (fchmod(fd, before.st_mode & 0777) == 0 && xeno_rt_contents(old, expected))) &&
        getrandom(&seed, sizeof seed, 0) == sizeof seed &&
        snprintf(temporary, sizeof temporary, ".xeno-%016llx", (unsigned long long)seed) == 22 &&
        xeno_rt_publish(dir, temporary, fd)) {
        ok = fstatat(dir, entry, &current, AT_SYMLINK_NOFOLLOW) == 0 &&
            current.st_dev == before.st_dev && current.st_ino == before.st_ino &&
            current.st_nlink == 1 && current.st_mode == before.st_mode &&
            current.st_size == before.st_size && renameat(dir, temporary, dir, entry) == 0;
        if (!ok) unlinkat(dir, temporary, 0);
    }
    close(fd);
    return ok;
}

// A non-null expected vector requests a conditional edit, including when empty.
static inline _Bool xeno_rt_update_file(const xeno_rt_vec *path, const xeno_rt_vec *expected,
                                        const xeno_rt_vec *data, unsigned mode) {
    char name[4096];
    const char *entry;
    int dir = xeno_rt_parent(path, name, &entry);
    if (dir < 0) return 0;
    struct open_how how = {
        .flags = O_RDWR | O_CLOEXEC | O_NOCTTY | O_NONBLOCK,
        .resolve = RESOLVE_NO_SYMLINKS
    };
    int old = (int)syscall(SYS_openat2, dir, entry, &how, sizeof how);
    _Bool ok = old >= 0 ? xeno_rt_replace(dir, entry, old, expected, data, mode)
                        : !expected && errno == ENOENT && xeno_rt_create_file(dir, entry, data, mode);
    if (old >= 0) close(old);
    close(dir);
    return ok;
}

static inline _Bool xeno_rt_fs_replace(const xeno_rt_vec *path, const xeno_rt_vec *expected,
                                       const xeno_rt_vec *data, size_t pos) {
    (void)pos;
    return xeno_rt_update_file(path, expected, data, 0600);
}

static inline _Bool xeno_rt_fs_publish(const xeno_rt_vec *path, const xeno_rt_vec *data,
                                       _Bool executable, size_t pos) {
    (void)pos;
    return xeno_rt_update_file(path, NULL, data, executable ? 0700 : 0600);
}

static inline _Bool xeno_rt_fs_list(const xeno_rt_vec *path, xeno_rt_vec *out, size_t pos) {
    char name[4096];
    if (!xeno_rt_path(path, name)) return 0;
    int fd = xeno_rt_open(name, O_DIRECTORY);
    if (fd < 0) return 0;
    DIR *dir = fdopendir(fd);
    if (!dir) { close(fd); return 0; }
    xeno_rt_vec v = {0};
    for (;;) {
        errno = 0;
        struct dirent *e = readdir(dir);
        if (!e) break;
        const unsigned char *p = (const unsigned char *)e->d_name;
        if (p[0] == '.' && (!p[1] || (p[1] == '.' && !p[2]))) continue;
        do { xeno_rt_vec_push_u8(&v, *p, pos); } while (*p++);
    }
    int error = errno;
    if (closedir(dir) != 0 || error) {
        xeno_rt_drop(&v);
        return 0;
    }
    xeno_rt_drop(out);
    *out = v;
    return 1;
}

static inline _Bool xeno_rt_read_file(const xeno_rt_vec *path, xeno_rt_vec *out, size_t pos,
                                      _Bool require_private) {
    char name[4096];
    if (!xeno_rt_path(path, name)) return 0;
    int fd = xeno_rt_open(name, O_RDONLY);
    if (fd < 0) return 0;
    struct stat st;
    xeno_rt_vec v = {0};
    _Bool ok = 0;
    if (fstat(fd, &st) == 0 && S_ISREG(st.st_mode) &&
        (!require_private || (xeno_rt_private(&st) && st.st_nlink == 1))) {
        for (;;) {
            if (v.len == v.cap) xeno_rt_vec_grow(&v, 1, pos);
            ssize_t n = read(fd, (unsigned char *)v.data + v.len, v.cap - v.len);
            if (n < 0 && errno == EINTR) continue;
            if (n <= 0) { ok = n == 0; break; }
            v.len += (size_t)n;
        }
    }
    if (close(fd) != 0 || !ok) {
        xeno_rt_drop(&v);
        return 0;
    }
    xeno_rt_drop(out);
    *out = v;
    return 1;
}

static inline _Bool xeno_rt_fs_read(const xeno_rt_vec *path, xeno_rt_vec *out, size_t pos) {
    return xeno_rt_read_file(path, out, pos, 0);
}

static inline _Bool xeno_rt_fs_read_private(const xeno_rt_vec *path, xeno_rt_vec *out, size_t pos) {
    return xeno_rt_read_file(path, out, pos, 1);
}
#endif

static int xeno_rt_argc;
static char **xeno_rt_argv;

static inline void xeno_rt_args(int argc, char **argv) {
    xeno_rt_argc = argc > 0 ? argc - 1 : 0;
    xeno_rt_argv = argv;
}

static inline int64_t xeno_rt_arg_count(size_t offset) {
    (void)offset;
    return xeno_rt_argc;
}

static inline xeno_rt_vec xeno_rt_arg(int64_t i, size_t offset) {
    if (i < 0 || i >= xeno_rt_argc) xeno_rt_fail(offset, "argument index out of bounds");
    xeno_rt_vec result = {0};
    const unsigned char *p = (const unsigned char *)xeno_rt_argv[i+1];
    while (*p) xeno_rt_vec_push_u8(&result, *p++, offset);
    return result;
}

static inline _Bool xeno_rt_env_var(const xeno_rt_vec *name, xeno_rt_vec *out, size_t pos) {
    if (name->len == 0) return 0;
    const unsigned char *bytes = name->data;
    for (size_t i = 0; i < name->len; ++i) {
        if (!bytes[i] || bytes[i] == '=') return 0;
    }
    char *key = malloc(name->len + 1);
    if (!key) return 0;
    for (size_t i = 0; i < name->len; ++i) key[i] = (char)bytes[i];
    key[name->len] = 0;
    const unsigned char *value = (const unsigned char *)getenv(key);
    free(key);
    if (!value) return 0;
    xeno_rt_vec result = {0};
    while (*value) xeno_rt_vec_push_u8(&result, *value++, pos);
    xeno_rt_drop(out);
    *out = result;
    return 1;
}
#endif

static inline int64_t xeno_rt_signed_shl(int64_t value, uint64_t count, unsigned width) {
    uint64_t mask = UINT64_MAX >> (64 - width);
    uint64_t bits = ((uint64_t)value << count) & mask;
    // Reconstruct the signed result without an out-of-range conversion.
    return bits <= (mask >> 1) ? (int64_t)bits : -1 - (int64_t)(mask ^ bits);
}

static inline int64_t xeno_rt_signed_shr(int64_t value, uint64_t count) {
    // Shift only nonnegative operands, even for INT64_MIN.
    return value < 0 ? -1 - ((-1 - value) >> count) : value >> count;
}

// The self-hosted compiler calls these checked i64 entry points directly.
static inline int64_t xeno_rt_shl(int64_t value, int64_t count, size_t offset) {
    if ((uint64_t)count >= 64) xeno_rt_fail(offset, "shift count out of range");
    return xeno_rt_signed_shl(value, count, 64);
}

static inline int64_t xeno_rt_shr(int64_t value, int64_t count, size_t offset) {
    if ((uint64_t)count >= 64) xeno_rt_fail(offset, "shift count out of range");
    return xeno_rt_signed_shr(value, count);
}

static inline int64_t xeno_rt_text_byte(xeno_rt_str text, int64_t index, size_t offset) {
    if (index < 0 || index >= text.len) xeno_rt_fail(offset, "text index out of bounds");
    return text.data[index];
}
