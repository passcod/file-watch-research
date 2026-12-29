// Plain recursive inotify, to compare with. Usage: ino DIRECTORY
#define _GNU_SOURCE
#include <errno.h>
#include <ftw.h>
#include <stdio.h>
#include <string.h>
#include <sys/inotify.h>
#include <unistd.h>
static int ino;
static int add(const char *path, const struct stat *s, int type, struct FTW *f) {
    (void)s, (void)f;
    if (type == FTW_D && inotify_add_watch(ino, path, IN_CREATE | IN_DELETE | IN_MOVE | IN_MODIFY | IN_ATTRIB | IN_ONLYDIR) < 0) {
        printf("add: %s\n", strerror(errno));
        return 1;
    }
    return 0;
}
int main(int argc, char **argv) {
    (void)argc;
    ino = inotify_init1(IN_CLOEXEC);
    if (nftw(argv[1], add, 64, FTW_PHYS)) return 1;
    printf("ready\n");
    fflush(stdout);
    static char buffer[65536] __attribute__((aligned(8)));
    for (ssize_t length; (length = read(ino, buffer, sizeof buffer)) > 0;) {
        for (char *at = buffer; at < buffer + length;) {
            struct inotify_event *event = (void *)at;
            printf("%x %s\n", event->mask, event->len ? event->name : "");
            at += sizeof *event + event->len;
        }
        fflush(stdout);
    }
}
