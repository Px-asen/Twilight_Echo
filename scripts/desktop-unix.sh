#!/usr/bin/env bash
# Run from the workspace root. Use the same engine for the application, hosts and tests.
set -euo pipefail

case "${1:-build}" in
  build|test|run|pixels|overlays) mode=${1:-build} ;;
  *) echo 'usage: bash scripts/desktop-unix.sh [build|test|run|pixels|overlays] [application arguments]' >&2; exit 2 ;;
esac
if (($#)); then shift; fi
native=${TAE_BUILD_DIR:-"$PWD/audio-engine/build/desktop"}
mkdir -p "$native"
native=$(cd "$native" && pwd)
case "$(uname -s)" in
  Linux) export LD_LIBRARY_PATH="$native${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" ;;
  Darwin)
    export DYLD_LIBRARY_PATH="$native${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
    if command -v brew >/dev/null && ! pkg-config --exists libavformat; then
      ffmpeg=$(brew --prefix ffmpeg@7)
      export PATH="$ffmpeg/bin:$PATH"
      export PKG_CONFIG_PATH="$ffmpeg/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
      export CMAKE_PREFIX_PATH="$ffmpeg:$(brew --prefix)${CMAKE_PREFIX_PATH:+:$CMAKE_PREFIX_PATH}"
    fi ;;
  *) echo 'The desktop Unix build supports Linux and macOS.' >&2; exit 2 ;;
esac
pkg-config --exists --print-errors libavformat libavcodec libavutil libswresample libswscale
cmake -S audio-engine -B "$native" -DCMAKE_BUILD_TYPE="${TAE_BUILD_TYPE:-Release}" \
  -DTAE_BUILD_NAPI=OFF -DTAE_BUILD_TESTS=ON -DTAE_REQUIRE_DESKTOP_AUDIO=ON \
  -DTAE_ENABLE_ALSA=ON -DTAE_ENABLE_COREAUDIO=ON -DTAE_ENABLE_SOXR=ON
cmake --build "$native" --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}" --target twilight_audio_engine

# Use Cargo's encoded flags so a checkout path containing spaces remains one linker argument.
flags=${RUSTFLAGS:-}
flags=${CARGO_ENCODED_RUSTFLAGS:-${flags// /$'\x1f'}}
export CARGO_ENCODED_RUSTFLAGS="-L"$'\x1f'"native=$native${flags:+$'\x1f'$flags}"
if [[ $mode == pixels ]]; then
  exec cargo run --locked -p twilight-app --example unix_projection -- "$@"
fi
if [[ $mode == overlays ]]; then
  exec cargo run --locked -p twilight-app --example desktop_overlays -- "$@"
fi
cargo desktop
if [[ $mode == run ]]; then
  exec "${CARGO_TARGET_DIR:-target}/debug/twilight-echo-gpui" "$@"
fi
if [[ $mode == test ]]; then
  cmake --build "$native" --parallel "${CMAKE_BUILD_PARALLEL_LEVEL:-4}" --target \
    twilight_platform_backend_smoke twilight_coreaudio_backend_tests twilight_alsa_backend_tests \
    twilight_runtime_queue_reroute_tests
  ctest --test-dir "$native" --output-on-failure --no-tests=error \
    -R '^twilight_(platform_backend_smoke|coreaudio_backend_unit|alsa_backend_unit)$'
  TAE_RUNTIME_UNIX_AUDIO_ONLY=1 ctest --test-dir "$native" --output-on-failure --no-tests=error \
    -R '^twilight_runtime_queue_reroute_unit$'
  cargo test --locked -p tae --test host_isolation_and_capabilities -- --test-threads=1
  cargo test --locked -p tae --lib -- router:: decoder_requires_executable
  cargo test --locked -p twilight-core --lib -- output_edit::
  cargo test --locked -p twilight-win32 --lib
  if [[ $(uname -s) == Linux ]]; then
    cargo test --locked -p twilight-win32 --test wayland_shortcuts
  fi
  cargo test --locked -p twilight-server --lib -- admin::tests upgrade::package_tests credentials::tests
  cargo test --locked -p twilight-server --test server_suite -- --test-threads=1
  cargo test --locked -p twilight-gpu-fx --lib --test gpu_fx_suite
  cargo test --locked -p twilight-windows --lib
  cargo test --locked -p twilight-app --lib -- unix_profile:: portable_profile_keeps_lan_binding
  cargo test --locked -p twilight-app --test gpui_paint_transform
fi
