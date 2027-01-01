#include "buffers.h"

int64_t c_copy(uint8_t *out, size_t capacity, const uint8_t *input, size_t length) {
    if (capacity != length + 1) return -1;
    for (size_t i = 0; i < length; ++i) out[i] = input[i];
    v_tag(out + length, 1, 0x5a);
    return (int64_t)length;
}

int main(void) {
    uint8_t buf[7] = {1, 0, 0, 0, 0, 0, 2};
    const uint8_t payload[] = {0, 42, 255};
    if (v_frame(buf + 1, 5, payload, sizeof payload) != 5) return 1;
    const uint8_t expected[] = {1, 0xa5, 0, 42, 255, 0x5a, 2};
    for (size_t i = 0; i < sizeof buf; ++i)
        if (buf[i] != expected[i]) return 2;
    if (v_frame(buf, 2, NULL, 0) != 2 || buf[0] != 0xa5 || buf[1] != 0x5a) return 3;
    return 0;
}
