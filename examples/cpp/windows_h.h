/* `windows.h` as a game that forgot NOMINMAX gets it: the real one on Windows,
 * elsewhere only the lowercase macros of it that a header can trip over. */
#ifdef _WIN32
#include <windows.h>
#else
#define near
#define far
#define small char
#define interface struct
#ifndef min
#define min(a, b) (((a) < (b)) ? (a) : (b))
#endif
#ifndef max
#define max(a, b) (((a) > (b)) ? (a) : (b))
#endif
#endif
