// Reports what happens below one directory, from inside of the kernel. The path is put together there, at the
// time of the event, and what is elsewhere never leaves the kernel.
#include <linux/bpf.h>
#include <bpf/bpf_helpers.h>
#include <bpf/bpf_tracing.h>
#include <bpf/bpf_core_read.h>

#pragma clang attribute push(__attribute__((preserve_access_index)), apply_to = record)
struct hlist_node { struct hlist_node *next; };
struct hlist_head { struct hlist_node *first; };
struct super_block { unsigned int s_dev; };
struct inode { unsigned short i_mode; unsigned long i_ino; struct super_block *i_sb; struct hlist_head i_dentry; };
struct qstr { union { struct { unsigned int hash; unsigned int len; }; }; const unsigned char *name; };
struct dentry { struct dentry *d_parent; struct qstr d_name; struct inode *d_inode; union { struct hlist_node d_alias; } d_u; };
#pragma clang attribute pop

#define DEPTH 32
#define SIZE 4096
#define SEEN_BY_THE_KERNEL(value) asm volatile("" : "+r"(value))

struct event { __u32 mask; __u32 cookie; __u32 start; char path[2 * SIZE + 64]; };
struct { __uint(type, BPF_MAP_TYPE_RINGBUF); __uint(max_entries, 1 << 24); } events SEC(".maps");
struct { __uint(type, BPF_MAP_TYPE_PERCPU_ARRAY); __uint(max_entries, 1); __type(key, __u32); __type(value, struct event); } scratch SEC(".maps");
volatile const unsigned long root_ino = 0;
volatile const unsigned int root_dev = 0;
__u64 lost = 0, seen = 0, outside = 0;

/// Puts a name in front of what is there. False if there's no more space.
static __always_inline int prepend(struct event *event, const unsigned char *name, __u32 length) {
	if (length == 0 || length > 255) return 0;
	__u32 start = event->start;
	if (start < length + 1 || start > SIZE) return 0;
	start -= length + 1;
	// The checks above are enough, but the kernel only believes what it can follow.
	__u32 slash = start, text = start + 1;
	SEEN_BY_THE_KERNEL(slash);
	SEEN_BY_THE_KERNEL(text);
	SEEN_BY_THE_KERNEL(length);
	slash &= SIZE - 1; text &= SIZE - 1; length &= 255;
	event->path[slash] = '/';
	bpf_probe_read_kernel(&event->path[text], length, name);
	event->start = start;
	return 1;
}

static __always_inline int tell(__u32 mask, __u32 cookie, struct dentry *dir, const unsigned char *name, __u32 length) {
	__sync_fetch_and_add(&seen, 1);
	// First only whether it's in there, as that's rarely so.
	struct dentry *at = dir;
	int found = 0;
	for (int i = 0; i < DEPTH; i++) {
		struct inode *inode = BPF_CORE_READ(at, d_inode);
		if (BPF_CORE_READ(inode, i_ino) == root_ino && BPF_CORE_READ(inode, i_sb, s_dev) == root_dev) { found = 1; break; }
		struct dentry *parent = BPF_CORE_READ(at, d_parent);
		if (parent == at || !parent) break;
		at = parent;
	}
	if (!found) { __sync_fetch_and_add(&outside, 1); return 0; }
	__u32 zero = 0;
	struct event *event = bpf_map_lookup_elem(&scratch, &zero);
	if (!event) return 0;
	event->mask = mask; event->cookie = cookie; event->start = SIZE;
	if (!prepend(event, name, length)) return 0;
	at = dir;
	for (int i = 0; i < DEPTH; i++) {
		if (BPF_CORE_READ(at, d_inode, i_ino) == root_ino) break;
		if (!prepend(event, BPF_CORE_READ(at, d_name.name), BPF_CORE_READ(at, d_name.len))) return 0;
		at = BPF_CORE_READ(at, d_parent);
	}
	__u32 start = event->start;
	SEEN_BY_THE_KERNEL(start);
	start &= SIZE - 1;
	struct { __u32 mask, cookie; } head = { mask, cookie };
	__u32 size = SIZE - start;
	SEEN_BY_THE_KERNEL(size);
	if (size > SIZE - 8) return 0;
	// The head goes right behind the path.
	*(typeof(head) *)&event->path[SIZE] = head;
	if (bpf_ringbuf_output(&events, &event->path[start], size + 8, 0)) __sync_fetch_and_add(&lost, 1);
	return 0;
}

/// Creation, deletion, and renames. The kernel only gets here if something is watched on the filesystem.
SEC("fentry/fsnotify")
int BPF_PROG(on_name, __u32 mask, const void *data, int data_type, struct inode *dir, const struct qstr *name, struct inode *inode, __u32 cookie) {
	if (!dir || !name || !(mask & 0x3c0)) return 0;
	struct hlist_node *alias = BPF_CORE_READ(dir, i_dentry.first);
	if (!alias) return 0;
	struct dentry *dentry = (void *)alias - bpf_core_field_offset(struct dentry, d_u.d_alias);
	return tell(mask, cookie, dentry, BPF_CORE_READ(name, name), BPF_CORE_READ(name, len));
}

/// Changes of content and attributes.
SEC("fentry/__fsnotify_parent")
int BPF_PROG(on_change, struct dentry *dentry, __u32 mask, const void *data, int data_type) {
	if (!(mask & 0xe)) return 0;
	return tell(mask, 0, BPF_CORE_READ(dentry, d_parent), BPF_CORE_READ(dentry, d_name.name), BPF_CORE_READ(dentry, d_name.len));
}

char LICENSE[] SEC("license") = "GPL";
