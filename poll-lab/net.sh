#!/bin/bash
# The lab on network disks, with 1 ms each way. Needs root. Usage: net.sh ./poll-lab ../probes/relay.py
lab=$(realpath "$1"); s=/tmp/pl-server; mkdir -p $s /tmp/pl-nfs /tmp/pl-smb; chmod 777 $s
exportfs -o rw,no_root_squash,insecure,fsid=9 127.0.0.1:$s
printf '[lab]\npath=%s\nread only=no\nforce user=root\n' $s >>/etc/samba/smb.conf
printf 'x\nx\n' | smbpasswd -s -a root >/dev/null; systemctl restart smbd
$lab cost $s/tree 500 20 >/dev/null
mount -t nfs -o vers=4.2 127.0.0.1:$s /tmp/pl-nfs && timeout 250 python3 -u "$2" $s /tmp/pl-nfs nfs; umount /tmp/pl-nfs
mount //127.0.0.1/lab /tmp/pl-smb -t cifs -o user=root,pass=x,vers=3.1.1 && timeout 250 python3 -u "$2" $s /tmp/pl-smb smb; umount -l /tmp/pl-smb
tc qdisc add dev lo root netem delay 1ms
for kind in "nfs-cached:-t nfs -o vers=4.2 127.0.0.1:$s /tmp/pl-nfs" \
            "nfs-attributes-expired:-t nfs -o vers=4.2,actimeo=0 127.0.0.1:$s /tmp/pl-nfs" \
            "smb-attributes-expired://127.0.0.1/lab /tmp/pl-smb -t cifs -o user=root,pass=x,vers=3.1.1,actimeo=0"; do
  echo; echo "=== ${kind%%:*} ==="; mount ${kind#*:} || continue
  at=$(echo "$kind" | grep -o '/tmp/pl-[ns][a-z]*' | tail -1); [[ $kind == smb* ]] && at=/tmp/pl-smb || at=/tmp/pl-nfs
  $lab cost $at/tree 500 20
  $lab wrong $at/wrong 2>&1 | grep "right after\|different"
  timeout 300 $lab check $at/check 20
  timeout 300 $lab check $at/check 0
  umount $at
done
tc qdisc del dev lo root
