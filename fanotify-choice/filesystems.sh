#!/bin/sh
# As root: makes a directory on each filesystem that this kernel has, and tries them as root and as an
# ordinary user. filesystems.sh CHOICE-BINARY REAL-BINARY
choice=$1 real=$2
base=/tmp/fs; mkdir -p $base; mount -t tmpfs none $base; mkdir $base/tmpfs
all="$base/tmpfs"
make() { # NAME MKFS OPTIONS
  modprobe -q "$1" 2>/dev/null
  truncate -s ${size:-400M} $base/$1.img && $2 $base/$1.img >/dev/null 2>&1 && mkdir -p $base/$1 &&
    mount -t $1 -o loop$3 $base/$1.img $base/$1 2>/dev/null && all="$all $base/$1" || echo "no $1"
}
ip link set lo up 2>/dev/null; modprobe -q loop 2>/dev/null
make ext4 "mkfs.ext4 -q"; make xfs mkfs.xfs; make btrfs mkfs.btrfs; make vfat mkfs.vfat ,umask=0
if [ -d $base/btrfs ]; then btrfs subvolume create $base/btrfs/subvolume >/dev/null && all="$all $base/btrfs/subvolume"; fi
modprobe -q overlay 2>/dev/null; mkdir -p $base/l $base/u $base/w $base/overlay
mount -t overlay overlay -o lowerdir=$base/l,upperdir=$base/u,workdir=$base/w $base/overlay 2>/dev/null && all="$all $base/overlay" || echo "no overlay"
modprobe -q fuse 2>/dev/null; mkdir -p $base/source $base/fuse; chmod 777 $base/source
bindfs $base/source $base/fuse 2>/dev/null && all="$all $base/fuse" || echo "no fuse"
mkdir -p $base/outer/mounted; mount -t tmpfs none $base/outer/mounted; all="$all $base/outer"
if [ -d $base/fuse ]; then mkdir -p $base/outer-fuse/mounted $base/source2; chmod 777 $base/source2; bindfs $base/source2 $base/outer-fuse/mounted 2>/dev/null && all="$all $base/outer-fuse"; fi
for directory in $all; do chmod 777 $directory $directory/mounted 2>/dev/null; done
$choice $all
setpriv --reuid 65534 --regid 65534 --clear-groups $choice $all
for directory in $base/tmpfs $base/ext4 $base/btrfs $base/overlay; do
  [ -d $directory ] || continue
  for user in 0 65534; do
    echo "random runs in $directory, user $user"
    TMPDIR=$directory timeout 60 setpriv --reuid $user --regid $user --clear-groups $real --runs 60 --outside --show 1 2>&1 | grep -v ": *0$" | tail -20
  done
done
