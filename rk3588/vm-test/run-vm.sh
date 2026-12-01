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
  # Show progress in the job log about once a minute.
  if (( SECONDS % 60 < 10 )); then
    echo "[$(date +%T)] last console line: $(tail -n 1 "$serial" | tr -cd '[:print:]' | cut -c1-160)"
  fi
done
if ! grep -q "=== BOOT-TEST-DONE ===" "$serial"; then
  python3 "$(dirname "$0")/qmp-status.py" "$qmp" || true
fi

# The guest prints its screenshot as base64 between markers.
sed -n '/=== SCREENSHOT-BEGIN ===/,/=== SCREENSHOT-END ===/p' "$serial" \
  | sed '1d;$d' | tr -d '\r\n' | base64 -d > "$results/screen.png" 2>/dev/null \
  && [[ -s "$results/screen.png" ]] && echo "Saved $results/screen.png" \
  || { rm -f "$results/screen.png"; echo "No screenshot in the boot report" >&2; }
kill "$qemu_pid" 2>/dev/null || true
wait "$qemu_pid" 2>/dev/null || true
grep -q "=== BOOT-TEST-DONE ===" "$serial"
