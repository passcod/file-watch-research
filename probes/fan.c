// Whole-filesystem fanotify. Usage: fan DIRECTORY [mount|filesystem|inode]
// Prints "ready", then a line for each event below any directory: mask, path of the directory now, name.
// Ends when a file called "end" is created.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/fanotify.h>
#include <unistd.h>

static const struct { unsigned long long bit; const char *name; } NAMES[] = {
    {FAN_CREATE, "create"}, {FAN_DELETE, "delete"}, {FAN_RENAME, "rename"},
    {FAN_MODIFY, "modify"}, {FAN_ATTRIB, "attrib"}, {FAN_Q_OVERFLOW, "OVERFLOW"}, {FAN_ONDIR, "dir"},
};

int main(int argc, char **argv) {
    const char *kind = argc > 2 ? argv[2] : "filesystem";
    int fan = fanotify_init(FAN_CLASS_NOTIF | FAN_CLOEXEC | FAN_REPORT_DFID_NAME | FAN_REPORT_FID |
                            FAN_REPORT_TARGET_FID, O_RDONLY);
    if (fan < 0) { printf("init: %s\n", strerror(errno)); return 1; }
    unsigned how = FAN_MARK_ADD | (!strcmp(kind, "filesystem") ? FAN_MARK_FILESYSTEM : 0);
    unsigned long long mask = FAN_CREATE | FAN_DELETE | FAN_RENAME | FAN_MODIFY | FAN_ATTRIB | FAN_ONDIR;
    if (fanotify_mark(fan, how, mask | (strcmp(kind, "inode") ? 0 : FAN_EVENT_ON_CHILD), AT_FDCWD, argv[1])) {
        printf("mark: %s\n", strerror(errno));
        return 1;
    }
    int root = open(argv[1], O_RDONLY | O_DIRECTORY);
    printf("ready\n");
    fflush(stdout);
    static char buffer[1 << 20] __attribute__((aligned(8)));
    for (;;) {
        ssize_t length = read(fan, buffer, sizeof buffer);
        if (length <= 0) return 1;
        for (struct fanotify_event_metadata *event = (void *)buffer; FAN_EVENT_OK(event, length);
             event = FAN_EVENT_NEXT(event, length)) {
            char line[256] = "";
            for (size_t i = 0; i < sizeof NAMES / sizeof *NAMES; i++)
                if (event->mask & NAMES[i].bit) { strcat(line, *line ? "+" : ""); strcat(line, NAMES[i].name); }
            printf("%s", line);
            int end = 0;
            for (char *at = (char *)(event + 1); at < (char *)event + event->event_len;) {
                struct fanotify_event_info_fid *info = (void *)at;
                at += info->hdr.len;
                int type = info->hdr.info_type;
                if (type != FAN_EVENT_INFO_TYPE_DFID_NAME && type != FAN_EVENT_INFO_TYPE_OLD_DFID_NAME &&
                    type != FAN_EVENT_INFO_TYPE_NEW_DFID_NAME) continue;
                struct file_handle *handle = (void *)info->handle;
                const char *name = (char *)handle->f_handle + handle->handle_bytes;
                char path[PATH_MAX] = "", link[64];
                int fd = open_by_handle_at(root, handle, O_PATH);
                if (fd < 0) snprintf(path, sizeof path, "?%s", strerrorname_np(errno));
                else {
                    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
                    ssize_t got = readlink(link, path, sizeof path - 1);
                    path[got < 0 ? 0 : got] = 0;
                    close(fd);
                }
                printf("\t%s\t%s", path, name);
                if (event->mask & FAN_CREATE && !strcmp(name, "end")) end = 1;
            }
            printf("\n");
            if (end) { fflush(stdout); return 0; }
        }
    }
}
