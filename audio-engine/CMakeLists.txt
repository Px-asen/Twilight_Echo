cmake_minimum_required(VERSION 3.25)

project(TwilightAudioEngine VERSION 0.1.0 LANGUAGES C CXX)

option(TAE_BUILD_NAPI "Build the Node-API bridge" OFF)
option(TAE_BUILD_TESTS "Build Twilight Audio Engine tests" ON)
option(TAE_ENABLE_WASAPI "Enable the Windows WASAPI backend" ON)
option(TAE_ENABLE_ASIO "Enable the Windows x64 ASIO compatibility backend" ON)
option(TAE_ENABLE_COREAUDIO "Enable the macOS CoreAudio backend" ON)
option(TAE_ENABLE_ALSA "Enable the Linux ALSA backend" ON)
option(TAE_ENABLE_OBOE "Enable Android Oboe output backend" OFF)
option(TAE_ENABLE_USB_DIRECT "Enable Android USB Host direct PCM output" ON)
option(TAE_ENABLE_IOS_AUDIOUNIT "Enable iOS AudioUnit output backend" OFF)
option(TAE_ENABLE_MINIAUDIO "Enable the miniaudio Shared/default PCM provider PoC" OFF)
option(TAE_ENABLE_SOXR "Build the direct SoX resampler with phase control" ON)
option(TAE_REQUIRE_DESKTOP_AUDIO "Require the native Unix desktop backend and processing libraries" OFF)

if(ANDROID OR CMAKE_SYSTEM_NAME STREQUAL "iOS")
  set(TAE_BUILD_NAPI OFF CACHE BOOL "Build the Node-API bridge" FORCE)
endif()

if(TAE_BUILD_TESTS)
  enable_testing()
endif()

set(TAE_DEFAULT_PCM_PROVIDER "legacy" CACHE STRING
  "Default Windows Shared/default PCM provider when TWILIGHT_AUDIO_PCM_PROVIDER is unset")
set_property(CACHE TAE_DEFAULT_PCM_PROVIDER PROPERTY STRINGS legacy miniaudio)
if(NOT TAE_DEFAULT_PCM_PROVIDER STREQUAL "legacy" AND NOT TAE_DEFAULT_PCM_PROVIDER STREQUAL "miniaudio")
  message(FATAL_ERROR "TAE_DEFAULT_PCM_PROVIDER must be legacy or miniaudio")
endif()
if(TAE_DEFAULT_PCM_PROVIDER STREQUAL "miniaudio")
  set(TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO 1)
else()
  set(TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO 0)
endif()

set(TAE_NODE_INCLUDE_DIR "" CACHE PATH "Path to Node-API headers")

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
if(MSVC)
  add_compile_options("$<$<COMPILE_LANGUAGE:C,CXX>:/utf-8>")
endif()

set(TAE_WASAPI_AVAILABLE OFF)
set(TAE_ASIO_AVAILABLE OFF)
set(TAE_COREAUDIO_AVAILABLE OFF)
set(TAE_ALSA_AVAILABLE OFF)
set(TAE_OBOE_AVAILABLE OFF)
set(TAE_IOS_AUDIOUNIT_AVAILABLE OFF)
set(TAE_MINIAUDIO_AVAILABLE OFF)

if(ANDROID)
  if(TAE_ENABLE_OBOE)
    set(TAE_OBOE_AVAILABLE ON)
  endif()
elseif(CMAKE_SYSTEM_NAME STREQUAL "iOS")
  if(TAE_ENABLE_IOS_AUDIOUNIT)
    set(TAE_IOS_AUDIOUNIT_AVAILABLE ON)
  endif()
elseif(WIN32)
  if(TAE_ENABLE_ASIO AND CMAKE_SIZEOF_VOID_P EQUAL 8)
    set(TAE_ASIO_AVAILABLE ON)
  elseif(TAE_ENABLE_ASIO)
    message(WARNING "ASIO compatibility backend is supported only in Windows x64 builds.")
  endif()
  if(TAE_ENABLE_WASAPI)
    set(TAE_WASAPI_AVAILABLE ON)
  endif()
  if(TAE_ENABLE_MINIAUDIO)
    set(TAE_MINIAUDIO_AVAILABLE ON)
  endif()
elseif(APPLE)
  if(TAE_ENABLE_COREAUDIO)
    set(TAE_COREAUDIO_AVAILABLE ON)
  endif()
elseif(CMAKE_SYSTEM_NAME STREQUAL "Linux" OR (UNIX AND NOT APPLE AND NOT ANDROID))
  if(TAE_ENABLE_ALSA)
    find_package(ALSA QUIET)
    if(ALSA_FOUND)
      set(TAE_ALSA_AVAILABLE ON)
    else()
      message(WARNING "ALSA development libraries were not found; ALSA backend will be disabled.")
      set(TAE_ENABLE_ALSA OFF CACHE BOOL "Enable the Linux ALSA backend" FORCE)
    endif()
  endif()
endif()
if(NOT WIN32 AND TAE_ENABLE_MINIAUDIO)
  message(WARNING "miniaudio PoC is currently limited to Windows WASAPI Shared/default PCM builds.")
endif()

set(TAE_DSD_READER_SOURCES
  decoder/DsdReader.cpp
  decoder/DstDecoder.cpp
  decoder/SacdDstDecoderProvider.cpp
  decoder/vendor/dstdec/dstdec.cpp
  decoder/SacdIsoDemuxer.cpp
  decoder/ScarletbookToc.cpp
)

set(TAE_ENGINE_SOURCES
  core/AudioBuffer.cpp
  core/AudioPipeline.cpp
  core/DsdMuteGuard.cpp
  core/AudioTypes.cpp
  core/DiagnosticLog.cpp
  core/TwilightAudioEngine.cpp
  analysis/BpmAnalyzer.cpp
  analysis/LoudnessAnalyzer.cpp
  media/PcmSegmentRenderer.cpp
  automix-native/AutoMixAdapter.cpp
  decoder/DopPacker.cpp
  ${TAE_DSD_READER_SOURCES}
  decoder/FFmpegDecoder.cpp
  devices/DeviceCatalog.cpp
  devices/DeviceManager.cpp
  dsp/ChannelRouter.cpp
  dsp/ConvolverProcessor.cpp
  dsp/CrossfeedProcessor.cpp
  dsp/DspChain.cpp
  dsp/DspWorkspaceProcessors.cpp
  dsp/DsdDownrateProcessor.cpp
  dsp/FftSpectrumAnalyzer.cpp
  dsp/KissFftAdapter.cpp
  dsp/ParametricEqProcessor.cpp
  dsp/PcmToDsdModulator.cpp
  dsp/ReplayGainProcessor.cpp
  dsp/Vst3BridgeProcessor.cpp
  dsp/WsolaResampler.cpp
  metadata/AudioMetadataService.cpp
  output/OutputBackendFactory.cpp
  output/bridge/BridgeReceiver.cpp
  output/bridge/BridgeResampler.cpp
  output/OutputClock.cpp
  output/bridge/BridgeApi.cpp
  playlist/QueueManager.cpp
  plugins/PluginRegistry.cpp
  utils/StringUtils.cpp
)

add_subdirectory(automix-native)
add_library(twilight_audio_engine SHARED ${TAE_ENGINE_SOURCES})
target_link_libraries(twilight_audio_engine PRIVATE twilight_automix_native)

target_include_directories(twilight_audio_engine
  PUBLIC
    ${CMAKE_CURRENT_SOURCE_DIR}/include
  PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
)

target_compile_definitions(
  twilight_audio_engine
  PRIVATE
    TAE_BUILDING_LIBRARY=1
    TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO=${TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO}
)
target_link_libraries(twilight_audio_engine PRIVATE ${CMAKE_DL_LIBS})
if(UNIX AND NOT APPLE)
  target_link_options(twilight_audio_engine PRIVATE "-Wl,-Bsymbolic")
endif()
if(CMAKE_CXX_COMPILER_ID MATCHES "GNU|Clang")
  target_compile_options(twilight_audio_engine PRIVATE -g)
endif()

if(ANDROID)
  add_subdirectory(third_party/ebur128)
  set(EBUR128_INCLUDE_DIR "${CMAKE_CURRENT_SOURCE_DIR}/third_party/ebur128/upstream/ebur128")
  set(EBUR128_LIBRARY twilight_ebur128)
else()
  find_path(EBUR128_INCLUDE_DIR ebur128.h)
  find_library(EBUR128_LIBRARY NAMES ebur128 libebur128)
endif()
set(TAE_EBUR128_AVAILABLE OFF)
if(EBUR128_INCLUDE_DIR AND EBUR128_LIBRARY)
  set(TAE_EBUR128_AVAILABLE ON)
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_HAS_EBUR128=1)
  target_include_directories(twilight_audio_engine PRIVATE ${EBUR128_INCLUDE_DIR})
  target_link_libraries(twilight_audio_engine PRIVATE ${EBUR128_LIBRARY})
else()
  message(WARNING "libebur128 was not found; DSP loudness metering will use the built-in fallback.")
endif()

if(WIN32)
  add_compile_definitions(WIN32_LEAN_AND_MEAN NOMINMAX)
  target_compile_definitions(twilight_audio_engine PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
  set_target_properties(twilight_audio_engine PROPERTIES
    OUTPUT_NAME "twilight-audio-engine"
    PREFIX ""
    WINDOWS_EXPORT_ALL_SYMBOLS OFF
  )
else()
  set_target_properties(twilight_audio_engine PROPERTIES
    OUTPUT_NAME "twilight-audio-engine"
  )
endif()

if(NOT FFMPEG_FOUND)
  find_package(FFMPEG QUIET)
endif()
if(NOT FFMPEG_FOUND)
  find_path(FFMPEG_INCLUDE_DIR libavformat/avformat.h)
  find_library(FFMPEG_AVFORMAT_LIBRARY avformat)
  find_library(FFMPEG_AVCODEC_LIBRARY avcodec)
  find_library(FFMPEG_AVUTIL_LIBRARY avutil)
  find_library(FFMPEG_SWRESAMPLE_LIBRARY swresample)
  if(FFMPEG_INCLUDE_DIR AND FFMPEG_AVFORMAT_LIBRARY AND FFMPEG_AVCODEC_LIBRARY AND FFMPEG_AVUTIL_LIBRARY AND FFMPEG_SWRESAMPLE_LIBRARY)
    set(FFMPEG_FOUND TRUE)
    set(FFMPEG_INCLUDE_DIRS ${FFMPEG_INCLUDE_DIR})
    set(FFMPEG_LIBRARIES
      ${FFMPEG_AVFORMAT_LIBRARY}
      ${FFMPEG_AVCODEC_LIBRARY}
      ${FFMPEG_AVUTIL_LIBRARY}
      ${FFMPEG_SWRESAMPLE_LIBRARY}
    )
  endif()
endif()

set(TAE_FFMPEG_EXTRA_LIBS)
if(FFMPEG_FOUND AND TAE_ENABLE_SOXR)
  add_subdirectory(third_party/soxr)
  list(APPEND TAE_FFMPEG_EXTRA_LIBS twilight_soxr)
  # The separately replaceable library is staged beside the engine on Linux.
  set_target_properties(twilight_audio_engine PROPERTIES BUILD_RPATH_USE_ORIGIN ON)
endif()
if(WIN32)
  list(APPEND TAE_FFMPEG_EXTRA_LIBS ws2_32 secur32 ncrypt crypt32 bcrypt user32 atomic)
elseif(UNIX AND NOT APPLE)
  list(APPEND TAE_FFMPEG_EXTRA_LIBS atomic)
endif()

if(FFMPEG_FOUND)
  # Static FFmpeg's assembly references need local symbol binding in ELF DSOs.
  # Keep dynamically linked builds and the Windows/macOS loaders unchanged.
  set(TAE_FFMPEG_LINK_OPTIONS)
  if(UNIX AND NOT APPLE AND "${FFMPEG_LIBRARIES}" MATCHES "\\.a($|;)")
    list(APPEND TAE_FFMPEG_LINK_OPTIONS "LINKER:-Bsymbolic")
  endif()
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_HAS_FFMPEG=1)
  target_include_directories(twilight_audio_engine PRIVATE ${FFMPEG_INCLUDE_DIRS})
  target_link_libraries(twilight_audio_engine PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  target_link_options(twilight_audio_engine PRIVATE ${TAE_FFMPEG_LINK_OPTIONS})
else()
  message(WARNING "FFmpeg development libraries were not found; native playback will report TAE_RESULT_BACKEND_UNAVAILABLE.")
endif()

if(TAE_WASAPI_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/wasapi/WasapiFormatNegotiator.cpp
    output/wasapi/WasapiSharedBackend.cpp
    output/wasapi/WasapiExclusiveBackend.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_WASAPI=1)
  target_link_libraries(twilight_audio_engine PRIVATE ole32 uuid avrt)
endif()

if(TAE_MINIAUDIO_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE output/miniaudio/MiniaudioImplementation.cpp)
  target_sources(twilight_audio_engine PRIVATE output/miniaudio/MiniaudioPcmBackend.cpp)
  target_include_directories(twilight_audio_engine PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/third_party/miniaudio)
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_MINIAUDIO=1)
  target_link_libraries(twilight_audio_engine PRIVATE ole32 uuid avrt)
endif()

if(TAE_ASIO_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/asio/AsioBackend.cpp
    output/asio/AsioQuirkRegistry.cpp
    output/asio/DeviceCapabilityCache.cpp
    output/asio/AsioFormatSupport.cpp
    output/asio/AsioHelperHost.cpp
    output/asio/AsioHostQueries.cpp
    output/asio/helper/AsioHelperProcess.cpp
    output/asio/windows/AsioDriverCatalog.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_ASIO=1)
  target_link_libraries(twilight_audio_engine PRIVATE user32 advapi32 ole32)

  include(output/asio/helper/AsioHelperTargets.cmake)
  tae_add_asio_helper(twilight_asio_helper)
endif()

if(TAE_COREAUDIO_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/coreaudio/CoreAudioBackend.cpp
    output/coreaudio/CoreAudioExclusiveBackend.cpp
    output/coreaudio/RealCoreAudioHost.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_COREAUDIO=1)
  target_link_libraries(twilight_audio_engine PRIVATE
    "-framework CoreAudio"
    "-framework CoreFoundation"
    "-framework AudioToolbox"
    "-framework AudioUnit"
  )
endif()

if(TAE_ALSA_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/alsa/AlsaBackend.cpp
    output/alsa/RealAlsaHost.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_ALSA=1)
  target_include_directories(twilight_audio_engine PRIVATE ${ALSA_INCLUDE_DIRS})
  target_link_libraries(twilight_audio_engine PRIVATE ${ALSA_LIBRARIES})
endif()

if(TAE_OBOE_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/android/OboeOutputBackend.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_OBOE=1)
  if(ANDROID)
    target_link_libraries(twilight_audio_engine PRIVATE aaudio log dl)
  endif()
  find_package(oboe QUIET)
  if(oboe_FOUND)
    target_link_libraries(twilight_audio_engine PRIVATE oboe::oboe)
  endif()
  find_library(ANDROID_OPENSLES_LIB OpenSLES)
  if(ANDROID_OPENSLES_LIB)
    target_link_libraries(twilight_audio_engine PRIVATE ${ANDROID_OPENSLES_LIB})
  endif()
endif()

if(ANDROID AND TAE_ENABLE_USB_DIRECT)
  add_subdirectory(third_party/libusb)
  target_sources(twilight_audio_engine PRIVATE
    output/usb/LibusbOutputBackend.cpp
    output/usb/UsbPacketScheduler.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_USB_DIRECT=1)
  target_link_libraries(twilight_audio_engine PRIVATE twilight_usb)
endif()

if(TAE_IOS_AUDIOUNIT_AVAILABLE)
  target_sources(twilight_audio_engine PRIVATE
    output/ios/IosAudioUnitBackend.cpp
  )
  target_compile_definitions(twilight_audio_engine PRIVATE TAE_ENABLE_IOS_AUDIOUNIT=1)
  target_link_libraries(twilight_audio_engine PRIVATE
    "-framework AudioToolbox"
    "-framework AVFoundation"
    "-framework CoreAudio"
    "-framework CoreFoundation"
  )
endif()

if(TAE_BUILD_NAPI)
  if(APPLE)
    set(TAE_NAPI_RPATH "@loader_path")
  else()
    set(TAE_NAPI_RPATH "$ORIGIN")
  endif()
  add_library(twilight_audio_node MODULE napi/twilight_audio_node.cpp)
  if(WIN32)
    target_sources(twilight_audio_node PRIVATE napi/node_api_dynamic_win32.cpp)
  endif()
  target_link_libraries(twilight_audio_node PRIVATE twilight_audio_engine)
  target_include_directories(twilight_audio_node PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  target_compile_definitions(twilight_audio_node PRIVATE NAPI_VERSION=10)
  set_target_properties(twilight_audio_node PROPERTIES
    PREFIX ""
    SUFFIX ".node"
    BUILD_RPATH "${TAE_NAPI_RPATH}"
    INSTALL_RPATH "${TAE_NAPI_RPATH}"
  )
  if(APPLE)
    target_link_options(twilight_audio_node PRIVATE "-undefined" "dynamic_lookup")
  endif()
  if(CMAKE_CXX_COMPILER_ID MATCHES "GNU|Clang")
    target_compile_options(twilight_audio_node PRIVATE -g)
  endif()

  if(NOT TAE_NODE_INCLUDE_DIR)
    set(_tae_local_node_api_headers "${CMAKE_CURRENT_SOURCE_DIR}/../node_modules/node-api-headers/include")
    if(EXISTS "${_tae_local_node_api_headers}/node_api.h")
      set(TAE_NODE_INCLUDE_DIR "${_tae_local_node_api_headers}")
    endif()
  endif()

  if(TAE_NODE_INCLUDE_DIR)
    target_include_directories(twilight_audio_node PRIVATE ${TAE_NODE_INCLUDE_DIR})
  else()
    message(FATAL_ERROR "TAE_NODE_INCLUDE_DIR is not set and node_modules/node-api-headers/include was not found.")
  endif()

  # The headless Server shares FFmpeg codecs, without loading the audio engine or Electron.
  if(FFMPEG_FOUND)
    find_library(TAE_SWSCALE_LIBRARY NAMES swscale libswscale HINTS ${FFMPEG_LIBRARY_DIRS})
    if(TAE_SWSCALE_LIBRARY)
      add_library(twilight_image_node MODULE napi/twilight_image_node.cpp)
      target_include_directories(twilight_image_node PRIVATE ${TAE_NODE_INCLUDE_DIR} ${FFMPEG_INCLUDE_DIRS})
      target_link_libraries(twilight_image_node PRIVATE ${TAE_SWSCALE_LIBRARY} ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
      target_link_options(twilight_image_node PRIVATE ${TAE_FFMPEG_LINK_OPTIONS})
      target_compile_definitions(twilight_image_node PRIVATE NAPI_VERSION=10)
      set_target_properties(twilight_image_node PROPERTIES PREFIX "" SUFFIX ".node"
        BUILD_RPATH "${TAE_NAPI_RPATH}" INSTALL_RPATH "${TAE_NAPI_RPATH}")
      if(WIN32)
        target_sources(twilight_image_node PRIVATE napi/node_api_dynamic_win32.cpp)
      endif()
      if(APPLE)
        target_link_options(twilight_image_node PRIVATE "-undefined" "dynamic_lookup")
      elseif(MINGW)
        target_link_options(twilight_image_node PRIVATE "$<$<NOT:$<CONFIG:Debug>>:-Wl,--strip-debug>")
      endif()
    endif()
  endif()
endif()

message(STATUS "Twilight Audio Engine feature summary:")
message(STATUS "  WASAPI: ${TAE_WASAPI_AVAILABLE}")
message(STATUS "  ASIO compatibility backend: ${TAE_ASIO_AVAILABLE}")
message(STATUS "  CoreAudio: ${TAE_COREAUDIO_AVAILABLE}")
if(TAE_ALSA_AVAILABLE)
  message(STATUS "  ALSA: ${TAE_ALSA_AVAILABLE} (libraries: ${ALSA_LIBRARIES})")
else()
  message(STATUS "  ALSA: ${TAE_ALSA_AVAILABLE}")
endif()
message(STATUS "  Android Oboe: ${TAE_OBOE_AVAILABLE}")
message(STATUS "  iOS AudioUnit: ${TAE_IOS_AUDIOUNIT_AVAILABLE}")
message(STATUS "  FFmpeg: ${FFMPEG_FOUND}")
message(STATUS "  libebur128: ${TAE_EBUR128_AVAILABLE}")
message(STATUS "  Default Shared PCM provider: ${TAE_DEFAULT_PCM_PROVIDER}")
if(TAE_MINIAUDIO_AVAILABLE)
  message(STATUS "  miniaudio: built (version: 0.11.25, backend: WASAPI)")
else()
  message(STATUS "  miniaudio: not-built")
endif()
message(STATUS "  Node-API: ${TAE_BUILD_NAPI}")

if(TAE_REQUIRE_DESKTOP_AUDIO)
  if(NOT TAE_COREAUDIO_AVAILABLE AND NOT TAE_ALSA_AVAILABLE)
    message(FATAL_ERROR "Desktop audio requires CoreAudio on macOS or ALSA on Linux")
  endif()
  if(NOT FFMPEG_FOUND OR NOT TAE_EBUR128_AVAILABLE OR NOT TARGET twilight_soxr)
    message(FATAL_ERROR "Desktop audio requires FFmpeg, libebur128 and SoX resampling")
  endif()
endif()

if(TAE_BUILD_TESTS)
  enable_testing()
  add_executable(twilight_usb_transport_tests
    tests/usb_transport_tests.cpp output/usb/UsbPacketScheduler.cpp core/AudioTypes.cpp)
  add_test(NAME twilight_usb_transport_unit COMMAND twilight_usb_transport_tests)
  add_executable(twilight_audio_tests tests/engine_smoke.cpp)
  target_link_libraries(twilight_audio_tests PRIVATE twilight_audio_engine)
  add_test(NAME twilight_audio_engine_smoke COMMAND twilight_audio_tests)

  add_executable(twilight_dsp_tests
    tests/dsp_tests.cpp
    dsp/ChannelRouter.cpp
    dsp/ConvolverProcessor.cpp
    dsp/CrossfeedProcessor.cpp
    dsp/DspChain.cpp
    dsp/DspWorkspaceProcessors.cpp
    dsp/FftSpectrumAnalyzer.cpp
    dsp/KissFftAdapter.cpp
    dsp/ParametricEqProcessor.cpp
    dsp/ReplayGainProcessor.cpp
    dsp/Vst3BridgeProcessor.cpp
    dsp/WsolaResampler.cpp
    plugins/PluginRegistry.cpp
  )
  target_include_directories(twilight_dsp_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  target_compile_definitions(twilight_dsp_tests PRIVATE TAE_DSP_CHAIN_TESTS=1)
  target_link_libraries(twilight_dsp_tests PRIVATE ${CMAKE_DL_LIBS})
  if(TAE_EBUR128_AVAILABLE)
    target_compile_definitions(twilight_dsp_tests PRIVATE TAE_HAS_EBUR128=1)
    target_include_directories(twilight_dsp_tests PRIVATE ${EBUR128_INCLUDE_DIR})
    target_link_libraries(twilight_dsp_tests PRIVATE ${EBUR128_LIBRARY})
  endif()
  add_test(NAME twilight_dsp_unit COMMAND twilight_dsp_tests)
  # Exercise the exact source-built dependency Android uses, even on hosts with
  # a different (or missing) system libebur128 installation.
  if(NOT TARGET twilight_ebur128)
    add_subdirectory(third_party/ebur128)
  endif()
  add_executable(twilight_android_loudness_tests tests/loudness_meter_tests.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_android_loudness_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_android_loudness_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_android_loudness_unit COMMAND twilight_android_loudness_tests)
  if(FFMPEG_FOUND AND TAE_EBUR128_AVAILABLE)
    add_executable(twilight_loudness_layout_tests tests/loudness_layout_tests.cpp dsp/DspWorkspaceProcessors.cpp)
    target_compile_definitions(twilight_loudness_layout_tests PRIVATE TAE_HAS_EBUR128=1)
    target_link_libraries(twilight_loudness_layout_tests PRIVATE twilight_audio_engine twilight_ebur128)
    add_test(NAME twilight_loudness_layout_unit COMMAND twilight_loudness_layout_tests)
  endif()
  add_executable(twilight_true_peak_tests tests/true_peak_tests.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_true_peak_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_true_peak_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_true_peak_unit COMMAND twilight_true_peak_tests)
  if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
    target_compile_definitions(twilight_true_peak_tests PRIVATE TAE_TEST_WRAP_ALLOCATORS=1)
    target_link_options(twilight_true_peak_tests PRIVATE "-Wl,--wrap=malloc,--wrap=calloc,--wrap=free")
  endif()
  add_test(NAME twilight_true_peak_realtime_unit COMMAND twilight_true_peak_tests --realtime)
  add_executable(twilight_audio_monitor_tests tests/audio_monitor_tests.cpp
    dsp/FftSpectrumAnalyzer.cpp dsp/KissFftAdapter.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_audio_monitor_tests PRIVATE TAE_HAS_EBUR128=1 TAE_TEST_PEAK_BANDS=1)
  target_link_libraries(twilight_audio_monitor_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_audio_monitor_unit COMMAND twilight_audio_monitor_tests)
  add_executable(twilight_dynamics_response_tests tests/dynamics_response_tests.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_dynamics_response_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_dynamics_response_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_dynamics_response_unit COMMAND twilight_dynamics_response_tests)
  add_executable(twilight_spatial_response_tests tests/spatial_response_tests.cpp
    dsp/DspWorkspaceProcessors.cpp dsp/CrossfeedProcessor.cpp third_party/bs2b/upstream/bs2b.c)
  target_compile_definitions(twilight_spatial_response_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_spatial_response_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_spatial_response_unit COMMAND twilight_spatial_response_tests)
  add_executable(twilight_crossfeed_response_tests tests/crossfeed_response_tests.cpp
    dsp/CrossfeedProcessor.cpp third_party/bs2b/upstream/bs2b.c)
  if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
    target_compile_definitions(twilight_crossfeed_response_tests PRIVATE TAE_TEST_WRAP_ALLOCATORS=1)
    target_link_options(twilight_crossfeed_response_tests PRIVATE "-Wl,--wrap=malloc,--wrap=calloc,--wrap=free")
  endif()
  add_test(NAME twilight_crossfeed_response_unit COMMAND twilight_crossfeed_response_tests)
  add_executable(twilight_double_bridge_tests tests/double_bridge_tests.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_double_bridge_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_double_bridge_tests PRIVATE twilight_ebur128)
  add_test(NAME twilight_double_bridge_unit COMMAND twilight_double_bridge_tests)
  add_executable(twilight_android_loudness_realtime_tests tests/loudness_realtime_tests.cpp dsp/DspWorkspaceProcessors.cpp)
  target_compile_definitions(twilight_android_loudness_realtime_tests PRIVATE TAE_HAS_EBUR128=1)
  target_link_libraries(twilight_android_loudness_realtime_tests PRIVATE twilight_ebur128)
  if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
    target_compile_definitions(twilight_android_loudness_realtime_tests PRIVATE TAE_TEST_WRAP_ALLOCATORS=1)
    target_link_options(twilight_android_loudness_realtime_tests PRIVATE "-Wl,--wrap=malloc,--wrap=calloc,--wrap=free")
  endif()
  add_test(NAME twilight_android_loudness_realtime_unit COMMAND twilight_android_loudness_realtime_tests)
  add_executable(twilight_convolver_tests tests/convolver_tests.cpp dsp/ConvolverProcessor.cpp dsp/KissFftAdapter.cpp)
  target_include_directories(twilight_convolver_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_convolver_unit COMMAND twilight_convolver_tests)
  if(TAE_EBUR128_AVAILABLE)
    add_executable(twilight_loudness_realtime_tests tests/loudness_realtime_tests.cpp dsp/DspWorkspaceProcessors.cpp)
    target_compile_definitions(twilight_loudness_realtime_tests PRIVATE TAE_HAS_EBUR128=1)
    target_include_directories(twilight_loudness_realtime_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${EBUR128_INCLUDE_DIR})
    target_link_libraries(twilight_loudness_realtime_tests PRIVATE ${EBUR128_LIBRARY})
    if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
      target_compile_definitions(twilight_loudness_realtime_tests PRIVATE TAE_TEST_WRAP_ALLOCATORS=1)
      target_link_options(twilight_loudness_realtime_tests PRIVATE "-Wl,--wrap=malloc,--wrap=calloc,--wrap=free")
    endif()
    add_test(NAME twilight_loudness_realtime_unit COMMAND twilight_loudness_realtime_tests)
  endif()

  add_executable(twilight_channel_router_tests
    tests/channel_router_tests.cpp
    dsp/ChannelRouter.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_channel_router_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_channel_router_unit COMMAND twilight_channel_router_tests)

  add_executable(twilight_wsola_tests
    tests/wsola_tests.cpp
    dsp/WsolaResampler.cpp
  )
  target_include_directories(twilight_wsola_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_wsola_unit COMMAND twilight_wsola_tests)
  add_executable(twilight_wsola_performance tests/wsola_performance.cpp dsp/WsolaResampler.cpp)
  target_include_directories(twilight_wsola_performance PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_wsola_performance_gate COMMAND twilight_wsola_performance)

  add_executable(twilight_audio_buffer_tests
    tests/audio_buffer_tests.cpp
    core/AudioBuffer.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_audio_buffer_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(MINGW AND CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
    # Source-only lock checks miss libstdc++'s mutex-backed atomic notification.
    target_compile_definitions(twilight_audio_buffer_tests PRIVATE TAE_TEST_RENDER_MUTEX_WRAP=1)
    target_link_options(twilight_audio_buffer_tests PRIVATE "-Wl,--wrap=pthread_mutex_lock")
  endif()
  add_test(NAME twilight_audio_buffer_unit COMMAND twilight_audio_buffer_tests)
  set_tests_properties(twilight_audio_buffer_unit PROPERTIES TIMEOUT 20)

  add_executable(twilight_diagnostic_log_tests
    tests/diagnostic_log_tests.cpp
    core/DiagnosticLog.cpp
  )
  target_include_directories(twilight_diagnostic_log_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_diagnostic_log_unit COMMAND twilight_diagnostic_log_tests)

  add_library(twilight_test_gain_dsp_plugin SHARED tests/test_gain_dsp_plugin.cpp)
  target_include_directories(twilight_test_gain_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_test_fault_dsp_plugin SHARED tests/test_fault_dsp_plugin.cpp)
  target_include_directories(twilight_test_fault_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_test_bad_abi_dsp_plugin SHARED tests/test_bad_abi_dsp_plugin.cpp)
  target_include_directories(twilight_test_bad_abi_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_test_invalid_param_dsp_plugin SHARED tests/test_invalid_param_dsp_plugin.cpp)
  target_include_directories(twilight_test_invalid_param_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_crossfeed_dsp_plugin SHARED tests/test_crossfeed_dsp_plugin.cpp)
  target_include_directories(twilight_crossfeed_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_test_crash_dsp_plugin SHARED tests/test_crash_dsp_plugin.cpp)
  target_include_directories(twilight_test_crash_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  add_library(twilight_test_v2_gain_dsp_plugin SHARED tests/test_v2_gain_dsp_plugin.cpp)
  target_include_directories(twilight_test_v2_gain_dsp_plugin PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  if(WIN32)
    set_target_properties(twilight_test_gain_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_test_fault_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_test_bad_abi_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_test_invalid_param_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_crossfeed_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_test_crash_dsp_plugin PROPERTIES PREFIX "")
    set_target_properties(twilight_test_v2_gain_dsp_plugin PROPERTIES PREFIX "")
  endif()

  add_executable(twilight_native_dsp_plugin_tests
    tests/native_dsp_plugin_tests.cpp
    plugins/PluginRegistry.cpp
  )
  target_include_directories(twilight_native_dsp_plugin_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/include)
  target_link_libraries(twilight_native_dsp_plugin_tests PRIVATE twilight_audio_engine)
  add_test(
    NAME twilight_native_dsp_plugin_unit
    COMMAND twilight_native_dsp_plugin_tests
      $<TARGET_FILE:twilight_test_gain_dsp_plugin>
      $<TARGET_FILE:twilight_test_fault_dsp_plugin>
      $<TARGET_FILE:twilight_test_bad_abi_dsp_plugin>
      $<TARGET_FILE:twilight_test_invalid_param_dsp_plugin>
      $<TARGET_FILE:twilight_crossfeed_dsp_plugin>
      $<TARGET_FILE:twilight_test_crash_dsp_plugin>
      $<TARGET_FILE:twilight_test_v2_gain_dsp_plugin>
  )
  add_test(
    NAME twilight_native_dsp_plugin_crash_fixture
    COMMAND twilight_native_dsp_plugin_tests
      --expect-crash-fixture
      $<TARGET_FILE:twilight_test_crash_dsp_plugin>
  )

  add_executable(twilight_metadata_tests
    metadata/metadata_tests.cpp
    tests/AudioFixtureLibrary.cpp
    metadata/AudioMetadataService.cpp
    decoder/SacdIsoDemuxer.cpp
    decoder/ScarletbookToc.cpp
    decoder/DstDecoder.cpp
    decoder/SacdDstDecoderProvider.cpp
    decoder/vendor/dstdec/dstdec.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_metadata_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(FFMPEG_FOUND)
    target_compile_definitions(twilight_metadata_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_metadata_tests PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_metadata_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  endif()
  add_test(NAME twilight_metadata_unit COMMAND twilight_metadata_tests)

  add_executable(twilight_bitperfect_tests
    tests/bitperfect_tests.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_bitperfect_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_bitperfect_unit COMMAND twilight_bitperfect_tests)

  add_executable(twilight_ffmpeg_decoder_tests
    tests/ffmpeg_decoder_tests.cpp
    tests/AudioFixtureLibrary.cpp
    decoder/FFmpegDecoder.cpp
    ${TAE_DSD_READER_SOURCES}
    core/DiagnosticLog.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_ffmpeg_decoder_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(FFMPEG_FOUND)
    target_compile_definitions(twilight_ffmpeg_decoder_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_ffmpeg_decoder_tests PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_ffmpeg_decoder_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  endif()
  add_test(NAME twilight_ffmpeg_decoder_unit COMMAND twilight_ffmpeg_decoder_tests)

  if(FFMPEG_FOUND)
    add_executable(twilight_channel_layout_tests
      tests/channel_layout_tests.cpp dsp/DspWorkspaceProcessors.cpp decoder/FFmpegDecoder.cpp
      ${TAE_DSD_READER_SOURCES} core/DiagnosticLog.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_channel_layout_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_channel_layout_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_channel_layout_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_channel_layout_unit COMMAND twilight_channel_layout_tests)
    add_executable(twilight_pcm_segment_tests
      tests/pcm_segment_tests.cpp media/PcmSegmentRenderer.cpp decoder/FFmpegDecoder.cpp
      ${TAE_DSD_READER_SOURCES} core/DiagnosticLog.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_pcm_segment_tests PRIVATE TAE_HAS_FFMPEG=1 TAE_BUILDING_LIBRARY=1)
    target_include_directories(twilight_pcm_segment_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_pcm_segment_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_pcm_segment_unit COMMAND twilight_pcm_segment_tests)
    add_executable(twilight_resampler_response_tests
      tests/resampler_response_tests.cpp decoder/FFmpegDecoder.cpp
      ${TAE_DSD_READER_SOURCES}
      core/DiagnosticLog.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_resampler_response_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_resampler_response_tests PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_resampler_response_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_resampler_response_unit COMMAND twilight_resampler_response_tests)
    add_executable(twilight_usb_pcm_decoder_tests
      tests/usb_pcm_decoder_tests.cpp decoder/FFmpegDecoder.cpp
      ${TAE_DSD_READER_SOURCES}
      core/DiagnosticLog.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_usb_pcm_decoder_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_usb_pcm_decoder_tests PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_usb_pcm_decoder_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_usb_pcm_decoder_unit COMMAND twilight_usb_pcm_decoder_tests)
    add_executable(twilight_convolver_format_tests
      tests/convolver_format_tests.cpp dsp/ConvolverProcessor.cpp dsp/KissFftAdapter.cpp
      decoder/FFmpegDecoder.cpp ${TAE_DSD_READER_SOURCES}
      core/DiagnosticLog.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_convolver_format_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_convolver_format_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_convolver_format_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_convolver_format_unit COMMAND twilight_convolver_format_tests "${CMAKE_CURRENT_BINARY_DIR}")
  endif()

  add_executable(twilight_dsd_dop_tests
    tests/dsd_dop_tests.cpp
    metadata/AudioMetadataService.cpp
    decoder/DopPacker.cpp
    decoder/DsdReader.cpp
    decoder/SacdIsoDemuxer.cpp
    decoder/ScarletbookToc.cpp
    decoder/DstDecoder.cpp
    decoder/SacdDstDecoderProvider.cpp
    decoder/vendor/dstdec/dstdec.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_dsd_dop_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(FFMPEG_FOUND)
    target_sources(twilight_dsd_dop_tests PRIVATE decoder/FFmpegDecoder.cpp core/DiagnosticLog.cpp)
    target_compile_definitions(twilight_dsd_dop_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_dsd_dop_tests PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_dsd_dop_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  endif()
  add_test(NAME twilight_dsd_dop_unit COMMAND twilight_dsd_dop_tests)

  add_executable(twilight_dsd_mute_guard_tests
    tests/dsd_mute_guard_tests.cpp
    core/DsdMuteGuard.cpp
  )
  target_include_directories(twilight_dsd_mute_guard_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_dsd_mute_guard_unit COMMAND twilight_dsd_mute_guard_tests)

  add_executable(twilight_dsd_downrate_tests
    tests/dsd_downrate_tests.cpp
    dsp/DsdDownrateProcessor.cpp
  )
  target_include_directories(twilight_dsd_downrate_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_dsd_downrate_unit COMMAND twilight_dsd_downrate_tests)

  add_executable(twilight_pcm_to_dsd_tests
    tests/pcm_to_dsd_tests.cpp
    dsp/PcmToDsdModulator.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_pcm_to_dsd_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_pcm_to_dsd_unit COMMAND twilight_pcm_to_dsd_tests)

  add_executable(twilight_queue_tests
    tests/queue_tests.cpp
    playlist/QueueManager.cpp
  )
  target_include_directories(twilight_queue_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_queue_unit COMMAND twilight_queue_tests)

  add_executable(twilight_backend_factory_tests
    tests/backend_factory_tests.cpp
    output/OutputBackendFactory.test.cpp
    output/OutputBackendFactory.cpp
    core/AudioTypes.cpp
  )
  add_executable(twilight_bridge_receiver_tests tests/bridge_receiver_tests.cpp
    output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
  target_include_directories(twilight_bridge_receiver_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_bridge_receiver_unit COMMAND twilight_bridge_receiver_tests)
  add_executable(twilight_bridge_formats_tests tests/bridge_formats_tests.cpp
    output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
  target_include_directories(twilight_bridge_formats_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_bridge_formats_unit COMMAND twilight_bridge_formats_tests)
  add_executable(twilight_bridge_automix_plan_tests tests/bridge_automix_plan_tests.cpp)
  target_include_directories(twilight_bridge_automix_plan_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  target_link_libraries(twilight_bridge_automix_plan_tests PRIVATE twilight_automix_native)
  add_test(NAME twilight_bridge_automix_plan_unit COMMAND twilight_bridge_automix_plan_tests)
  add_executable(twilight_bridge_timed_tests tests/bridge_timed_tests.cpp
    output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
  target_include_directories(twilight_bridge_timed_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_bridge_timed_unit COMMAND twilight_bridge_timed_tests)
  if(FFMPEG_FOUND)
    add_executable(twilight_bridge_resampler_tests tests/bridge_resampler_tests.cpp output/bridge/BridgeResampler.cpp)
    target_compile_definitions(twilight_bridge_resampler_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_bridge_resampler_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_bridge_resampler_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_bridge_resampler_unit COMMAND twilight_bridge_resampler_tests)
    add_executable(twilight_bridge_adaptive_tests tests/bridge_adaptive_tests.cpp
      output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_bridge_adaptive_tests PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_bridge_adaptive_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_bridge_adaptive_tests PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_test(NAME twilight_bridge_adaptive_unit COMMAND twilight_bridge_adaptive_tests)
    add_executable(twilight_bridge_sync_fixture tests/bridge_sync_fixture.cpp
      output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_bridge_sync_fixture PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_bridge_sync_fixture PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_bridge_sync_fixture PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
    add_executable(twilight_bridge_group_fixture tests/bridge_group_fixture.cpp
      output/bridge/BridgeReceiver.cpp output/bridge/BridgeResampler.cpp output/OutputClock.cpp core/AudioTypes.cpp)
    target_compile_definitions(twilight_bridge_group_fixture PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_bridge_group_fixture PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_bridge_group_fixture PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  endif()
  target_include_directories(twilight_backend_factory_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  target_compile_definitions(
    twilight_backend_factory_tests
    PRIVATE TAE_TEST_MINIAUDIO_AVAILABLE=$<BOOL:${TAE_MINIAUDIO_AVAILABLE}>
    TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO=${TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO}
  )
  target_link_libraries(twilight_backend_factory_tests PRIVATE twilight_audio_engine)
  add_test(NAME twilight_backend_factory_unit COMMAND twilight_backend_factory_tests)
  add_test(
    NAME twilight_pcm_provider_miniaudio_unit
    COMMAND twilight_backend_factory_tests --provider-miniaudio
  )
  add_test(
    NAME twilight_pcm_provider_invalid_unit
    COMMAND twilight_backend_factory_tests --provider-invalid
  )
  add_test(
    NAME twilight_pcm_provider_special_unit
    COMMAND twilight_backend_factory_tests --provider-special
  )
  add_test(
    NAME twilight_pcm_provider_default_unit
    COMMAND twilight_backend_factory_tests --provider-default
  )

  add_executable(twilight_platform_backend_smoke
    tests/platform_backend_smoke.cpp
    output/android/OboeOutputBackend.cpp
    output/ios/IosAudioUnitBackend.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_platform_backend_smoke PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  target_link_libraries(twilight_platform_backend_smoke PRIVATE twilight_audio_engine)
  if(TAE_WASAPI_AVAILABLE)
    add_executable(twilight_wasapi_clock_tests tests/wasapi_clock_tests.cpp)
    target_include_directories(twilight_wasapi_clock_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_wasapi_clock_tests PRIVATE TAE_ENABLE_WASAPI=1)
    target_link_libraries(twilight_wasapi_clock_tests PRIVATE ole32 uuid)
    add_test(NAME twilight_wasapi_clock_unit COMMAND twilight_wasapi_clock_tests)
    target_sources(twilight_platform_backend_smoke PRIVATE
      output/OutputClock.cpp
      output/wasapi/WasapiFormatNegotiator.cpp
      output/wasapi/WasapiSharedBackend.cpp
      output/wasapi/WasapiExclusiveBackend.cpp
    )
    target_compile_definitions(twilight_platform_backend_smoke PRIVATE TAE_ENABLE_WASAPI=1)
    target_link_libraries(twilight_platform_backend_smoke PRIVATE ole32 uuid avrt)
  endif()
  if(TAE_COREAUDIO_AVAILABLE)
    target_sources(twilight_platform_backend_smoke PRIVATE
      output/coreaudio/CoreAudioBackend.cpp
      output/coreaudio/CoreAudioExclusiveBackend.cpp
      output/coreaudio/RealCoreAudioHost.cpp
    )
    target_compile_definitions(twilight_platform_backend_smoke PRIVATE TAE_ENABLE_COREAUDIO=1)
    target_link_libraries(twilight_platform_backend_smoke PRIVATE
      "-framework CoreAudio"
      "-framework CoreFoundation"
      "-framework AudioToolbox"
      "-framework AudioUnit"
    )
  endif()
  if(TAE_ALSA_AVAILABLE)
    target_sources(twilight_platform_backend_smoke PRIVATE output/alsa/AlsaBackend.cpp)
    target_compile_definitions(twilight_platform_backend_smoke PRIVATE TAE_ENABLE_ALSA=1)
    target_include_directories(twilight_platform_backend_smoke PRIVATE ${ALSA_INCLUDE_DIRS})
    target_link_libraries(twilight_platform_backend_smoke PRIVATE ${ALSA_LIBRARIES})
  endif()
  add_test(NAME twilight_platform_backend_smoke COMMAND twilight_platform_backend_smoke)

  add_executable(twilight_miniaudio_backend_tests
    tests/miniaudio_backend_tests.cpp
    devices/DeviceCatalog.cpp
    devices/DeviceCatalog.test.cpp
    output/miniaudio/MiniaudioPcmBackend.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_miniaudio_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(TAE_MINIAUDIO_AVAILABLE)
    target_sources(twilight_miniaudio_backend_tests PRIVATE
      output/OutputClock.cpp
      output/miniaudio/MiniaudioImplementation.cpp
      output/OutputBackendFactory.cpp
      output/wasapi/WasapiFormatNegotiator.cpp
      output/wasapi/WasapiSharedBackend.cpp
      output/wasapi/WasapiExclusiveBackend.cpp
    )
    target_include_directories(twilight_miniaudio_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/third_party/miniaudio)
    target_compile_definitions(
      twilight_miniaudio_backend_tests
      PRIVATE
        TAE_ENABLE_MINIAUDIO=1
        TAE_ENABLE_WASAPI=1
        TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO=${TAE_DEFAULT_PCM_PROVIDER_MINIAUDIO}
    )
    target_link_libraries(twilight_miniaudio_backend_tests PRIVATE ole32 uuid avrt)
  endif()
  add_test(NAME twilight_miniaudio_backend_unit COMMAND twilight_miniaudio_backend_tests)

  if(TAE_WASAPI_AVAILABLE)
    add_executable(twilight_wasapi_format_negotiator_tests
      tests/wasapi_format_negotiator_tests.cpp
      output/wasapi/WasapiFormatNegotiator.cpp
      core/AudioTypes.cpp
    )
    target_include_directories(twilight_wasapi_format_negotiator_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_wasapi_format_negotiator_tests PRIVATE TAE_ENABLE_WASAPI=1)
    target_link_libraries(twilight_wasapi_format_negotiator_tests PRIVATE ole32 uuid)
    add_test(NAME twilight_wasapi_format_negotiator_unit COMMAND twilight_wasapi_format_negotiator_tests)
  endif()

  if(TAE_ASIO_AVAILABLE)
    add_executable(twilight_asio_backend_tests
      tests/asio_backend_tests.cpp
      output/asio/AsioBackend.cpp
      output/asio/AsioQuirkRegistry.cpp
      output/asio/DeviceCapabilityCache.cpp
      output/asio/AsioFormatSupport.cpp
      output/asio/AsioHelperHost.cpp
      output/asio/AsioHostQueries.cpp
      output/asio/MockAsioHost.cpp
      output/asio/helper/AsioHelperProcess.cpp
      output/asio/windows/AsioDriverCatalog.cpp
      core/AudioTypes.cpp
      core/DiagnosticLog.cpp
    )
    target_include_directories(twilight_asio_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_asio_backend_tests PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_backend_tests PRIVATE user32 advapi32 ole32)
    add_dependencies(twilight_asio_backend_tests twilight_asio_helper)
    add_test(NAME twilight_asio_backend_unit COMMAND twilight_asio_backend_tests)
    add_test(NAME twilight_asio_helper_selftest COMMAND twilight_asio_helper --self-test)

    add_executable(twilight_asio_driver_compatibility_tests
      tests/asio_driver_compatibility_tests.cpp
      output/asio/AsioFormatSupport.cpp
      output/asio/DeviceCapabilityCache.cpp
      output/asio/windows/AsioDriverCatalog.cpp
      output/asio/windows/AsioDriverSession.cpp
      output/asio/windows/AsioControlThread.cpp
      output/asio/windows/AsioCallbackRouter.cpp
      output/asio/AsioHostQueries.cpp
      output/asio/AsioHelperHost.cpp
      output/asio/helper/AsioHelperProcess.cpp
      core/AudioTypes.cpp
    )
    target_include_directories(twilight_asio_driver_compatibility_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_asio_driver_compatibility_tests PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_driver_compatibility_tests PRIVATE ole32 uuid advapi32 user32)
    add_test(NAME twilight_asio_driver_compatibility_unit COMMAND twilight_asio_driver_compatibility_tests)
    set_tests_properties(twilight_asio_driver_compatibility_unit PROPERTIES TIMEOUT 30)

    add_executable(twilight_asio_helper_fixture
      output/asio/helper/AsioHelperFixture.cpp
      output/asio/helper/AsioHelperServer.cpp
      core/AudioTypes.cpp
    )
    target_include_directories(twilight_asio_helper_fixture PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_asio_helper_fixture PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_helper_fixture PRIVATE user32)
    set_target_properties(
      twilight_asio_helper_fixture
      PROPERTIES OUTPUT_NAME "twilight-asio-helper-fixture"
    )

    add_executable(twilight_asio_helper_parent_fixture
      output/asio/helper/AsioHelperParentFixture.cpp
      output/asio/helper/AsioHelperProcess.cpp
      core/AudioTypes.cpp
    )
    target_include_directories(
      twilight_asio_helper_parent_fixture
      PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}
    )
    target_compile_definitions(twilight_asio_helper_parent_fixture PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_helper_parent_fixture PRIVATE user32)
    set_target_properties(
      twilight_asio_helper_parent_fixture
      PROPERTIES OUTPUT_NAME "twilight-asio-helper-parent-fixture"
    )

    add_executable(twilight_asio_helper_process_tests
      output/asio/helper/AsioHelperProcess.test.cpp
      output/asio/windows/AsioDriverCatalog.cpp
      output/asio/AsioHelperHost.cpp
      output/asio/DeviceCapabilityCache.cpp
      output/asio/helper/AsioHelperProcess.cpp
      core/AudioTypes.cpp
    )
    target_include_directories(
      twilight_asio_helper_process_tests
      PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}
    )
    target_compile_definitions(twilight_asio_helper_process_tests PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_helper_process_tests PRIVATE user32 advapi32 ole32)
    add_dependencies(
      twilight_asio_helper_process_tests
      twilight_asio_helper_fixture
      twilight_asio_helper_parent_fixture
    )
    if(MINGW)
      foreach(_tae_unicode_target IN ITEMS
          twilight_asio_helper_fixture
          twilight_asio_helper_parent_fixture
          twilight_asio_helper_process_tests)
        target_link_options(${_tae_unicode_target} PRIVATE -municode)
      endforeach()
    endif()
    add_test(
      NAME twilight_asio_helper_process_unit
      COMMAND
        twilight_asio_helper_process_tests
        $<TARGET_FILE:twilight_asio_helper_fixture>
        $<TARGET_FILE:twilight_asio_helper_parent_fixture>
    )
    set_tests_properties(twilight_asio_helper_process_unit PROPERTIES TIMEOUT 30)
  endif()

  if(TAE_ASIO_AVAILABLE)
    add_executable(twilight_asio_helper_layout output/asio/helper/AsioHelperLayout.cpp)
    add_executable(twilight_asio_abi_checks output/asio/abi/AsioAbiChecks.cpp)
    target_include_directories(twilight_asio_abi_checks PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_link_libraries(twilight_asio_abi_checks PRIVATE ole32 uuid)
    add_test(NAME twilight_asio_abi_checks COMMAND twilight_asio_abi_checks)

    add_executable(twilight_asio_abi_manifest output/asio/abi/AsioAbiManifest.cpp)
    target_include_directories(twilight_asio_abi_manifest PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_link_libraries(twilight_asio_abi_manifest PRIVATE ole32 uuid)
    add_test(NAME twilight_asio_abi_manifest COMMAND twilight_asio_abi_manifest)

    add_executable(twilight_asio_abi_cross_dll_tests tests/asio_abi_cross_dll_tests.cpp)
    target_include_directories(twilight_asio_abi_cross_dll_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_link_libraries(twilight_asio_abi_cross_dll_tests PRIVATE ole32 uuid)
    add_test(NAME twilight_asio_abi_cross_dll COMMAND twilight_asio_abi_cross_dll_tests)
    set_tests_properties(twilight_asio_abi_cross_dll PROPERTIES SKIP_RETURN_CODE 77)

    add_executable(twilight_asio_control_thread_tests
      output/asio/windows/AsioControlThread.test.cpp
      output/asio/windows/AsioControlThread.cpp
    )
    target_include_directories(twilight_asio_control_thread_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    target_compile_definitions(twilight_asio_control_thread_tests PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_asio_control_thread_tests PRIVATE ole32 uuid advapi32 user32)
    add_test(NAME twilight_asio_control_thread_unit COMMAND twilight_asio_control_thread_tests)
    set_tests_properties(twilight_asio_control_thread_unit PROPERTIES TIMEOUT 120)
  endif()

  add_executable(twilight_output_backend_tests
    tests/output_backend_tests.cpp
    output/asio/AsioBackend.cpp
    output/asio/AsioQuirkRegistry.cpp
    output/asio/DeviceCapabilityCache.cpp
    output/asio/AsioFormatSupport.cpp
    output/asio/AsioHostQueries.cpp
    output/asio/MockAsioHost.cpp
    core/AudioTypes.cpp
    core/DiagnosticLog.cpp
  )
  target_include_directories(twilight_output_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(TAE_ASIO_AVAILABLE)
    target_sources(twilight_output_backend_tests PRIVATE
      output/asio/AsioHelperHost.cpp
      output/asio/helper/AsioHelperProcess.cpp
      output/asio/windows/AsioDriverCatalog.cpp
    )
    target_compile_definitions(twilight_output_backend_tests PRIVATE TAE_ENABLE_ASIO=1)
    target_link_libraries(twilight_output_backend_tests PRIVATE user32 advapi32 ole32)
    add_dependencies(twilight_output_backend_tests twilight_asio_helper)
  endif()
  add_test(NAME twilight_output_backend_unit COMMAND twilight_output_backend_tests)

  add_executable(twilight_runtime_queue_reroute_tests
    tests/runtime_queue_reroute_tests.cpp
    core/AudioBuffer.cpp
    core/AudioPipeline.cpp
    core/DsdMuteGuard.cpp
    core/AudioTypes.cpp
    core/DiagnosticLog.cpp
    core/TwilightAudioEngine.cpp
    analysis/BpmAnalyzer.cpp
    analysis/LoudnessAnalyzer.cpp
    decoder/DopPacker.cpp
    decoder/DsdReader.cpp
    decoder/SacdIsoDemuxer.cpp
    decoder/ScarletbookToc.cpp
    decoder/DstDecoder.cpp
    decoder/SacdDstDecoderProvider.cpp
    decoder/vendor/dstdec/dstdec.cpp
    dsp/ChannelRouter.cpp
    dsp/ConvolverProcessor.cpp
    dsp/CrossfeedProcessor.cpp
    dsp/DspChain.cpp
    dsp/DsdDownrateProcessor.cpp
    dsp/DspWorkspaceProcessors.cpp
    dsp/FftSpectrumAnalyzer.cpp
    dsp/KissFftAdapter.cpp
    dsp/ParametricEqProcessor.cpp
    dsp/PcmToDsdModulator.cpp
    dsp/ReplayGainProcessor.cpp
    dsp/WsolaResampler.cpp
    dsp/Vst3BridgeProcessor.cpp
    plugins/PluginRegistry.cpp
    playlist/QueueManager.cpp
  )
  target_include_directories(twilight_runtime_queue_reroute_tests PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
    ${CMAKE_CURRENT_SOURCE_DIR}/include
  )
  target_link_libraries(twilight_runtime_queue_reroute_tests PRIVATE ${CMAKE_DL_LIBS})
  target_sources(twilight_runtime_queue_reroute_tests PRIVATE automix-native/AutoMixAdapter.cpp)
  target_link_libraries(twilight_runtime_queue_reroute_tests PRIVATE twilight_automix_native)
  if(WIN32)
    # The fixture is a controlled process-level stand-in for the external VST3
    # host. It exercises the same shared-memory lifecycle without pretending
    # to validate a third-party VST3 module.
    add_executable(twilight_vst3_host_pressure_fixture tests/vst3_host_pressure_fixture.cpp)
    target_include_directories(twilight_vst3_host_pressure_fixture PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
    # MinGW needs this switch to select wmain; MSVC recognizes wmain directly.
    if(MINGW)
      target_link_options(twilight_vst3_host_pressure_fixture PRIVATE -municode)
    endif()
    set_target_properties(twilight_vst3_host_pressure_fixture PROPERTIES
      OUTPUT_NAME "twilight-vst3-host-pressure-fixture"
    )
    add_dependencies(twilight_runtime_queue_reroute_tests twilight_vst3_host_pressure_fixture)
    add_custom_command(
      TARGET twilight_runtime_queue_reroute_tests
      POST_BUILD
      COMMAND ${CMAKE_COMMAND} -E copy_if_different
        $<TARGET_FILE:twilight_vst3_host_pressure_fixture>
        $<TARGET_FILE_DIR:twilight_runtime_queue_reroute_tests>/twilight-vst3-host.exe
    )
    target_link_libraries(twilight_runtime_queue_reroute_tests PRIVATE psapi)
  endif()
  if(TAE_EBUR128_AVAILABLE)
    target_compile_definitions(twilight_runtime_queue_reroute_tests PRIVATE TAE_HAS_EBUR128=1)
    target_include_directories(twilight_runtime_queue_reroute_tests PRIVATE ${EBUR128_INCLUDE_DIR})
    target_link_libraries(twilight_runtime_queue_reroute_tests PRIVATE ${EBUR128_LIBRARY})
  endif()
  add_test(NAME twilight_runtime_queue_reroute_unit COMMAND twilight_runtime_queue_reroute_tests)

  # This is deliberately a native behavior gate, not an array-fill benchmark.
  # It drives the production AudioPipeline and FFmpeg decoder through a
  # controlled callback pump. Real-device scheduling remains an opt-in smoke.
  add_executable(twilight_audio_performance_gate
    tests/audio_performance_gate.cpp
    tests/AudioFixtureLibrary.cpp
    core/AudioBuffer.cpp
    core/AudioPipeline.cpp
    core/DsdMuteGuard.cpp
    core/AudioTypes.cpp
    core/DiagnosticLog.cpp
    core/TwilightAudioEngine.cpp
    metadata/AudioMetadataService.cpp
    analysis/BpmAnalyzer.cpp
    analysis/LoudnessAnalyzer.cpp
    decoder/DopPacker.cpp
    decoder/DsdReader.cpp
    decoder/SacdIsoDemuxer.cpp
    decoder/ScarletbookToc.cpp
    decoder/DstDecoder.cpp
    decoder/SacdDstDecoderProvider.cpp
    decoder/vendor/dstdec/dstdec.cpp
    decoder/FFmpegDecoder.cpp
    dsp/ChannelRouter.cpp
    dsp/ConvolverProcessor.cpp
    dsp/CrossfeedProcessor.cpp
    dsp/DspChain.cpp
    dsp/DsdDownrateProcessor.cpp
    dsp/DspWorkspaceProcessors.cpp
    dsp/FftSpectrumAnalyzer.cpp
    dsp/KissFftAdapter.cpp
    dsp/ParametricEqProcessor.cpp
    dsp/PcmToDsdModulator.cpp
    dsp/ReplayGainProcessor.cpp
    dsp/WsolaResampler.cpp
    dsp/Vst3BridgeProcessor.cpp
    plugins/PluginRegistry.cpp
    playlist/QueueManager.cpp
  )
  target_include_directories(twilight_audio_performance_gate PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
    ${CMAKE_CURRENT_SOURCE_DIR}/include
  )
  target_compile_definitions(twilight_audio_performance_gate PRIVATE TAE_BUILDING_LIBRARY=1)
  # NDEBUG is stripped from every test target at the end of this block.
  target_link_libraries(twilight_audio_performance_gate PRIVATE ${CMAKE_DL_LIBS})
  target_sources(twilight_audio_performance_gate PRIVATE automix-native/AutoMixAdapter.cpp)
  target_link_libraries(twilight_audio_performance_gate PRIVATE twilight_automix_native)
  if(FFMPEG_FOUND)
    target_compile_definitions(twilight_audio_performance_gate PRIVATE TAE_HAS_FFMPEG=1)
    target_include_directories(twilight_audio_performance_gate PRIVATE ${FFMPEG_INCLUDE_DIRS})
    target_link_libraries(twilight_audio_performance_gate PRIVATE ${FFMPEG_LIBRARIES} ${TAE_FFMPEG_EXTRA_LIBS})
  endif()
  if(TAE_EBUR128_AVAILABLE)
    target_compile_definitions(twilight_audio_performance_gate PRIVATE TAE_HAS_EBUR128=1)
    target_include_directories(twilight_audio_performance_gate PRIVATE ${EBUR128_INCLUDE_DIR})
    target_link_libraries(twilight_audio_performance_gate PRIVATE ${EBUR128_LIBRARY})
  endif()
  if(WIN32)
    add_dependencies(twilight_audio_performance_gate twilight_vst3_host_pressure_fixture)
    add_custom_command(
      TARGET twilight_audio_performance_gate
      POST_BUILD
      COMMAND ${CMAKE_COMMAND} -E copy_if_different
        $<TARGET_FILE:twilight_vst3_host_pressure_fixture>
        $<TARGET_FILE_DIR:twilight_audio_performance_gate>/twilight-vst3-host.exe
    )
    target_link_libraries(twilight_audio_performance_gate PRIVATE psapi)
  endif()
  add_test(NAME twilight_audio_performance_gate COMMAND twilight_audio_performance_gate)
  set_tests_properties(twilight_audio_performance_gate PROPERTIES TIMEOUT 180 SKIP_RETURN_CODE 77)
  add_test(NAME twilight_audio_pcm_transparency
    COMMAND twilight_audio_performance_gate --verify-neutral-pcm)
  set_tests_properties(twilight_audio_pcm_transparency PROPERTIES TIMEOUT 30 SKIP_RETURN_CODE 77)
  add_test(NAME twilight_audio_flac_tail_continuation
    COMMAND twilight_audio_performance_gate --verify-flac-tail)
  set_tests_properties(twilight_audio_flac_tail_continuation PROPERTIES TIMEOUT 20 SKIP_RETURN_CODE 77)
  add_test(NAME twilight_audio_channel_layout
    COMMAND twilight_audio_performance_gate --verify-channel-layout)
  set_tests_properties(twilight_audio_channel_layout PROPERTIES TIMEOUT 30 SKIP_RETURN_CODE 77)
  add_test(NAME twilight_audio_automix_continuation
    COMMAND twilight_audio_performance_gate --verify-automix-transport)
  set_tests_properties(twilight_audio_automix_continuation PROPERTIES TIMEOUT 45 SKIP_RETURN_CODE 77)

  add_executable(twilight_dst_decoder_tests
    tests/dst_decoder_tests.cpp
    decoder/DstDecoder.cpp
    decoder/vendor/dstdec/dstdec.cpp
  )
  target_include_directories(twilight_dst_decoder_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  add_test(NAME twilight_dst_decoder_unit COMMAND twilight_dst_decoder_tests)

  add_executable(twilight_coreaudio_backend_tests
    tests/coreaudio_backend_tests.cpp
    output/coreaudio/CoreAudioBackend.cpp
    output/coreaudio/CoreAudioExclusiveBackend.cpp
    output/coreaudio/MockCoreAudioHost.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_coreaudio_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(TAE_COREAUDIO_AVAILABLE)
    target_sources(twilight_coreaudio_backend_tests PRIVATE output/coreaudio/RealCoreAudioHost.cpp)
    target_compile_definitions(twilight_coreaudio_backend_tests PRIVATE TAE_ENABLE_COREAUDIO=1)
    target_link_libraries(twilight_coreaudio_backend_tests PRIVATE
      "-framework CoreAudio"
      "-framework CoreFoundation"
      "-framework AudioToolbox"
      "-framework AudioUnit"
    )
  endif()
  add_test(NAME twilight_coreaudio_backend_unit COMMAND twilight_coreaudio_backend_tests)

  add_executable(twilight_alsa_backend_tests
    tests/alsa_backend_tests.cpp
    output/alsa/AlsaBackend.cpp
    output/alsa/MockAlsaHost.cpp
    output/alsa/RealAlsaHost.cpp
    core/AudioTypes.cpp
  )
  target_include_directories(twilight_alsa_backend_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
  if(TAE_ALSA_AVAILABLE)
    target_compile_definitions(twilight_alsa_backend_tests PRIVATE TAE_ENABLE_ALSA=1)
    target_include_directories(twilight_alsa_backend_tests PRIVATE ${ALSA_INCLUDE_DIRS})
    target_link_libraries(twilight_alsa_backend_tests PRIVATE ${ALSA_LIBRARIES})
  endif()
  add_test(NAME twilight_alsa_backend_unit COMMAND twilight_alsa_backend_tests)

  # Every native test asserts its expectations with assert(). The Release
  # configuration defines NDEBUG, which deletes those calls outright -- and with
  # them any side effects in the asserted expression, e.g. assert(decoder.init(...)).
  # That silently turns the whole suite into a no-op that still reports "Passed".
  # Keep assertions live on every test target regardless of configuration.
  set(TAE_TEST_TARGETS
    twilight_resampler_response_tests
    twilight_usb_pcm_decoder_tests
    twilight_bridge_receiver_tests
    twilight_bridge_formats_tests
    twilight_bridge_automix_plan_tests
    twilight_bridge_timed_tests
    twilight_bridge_resampler_tests
    twilight_bridge_adaptive_tests
    twilight_bridge_sync_fixture
    twilight_bridge_group_fixture
    twilight_usb_transport_tests
    twilight_audio_tests
    twilight_dsp_tests
    twilight_convolver_tests
    twilight_convolver_format_tests
    twilight_loudness_realtime_tests
    twilight_android_loudness_tests
    twilight_loudness_layout_tests
    twilight_true_peak_tests
    twilight_audio_monitor_tests
    twilight_dynamics_response_tests
    twilight_spatial_response_tests
    twilight_crossfeed_response_tests
    twilight_double_bridge_tests
    twilight_android_loudness_realtime_tests
    twilight_channel_router_tests
    twilight_wsola_tests
    twilight_wsola_performance
    twilight_audio_buffer_tests
    twilight_diagnostic_log_tests
    twilight_native_dsp_plugin_tests
    twilight_metadata_tests
    twilight_bitperfect_tests
    twilight_ffmpeg_decoder_tests
    twilight_pcm_segment_tests
    twilight_channel_layout_tests
    twilight_dsd_dop_tests
    twilight_dsd_mute_guard_tests
    twilight_dsd_downrate_tests
    twilight_pcm_to_dsd_tests
    twilight_queue_tests
    twilight_backend_factory_tests
    twilight_miniaudio_backend_tests
    twilight_platform_backend_smoke
    twilight_wasapi_clock_tests
    twilight_wasapi_format_negotiator_tests
    twilight_asio_backend_tests
    twilight_asio_driver_compatibility_tests
    twilight_asio_helper
    twilight_asio_helper_process_tests
    twilight_asio_abi_checks
    twilight_asio_abi_manifest
    twilight_asio_abi_cross_dll_tests
    twilight_asio_control_thread_tests
    twilight_output_backend_tests
    twilight_runtime_queue_reroute_tests
    twilight_vst3_host_pressure_fixture
    twilight_audio_performance_gate
    twilight_dst_decoder_tests
    twilight_coreaudio_backend_tests
    twilight_alsa_backend_tests
  )
  foreach(tae_test_target IN LISTS TAE_TEST_TARGETS)
    if(TARGET ${tae_test_target})
      if(MSVC)
        target_compile_options(${tae_test_target} PRIVATE /UNDEBUG)
      else()
        target_compile_options(${tae_test_target} PRIVATE -UNDEBUG)
      endif()
    endif()
  endforeach()

endif()

# AudioBuffer's Windows producer wake must bypass libstdc++'s mutex-backed
# atomic notification. WaitOnAddress/WakeByAddress* are provided by this SDK lib.
if(WIN32)
  foreach(tae_buffer_target
      twilight_audio_engine twilight_audio_buffer_tests
      twilight_runtime_queue_reroute_tests twilight_audio_performance_gate)
    if(TARGET ${tae_buffer_target})
      target_link_libraries(${tae_buffer_target} PRIVATE synchronization)
    endif()
  endforeach()
endif()
