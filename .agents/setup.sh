#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_BIN_DIR="${CARGO_HOME:-${HOME}/.cargo}/bin"
mkdir -p "${CARGO_BIN_DIR}"
export PATH="${CARGO_BIN_DIR}:${PATH}"

if [ "$(uname -s)" = "Linux" ] && [ -f "${HOME}/.bashrc" ]; then
  sed -i '/case \$- in/,/esac/d' "${HOME}/.bashrc" 2>/dev/null || true
  PATH_LINE="export PATH=\"${CARGO_BIN_DIR}:\$PATH\""
  grep -qxF "${PATH_LINE}" "${HOME}/.bashrc" || echo "${PATH_LINE}" >> "${HOME}/.bashrc"
fi

if ! command -v valgrind >/dev/null 2>&1 && command -v apt-get >/dev/null 2>&1; then
  if [ "$(id -u)" -eq 0 ]; then
    DEBIAN_FRONTEND=noninteractive apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends valgrind
  elif command -v sudo >/dev/null 2>&1; then
    sudo env DEBIAN_FRONTEND=noninteractive apt-get update -qq
    sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends valgrind
  fi
fi

if ! rustup target list --installed | grep -qx 'thumbv7em-none-eabihf'; then
  rustup target add thumbv7em-none-eabihf
fi

INSTALLED_COMPONENTS=$(rustup component list --installed)
MISSING_COMPONENTS=()
for entry in "clippy:clippy" "rustfmt:rustfmt" "llvm-tools-preview:llvm-tools"; do
  comp="${entry%%:*}"
  prefix="${entry##*:}"
  if ! printf '%s\n' "${INSTALLED_COMPONENTS}" | grep -q "^${prefix}-"; then
    MISSING_COMPONENTS+=("${comp}")
  fi
done
if [ "${#MISSING_COMPONENTS[@]}" -gt 0 ]; then
  rustup component add "${MISSING_COMPONENTS[@]}"
fi

MSRV=$(sed -n 's/^rust-version *= *"\([^"]*\)".*/\1/p' "${REPO_DIR}/Cargo.toml" | head -n1)
if [[ "${MSRV}" =~ ^[0-9]+\.[0-9]+$ ]]; then
  MSRV="${MSRV}.0"
fi
if [ -n "${MSRV}" ] && ! rustup toolchain list | grep -q "^${MSRV}-"; then
  rustup toolchain install "${MSRV}" --profile minimal --no-self-update
fi

ARCH=$(uname -m)
case "${ARCH}" in
  x86_64|amd64) RUST_ARCH="x86_64" ;;
  aarch64|arm64) RUST_ARCH="aarch64" ;;
  *) echo "Unsupported architecture: ${ARCH}" >&2; exit 1 ;;
esac

if ! command -v cargo-binstall >/dev/null 2>&1; then
  TMP_DIR=$(mktemp -d)
  trap 'rm -rf "${TMP_DIR}"' EXIT
  curl -fsSL "https://github.com/cargo-bins/cargo-binstall/releases/latest/download/cargo-binstall-${RUST_ARCH}-unknown-linux-musl.tgz" \
    -o "${TMP_DIR}/cargo-binstall.tgz"
  tar -xzf "${TMP_DIR}/cargo-binstall.tgz" -C "${CARGO_BIN_DIR}"
  rm -rf "${TMP_DIR}"
  trap - EXIT
fi

for pkg in cargo-nextest cargo-llvm-cov cargo-deny cargo-audit cargo-semver-checks; do
  if ! command -v "${pkg}" >/dev/null 2>&1; then
    cargo binstall --no-confirm --disable-telemetry \
      --strategies crate-meta-data,quick-install \
      --install-path "${CARGO_BIN_DIR}" "${pkg}"
  fi
done

GUNGRAUN_VER=$(awk '
  $0 == "[[package]]" { in_pkg = 1; is_gungraun = 0; next }
  in_pkg && /^name = "gungraun"$/ { is_gungraun = 1; next }
  in_pkg && is_gungraun && /^version = / {
    gsub(/^version = "|"/, "", $0); print; exit
  }
' "${REPO_DIR}/Cargo.lock")

if [ -n "${GUNGRAUN_VER}" ]; then
  CURRENT_RUNNER_VER=""
  if command -v gungraun-runner >/dev/null 2>&1; then
    CURRENT_RUNNER_VER=$(gungraun-runner --version 2>/dev/null | awk '{print $2}' || true)
  fi
  if [ "${CURRENT_RUNNER_VER}" != "${GUNGRAUN_VER}" ]; then
    TMP_DIR=$(mktemp -d)
    trap 'rm -rf "${TMP_DIR}"' EXIT
    curl -fsSL "https://github.com/gungraun/gungraun/releases/download/v${GUNGRAUN_VER}/gungraun-runner-v${GUNGRAUN_VER}-${RUST_ARCH}-unknown-linux-gnu.tar.gz" \
      -o "${TMP_DIR}/gungraun-runner.tgz"
    tar -xzf "${TMP_DIR}/gungraun-runner.tgz" -C "${TMP_DIR}"
    RUNNER_BIN=$(find "${TMP_DIR}" -type f -name gungraun-runner | head -n1)
    install -m 0755 "${RUNNER_BIN}" "${CARGO_BIN_DIR}/gungraun-runner"
    rm -rf "${TMP_DIR}"
    trap - EXIT
  fi
fi

cargo fetch --locked --manifest-path "${REPO_DIR}/Cargo.toml"
