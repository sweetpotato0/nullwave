#include <errno.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <unistd.h>

// The parent starts this executable in a new session with the slave PTY on
// stdin/out/err. Acquiring its controlling terminal enables shell job control.
int main(int argc, char **argv) {
    if (argc < 3) return 2;
    if (ioctl(STDIN_FILENO, TIOCSCTTY, 0) < 0 ||
        tcsetpgrp(STDIN_FILENO, getpgrp()) < 0 || chdir(argv[1]) < 0) {
        perror("pty-session");
        return 1;
    }
    execv(argv[2], argv + 2);
    int status = errno == ENOENT ? 127 : 126;
    perror(argv[2]);
    return status;
}
