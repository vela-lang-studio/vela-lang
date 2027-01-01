#include <stdint.h>

extern int64_t successor(int64_t x);

int main(void) {
    if (successor(INT64_MIN) != INT64_MIN + 1) return 1;
    if (successor(-1) != 0) return 2;
    if (successor(0) != 1) return 3;
    if (successor(41) != 42) return 4;
    if (successor(INT64_MAX - 1) != INT64_MAX) return 5;
    return 0;
}
