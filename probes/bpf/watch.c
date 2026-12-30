// Usage: watch DIRECTORY [quiet]. Prints events until its input ends, then what it cost.
#include <bpf/bpf.h>
#include <bpf/libbpf.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <sys/inotify.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

static int quiet;
static unsigned long count;
static int on_event(void *context, void *data, size_t size) {
	unsigned head[2];
	memcpy(head, (char *)data + size - 8, 8);
	count++;
	if (!quiet) printf("%s%s%s%s%s%s%s %.*s\n", head[0] & 0x40000000 ? "directory " : "", head[0] & 0x100 ? "create" : "", head[0] & 0x200 ? "delete" : "", head[0] & 0x40 ? "from" : "", head[0] & 0x80 ? "to" : "", head[0] & 2 ? "modify" : "", head[0] & 4 ? "attributes" : "", (int)size - 8, (char *)data);
	return 0;
}
int main(int argc, char **argv) {
	quiet = argc > 2;
	struct stat root;
	if (stat(argv[1], &root)) return perror(argv[1]), 1;
	// The kernel leaves out all of this if nobody watches anything on the filesystem.
	inotify_add_watch(inotify_init1(IN_CLOEXEC), argv[1], IN_DELETE_SELF);
	struct bpf_object *object = bpf_object__open_file("watch.bpf.o", NULL);
	struct bpf_map *settings = bpf_object__find_map_by_name(object, ".rodata"), *counts = bpf_object__find_map_by_name(object, ".bss");
	struct { unsigned long ino; unsigned dev; } value = { root.st_ino, (major(root.st_dev) << 20) | minor(root.st_dev) };
	size_t size; void *data = bpf_map__initial_value(settings, &size);
	memcpy(data, &value, 12);
	if (bpf_object__load(object)) return 1;
	struct bpf_program *program;
	bpf_object__for_each_program(program, object) if (!bpf_program__attach(program)) return perror("attach"), 1;
	struct ring_buffer *ring = ring_buffer__new(bpf_object__find_map_fd_by_name(object, "events"), on_event, NULL, NULL);
	fprintf(stderr, "ready\n");
	struct pollfd fds[2] = { { 0, POLLIN }, { ring_buffer__epoll_fd(ring), POLLIN } };
	while (poll(fds, 2, -1) >= 0) { ring_buffer__consume(ring); if (fds[0].revents) break; }
	ring_buffer__consume(ring);
	struct rusage usage; getrusage(RUSAGE_SELF, &usage);
	unsigned long numbers[3]; unsigned zero = 0;
	bpf_map__lookup_elem(counts, &zero, 4, numbers, 24, 0);
	fprintf(stderr, "%lu events here, %lu lost, %lu seen in the kernel, %lu of them elsewhere; %ld ms\n", count, numbers[0], numbers[1], numbers[2], usage.ru_utime.tv_sec * 1000 + usage.ru_utime.tv_usec / 1000 + usage.ru_stime.tv_sec * 1000 + usage.ru_stime.tv_usec / 1000);
	return 0;
}
