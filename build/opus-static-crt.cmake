# Handed to CMake when the opus crate builds libopus (see .cargo/config.toml).
#
# The app links the C runtime statically (+crt-static), so it runs on machines
# without the Visual C++ Redistributable. libopus's own CMakeLists forces the
# DLL runtime unless OPUS_STATIC_RUNTIME is on, and the two cannot be mixed in
# one executable (the link fails on __imp_floor and friends).
set(OPUS_STATIC_RUNTIME ON CACHE BOOL "Link libopus against the static MSVC runtime" FORCE)

# libopus optimized, whatever the generator. The opus crate builds with Ninja
# when `ninja` is on PATH, and CMake's release flags (/O2) stand. Without it,
# the Visual Studio generator gets the cmake crate's release flags instead,
# which carry no optimization, and cl's default is /Od: every call encoded
# 10 ms of the microphone in 0.35 ms instead of 0.10 ms, and decoded each
# packet in twice the time.
if(DEFINED CACHE{CMAKE_C_FLAGS_RELEASE}
   AND NOT "$CACHE{CMAKE_C_FLAGS_RELEASE}" MATCHES "(^| )[-/]O[12x]( |$)")
  set(CMAKE_C_FLAGS_RELEASE "$CACHE{CMAKE_C_FLAGS_RELEASE} /O2 /Ob2 /DNDEBUG"
      CACHE STRING "Flags used by the C compiler during RELEASE builds." FORCE)
endif()
