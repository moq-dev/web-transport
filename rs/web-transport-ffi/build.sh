#!/usr/bin/env bash
set -euo pipefail

# Stage native libraries in <output>/<target>, or generate Kotlin and Swift
# bindings from an already built library in <output>/bindings/<language>.
manifest="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/Cargo.toml"
output=dist
target=""
library=""

while [[ $# -gt 0 ]]; do
    case $1 in
        --target) target="$2"; shift 2 ;;
        --bindings-from) library="$2"; shift 2 ;;
        --output) output="$2"; shift 2 ;;
        -h|--help)
            echo "Usage: $0 (--target TARGET | --bindings-from LIBRARY) [--output DIR]"
            exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done

if [[ -n "$library" && -z "$target" ]]; then
    # Reuse the native job’s explicit-target Cargo build for the generator.
    host=$(rustc -vV | awk '/^host:/ {print $2}')
    for lang in kotlin swift; do
        cargo run --release --target "$host" --manifest-path "$manifest" --bin uniffi-bindgen -- \
            generate --library "$library" --language "$lang" --out-dir "$output/bindings/$lang"
    done
    exit 0
elif [[ -n "$library" || -z "$target" ]]; then
    echo "Specify either --target or --bindings-from" >&2
    exit 1
fi

base=$(cargo metadata --format-version 1 --manifest-path "$manifest" --no-deps | jq -r .target_directory | tr -d '\r')
dest="$output/$target"
build=(build --release --manifest-path "$manifest" --lib)

case "$target" in
    universal-apple-darwin)
        cargo "${build[@]}" --target x86_64-apple-darwin --target aarch64-apple-darwin
        mkdir -p "$dest"
        for lib in libweb_transport_ffi.a libweb_transport_ffi.dylib; do
            lipo -create "$base/x86_64-apple-darwin/release/$lib" \
                "$base/aarch64-apple-darwin/release/$lib" -output "$dest/$lib"
        done
        exit 0 ;;
    *-linux-android*)
        cargo ndk --target "$target" --platform 24 -- "${build[@]}"
        lib=libweb_transport_ffi.so ;;
    *)
        case "$target" in
            *-apple-ios*) lib=libweb_transport_ffi.a ;;
            *-windows-*) lib=web_transport_ffi.dll ;;
            *-unknown-linux-gnu) lib=libweb_transport_ffi.so ;;
            *) echo "Unsupported target: $target" >&2; exit 1 ;;
        esac
        if [[ "$target" == aarch64-unknown-linux-gnu ]]; then
            export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
        fi
        cargo "${build[@]}" --target "$target" ;;
esac

mkdir -p "$dest"
cp "$base/$target/release/$lib" "$dest/"
