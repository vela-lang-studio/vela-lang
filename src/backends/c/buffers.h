struct xeno_rt_range {
    uintptr_t start, end;
    _Bool exclusive;
};

static inline struct xeno_rt_range xeno_rt_check_buffer(
    const void *data, size_t count, size_t limit, size_t width, size_t alignment,
    _Bool exclusive, size_t pos
) {
    if (count > limit) xeno_rt_fail(pos, "C buffer too long");
    if (count && !data) xeno_rt_fail(pos, "null C buffer");
    uintptr_t start = (uintptr_t)data;
    if (count && start % alignment) xeno_rt_fail(pos, "misaligned C buffer");
    if (count > (UINTPTR_MAX - start) / width) xeno_rt_fail(pos, "C buffer address overflow");
    return (struct xeno_rt_range){start, start + count * width, exclusive};
}

static inline void xeno_rt_disjoint(const struct xeno_rt_range *ranges, size_t count, size_t pos) {
    for (size_t i = 0; i < count; ++i) {
        struct xeno_rt_range a = ranges[i];
        if (!a.exclusive || a.start == a.end) continue;
        for (size_t j = 0; j < count; ++j) {
            struct xeno_rt_range b = ranges[j];
            if (i == j || b.start == b.end) continue;
            if (a.start < b.end && b.start < a.end)
                xeno_rt_fail(pos, "overlapping C buffers");
        }
    }
}
