#include "records.h"

_Static_assert(sizeof(struct Pair) == 8, "Pair size");
_Static_assert(_Alignof(struct Pair) == 4, "Pair alignment");
_Static_assert(offsetof(struct Pair, right) == 4, "Pair right");
_Static_assert(sizeof(struct Message) == 24, "Message size");
_Static_assert(_Alignof(struct Message) == 8, "Message alignment");
_Static_assert(offsetof(struct Message, count) == 4, "Message count");
_Static_assert(offsetof(struct Message, stamp) == 8, "Message stamp");
_Static_assert(offsetof(struct Message, flags) == 16, "Message flags");

struct Message c_adjust(struct Message message, struct Pair pair) {
    struct Pair changed = v_swap(pair);
    message.count += changed.right;
    message.stamp += changed.left;
    return message;
}

int main(void) {
    struct Pair pair = {-2, 1};
    struct Message original = {255, 40, -44, 17};
    struct Message response = v_send(pair, original);
    if (original.stamp != -44 || pair.left != -2) return 1;
    if (response.tag != 255 || response.flags != 0x8011) return 2;
    return response.count == 42 && response.stamp == -42 ? 0 : 3;
}
