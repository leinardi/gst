// Minimal form of OpenDCDiag's framework/sysdeps/linux/malloc.cpp
#include <malloc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
extern "C" { extern decltype(malloc) __libc_malloc; }
static void *bzero_block(void *ptr, size_t len) { return memset(ptr, 0, len); }
static inline void *checked_allocation(size_t size, void *block)
{
    (void) size;
    size = malloc_usable_size(block);
    return bzero_block(block, size);
}
void *malloc(size_t size) { return checked_allocation(size, __libc_malloc(size)); }
int main(int argc, char **)
{
    void *p = malloc(100 + argc);
    printf("asked for %d bytes, usable %zu: no abort\n", 100 + argc, malloc_usable_size(p));
    return 0;
}
