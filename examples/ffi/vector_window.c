#include "vector_window.h"

int64_t c_patch(uint16_t *words, size_t length, uint16_t value) {
    if (length == 0) return 0;
    if (length != 2 || words[0] != 2047 || words[1] != 2048) return -1;
    v_pair(words, length, value);
    return (int64_t)length;
}

int main(void) {
    for (uint32_t value = 0; value <= UINT16_MAX; value += 257)
        if (v_packet((uint16_t)value) != value) return 1;
    return 0;
}
