// Native qualification only. Run in a fresh, disposable macOS process.
// Neither anonymous mapping is touched. This checks address space, not RSS.
#include <errno.h>
#include <libproc.h>
#include <stdio.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <unistd.h>
int main(void) {
  struct proc_taskinfo info;
  if (proc_pidinfo(getpid(), PROC_PIDTASKINFO, 0, &info, sizeof info) !=
      sizeof info) {
    perror("proc_pidinfo");
    return 2;
  }
  const unsigned long long mb = 1024 * 1024;
  struct rlimit lim = {info.pti_virtual_size + 64 * mb,
                       info.pti_virtual_size + 64 * mb};
  printf("initial=%llu cap=%llu\n", (unsigned long long)info.pti_virtual_size,
         (unsigned long long)lim.rlim_cur);
  if (setrlimit(RLIMIT_AS, &lim) != 0) {
    perror("setrlimit");
    return 3;
  }
  if (getrlimit(RLIMIT_AS, &lim) != 0) {
    perror("getrlimit");
    return 4;
  }
  printf("actual=%llu max=%llu\n", (unsigned long long)lim.rlim_cur,
         (unsigned long long)lim.rlim_max);
  void *large = mmap(NULL, 96 * mb, PROT_READ | PROT_WRITE,
                     MAP_PRIVATE | MAP_ANON, -1, 0);
  int err = errno;
  printf("large=%s errno=%d\n", large == MAP_FAILED ? "denied" : "allowed",
         err);
  if (large != MAP_FAILED)
    munmap(large, 96 * mb);
  void *small =
      mmap(NULL, mb, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
  printf("small=%s\n", small == MAP_FAILED ? "denied" : "allowed");
  if (small != MAP_FAILED)
    munmap(small, mb);
  return large == MAP_FAILED && err == ENOMEM && small != MAP_FAILED ? 0 : 5;
}
