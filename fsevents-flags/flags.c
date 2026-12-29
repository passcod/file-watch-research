// Prints what FSEvents says, without Notify in between.
//
// Usage: flags [--no-root] [--plain] [--since EVENT_ID] PATH...
//        flags --now
// With --plain, the paths come as C strings, as in Notify, and there are no file IDs.
// Each line has: seconds, event ID, file ID, flags, path.

#include <CoreServices/CoreServices.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

static const struct {
    FSEventStreamEventFlags flag;
    const char *name;
} NAMES[] = {
    {kFSEventStreamEventFlagMustScanSubDirs, "SCAN"},
    {kFSEventStreamEventFlagUserDropped, "user-dropped"},
    {kFSEventStreamEventFlagKernelDropped, "kernel-dropped"},
    {kFSEventStreamEventFlagHistoryDone, "history-done"},
    {kFSEventStreamEventFlagRootChanged, "ROOT"},
    {kFSEventStreamEventFlagItemCreated, "created"},
    {kFSEventStreamEventFlagItemRemoved, "removed"},
    {kFSEventStreamEventFlagItemRenamed, "renamed"},
    {kFSEventStreamEventFlagItemModified, "modified"},
    {kFSEventStreamEventFlagItemInodeMetaMod, "inode"},
    {kFSEventStreamEventFlagItemFinderInfoMod, "finder"},
    {kFSEventStreamEventFlagItemChangeOwner, "owner"},
    {kFSEventStreamEventFlagItemXattrMod, "xattr"},
    {kFSEventStreamEventFlagItemCloned, "cloned"},
    {kFSEventStreamEventFlagItemIsHardlink, "hardlink"},
    {kFSEventStreamEventFlagItemIsLastHardlink, "last-hardlink"},
};

static int plain = 0;

static void receive(ConstFSEventStreamRef stream, void *info, size_t count, void *paths,
                    const FSEventStreamEventFlags flags[], const FSEventStreamEventId ids[]) {
    (void)stream, (void)info;
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    for (size_t index = 0; index < count; index++) {
        char path[4096] = "?";
        long long file = 0;
        if (plain) {
            strlcpy(path, ((char **)paths)[index], sizeof path);
        } else {
            CFDictionaryRef event = CFArrayGetValueAtIndex(paths, index);
            CFStringRef name = CFDictionaryGetValue(event, kFSEventStreamEventExtendedDataPathKey);
            CFNumberRef number = CFDictionaryGetValue(event, kFSEventStreamEventExtendedFileIDKey);
            if (!name || !CFStringGetCString(name, path, sizeof path, kCFStringEncodingUTF8)) {
                // The name isn't UTF-8. What is there instead?
                CFStringRef text = CFCopyDescription(event);
                fprintf(stderr, "  no path (%s): ", name ? "a string" : "missing");
                CFShow(text);
                if (name) {
                    char other[4096] = "";
                    Boolean representable = CFStringGetFileSystemRepresentation(name, other, sizeof other);
                    fprintf(stderr, "  %ld characters, file system representation: %d %s\n",
                            (long)CFStringGetLength(name), representable, other);
                }
            }
            if (number) CFNumberGetValue(number, kCFNumberLongLongType, &file);
        }
        char list[512] = "";
        for (size_t each = 0; each < sizeof NAMES / sizeof *NAMES; each++) {
            if (flags[index] & NAMES[each].flag) {
                strlcat(list, *list ? "+" : "", sizeof list);
                strlcat(list, NAMES[each].name, sizeof list);
            }
        }
        printf("%lld.%03ld\t%llu\t%lld\t%s\t%s\n", (long long)now.tv_sec, now.tv_nsec / 1000000,
               ids[index], file, *list ? list : "-", path);
    }
    fflush(stdout);
}

int main(int argc, char **argv) {
    FSEventStreamCreateFlags flags = kFSEventStreamCreateFlagUseCFTypes |
                                     kFSEventStreamCreateFlagUseExtendedData |
                                     kFSEventStreamCreateFlagFileEvents |
                                     kFSEventStreamCreateFlagNoDefer |
                                     kFSEventStreamCreateFlagWatchRoot;
    FSEventStreamEventId since = kFSEventStreamEventIdSinceNow;
    CFMutableArrayRef paths = CFArrayCreateMutable(NULL, 0, &kCFTypeArrayCallBacks);
    for (int index = 1; index < argc; index++) {
        if (!strcmp(argv[index], "--no-root")) {
            flags &= ~kFSEventStreamCreateFlagWatchRoot;
            continue;
        }
        if (!strcmp(argv[index], "--now")) {
            printf("%llu\n", FSEventsGetCurrentEventId());
            return 0;
        }
        if (!strcmp(argv[index], "--since") && index + 1 < argc) {
            since = strtoull(argv[++index], NULL, 10);
            continue;
        }
        if (!strcmp(argv[index], "--plain")) {
            plain = 1;
            flags &= ~(kFSEventStreamCreateFlagUseCFTypes | kFSEventStreamCreateFlagUseExtendedData);
            continue;
        }
        CFArrayAppendValue(paths,
                           CFStringCreateWithCString(NULL, argv[index], kCFStringEncodingUTF8));
    }
    FSEventStreamRef stream = FSEventStreamCreate(NULL, receive, NULL, paths,
                                                  since, 0, flags);
    FSEventStreamSetDispatchQueue(stream, dispatch_queue_create("flags", NULL));
    // Before the stream starts, as its thread prints too.
    printf("ready\n");
    fflush(stdout);
    if (!FSEventStreamStart(stream)) return 1;
    dispatch_main();
}
