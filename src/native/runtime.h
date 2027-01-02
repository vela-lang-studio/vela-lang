#include <stdint.h>
#include <stddef.h>

typedef struct {
    const unsigned char *data;
    int64_t len;
} vela_rt_str;

#ifdef vela_rt_freestanding
#define vela_rt_fail(offset, reason) __builtin_trap()
#else
#include <stdio.h>
#include <stdlib.h>

static _Noreturn void vela_rt_fail(size_t offset, const char *reason) {
    fprintf(stderr, "vela: byte %zu: %s\n", offset, reason);
    exit(1);
}

static inline int64_t vela_rt_read(size_t offset) {
    if (fflush(stdout) == EOF) vela_rt_fail(offset, "output error");
    int byte = fgetc(stdin);
    if (byte == EOF && ferror(stdin)) vela_rt_fail(offset, "input error");
    return byte == EOF ? -1 : byte;
}

static inline void vela_rt_write(int64_t byte, size_t offset) {
    if (byte < 0 || byte > 255) vela_rt_fail(offset, "byte out of range");
    if (fputc((int)byte, stdout) == EOF) vela_rt_fail(offset, "output error");
}

static inline void vela_rt_print_i64(int64_t n, _Bool newline, size_t offset) {
    if (printf("%lld%s", (long long)n, newline ? "\n" : "") < 0) {
        vela_rt_fail(offset, "output error");
    }
}

static inline void vela_rt_print_str(vela_rt_str text, _Bool newline, size_t offset) {
    size_t size = (size_t)text.len;
    if (fwrite(text.data, 1, size, stdout) != size) vela_rt_fail(offset, "output error");
    if (newline) vela_rt_write('\n', offset);
}

typedef struct {
    void *data;
    size_t len, cap;
} vela_rt_vec;

static inline vela_rt_vec vela_rt_take(vela_rt_vec *slot) {
    vela_rt_vec value = *slot;
    *slot = (vela_rt_vec){0};
    return value;
}

static inline void vela_rt_drop(vela_rt_vec *slot) {
    free(vela_rt_take(slot).data);
}

static inline int64_t vela_rt_vec_len(const vela_rt_vec *v) {
    return (int64_t)v->len;
}

static inline size_t vela_rt_vec_index(const vela_rt_vec *v, int64_t index, size_t offset) {
    if (index < 0 || (uint64_t)index >= v->len) vela_rt_fail(offset, "vector index out of bounds");
    return (size_t)index;
}

static inline void vela_rt_vec_grow(vela_rt_vec *v, size_t width, size_t offset) {
    if (v->cap > SIZE_MAX / width / 2 || v->cap > INT64_MAX / 2)
        vela_rt_fail(offset, "vector capacity overflow");
    size_t cap = v->cap ? v->cap * 2 : 4;
    void *data = realloc(v->data, cap * width);
    if (!data) vela_rt_fail(offset, "vector allocation failed");
    v->data = data;
    v->cap = cap;
}

// All accesses to one allocation use the static element type of its owner.
// Keep array subscripts visible so optimizers can distinguish adjacent stores.
#define vela_rt_vector(T, suffix) \
static inline T vela_rt_vec_get##suffix(const vela_rt_vec *v, int64_t i, size_t pos) { \
    size_t at = vela_rt_vec_index(v, i, pos); \
    return (*(const T (*)[])v->data)[at]; \
} \
static inline void vela_rt_vec_set##suffix(vela_rt_vec *v, int64_t i, T value, size_t pos) { \
    size_t at = vela_rt_vec_index(v, i, pos); \
    (*(T (*)[])v->data)[at] = value; \
} \
static inline T vela_rt_vec_pop##suffix(vela_rt_vec *v, size_t pos) { \
    if (!v->len) vela_rt_fail(pos, "cannot pop an empty vector"); \
    return (*(T (*)[])v->data)[--v->len]; \
} \
static inline void vela_rt_vec_push##suffix(vela_rt_vec *v, T value, size_t pos) { \
    if (v->len == v->cap) vela_rt_vec_grow(v, sizeof(T), pos); \
    (*(T (*)[])v->data)[v->len++] = value; \
}

vela_rt_vector(int64_t, )
vela_rt_vector(int8_t, _i8)
vela_rt_vector(uint8_t, _u8)
vela_rt_vector(int16_t, _i16)
vela_rt_vector(uint16_t, _u16)
vela_rt_vector(int32_t, _i32)
vela_rt_vector(uint32_t, _u32)
vela_rt_vector(uint64_t, _u64)
#undef vela_rt_vector
#endif

static inline int64_t vela_rt_signed_shl(int64_t value, uint64_t count, unsigned width) {
    uint64_t mask = UINT64_MAX >> (64 - width);
    uint64_t bits = ((uint64_t)value << count) & mask;
    // Reconstruct the signed result without an out-of-range conversion.
    return bits <= (mask >> 1) ? (int64_t)bits : -1 - (int64_t)(mask ^ bits);
}

static inline int64_t vela_rt_signed_shr(int64_t value, uint64_t count) {
    // Shift only nonnegative operands, even for INT64_MIN.
    return value < 0 ? -1 - ((-1 - value) >> count) : value >> count;
}

// The self-hosted compiler calls these checked i64 entry points directly.
static inline int64_t vela_rt_shl(int64_t value, int64_t count, size_t offset) {
    if ((uint64_t)count >= 64) vela_rt_fail(offset, "shift count out of range");
    return vela_rt_signed_shl(value, count, 64);
}

static inline int64_t vela_rt_shr(int64_t value, int64_t count, size_t offset) {
    if ((uint64_t)count >= 64) vela_rt_fail(offset, "shift count out of range");
    return vela_rt_signed_shr(value, count);
}

static inline int64_t vela_rt_text_byte(vela_rt_str text, int64_t index, size_t offset) {
    if (index < 0 || index >= text.len) vela_rt_fail(offset, "text index out of bounds");
    return text.data[index];
}
