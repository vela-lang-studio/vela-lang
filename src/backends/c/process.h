
// Linux x86-64 process adapter. No additional libc declarations enter the
// program's C namespace. Kernel errors are already negative errno values.
#if !defined(__linux__) || !defined(__x86_64__)
#error "process::run requires Linux x86-64"
#endif
static char **xeno_rt_environment;

static inline long xeno_rt_sys5(long nr, long a, long b, long c, long d, long e) {
    register long fourth __asm__("r10") = d;
    register long fifth __asm__("r8") = e;
    long result;
    __asm__ volatile ("syscall" : "=a"(result) :
        "a"(nr), "D"(a), "S"(b), "d"(c), "r"(fourth), "r"(fifth) :
        "rcx", "r11", "cc", "memory");
    return result;
}

static inline long xeno_rt_sys(long nr, long a, long b, long c, long d) {
    return xeno_rt_sys5(nr, a, b, c, d, 0);
}

static inline void xeno_rt_close(long fd) {
    if (fd >= 0) xeno_rt_sys(3, fd, 0, 0, 0);
}

static inline long xeno_rt_send(long fd, const void *data, size_t len) {
    const unsigned char *bytes = data;
    while (len != 0) {
        long n = xeno_rt_sys(1, fd, (long)bytes, len, 0); // write
        if (n == -4) continue;
        if (n <= 0) return n < 0 ? n : -5;
        len -= (size_t)n;
        bytes += n;
    }
    return 0;
}

static inline _Bool xeno_rt_process_write_stderr(const xeno_rt_vec *bytes, size_t pos) {
    (void)pos;
    return xeno_rt_send(2, bytes->data, bytes->len) == 0;
}

// A closed standard descriptor can be allocated to the memfd itself.
// dup2(fd,fd) would leave its close-on-exec flag set.
static inline long xeno_rt_redirect(long fd, long dest) {
    if (fd == dest) return xeno_rt_sys(72, fd, 2, 0, 0); // F_SETFD
    return xeno_rt_sys(33, fd, dest, 0, 0); // dup2
}

static _Noreturn void xeno_rt_exec(char **argv, long in, long out, long err, long image, int report) {
    long action[4] = {0};
    long result = xeno_rt_sys(13, 13, (long)action, 0, 8); // SIGPIPE to SIG_DFL
    if (result >= 0) result = xeno_rt_redirect(in, 0);
    if (result >= 0) result = xeno_rt_redirect(out, 1);
    if (result >= 0 && err >= 0) result = xeno_rt_redirect(err, 2);
    if (result >= 0) {
        if (image >= 0) // execveat(AT_EMPTY_PATH)
            result = xeno_rt_sys5(322, image, (long)"", (long)argv, (long)xeno_rt_environment, 0x1000);
        else result = xeno_rt_sys(59, (long)argv[0], (long)argv, (long)xeno_rt_environment, 0);
    }
    xeno_rt_send(report, &result, sizeof result);
    xeno_rt_sys(60, 127, 0, 0, 0);
    __builtin_unreachable();
}

static inline long xeno_rt_wait(char **argv, long in, long out, long err, long image) {
    int fds[2], status;
    // Both input and output already exist, so the pipe writer is above fd 2.
    long result = xeno_rt_sys(293, (long)fds, 0x80000, 0, 0); // pipe2(O_CLOEXEC)
    if (result < 0) return result;
    long child = xeno_rt_sys(57, 0, 0, 0, 0); // fork
    if (!child) xeno_rt_exec(argv, in, out, err, image, fds[1]);
    xeno_rt_close(fds[1]);
    result = child;
    if (child > 0) {
        do {
            result = xeno_rt_sys(61, child, (long)&status, 0, 0); // wait4
        } while (result == -4);
        if (result > 0) {
            long error;
            do {
                result = xeno_rt_sys(0, fds[0], (long)&error, sizeof error, 0);
            } while (result == -4);
            if (result == 0) {
                int signal = status & 127;
                result = signal ? 256 + signal : (status >> 8) & 255;
            } else if (result > 0) {
                result = result == (long)sizeof error ? error : -5;
            }
        }
    }
    xeno_rt_close(fds[0]);
    return result;
}

static inline long xeno_rt_capture(long fd, xeno_rt_vec *out, size_t pos) {
    xeno_rt_vec bytes = {0};
    long result = xeno_rt_sys(8, fd, 0, 0, 0); // lseek(SEEK_SET)
    if (result < 0) return result;
    for (;;) {
        if (bytes.len == bytes.cap) xeno_rt_vec_grow(&bytes, 1, pos);
        result = xeno_rt_sys(0, fd, (long)bytes.data + bytes.len, bytes.cap - bytes.len, 0);
        if (result == -4) continue;
        if (result <= 0) break;
        bytes.len += (size_t)result;
    }
    if (result < 0) xeno_rt_drop(&bytes);
    else {
        xeno_rt_drop(out);
        *out = bytes;
    }
    return result;
}

static inline _Bool xeno_rt_process_image(xeno_rt_vec *out, size_t pos) {
    long fd = xeno_rt_sys(2, (long)"/proc/self/exe", 0x80000, 0, 0); // open(O_CLOEXEC)
    if (fd < 0) return 0;
    xeno_rt_vec bytes = {0};
    long status = xeno_rt_capture(fd, &bytes, pos);
    if (xeno_rt_sys(3, fd, 0, 0, 0) < 0 || status < 0) {
        xeno_rt_drop(&bytes);
        return 0;
    }
    xeno_rt_drop(out);
    *out = bytes;
    return 1;
}

static inline long xeno_rt_memfd(void) {
    return xeno_rt_sys(319, (long)"xeno", 1, 0, 0); // memfd_create(MFD_CLOEXEC)
}

static inline int64_t xeno_rt_invoke(char **argv, const xeno_rt_vec *image, const xeno_rt_vec *input,
                                     xeno_rt_vec *output, size_t pos, _Bool quiet) {
    long in = xeno_rt_memfd(), out = -1, err = -1, binary = -1;
    long result = in;
    if (result >= 0) result = xeno_rt_send(in, input->data, input->len);
    if (result >= 0) result = xeno_rt_sys(8, in, 0, 0, 0);
    if (result >= 0) result = out = xeno_rt_memfd();
    if (result >= 0 && quiet) result = err = xeno_rt_memfd();
    if (result >= 0 && image) {
        result = binary = xeno_rt_memfd();
        if (result >= 0) result = xeno_rt_send(binary, image->data, image->len);
    }
    if (result >= 0) result = xeno_rt_wait(argv, in, out, err, binary);
    if (result >= 0 && quiet) {
        long size = xeno_rt_sys(8, err, 0, 2, 0); // lseek(SEEK_END)
        if (size != 0) result = size < 0 ? size : -4096;
    }
    if (result >= 0) {
        long captured = xeno_rt_capture(out, output, pos);
        if (captured < 0) result = captured;
    }
    xeno_rt_close(binary);
    xeno_rt_close(in);
    xeno_rt_close(err);
    xeno_rt_close(out);
    return result;
}

// A name is valid until the direct child exits. The parent keeps the
// close-on-exec descriptor open, with the file contents sealed.
typedef struct { long fd; char name[32]; } xeno_rt_input;

static inline long xeno_rt_file_args(char **argv, const xeno_rt_vec *input, xeno_rt_vec *output,
                                     size_t pos, size_t count) {
    xeno_rt_input *files = calloc(count, sizeof *files);
    if (!files) return -12;
    const unsigned char *bytes = input->data;
    size_t offset = 0, opened = 0;
    long status = 0;
    for (size_t i = 1; i < count; ++i) {
        if (*argv[i]) continue;
        if (input->len - offset < 8) { status = -22; break; }
        uint64_t size;
        __builtin_memcpy(&size, bytes + offset, 8);
        offset += 8;
        if (size > input->len - offset) { status = -22; break; }
        long fd = xeno_rt_sys(319, (long)"xeno", 3, 0, 0); // CLOEXEC | ALLOW_SEALING
        if (fd < 0) { status = fd; break; }
        xeno_rt_input *file = &files[opened++];
        file->fd = fd;
        status = xeno_rt_send(fd, bytes + offset, size);
        if (status < 0) break;
        status = xeno_rt_sys(72, fd, 1033, 15, 0); // F_ADD_SEALS
        if (status < 0) break;
        int n = snprintf(file->name, sizeof file->name, "/proc/%ld/fd/%ld",
                         xeno_rt_sys(39, 0, 0, 0, 0), fd);
        if (n < 0 || (size_t)n >= sizeof file->name) { status = -5; break; }
        argv[i] = file->name;
        offset += size;
    }
    if (status >= 0) {
        xeno_rt_vec empty = {0};
        status = offset == input->len ? xeno_rt_invoke(argv, NULL, &empty, output, pos, 0) : -22;
    }
    while (opened) xeno_rt_close(files[--opened].fd);
    free(files);
    return status;
}

static inline int64_t xeno_rt_process(const xeno_rt_vec *command, const xeno_rt_vec *input,
                                      xeno_rt_vec *output, size_t pos, _Bool quiet, _Bool files) {
    char *bytes = command->data;
    if (!command->len || bytes[command->len - 1] != 0) return -22;
    size_t i = 0;
    while (bytes[i] && bytes[i] != '/') ++i;
    if (!bytes[i]) return -22;
    size_t count = 0;
    for (i = 0; i < command->len; ++i) if (!bytes[i]) ++count;
    char **argv = calloc(count + 1, sizeof *argv);
    if (!argv) return -12;
    size_t next = 0;
    for (i = 0; i < command->len; ++i)
        if (!i || !bytes[i - 1]) argv[next++] = bytes + i;
    long result = files ? xeno_rt_file_args(argv, input, output, pos, count)
                        : xeno_rt_invoke(argv, NULL, input, output, pos, quiet);
    free(argv);
    return result;
}

static inline int64_t xeno_rt_process_run_image(const xeno_rt_vec *image, const xeno_rt_vec *input,
                                                xeno_rt_vec *output, size_t pos) {
    if (image->len < 64 || __builtin_memcmp(image->data, "\177ELF\002\001\001", 7)) return -8;
    char *argv[] = {"xeno-test", NULL};
    return xeno_rt_invoke(argv, image, input, output, pos, 0);
}

static inline int64_t xeno_rt_process_run(const xeno_rt_vec *command, const xeno_rt_vec *input,
                                          xeno_rt_vec *output, size_t pos) {
    return xeno_rt_process(command, input, output, pos, 0, 0);
}

static inline int64_t xeno_rt_process_run_files(const xeno_rt_vec *command, const xeno_rt_vec *input,
                                                xeno_rt_vec *output, size_t pos) {
    return xeno_rt_process(command, input, output, pos, 0, 1);
}

static inline int64_t xeno_rt_process_run_quiet(const xeno_rt_vec *command, const xeno_rt_vec *input,
                                                xeno_rt_vec *output, size_t pos) {
    return xeno_rt_process(command, input, output, pos, 1, 0);
}
