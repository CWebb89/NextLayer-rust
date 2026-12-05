#!/usr/bin/env sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Run NextLayer-Rust from anywhere, from a checkout that has already been built.
#
#   ./run.sh              launch the app
#   ./run.sh --release    launch the release build (build it first)
#
# First build is heavy: use the memory-capped command from docs/DEVELOPMENT.md.
set -eu
cd "$(dirname "$0")"
exec cargo run -p nextlayer-desktop -- "$@"
