cmake_minimum_required(VERSION 3.18)
project(ponko_native_examples LANGUAGES C CXX)
set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
# The package a release archive holds in lib/cmake/ponko. From this source tree
# it takes the library cargo built, from PONKO_LIBRARY_DIR.
set(ponko_DIR "${CMAKE_CURRENT_LIST_DIR}/../../crates/ponko_ffi/cmake" CACHE PATH "Folder of ponko-config.cmake")
set(PONKO_LIBRARY_DIR "" CACHE PATH "Folder of the ponko_ffi library, if not the archive's or target/release")
find_package(ponko REQUIRED)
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
    target_link_libraries(${target} PRIVATE ponko::ponko)
    if(MSVC)
        target_compile_options(${target} PRIVATE /W4)
    else()
        target_compile_options(${target} PRIVATE -Wall -Wextra -Wpedantic)
    endif()
    # Games find textures in an assets/ folder next to the executable.
    ponko_bundle(${target} ASSETS "${CMAKE_CURRENT_LIST_DIR}/../../assets")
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
# Hosts players in a browser (web/smoke/cpp-multiplayer.mjs builds and runs it).
ponko_native(ponko_cpp_multiplayer multiplayer.cpp)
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
# A shipped game: ponko_bundle gives it the library next to it, and it loads
# that one, not the one in the build folder it was linked against.
if(UNIX)
    ponko_native(ponko_c_shipped shipped.c)
    target_link_libraries(ponko_c_shipped PRIVATE ${CMAKE_DL_LIBS})
    set_target_properties(ponko_c_shipped PROPERTIES RUNTIME_OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/shipped")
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
# Its scenario test plays the Rust game's round and this game's own menus;
# the smoke run plays it through once.
ponko_native(ponko_cpp_coin_dash coin_dash/main.cpp)
ponko_native(ponko_cpp_coin_dash_scenarios coin_dash/scenarios.cpp)
add_test(NAME cpp_coin_dash_scenarios COMMAND ponko_cpp_coin_dash_scenarios
  "${CMAKE_CURRENT_LIST_DIR}/coin_dash/scenarios/menus.json" "${CMAKE_CURRENT_LIST_DIR}/../coin_dash/scenarios/session.json")
add_test(NAME cpp_coin_dash_smoke COMMAND ponko_cpp_coin_dash --smoke headless)
set_tests_properties(cpp_coin_dash_smoke PROPERTIES ENVIRONMENT "PONKO_DATA_DIR=${CMAKE_CURRENT_BINARY_DIR}/coin-dash-data")
