#!/usr/bin/env bash
set -euo pipefail

echo "Building Setu compiler (release)..."
cargo build --release

INSTALL_DIR="${HOME}/.local/bin"
mkdir -p "${INSTALL_DIR}"
cp target/release/setu "${INSTALL_DIR}/setu"
chmod +x "${INSTALL_DIR}/setu"

echo "Installed setu -> ${INSTALL_DIR}/setu"
if [[ ":${PATH}:" != *":${INSTALL_DIR}:"* ]]; then
  echo "Add ${INSTALL_DIR} to your PATH: export PATH=\"${INSTALL_DIR}:\$PATH\""
fi
echo "Try: setu new hello_ai"
