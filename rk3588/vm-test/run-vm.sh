#!/usr/bin/env bash
# Boot the prepared VM disk in QEMU and wait for the guest's report service to
# power it off. Then read the report and screenshot back out of the disk image.
#
# Must run as root (it mounts the disk image afterwards).
#
# Usage: run-vm.sh <work-dir> <results-dir> [timeout-seconds]
set -euo pipefail

work=$(realpath "$1")
results=$(realpath -m "$2")
timeout=${3:-2700}
here=$(cd "$(dirname "$0")" && pwd)
root_part=$(cat "$work/root-part")
mkdir -p "$results"
serial="$results/serial.log"
qmp="$work/qmp.sock"
: > "$serial"

if [[ -w /dev/kvm ]]; then
  accel=(-accel kvm -cpu host)
  echo "Using KVM acceleration"
else
  accel=(-accel tcg,thread=multi -cpu max,pauth-impdef=on)
  echo "No KVM on this machine: using slower full emulation"
fi

# No virtual GPU: under full emulation the guest stalled in the virtio-gpu
# driver, and cage runs on wlroots' headless backend in the test copy anyway.
qemu-system-aarch64 -M virt "${accel[@]}" -smp 4 -m 4096 \
  -kernel "$work/vmlinuz" -initrd "$work/initrd.img" \
  -append "root=/dev/vda${root_part} rw console=ttyAMA0 systemd.show_status=1" \
  -drive "file=$work/disk.img,format=raw,if=virtio" \
  -device qemu-xhci -device usb-kbd \
  -netdev user,id=net0 -device virtio-net-pci,netdev=net0,romfile= \
  -serial "file:$serial" -display none -monitor none -no-reboot \
  -qmp "unix:$qmp,server=on,wait=off" &
qemu_pid=$!
trap 'kill "$qemu_pid" 2>/dev/null || true' EXIT

deadline=$((SECONDS + timeout))
timed_out=no
while kill -0 "$qemu_pid" 2>/dev/null; do
  if (( SECONDS > deadline )); then
    echo "Timed out after ${timeout}s waiting for the VM to finish" >&2
    python3 "$here/qmp-status.py" "$qmp" || true
    timed_out=yes
    kill "$qemu_pid" 2>/dev/null || true
    break
  fi
  sleep 10
  # Show progress in the job log about once a minute.
  if (( SECONDS % 60 < 10 )); then
    echo "[$(date +%T)] last console line: $(tail -n 1 "$serial" | tr -cd '[:print:]' | cut -c1-160)"
  fi
done
wait "$qemu_pid" 2>/dev/null || true
trap - EXIT
echo "VM stopped (timed out: $timed_out)"

# Read the results back out of the disk image.
mnt="$work/results-mnt"
mkdir -p "$mnt"
loop=$(losetup -fP --show "$work/disk.img")
mount -o ro "${loop}p${root_part}" "$mnt" || { losetup -d "$loop"; exit 1; }
cp "$mnt/var/lib/vm-boot-test/report.txt" "$results/report.txt" 2>/dev/null \
  || echo "The guest saved no report" >&2
cp "$mnt/var/lib/vm-boot-test/screen.png" "$results/screen.png" 2>/dev/null \
  || echo "The guest saved no screenshot" >&2
umount "$mnt"
losetup -d "$loop"
[[ -s "$results/report.txt" ]]
