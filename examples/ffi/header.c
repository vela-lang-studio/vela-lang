#include "header.h"

int main(void) {
    struct Header h = {{0xff, 0x2a, 0x80, 0, 3, 1, 0, 0x7f, 1}};
    for (int i = 0; i <= 7; i++) {
        uint16_t expected = ((uint16_t)h.bytes[i] << 8) | h.bytes[i + 1];
        if (v_header_word(h, i) != expected) return 1;
    }
    return 0;
}
