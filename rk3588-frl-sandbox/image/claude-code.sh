
# ---------------------------------------------------------------------------
# Beta image only: Claude Code, for Remote Control board tests.
# The Beta workflow appends this to its own copy of configure-rootfs.sh, so it
# runs at the end of the chroot step and the Stable builder never sees it.
#
# Installed from Anthropic's signed apt repository (stable channel), as in
# https://code.claude.com/docs/en/setup#install-with-linux-package-managers
# No credentials go into the image. Remote Control starts at every boot
# (claude-remote.service); the first time, you sign Claude Code in from your
# phone at http://opennow-box.local (claude-signin.service), with no login on
# the box. Update Claude Code later with: apt update && apt upgrade claude-code
# ---------------------------------------------------------------------------
claude_key=/etc/apt/keyrings/claude-code.asc
claude_fpr=31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE
apt-get update
apt-get install -y --no-install-recommends ca-certificates curl gnupg tmux avahi-daemon python3
install -d -m 0755 /etc/apt/keyrings
curl -fsSL --retry 3 https://downloads.claude.ai/keys/claude-code.asc -o "$claude_key"
gnupg_tmp=$(mktemp -d)
fpr=$(GNUPGHOME="$gnupg_tmp" gpg --show-keys --with-colons "$claude_key" \
  | awk -F: '$1 == "pub" { p = 1; next } p && $1 == "fpr" { print $10; exit }')
rm -rf "$gnupg_tmp"
if [[ "$fpr" != "$claude_fpr" ]]; then
  echo "Claude Code signing key has fingerprint '$fpr', expected $claude_fpr" >&2
  exit 1
fi
chmod 0644 "$claude_key"
echo "deb [signed-by=$claude_key] https://downloads.claude.ai/claude-code/apt/stable stable main" \
  > /etc/apt/sources.list.d/claude-code.list
# Armbian's own repository also carries a claude-code package. Always take
# Anthropic's signed one.
cat > /etc/apt/preferences.d/claude-code <<'PIN'
Package: claude-code
Pin: origin downloads.claude.ai
Pin-Priority: 990
PIN
apt-get update
apt-cache policy claude-code
apt-get install -y --no-install-recommends claude-code
# Check the package installed is byte for byte the one in Anthropic's signed
# index, whichever mirror apt fetched it from.
claude_deb=$(ls /var/cache/apt/archives/claude-code_*.deb)
claude_sum=$(sha256sum "$claude_deb" | cut -d' ' -f1)
for f in /var/lib/apt/lists/downloads.claude.ai_*Packages*; do
  /usr/lib/apt/apt-helper cat-file "$f"
done | grep -x "SHA256: $claude_sum" >/dev/null \
  || { echo "$(basename "$claude_deb") isn't the package Anthropic's repository lists" >&2; exit 1; }
echo "$(basename "$claude_deb") matches Anthropic's repository (sha256 $claude_sum)"
# Prove the arm64 binary runs on this Debian, without leaving any config behind.
claude_home=$(mktemp -d)
HOME="$claude_home" claude --version
rm -rf "$claude_home"

# Start Remote Control at boot, and the one-time sign-in page while needed.
install -d -m 0700 /root/board-test
systemctl enable claude-remote.service claude-signin.service avahi-daemon.service

# Nobody logs in, so the default root password is never changed: turn off SSH
# password logins (rootfs/etc/ssh/sshd_config.d/50-opennow-beta.conf). That
# only works if sshd reads the folder before its own settings.
if [[ -f /etc/ssh/sshd_config ]]; then
  awk '/^[[:space:]]*Include[[:space:]]+\/etc\/ssh\/sshd_config\.d\// { inc = 1 }
       /^[[:space:]]*(PasswordAuthentication|KbdInteractiveAuthentication)[[:space:]]/ && !inc { bad = 1 }
       END { exit (inc && !bad) ? 0 : 1 }' /etc/ssh/sshd_config \
    || { echo "sshd_config doesn't read sshd_config.d first; password logins would stay on" >&2; exit 1; }
fi
apt-get clean
rm -rf /var/lib/apt/lists/*
