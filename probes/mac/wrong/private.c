// Calls functions that are in the libraries of macOS, but that Apple has not published for programs: one is in no header, one only in a
// header for code inside the kernel, and one only in a comment.

int __ulock_wake(unsigned operation, void *address, unsigned long long value);
int __mac_syscall(const char *policy, int call, void *argument);
int csops(int process, unsigned operation, void *address, unsigned long size);

int wake(void *address) { return __ulock_wake(1, address, 0) + __mac_syscall("", 0, address) + csops(0, 0, address, 0); }
