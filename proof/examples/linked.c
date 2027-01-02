#include <stdint.h>

extern int64_t successor(int64_t);
extern int64_t maximum(int64_t, int64_t);
extern int64_t swap(int64_t, int64_t);
extern int64_t magnitude(int64_t);
extern int64_t batch_remainder(int64_t, int64_t);
extern int64_t advance_by(int64_t, int64_t);
extern int64_t quota_grant(int64_t, int64_t);
extern int64_t tail_room(int64_t, int64_t);
extern int64_t remaining(int64_t, int64_t);
extern int64_t framed_size(int64_t, int64_t);
extern int64_t field_sum(int8_t, uint8_t, int16_t, uint16_t, int32_t, uint32_t);
extern int64_t wide_echo(uint8_t);
extern uint8_t checked_octet(uint16_t);
extern uint16_t be16(uint8_t, uint8_t);
extern uint64_t cap_size(uint64_t, uint64_t);
extern uint64_t window_end(uint64_t, uint64_t, uint64_t);

int main(void) {
    const int64_t values[] = {INT64_MIN, -1, 0, 41, INT64_MAX - 1, INT64_MAX};
    for (unsigned i = 0; i < sizeof(values) / sizeof(*values); ++i) {
        int64_t x = values[i];
        if (x < INT64_MAX && successor(x) != x + 1) return 1;
        if (x > INT64_MIN && magnitude(x) != (x < 0 ? -x : x)) return 4;
        for (unsigned j = 0; j < sizeof(values) / sizeof(*values); ++j) {
            int64_t y = values[j];
            if (maximum(x, y) != (x > y ? x : y)) return 2;
            if (swap(x, y) != x) return 3;
        }
    }
    if (batch_remainder(INT64_MAX, INT64_MAX - 17) != 17) return 5;
    if (batch_remainder(1000003, 2) != 1) return 6;
    for (int64_t n = 0; n < 512; ++n)
        for (int64_t size = 1; size <= 32; ++size)
            if (batch_remainder(n, size) != n % size) return 7;
    if (advance_by(INT64_MIN, 13) != INT64_MIN + 13) return 8;
    if (advance_by(INT64_MAX - 1, 1) != INT64_MAX) return 9;
    for (int64_t n = 0; n < 512; ++n)
        if (advance_by(-37, n) != n - 37) return 10;
    if (quota_grant(INT64_MAX, 3) != 3) return 11;
    if (quota_grant(61, INT64_MAX) != 61) return 12;
    for (int64_t n = 0; n < 128; ++n)
        for (int64_t cap = 0; cap < 64; ++cap)
            if (quota_grant(n, cap) != (n < cap ? n : cap)) return 13;
    if (tail_room(0, INT64_MAX) != INT64_MAX - 1) return 14;
    if (tail_room(INT64_MAX - 1, INT64_MAX) != 0) return 15;
    for (int64_t capacity = 1; capacity <= 256; ++capacity)
        for (int64_t used = 0; used < capacity; ++used)
            if (tail_room(used, capacity) != capacity - (used + 1)) return 16;
    if (remaining(INT64_MAX, INT64_MAX - 1) != 1) return 17;
    if (remaining(0, INT64_MAX) != 0) return 18;
    if (remaining(INT64_MAX, 0) != INT64_MAX) return 19;
    for (int64_t available = 0; available < 256; ++available)
        for (int64_t request = 0; request < 256; ++request)
            if (remaining(available, request) != (available > request ? available - request : 0))
                return 20;
    for (int64_t payload = 0; payload <= 65535; ++payload)
        for (int64_t options = 0; options <= 1020; ++options)
            if (framed_size(payload, options) != payload + 2 * (options + 4))
                return 21;
    const uint64_t starts[] = {0, (UINT64_C(1) << 63) - 128, UINT64_MAX - 255};
    for (unsigned i = 0; i < 768; ++i)
        for (unsigned j = 0; j < 768; ++j) {
            uint64_t x = starts[i / 256] + i % 256;
            uint64_t y = starts[j / 256] + j % 256;
            if (cap_size(x, y) != (x < y ? x : y)) return 22;
        }
    for (unsigned i = 0; i < 768; ++i) {
        uint64_t offset = starts[i / 256] + i % 256;
        uint64_t limit = (UINT64_MAX - offset) / 2;
        for (uint64_t n = 0; n < 256; ++n) {
            uint64_t trim = n < offset ? n : offset;
            uint64_t small = n < limit ? n : limit;
            if (window_end(offset, small, trim) != offset - trim + 2 * small) return 23;
            if (window_end(offset, limit - small, offset - trim) != trim + 2 * (limit - small))
                return 24;
        }
    }
    for (uint32_t n = 0; n <= UINT16_MAX; ++n)
        if (be16(n / 256, n % 256) != n) return 25;
    for (uint16_t n = 0; n <= UINT8_MAX; ++n)
        if (checked_octet(n) != n) return 26;
    const int8_t a[] = {INT8_MIN, -1, 0, 1, INT8_MAX};
    const uint8_t b[] = {0, 1, INT8_MAX, INT8_MAX + 1, UINT8_MAX};
    const int16_t c[] = {INT16_MIN, -1, 0, 1, INT16_MAX};
    const uint16_t d[] = {0, 1, INT16_MAX, INT16_MAX + 1, UINT16_MAX};
    const int32_t e[] = {INT32_MIN, -1, 0, 1, INT32_MAX};
    const uint32_t f[] = {0, 1, INT32_MAX, INT32_MAX + 1U, UINT32_MAX};
    for (unsigned n = 0; n < 15625; ++n) {
        unsigned i = n % 5, j = n / 5 % 5, k = n / 25 % 5;
        unsigned l = n / 125 % 5, m = n / 625 % 5, p = n / 3125;
        int64_t expected = (int64_t)a[i] + b[j] + c[k] + d[l] + e[m] + f[p];
        if (field_sum(a[i], b[j], c[k], d[l], e[m], f[p]) != expected) return 27;
    }
    for (uint16_t n = 0; n <= UINT8_MAX; ++n)
        if (wide_echo(n) != n) return 28;
    return 0;
}
