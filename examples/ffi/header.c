#include "header.h"

int main(void) {
    struct Header h = {{0xff, 0x2a, 0x80, 0, 3, 1, 0, 0x7f, 1}};
    for (int i = 0; i <= 7; i++) {
        uint16_t expected = ((uint16_t)h.bytes[i] << 8) | h.bytes[i + 1];
        if (v_header_word(h, i) != expected) return 1;
        for (uint32_t value = 0; value <= UINT16_MAX; ++value) {
            struct Header copy = v_header_with_word(h, i, (uint16_t)value);
            if (v_header_word(copy, i) != value) return 2;
            for (int j = 0; j < 9; ++j) {
                uint8_t byte = h.bytes[j];
                if (j == i) byte = (uint8_t)(value >> 8);
                if (j == i + 1) byte = (uint8_t)value;
                if (copy.bytes[j] != byte) return 3;
            }
        }
    }
    return 0;
}
