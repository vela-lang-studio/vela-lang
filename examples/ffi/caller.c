#include "vela_math.h"
#include <inttypes.h>
#include <stdio.h>

int main(void) {
    int64_t result = v_add(-17, 59);
    printf("%" PRId64 "\n", result);
    return result == 42 ? 0 : 1;
}
