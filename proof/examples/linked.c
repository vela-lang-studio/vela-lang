#include <stdint.h>

extern int64_t successor(int64_t);
extern int64_t maximum(int64_t, int64_t);
extern int64_t swap(int64_t, int64_t);
extern int64_t magnitude(int64_t);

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
    return 0;
}
