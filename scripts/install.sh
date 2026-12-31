#!/bin/sh
set -eu

repo="${GIGKREW_REPO:-sakku116/gigkrew}"
version="${GIGKREW_VERSION:-latest}"
install_dir="${GIGKREW_INSTALL_DIR:-${HOME}/.local/bin}"
release_base="${GIGKREW_RELEASE_BASE:-}"

fail() {
  echo "Error: $*" >&2
  exit 1
}

fetch() {
  url="$1"
  out="$2"
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    curl -fsSL -H "Authorization: Bearer ${GITHUB_TOKEN}" "$url" -o "$out"
  else
    curl -fsSL "$url" -o "$out"
  fi
}

command -v curl >/dev/null 2>&1 || fail "curl is required."
command -v tar >/dev/null 2>&1 || fail "tar is required."

os_raw=$(uname -s)
case "$os_raw" in
  Darwin) os="macos" ;;
  Linux) os="linux" ;;
  *) fail "Unsupported OS: $os_raw. GigKrew supports macOS (arm64) and Linux (x86_64)." ;;
esac

arch_raw=$(uname -m)
case "$arch_raw" in
  arm64|aarch64) arch="arm64" ;;
  x86_64|amd64) arch="x86_64" ;;
  *) fail "Unsupported architecture: $arch_raw. GigKrew supports macOS (arm64) and Linux (x86_64)." ;;
esac

platform="${os}-${arch}"
case "$platform" in
  macos-arm64|linux-x86_64) ;;
  *) fail "Unsupported platform: $platform. GigKrew supports macos-arm64 and linux-x86_64." ;;
esac

tmpdir=$(mktemp -d)
cleanup() {
  rm -rf "$tmpdir"
}
trap cleanup EXIT INT TERM

release_base="${release_base%/}"

if [ "$version" = "latest" ]; then
  if [ -n "$release_base" ]; then
    latest_url="${release_base}/latest.json"
  else
    latest_url="https://api.github.com/repos/${repo}/releases/latest"
  fi
  fetch "$latest_url" "$tmpdir/latest.json"
  tag=$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$tmpdir/latest.json" | head -n 1)
  [ -n "$tag" ] || fail "Could not resolve latest release tag from $latest_url."
  tag="v${tag#v}"
else
  [ -n "$version" ] || fail "GIGKREW_VERSION must not be empty."
  tag="v${version#v}"
fi

archive="gigkrew-${tag}-${platform}.tar.gz"
if [ -n "$release_base" ]; then
  download_base="${release_base}/${tag}"
else
  download_base="https://github.com/${repo}/releases/download/${tag}"
fi

echo "Downloading gigkrew ${tag} (${platform})..."
fetch "${download_base}/${archive}" "${tmpdir}/${archive}"
fetch "${download_base}/SHA256SUMS.txt" "${tmpdir}/SHA256SUMS.txt"

expected=$(tr -d '\r' < "${tmpdir}/SHA256SUMS.txt" | awk -v f="$archive" '($2 == f || $2 == "*" f) && length($1) == 64 && $1 ~ /^[0-9a-fA-F]+$/ { print tolower($1); exit }')
[ -n "$expected" ] || fail "Checksum for ${archive} not found in SHA256SUMS.txt."

if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "${tmpdir}/${archive}" | awk '{ print tolower($1) }')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "${tmpdir}/${archive}" | awk '{ print tolower($1) }')
else
  fail "sha256sum or shasum is required to verify the download."
fi

[ "$actual" = "$expected" ] || fail "SHA-256 mismatch for ${archive} (expected ${expected}, got ${actual})."

tar -xzf "${tmpdir}/${archive}" -C "$tmpdir"
[ -f "${tmpdir}/gigkrew" ] || fail "Archive ${archive} does not contain gigkrew."

mkdir -p "$install_dir"
cp "${tmpdir}/gigkrew" "${install_dir}/gigkrew.tmp"
chmod 755 "${install_dir}/gigkrew.tmp"
mv -f "${install_dir}/gigkrew.tmp" "${install_dir}/gigkrew"

echo "Installed gigkrew ${tag} to ${install_dir}/gigkrew"
echo "Next steps for REAPER Native:"
echo "  1. Enable Preferences -> Control/OSC/web -> Add -> Web browser interface (port 8080)."
echo "  2. Run 'gigkrew' to open the Desktop Launcher (or 'gigkrew setup --reaper-native' for the FX helper)."
echo "  3. Restart REAPER once, then scan the QR code from your phone."
case ":${PATH:-}:" in
  *":${install_dir}:"*) ;;
  *) echo "Add it to your PATH: export PATH=\"${install_dir}:\$PATH\"" ;;
esac
