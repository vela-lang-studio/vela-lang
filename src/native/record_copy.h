
// A C backend may lower an aggregate return to memcpy even with -ffreestanding.
// Keep that symbol local so two independently compiled objects can be linked.
static void *vela_rt_copy(void *to, const void *from, size_t n)
    __asm__("memcpy") __attribute__((used));
static void *vela_rt_copy(void *to, const void *from, size_t n) {
    volatile unsigned char *out = to;
    const unsigned char *in = from;
    for (size_t i = 0; i < n; ++i) out[i] = in[i];
    return to;
}
