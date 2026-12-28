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
  ${MACOSX_DEPLOYMENT_TARGET:+-DCMAKE_OSX_DEPLOYMENT_TARGET="$MACOSX_DEPLOYMENT_TARGET"} \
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
profile=${TE_PROFILE:-debug}
build_args=(build --locked --timings)
if [[ $profile != debug ]]; then
  build_args+=(--profile "$profile")
fi
build_args+=(
  -p twilight-app --bin twilight-echo-gpui
  -p tae --bin twilight-audio-host
  -p twilight-plugins --bin twilight-plugin-host
  -p twilight-server --bin twilight-server
)
cargo "${build_args[@]}"
if [[ $(uname -s) == Linux ]]; then
  # Web pages run in a helper of their own, so the application starts without WebKitGTK too.
  # The webview tests load it from target/debug; packaging and running need it beside the application.
  if [[ $mode != test && $profile != debug ]] && pkg-config --exists webkit2gtk-4.1; then
    cargo build --locked --profile "$profile" -p twilight-webview
  elif [[ $mode == test ]] || pkg-config --exists webkit2gtk-4.1; then
    cargo build --locked -p twilight-webview
  else
    echo 'libwebkit2gtk-4.1-dev is missing: building without embedded web pages.' >&2
  fi
fi
if [[ $mode == run ]]; then
  exec "${CARGO_TARGET_DIR:-target}/$profile/twilight-echo-gpui" "$@"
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
  if [[ $(uname -s) == Linux ]]; then
    cargo test --locked -p twilight-win32 --test wayland_shortcuts
    target=$(cd "${CARGO_TARGET_DIR:-target}" && pwd)
    session=(env TWILIGHT_REQUIRE_WEBVIEW=1 TWILIGHT_WEBVIEW_HELPER="$target/debug/twilight-webview")
    if [[ -z ${DISPLAY:-}${WAYLAND_DISPLAY:-} ]]; then
      session+=(xvfb-run -a -s '-screen 0 1600x1000x24' dbus-run-session --)
    fi
    "${session[@]}" cargo test --locked -p twilight-win32 --lib --test webview_linux -- --test-threads=2
    cargo test --locked -p twilight-shell --lib -- remote_page::
  else
    cargo test --locked -p twilight-win32 --lib
  fi
  cargo test --locked -p twilight-server --lib -- admin::tests upgrade::package_tests credentials::tests
  cargo test --locked -p twilight-server --test server_suite -- --test-threads=1
  cargo test --locked -p twilight-gpu-fx --lib --test gpu_fx_suite \
    --test portable_backdrop --test shader_contract
  cargo test --locked -p twilight-windows --lib
  cargo test --locked -p twilight-app --lib -- unix_profile:: portable_profile_keeps_lan_binding
  cargo test --locked -p twilight-app --test gpui_paint_transform
fi
