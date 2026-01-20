#!/bin/bash
set -e

cd "$(dirname "$0")/../.."

echo "=== Building libvterm-rs ==="
cargo build --release

echo ""
echo "=== Compiling C FFI test ==="
gcc -o target/release/test_ffi \
    tests/ffi/test_ffi.c \
    -L target/release \
    -llibvterm_rs \
    -Wl,-rpath,'$ORIGIN' \
    -lpthread -ldl -lm

echo ""
echo "=== Running C FFI test ==="
cd target/release
./test_ffi

echo ""
echo "=== C FFI Compatibility Test PASSED ==="
