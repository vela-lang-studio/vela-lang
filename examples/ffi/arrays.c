#include "arrays.h"

_Static_assert(sizeof(struct Address) == 6, "Address size");
_Static_assert(offsetof(struct Address, port) == 4, "Address port");
_Static_assert(sizeof(struct Frame) == 24, "Frame size");
_Static_assert(_Alignof(struct Frame) == 2, "Frame alignment");
_Static_assert(offsetof(struct Frame, payload) == 8, "Frame payload");

struct Frame c_route(struct Frame frame, struct Address route) {
    frame.peer = v_rewrite(route, frame.payload[0]);
    frame.flags |= 0x8000;
    frame.payload[0] = route.octets[3];
    return frame;
}

int main(void) {
    struct Address route = {{192, 0, 2, 254}, 65535};
    struct Frame input = {{{203, 0, 113, 42}, 80}, 1, {128}};
    struct Frame out = v_send_frame(input, route, 15);
    if (input.peer.octets[3] != 42 || input.payload[0] != 128 || input.payload[15]) return 1;
    if (route.octets[3] != 254 || out.peer.port != 65535 || out.flags != 0x8001) return 2;
    for (int i = 0; i < 3; ++i)
        if (out.peer.octets[i] != route.octets[i]) return 3;
    if (out.peer.octets[3] != 128 || out.payload[0] != 254) return 4;
    for (int i = 1; i < 15; ++i)
        if (out.payload[i] != 0) return 5;
    return out.payload[15] == 42 ? 0 : 6;
}
