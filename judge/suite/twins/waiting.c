// Waits for a signal as macOS does it. Linux gives a descriptor for signals, and `std::signal` needs that.

#include <signal.h>

static sigset_t both(void) {
    sigset_t set;
    sigemptyset(&set);
    sigaddset(&set, SIGINT);
    sigaddset(&set, SIGTERM);
    return set;
}

// They no longer end the process, unless another thread takes them. A thread starts with what is blocked on the one that starts it.
void block_signals(void) {
    sigset_t set = both();
    pthread_sigmask(SIG_BLOCK, &set, 0);
}

int wait_for_signal(void) {
    sigset_t set = both();
    int number;
    while (sigwait(&set, &number)) {}
    return number;
}
