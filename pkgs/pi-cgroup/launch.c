// Usage: launch CGROUP PROGRAM [ARG]...
//
// Runs PROGRAM in the cgroup directory CGROUP, which a process cannot be
// spawned into from Node, and exits as PROGRAM does.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/sched.h>
#include <signal.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
  if (argc < 3) {
    fprintf(stderr, "usage: %s CGROUP PROGRAM [ARG]...\n", argv[0]);
    return 125;
  }

  int cgroup = open(argv[1], O_RDONLY | O_DIRECTORY | O_CLOEXEC);
  if (cgroup < 0) {
    perror(argv[1]);
    return 125;
  }

  struct clone_args args = {
      .flags = CLONE_INTO_CGROUP,
      .exit_signal = SIGCHLD,
      .cgroup = cgroup,
  };
  pid_t pid = syscall(SYS_clone3, &args, sizeof args);
  if (pid < 0) {
    perror("clone3");
    return 125;
  }
  if (pid == 0) {
    execvp(argv[2], argv + 2);
    perror(argv[2]);
    _exit(127);
  }

  int status;
  while (waitpid(pid, &status, 0) < 0) {
    if (errno != EINTR) {
      perror("waitpid");
      return 125;
    }
  }
  if (WIFEXITED(status)) return WEXITSTATUS(status);

  // Die of the program's signal, for the caller to see its death as such.
  setrlimit(RLIMIT_CORE, &(struct rlimit){0, 0});
  signal(WTERMSIG(status), SIG_DFL);
  raise(WTERMSIG(status));
  return 128 + WTERMSIG(status);
}
