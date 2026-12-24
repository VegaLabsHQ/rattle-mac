// Tests of error numbers and of terminals, whose structs and bits all differ.

#include "test.h"

#include <errno.h>
#include <fcntl.h>
#include <string.h>
#include <termios.h>
#include <util.h>

// Linux's numbers, from its `asm-generic/errno-base.h` and `asm-generic/errno.h`.
static const struct { const char *name; int own, linux; } shared[] = {
#define SAME(name, number) {#name, name, number}
    SAME(EPERM, 1), SAME(ENOENT, 2), SAME(ESRCH, 3), SAME(EINTR, 4), SAME(EIO, 5), SAME(ENXIO, 6), SAME(E2BIG, 7), SAME(ENOEXEC, 8), SAME(EBADF, 9),
    SAME(ECHILD, 10), SAME(EAGAIN, 11), SAME(ENOMEM, 12), SAME(EACCES, 13), SAME(EFAULT, 14), SAME(ENOTBLK, 15), SAME(EBUSY, 16), SAME(EEXIST, 17),
    SAME(EXDEV, 18), SAME(ENODEV, 19), SAME(ENOTDIR, 20), SAME(EISDIR, 21), SAME(EINVAL, 22), SAME(ENFILE, 23), SAME(EMFILE, 24), SAME(ENOTTY, 25),
    SAME(ETXTBSY, 26), SAME(EFBIG, 27), SAME(ENOSPC, 28), SAME(ESPIPE, 29), SAME(EROFS, 30), SAME(EMLINK, 31), SAME(EPIPE, 32), SAME(EDOM, 33),
    SAME(ERANGE, 34), SAME(EDEADLK, 35), SAME(ENAMETOOLONG, 36), SAME(ENOLCK, 37), SAME(ENOSYS, 38), SAME(ENOTEMPTY, 39), SAME(ELOOP, 40),
    SAME(EWOULDBLOCK, 11), SAME(ENOMSG, 42), SAME(EIDRM, 43), SAME(ENOSTR, 60), SAME(ENODATA, 61), SAME(ETIME, 62), SAME(ENOSR, 63), SAME(EREMOTE, 66),
    SAME(ENOLINK, 67), SAME(EPROTO, 71), SAME(EMULTIHOP, 72), SAME(EBADMSG, 74), SAME(EOVERFLOW, 75), SAME(EILSEQ, 84), SAME(EUSERS, 87),
    SAME(ENOTSOCK, 88), SAME(EDESTADDRREQ, 89), SAME(EMSGSIZE, 90), SAME(EPROTOTYPE, 91), SAME(ENOPROTOOPT, 92), SAME(EPROTONOSUPPORT, 93),
    SAME(ESOCKTNOSUPPORT, 94), SAME(EOPNOTSUPP, 95), SAME(EPFNOSUPPORT, 96), SAME(EAFNOSUPPORT, 97), SAME(EADDRINUSE, 98), SAME(EADDRNOTAVAIL, 99),
    SAME(ENETDOWN, 100), SAME(ENETUNREACH, 101), SAME(ENETRESET, 102), SAME(ECONNABORTED, 103), SAME(ECONNRESET, 104), SAME(ENOBUFS, 105),
    SAME(EISCONN, 106), SAME(ENOTCONN, 107), SAME(ESHUTDOWN, 108), SAME(ETOOMANYREFS, 109), SAME(ETIMEDOUT, 110), SAME(ECONNREFUSED, 111),
    SAME(EHOSTDOWN, 112), SAME(EHOSTUNREACH, 113), SAME(EALREADY, 114), SAME(EINPROGRESS, 115), SAME(ESTALE, 116), SAME(EDQUOT, 122),
    SAME(ECANCELED, 125), SAME(EOWNERDEAD, 130), SAME(ENOTRECOVERABLE, 131),
    // Linux has two names for one number, and macOS two numbers.
    SAME(ENOTSUP, 95),
    // Linux says ENODATA where macOS says that an attribute isn't there.
    SAME(ENOATTR, 61),
};

// If an SDK ever has one of Linux's other names, it belongs in the list above.
#if defined(ECHRNG) || defined(EL2NSYNC) || defined(EL3HLT) || defined(EL3RST) || defined(ELNRNG) || defined(EUNATCH) || defined(ENOCSI) || defined(EL2HLT) \
    || defined(EBADE) || defined(EBADR) || defined(EXFULL) || defined(ENOANO) || defined(EBADRQC) || defined(EBADSLT) || defined(EBFONT) || defined(ENONET) \
    || defined(ENOPKG) || defined(EADV) || defined(ESRMNT) || defined(ECOMM) || defined(EDOTDOT) || defined(ENOTUNIQ) || defined(EBADFD) || defined(EREMCHG) \
    || defined(ELIBACC) || defined(ELIBBAD) || defined(ELIBSCN) || defined(ELIBMAX) || defined(ELIBEXEC) || defined(ERESTART) || defined(ESTRPIPE) \
    || defined(EUCLEAN) || defined(ENOTNAM) || defined(ENAVAIL) || defined(EISNAM) || defined(EREMOTEIO) || defined(ENOMEDIUM) || defined(EMEDIUMTYPE) \
    || defined(ENOKEY) || defined(EKEYEXPIRED) || defined(EKEYREVOKED) || defined(EKEYREJECTED) || defined(ERFKILL) || defined(EHWPOISON)
#error "macOS has another of Linux's error names"
#endif

// What only macOS has. Linux has nothing that says more than EIO.
static const int foreign[] = {EPROCLIM, EBADRPC, ERPCMISMATCH, EPROGUNAVAIL, EPROGMISMATCH, EPROCUNAVAIL, EFTYPE, EAUTH, ENEEDAUTH, EPWROFF, EDEVERR,
    EBADEXEC, EBADARCH, ESHLIBVERS, EBADMACHO, ENOPOLICY, EQFULL, ENOTCAPABLE};

static int64_t answer_for(int own) {
    fail_fcntl(F_GETFD, own);
    int64_t answer = rattle_sys_fcntl_getfd(0, 1);
    fail_fcntl(0, 0);
    return answer;
}

TEST(errors) {
    static char is_known[ELAST + 1];
    for (size_t i = 0; i < sizeof shared / sizeof *shared; i++) {
        int64_t answer = answer_for(shared[i].own);
        if (answer != -shared[i].linux) fail(__FILE__, __LINE__, shared[i].name, answer, -shared[i].linux);
        is_known[shared[i].own] = 1;
    }
    for (size_t i = 0; i < sizeof foreign / sizeof *foreign; i++) {
        IS(answer_for(foreign[i]), -5 /* EIO */);
        HOLDS(!is_known[foreign[i]]);
        is_known[foreign[i]] = 1;
    }
    // Every number that macOS has is in one of the lists.
    for (int own = 1; own <= ELAST; own++) if (!is_known[own]) fail(__FILE__, __LINE__, strerror(own), own, 0);
}

// ---- Terminals

TEST(terminals) {
    int first, second, null = open("/dev/null", O_RDWR), ends[2];
    // A pattern of ones, to see what is written and what isn't.
    struct { uint32_t input, output, control, local; uint8_t line, keys[19], after[4]; } got;
    struct { uint16_t rows, columns, width, height; } size;
    struct termios own;
    IS(openpty(&first, &second, NULL, NULL, &(struct winsize){.ws_row = 24, .ws_col = 80}), 0);
    IS(rattle_sys_ioctl_tiocgwinsz(second, 0x5413, AT(&size)), 0);
    HOLDS(size.rows == 24 && size.columns == 80);

    // The usual settings of a terminal. The numbers are Linux's names, from its `asm-generic/termbits.h`.
    memset(&own, 0, sizeof own);
    own.c_iflag = BRKINT | ICRNL | IXON | IMAXBEL | IUTF8;
    own.c_oflag = OPOST | ONLCR;
    own.c_cflag = CS8 | CREAD | HUPCL;
    own.c_lflag = ISIG | ICANON | ECHO | ECHOE | ECHOK | ECHOCTL | ECHOKE | IEXTEN;
    memset(own.c_cc, 0xff, sizeof own.c_cc);
    own.c_cc[VINTR] = 3; own.c_cc[VQUIT] = 28; own.c_cc[VERASE] = 127; own.c_cc[VKILL] = 21; own.c_cc[VEOF] = 4; own.c_cc[VTIME] = 7; own.c_cc[VMIN] = 1;
    own.c_cc[VSTART] = 17; own.c_cc[VSTOP] = 19; own.c_cc[VSUSP] = 26; own.c_cc[VREPRINT] = 18; own.c_cc[VDISCARD] = 15; own.c_cc[VWERASE] = 23; own.c_cc[VLNEXT] = 22;
    cfsetspeed(&own, B38400);
    IS(tcsetattr(second, TCSANOW, &own), 0);
    memset(&got, 0xff, sizeof got);
    IS(rattle_sys_ioctl_tcgets(second, 0x5401, AT(&got)), 0);
    IS(got.input, 0x0002 | 0x0100 | 0x0400 | 0x2000 | 0x4000);
    IS(got.output, 0x0001 | 0x0004);
    IS(got.control, 0x000f /* B38400 */ | 0x0030 /* CS8 */ | 0x0080 /* CREAD */ | 0x0400 /* HUPCL */);
    IS(got.local, 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0020 | 0x0200 | 0x0800 | 0x8000);
    IS(got.line, 0);
    // INTR, QUIT, ERASE, KILL, EOF, TIME, MIN, SWTC, START, STOP, SUSP, EOL, REPRINT, DISCARD, WERASE, LNEXT, EOL2.
    static const uint8_t keys[19] = {3, 28, 127, 21, 4, 7, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0};
    for (int i = 0; i < 19; i++) IS(got.keys[i], keys[i]);
    // Linux's struct has 36 bytes.
    for (int i = 0; i < 4; i++) IS(got.after[i], 0xff);

    // Every other setting.
    own.c_iflag = IGNBRK | IGNPAR | PARMRK | INPCK | ISTRIP | INLCR | IGNCR | IXANY | IXOFF;
    own.c_oflag = OCRNL | ONOCR | ONLRET;
    own.c_cflag = CS7 | CSTOPB | PARENB | PARODD | CLOCAL;
    own.c_lflag = ECHONL | NOFLSH | TOSTOP | ECHOPRT;
    cfsetspeed(&own, B115200);
    IS(tcsetattr(second, TCSANOW, &own), 0);
    IS(rattle_sys_ioctl_tcgets(second, 0x5401, AT(&got)), 0);
    IS(got.input, 0x0001 | 0x0004 | 0x0008 | 0x0010 | 0x0020 | 0x0040 | 0x0080 | 0x0800 | 0x1000);
    IS(got.output, 0x0008 | 0x0010 | 0x0020);
    IS(got.control, 0x1002 /* B115200 */ | 0x0020 /* CS7 */ | 0x0040 | 0x0100 | 0x0200 | 0x0800);
    IS(got.local, 0x0040 | 0x0080 | 0x0100 | 0x0400);

    // Each key at its own place, and two that are numbers and no keys: 255 turns only a key off.
    for (int i = 0; i < NCCS; i++) own.c_cc[i] = (cc_t)(100 + i);
    own.c_cc[VMIN] = own.c_cc[VTIME] = 255;
    IS(tcsetattr(second, TCSANOW, &own), 0);
    IS(rattle_sys_ioctl_tcgets(second, 0x5401, AT(&got)), 0);
    const uint8_t places[19] = {100 + VINTR, 100 + VQUIT, 100 + VERASE, 100 + VKILL, 100 + VEOF, 255, 255, 0, 100 + VSTART, 100 + VSTOP, 100 + VSUSP, 100 + VEOL,
        100 + VREPRINT, 100 + VDISCARD, 100 + VWERASE, 100 + VLNEXT, 100 + VEOL2, 0, 0};
    for (int i = 0; i < 19; i++) IS(got.keys[i], places[i]);

    // What isn't a terminal.
    IS(rattle_sys_pipe2(AT(ends), 0), 0);
    const int64_t others[] = {null, ends[0], make_file("a", ""), rattle_sys_socket(2, 2, 0), rattle_sys_openat(HERE, AT("."), 0x10000, 0)};
    for (size_t i = 0; i < sizeof others / sizeof *others; i++) {
        HOLDS(others[i] >= 0);
        IS(rattle_sys_ioctl_tcgets(others[i], 0x5401, AT(&got)), -25 /* ENOTTY */);
        IS(rattle_sys_ioctl_tiocgwinsz(others[i], 0x5413, AT(&size)), -25 /* ENOTTY */);
    }
    IS(rattle_sys_ioctl_tcgets(99, 0x5401, AT(&got)), -9 /* EBADF */);
    IS(rattle_sys_ioctl_tiocgwinsz(99, 0x5413, AT(&size)), -9 /* EBADF */);
}
