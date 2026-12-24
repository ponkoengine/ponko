# Ponko for CMake: `find_package(ponko REQUIRED)`, CMake 3.18 or newer.
#
#   list(APPEND CMAKE_PREFIX_PATH "/path/to/ponko-vX.Y.Z-macos-arm64")  # or -DCMAKE_PREFIX_PATH=...
#   find_package(ponko REQUIRED)
#   add_executable(my_game main.cpp)
#   target_link_libraries(my_game PRIVATE ponko::ponko)
#   ponko_bundle(my_game ASSETS assets)
#
# ponko::ponko    the shared library: include path, library, threads, C++17.
# ponko_bundle    makes the program's folder one you can ship: copies the
#                 library next to the program, which looks for it there, and
#                 with ASSETS <folder> that folder as `assets/`.
#
# A release archive holds this file in lib/cmake/ponko. In the engine's own
# source tree (`-Dponko_DIR=<ponko>/crates/ponko_ffi/cmake`) it takes the
# library that cargo built. PONKO_LIBRARY_DIR names another folder with it.

if(NOT TARGET ponko::ponko)
    get_filename_component(_ponko_root "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)
    if(PONKO_LIBRARY_DIR)
        set(_ponko_dirs "${PONKO_LIBRARY_DIR}")
    else()
        set(_ponko_dirs "${_ponko_root}/lib" "${_ponko_root}/target/release" "${_ponko_root}/target/debug")
    endif()
    if(WIN32)
        set(_ponko_name ponko_ffi.dll)
    elseif(APPLE)
        set(_ponko_name libponko_ffi.dylib)
    else()
        set(_ponko_name libponko_ffi.so)
    endif()
    set(_ponko_library "")
    foreach(_ponko_dir IN LISTS _ponko_dirs)
        if(NOT _ponko_library AND EXISTS "${_ponko_dir}/${_ponko_name}")
            set(_ponko_library "${_ponko_dir}/${_ponko_name}")
        endif()
    endforeach()
    if(NOT _ponko_library)
        string(REPLACE ";" ", " _ponko_dirs "${_ponko_dirs}")
        set(ponko_FOUND FALSE)
        set(ponko_NOT_FOUND_MESSAGE "no ${_ponko_name} in ${_ponko_dirs} (is the archive the one for this platform? in the engine's source tree, run `cargo build -p ponko_ffi --release` first)")
        return()
    endif()

    include(CMakeFindDependencyMacro)
    # glibc before 2.34 keeps pthread_create in libpthread: a program that
    # starts threads must link it.
    find_dependency(Threads)

    add_library(ponko::ponko SHARED IMPORTED)
    set_target_properties(ponko::ponko PROPERTIES
        IMPORTED_LOCATION "${_ponko_library}"
        INTERFACE_INCLUDE_DIRECTORIES "${_ponko_root}/include"
        INTERFACE_LINK_LIBRARIES Threads::Threads)
    if(CMAKE_CXX_COMPILER_LOADED) # a project in C alone knows no C++ features
        set_target_properties(ponko::ponko PROPERTIES INTERFACE_COMPILE_FEATURES cxx_std_17)
    endif()
    if(WIN32)
        set_target_properties(ponko::ponko PROPERTIES IMPORTED_IMPLIB "${_ponko_library}.lib")
    elseif(APPLE)
        set_target_properties(ponko::ponko PROPERTIES IMPORTED_SONAME "@rpath/libponko_ffi.dylib")
    else()
        # The .so has no SONAME: link it by name, not by the path it was found at.
        set_target_properties(ponko::ponko PROPERTIES IMPORTED_NO_SONAME ON)
    endif()
endif()

set(_ponko_cmake_dir "${CMAKE_CURRENT_LIST_DIR}")

function(ponko_bundle target)
    cmake_parse_arguments(PARSE_ARGV 1 arg "" "ASSETS" "")
    if(arg_UNPARSED_ARGUMENTS)
        message(FATAL_ERROR "ponko_bundle(${target}): unknown arguments ${arg_UNPARSED_ARGUMENTS}; it takes ASSETS <folder>")
    endif()
    if(APPLE)
        set(here "@executable_path")
    else()
        set(here "$ORIGIN")
    endif()
    set_target_properties(${target} PROPERTIES BUILD_WITH_INSTALL_RPATH ON INSTALL_RPATH "${here}")
    # Programs in one folder share the copies, so parallel builds take turns.
    set(copies "-DLIBRARY=$<TARGET_FILE:ponko::ponko>" "-DTO=$<TARGET_FILE_DIR:${target}>" "-DLOCK=${CMAKE_BINARY_DIR}/ponko-bundle.lock")
    if(arg_ASSETS)
        get_filename_component(assets "${arg_ASSETS}" ABSOLUTE)
        if(NOT IS_DIRECTORY "${assets}")
            message(FATAL_ERROR "ponko_bundle(${target}): the ASSETS folder ${assets} does not exist")
        endif()
        list(APPEND copies "-DASSETS=${assets}")
    endif()
    add_custom_command(TARGET ${target} POST_BUILD
        COMMAND ${CMAKE_COMMAND} ${copies} -P "${_ponko_cmake_dir}/ponko-bundle.cmake" VERBATIM)
endfunction()
