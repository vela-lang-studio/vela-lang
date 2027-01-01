#include <stdint.h>
#include <stdlib.h>

int64_t c_add(int64_t x, int64_t y) {
    int64_t result;
    if (__builtin_add_overflow(x, y, &result)) {
        abort();
    }
    return result;
}
