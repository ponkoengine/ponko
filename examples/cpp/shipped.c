/* Which copy of the library this program loaded: it must be the one next to it,
 * as in a shipped game. */
#define _GNU_SOURCE
#include "ponko.h"
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static size_t folder(const char *path) {
    const char *slash = strrchr(path, '/');
    return slash ? (size_t)(slash - path) : 0;
}

int main(int argc, char **argv) {
    (void)argc;
    Dl_info library;
    if (!dladdr((const void *)(uintptr_t)&ponko_abi_version, &library)) return 1;
    const size_t here = folder(argv[0]);
    if (folder(library.dli_fname) == here && strncmp(library.dli_fname, argv[0], here) == 0) return 0;
    fprintf(stderr, "%s loaded %s\n", argv[0], library.dli_fname);
    return 1;
}
