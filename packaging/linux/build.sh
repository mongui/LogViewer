#!/bin/sh
# Builds the Linux release binary into target/linux-release/logviewer.
# From Windows (project folder): wsl -d Ubuntu -- sh packaging/linux/build.sh
# The build cache lives in $HOME/logviewer-target (outside /mnt/c: faster and
# separate from the Windows one).
set -e
cd "$(dirname "$0")/../.."
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
CARGO_TARGET_DIR="$HOME/logviewer-target" cargo build --release
mkdir -p target/linux-release
cp "$HOME/logviewer-target/release/logviewer" target/linux-release/
echo "Built target/linux-release/logviewer"
