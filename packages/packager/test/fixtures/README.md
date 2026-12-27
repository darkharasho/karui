`needs-glibc-2.17.so` asks for `GLIBC_2.9` and `GLIBC_2.17`. It was built from

```c
#include <time.h>
#include <sys/epoll.h>
int needs(void) { struct timespec t; return clock_gettime(CLOCK_MONOTONIC, &t) + epoll_create1(0); }
```

with `gcc -shared -fPIC -O1 -nostartfiles -s -Wl,-z,noseparate-code,-z,max-page-size=4096,--build-id=none`.
