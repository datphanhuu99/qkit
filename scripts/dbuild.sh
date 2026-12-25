#!/usr/bin/env bash
# Build trong container (cargo máy 1.75 không hỗ trợ edition 2024).
# Lần đầu: docker build -t qkit-builder -f scripts/Dockerfile.builder scripts
# Dùng: scripts/dbuild.sh [lệnh cargo, mặc định build --release --locked]
set -eu
cd "$(dirname "$0")/.."
args=${*:-build --release --locked}
exec docker run --rm -u "$(id -u):$(id -g)" -v "$PWD":/w -w /w -e HOME=/tmp \
  -v cargo:/cache/cargo -v rustup:/cache/rustup \
  -e CARGO_HOME=/cache/cargo -e RUSTUP_HOME=/cache/rustup -e PATH=/cache/cargo/bin:/usr/bin:/bin \
  qkit-builder sh -c "cargo $args"
