#!/usr/bin/env bash
# Boot the prepared VM disk in QEMU, wait for the boot report, take a
# screenshot of the virtual screen, then shut QEMU down.
#
# Usage: run-vm.sh <work-dir> <results-dir> [timeout-seconds]
set -euo pipefail

work=$(realpath "$1")
results=$(realpath -m "$2")
timeout=${3:-1800}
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

qemu-system-aarch64 -M virt "${accel[@]}" -smp 4 -m 4096 \
  -kernel "$work/vmlinuz" -initrd "$work/initrd.img" \
  -append "root=/dev/vda${root_part} rw console=ttyAMA0 systemd.show_status=1" \
  -drive "file=$work/disk.img,format=raw,if=virtio" \
  -device virtio-gpu-pci,xres=1920,yres=1080 \
  -device qemu-xhci -device usb-kbd -device usb-tablet \
  -netdev user,id=net0 -device virtio-net-pci,netdev=net0,romfile= \
  -serial "file:$serial" -display none -monitor none \
  -qmp "unix:$qmp,server=on,wait=off" &
qemu_pid=$!
trap 'kill "$qemu_pid" 2>/dev/null || true' EXIT

deadline=$((SECONDS + timeout))
until grep -q "=== BOOT-TEST-DONE ===" "$serial"; do
  if ! kill -0 "$qemu_pid" 2>/dev/null; then
    echo "QEMU exited before the boot report finished" >&2
    exit 1
  fi
  if (( SECONDS > deadline )); then
    echo "Timed out after ${timeout}s waiting for the boot report" >&2
    break
  fi
  sleep 10
done

python3 "$(dirname "$0")/qmp-screenshot.py" "$qmp" "$results/screen.png" || echo "Screenshot failed" >&2
kill "$qemu_pid" 2>/dev/null || true
wait "$qemu_pid" 2>/dev/null || true
grep -q "=== BOOT-TEST-DONE ===" "$serial"
