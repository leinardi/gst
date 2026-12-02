// Test shim: makes the Nth pthread_cond_wait of the process fail, as a corrupted register did in spike 3.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdlib.h>

static atomic_long calls;

int pthread_cond_wait(pthread_cond_t *cond, pthread_mutex_t *mutex)
{
	static int (*real)(pthread_cond_t *, pthread_mutex_t *);
	if (!real) real = dlsym(RTLD_NEXT, "pthread_cond_wait");
	const char *nth = getenv("CONDFAIL_NTH");
	if (nth && atomic_fetch_add(&calls, 1) + 1 == atol(nth)) return EINVAL;
	return real(cond, mutex);
}
