# What ponko_bundle (ponko-config.cmake) runs after a program is linked:
# copies LIBRARY, and the folder ASSETS as `assets`, into the folder TO.
# Programs may share that folder, so parallel builds take turns on LOCK, held
# until this script ends (GUARD FILE crashes CMake on arm64 Linux with glibc 2.28).
file(LOCK "${LOCK}" GUARD PROCESS TIMEOUT 300 RESULT_VARIABLE locked)
if(NOT locked STREQUAL "0")
    message(FATAL_ERROR "could not lock ${LOCK}: ${locked}")
endif()
file(COPY "${LIBRARY}" DESTINATION "${TO}")
if(ASSETS)
    file(COPY "${ASSETS}/" DESTINATION "${TO}/assets")
endif()
