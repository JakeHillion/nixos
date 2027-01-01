// The capture device's driver claims its frame rate can be set, but refuses to
// set it, which Chromium treats as a broken camera. Answer with the rate it has.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <linux/videodev2.h>
#include <stdarg.h>

int ioctl(int fd, unsigned long request, ...) {
  va_list args;
  va_start(args, request);
  void *arg = va_arg(args, void *);
  va_end(args);

  int (*next)(int, unsigned long, ...) = dlsym(RTLD_NEXT, "ioctl");
  int result = next(fd, request, arg);
  // Chromium passes the request as an int, which sign-extends it
  if (result < 0 && errno == ENOTTY && (unsigned int)request == VIDIOC_S_PARM)
    return next(fd, VIDIOC_G_PARM, arg);
  return result;
}
