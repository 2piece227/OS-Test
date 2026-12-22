// One binary, three programs, chosen by the name it is started with. Sharing
// a file means the guest reads its pages from disk only once.
#include "app.h"
#include <FL/Fl.H>
#include <csignal>
#include <cstring>
#include <fcntl.h>
#include <unistd.h>

void launch(const std::vector<std::string> &argv) {
  if (fork() != 0) return;
  setsid();
  std::vector<char *> a;
  for (auto &s : argv) a.push_back(const_cast<char *>(s.c_str()));
  a.push_back(nullptr);
  for (int fd = 3; fd < 64; fd++) close(fd);
  signal(SIGCHLD, SIG_DFL);
  execvp(a[0], a.data());
  _exit(127);
}

void app_style() {
  Fl::scheme("gtk+");
  Fl::background(0xe6, 0xe8, 0xeb);
  Fl::background2(0xff, 0xff, 0xff);
  Fl::foreground(0x22, 0x26, 0x2d);
  Fl::set_color(FL_SELECTION_COLOR, 0x2f, 0x6f, 0xb5);
}

int main(int argc, char **argv) {
  signal(SIGCHLD, SIG_IGN); // children clean up after themselves
  const char *name = strrchr(argv[0], '/');
  name = name ? name + 1 : argv[0];
  if (!strcmp(name, "rvdesk")) return desk_main(argc, argv);
  if (!strcmp(name, "rvedit")) return edit_main(argc, argv);
  return files_main(argc, argv);
}
