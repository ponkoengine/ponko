cmake_minimum_required(VERSION 3.18)
project(ponko_native_examples LANGUAGES C CXX)
set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(PONKO_LIBRARY_DIR "${CMAKE_CURRENT_LIST_DIR}/../../target/release" CACHE PATH "Directory containing the Rust cdylib")
set(PONKO_INCLUDE_DIR "${CMAKE_CURRENT_LIST_DIR}/../../include" CACHE PATH "Directory containing ponko.h and ponko.hpp")
# Use only the shared library: linking Rust staticlibs requires platform-specific dependencies.
if(WIN32)
    find_library(PONKO_LIBRARY NAMES ponko_ffi.dll.lib ponko_ffi PATHS "${PONKO_LIBRARY_DIR}" NO_DEFAULT_PATH REQUIRED)
elseif(APPLE)
    find_file(PONKO_LIBRARY NAMES libponko_ffi.dylib PATHS "${PONKO_LIBRARY_DIR}" NO_DEFAULT_PATH REQUIRED)
else()
    find_file(PONKO_LIBRARY NAMES libponko_ffi.so PATHS "${PONKO_LIBRARY_DIR}" NO_DEFAULT_PATH REQUIRED)
endif()
add_library(ponko_ffi INTERFACE)
target_include_directories(ponko_ffi INTERFACE "${PONKO_INCLUDE_DIR}")
target_link_libraries(ponko_ffi INTERFACE "${PONKO_LIBRARY}")
# glibc before 2.34 keeps pthread_create in libpthread: programs that start
# threads (the guide's, the tests) must link it.
find_package(Threads REQUIRED)
target_link_libraries(ponko_ffi INTERFACE Threads::Threads)
set(CMAKE_BUILD_RPATH "${PONKO_LIBRARY_DIR}")
# AddressSanitizer and UndefinedBehaviorSanitizer on the C and C++ programs
# (Clang or GCC): -DPONKO_SANITIZE=ON. Every heap block the library hands out
# comes from the C allocator, so ASan also checks the Rust side's frees and
# double frees of what the programs own. The command list is in
# book/src/contributing.md, "Running the unsafe-code checks".
option(PONKO_SANITIZE "Build the programs with AddressSanitizer and UndefinedBehaviorSanitizer" OFF)
if(PONKO_SANITIZE AND NOT MSVC)
    add_compile_options(-fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-omit-frame-pointer)
    add_link_options(-fsanitize=address,undefined)
endif()
function(ponko_native target source)
    add_executable(${target} ${source})
    target_link_libraries(${target} PRIVATE ponko_ffi)
    if(MSVC)
        target_compile_options(${target} PRIVATE /W4)
    else()
        target_compile_options(${target} PRIVATE -Wall -Wextra -Wpedantic)
    endif()
    if(WIN32)
        add_custom_command(TARGET ${target} POST_BUILD COMMAND ${CMAKE_COMMAND} -E copy_if_different "${PONKO_LIBRARY_DIR}/ponko_ffi.dll" "$<TARGET_FILE_DIR:${target}>")
    endif()
    # Games find textures in an assets/ folder next to the executable. All targets share
    # that folder, so the copy takes a lock (parallel builds raced on copy_directory).
    add_custom_command(TARGET ${target} POST_BUILD COMMAND ${CMAKE_COMMAND} "-DSRC=${CMAKE_CURRENT_LIST_DIR}/../../assets" "-DDST=$<TARGET_FILE_DIR:${target}>/assets" -P "${CMAKE_CURRENT_LIST_DIR}/copy-assets.cmake")
endfunction()
ponko_native(ponko_c_example main.c)
ponko_native(ponko_cpp_example main.cpp)
ponko_native(ponko_c_tests tests.c)
ponko_native(ponko_cpp_tests tests.cpp)
# Say so when the library was built with `--features webrtc`: the tests then
# check the WebRTC calls with the feature, not the error they give without it.
option(PONKO_WEBRTC "ponko_ffi was built with the webrtc feature" OFF)
if(PONKO_WEBRTC)
    target_compile_definitions(ponko_c_tests PRIVATE PONKO_WEBRTC=1)
    target_compile_definitions(ponko_cpp_tests PRIVATE PONKO_WEBRTC=1)
endif()
# Say so when the library was built with `--features mods-wasm`: the tests then
# call code mods, not check the error they give without it.
option(PONKO_MODS_WASM "ponko_ffi was built with the mods-wasm feature" OFF)
if(PONKO_MODS_WASM)
    target_compile_definitions(ponko_cpp_tests PRIVATE PONKO_MODS_WASM=1)
endif()
ponko_native(ponko_cpp_bench bench.cpp)
ponko_native(ponko_cpp_boids boids.cpp)
ponko_native(ponko_cpp_guide guide.cpp)
ponko_native(ponko_cpp_first_game first_game.cpp)
ponko_native(ponko_cpp_cookbook cookbook.cpp)
ponko_native(ponko_cpp_battle battle.cpp)
enable_testing()
add_test(NAME c_example COMMAND ponko_c_example)
add_test(NAME cpp_example COMMAND ponko_cpp_example)
add_test(NAME c_abi COMMAND ponko_c_tests)
add_test(NAME cpp_wrapper COMMAND ponko_cpp_tests)
add_test(NAME cpp_guide COMMAND ponko_cpp_guide)
add_test(NAME cpp_cookbook COMMAND ponko_cpp_cookbook)
add_test(NAME cpp_boids_headless COMMAND ponko_cpp_boids)
set_tests_properties(cpp_boids_headless PROPERTIES ENVIRONMENT "HEADLESS=1;BOIDS=2000;TICKS=30")
add_test(NAME cpp_battle_headless COMMAND ponko_cpp_battle)
set_tests_properties(cpp_battle_headless PROPERTIES ENVIRONMENT "HEADLESS=1;UNITS=2000;TICKS=600")
ponko_native(ponko_c_capability_schema capability_schema.c)
ponko_native(ponko_cpp_capability_schema capability_schema.cpp)
add_test(NAME c_capability_schema COMMAND ponko_c_capability_schema)
add_test(NAME cpp_capability_schema COMMAND ponko_cpp_capability_schema)
# A client written against the retained ABI 3 baseline header, linked to the current library.
ponko_native(ponko_c_abi_baseline abi_baseline.c)
target_include_directories(ponko_c_abi_baseline PRIVATE "${CMAKE_CURRENT_LIST_DIR}/../../crates/ponko_ffi/tests/fixtures/abi")
add_test(NAME c_abi_baseline COMMAND ponko_c_abi_baseline)
# A program built against the ponko.h v0.2.0 shipped (C ABI 2) is refused with a
# clear message (book/src/c-abi-1.0.md). BEFORE: ahead of the current ponko.h.
ponko_native(ponko_c_abi2_client abi2_client.c)
target_include_directories(ponko_c_abi2_client BEFORE PRIVATE "${CMAKE_CURRENT_LIST_DIR}/../../tests/fixtures/releases/v0.2.0")
add_test(NAME c_abi2_client COMMAND ponko_c_abi2_client)
# A shipped game: a program with a relative rpath loads the library next to it,
# not the one in the build folder it was linked against.
if(UNIX)
    ponko_native(ponko_c_shipped shipped.c)
    target_link_libraries(ponko_c_shipped PRIVATE ${CMAKE_DL_LIBS})
    set(PONKO_SHIPPED_DIR "${CMAKE_CURRENT_BINARY_DIR}/shipped")
    set_target_properties(ponko_c_shipped PROPERTIES
        RUNTIME_OUTPUT_DIRECTORY "${PONKO_SHIPPED_DIR}"
        BUILD_WITH_INSTALL_RPATH ON
        INSTALL_RPATH "$<IF:$<PLATFORM_ID:Darwin>,@executable_path,$ORIGIN>")
    add_custom_command(TARGET ponko_c_shipped POST_BUILD COMMAND ${CMAKE_COMMAND} -E copy_if_different "${PONKO_LIBRARY}" "${PONKO_SHIPPED_DIR}")
    add_test(NAME c_shipped COMMAND ponko_c_shipped)
endif()
ponko_native(ponko_c_dimensions dimensions.c)
ponko_native(ponko_cpp_dimensions dimensions.cpp)
add_test(NAME c_dimensions COMMAND ponko_c_dimensions)
add_test(NAME cpp_dimensions COMMAND ponko_cpp_dimensions)
# ponko.h and ponko.hpp next to windows.h, whose macros they must not trip over
# (off Windows, a stand-in defines the same macros).
ponko_native(ponko_c_windows_h windows_h.c)
ponko_native(ponko_cpp_windows_h windows_h.cpp)
add_test(NAME c_windows_h COMMAND ponko_c_windows_h)
add_test(NAME cpp_windows_h COMMAND ponko_cpp_windows_h)
# The guide's C snippets (book/src includes them by anchor).
ponko_native(ponko_c_guide guide.c)
add_test(NAME c_guide COMMAND ponko_c_guide)
ponko_native(ponko_cpp_window window.cpp)
add_test(NAME cpp_window_headless COMMAND ponko_cpp_window)
# The guide's first C++ game opens a window: a smoke run (PONKO_SMOKE, the
# engine's own) runs its setup and 600 ticks without one, finding crab.png.
add_test(NAME cpp_first_game_smoke COMMAND ponko_cpp_first_game)
set_tests_properties(cpp_first_game_smoke PROPERTIES ENVIRONMENT "PONKO_SMOKE=600" PASS_REGULAR_EXPRESSION "smoke run passed: 600 ticks")
# Coin Dash, the complete reference game (examples/coin_dash) ported to C++.
# Its scenario test runs the same input scenarios as the Rust game's tests,
# from the files they check against; the smoke run plays it through once.
ponko_native(ponko_cpp_coin_dash coin_dash/main.cpp)
ponko_native(ponko_cpp_coin_dash_scenarios coin_dash/scenarios.cpp)
add_test(NAME cpp_coin_dash_scenarios COMMAND ponko_cpp_coin_dash_scenarios "${CMAKE_CURRENT_LIST_DIR}/../coin_dash/scenarios")
add_test(NAME cpp_coin_dash_smoke COMMAND ponko_cpp_coin_dash --smoke headless)
set_tests_properties(cpp_coin_dash_smoke PROPERTIES ENVIRONMENT "PONKO_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR}/coin-dash-data")
