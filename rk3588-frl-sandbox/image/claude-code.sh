
# ---------------------------------------------------------------------------
# Beta image only: Claude Code, for Remote Control board tests.
# The Beta workflow appends this to its own copy of configure-rootfs.sh, so it
# runs at the end of the chroot step and the Stable builder never sees it.
#
# Installed from Anthropic's signed apt repository (stable channel), as in
# https://code.claude.com/docs/en/setup#install-with-linux-package-managers
# No credentials go into the image: you sign in on the board with `remote`.
# Update later with: apt update && apt upgrade claude-code
# ---------------------------------------------------------------------------
claude_key=/etc/apt/keyrings/claude-code.asc
claude_fpr=31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE
apt-get update
apt-get install -y --no-install-recommends ca-certificates curl gnupg tmux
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
apt-get update
apt-get install -y --no-install-recommends claude-code
# Prove the arm64 binary runs on this Debian, without leaving any config behind.
claude_home=$(mktemp -d)
HOME="$claude_home" claude --version
rm -rf "$claude_home"
command -v remote
apt-get clean
rm -rf /var/lib/apt/lists/*
