#include "wire.h"

int main(void) {
    uint8_t data[19];
    for (size_t at = 0; at + 1 < sizeof data; ++at) {
        for (uint32_t word = 0; word <= UINT16_MAX; ++word) {
            for (size_t j = 0; j < sizeof data; ++j) data[j] = (uint8_t)(j + word);
            uint16_t before = (uint16_t)(data[at] << 8 | data[at + 1]);
            if (v_exchange_be(data, sizeof data, (int64_t)at, (uint16_t)word) != before) return 1;
            for (size_t j = 0; j < sizeof data; ++j) {
                uint8_t byte = j == at ? (uint8_t)(word >> 8) :
                               j == at + 1 ? (uint8_t)word : (uint8_t)(j + word);
                if (data[j] != byte) return 2;
            }
        }
    }
    return 0;
}
