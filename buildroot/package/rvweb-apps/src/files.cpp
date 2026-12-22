// A small file manager.
#include "app.h"
#include <FL/Fl.H>
#include <FL/Fl_Box.H>
#include <FL/Fl_Button.H>
#include <FL/Fl_Double_Window.H>
#include <FL/Fl_Input.H>
#include <FL/Fl_Table_Row.H>
#include <FL/fl_ask.H>
#include <FL/fl_draw.H>
#include <algorithm>
#include <cerrno>
#include <climits>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <dirent.h>
#include <sys/stat.h>
#include <unistd.h>

namespace {

struct Entry {
  std::string name;
  bool dir, link;
  mode_t mode;
  off_t size;
  time_t time;
};

std::string human(off_t n) {
  char b[32];
  if (n < 1024) snprintf(b, sizeof b, "%lld B", (long long)n);
  else if (n < 1048576) snprintf(b, sizeof b, "%.1f KB", n / 1024.0);
  else snprintf(b, sizeof b, "%.1f MB", n / 1048576.0);
  return b;
}

class List : public Fl_Table_Row {
public:
  std::vector<Entry> items;
  void (*open)() = nullptr;
  void (*changed)() = nullptr;

  List(int x, int y, int w, int h) : Fl_Table_Row(x, y, w, h) {
    type(SELECT_SINGLE);
    col_header(1);
    col_header_height(24);
    cols(3);
    row_header(0);
    end();
    when(FL_WHEN_CHANGED | FL_WHEN_RELEASE);
    callback([](Fl_Widget *w, void *) {
      auto *l = static_cast<List *>(w);
      if (l->callback_context() != CONTEXT_CELL) return;
      if (l->changed) l->changed();
      if (Fl::event() == FL_PUSH && Fl::event_clicks() && Fl::event_button() == FL_LEFT_MOUSE) {
        Fl::event_clicks(0);
        if (l->open) l->open();
      }
    });
    fit();
  }
  void fit() {
    int inner = w() - 20;
    col_width(1, 90);
    col_width(2, 140);
    col_width(0, std::max(120, inner - 230));
  }
  void resize(int x, int y, int w, int h) override {
    Fl_Table_Row::resize(x, y, w, h);
    fit();
  }
  void show_items() {
    rows(0);
    rows(int(items.size()));
    row_height_all(22);
    select_all_rows(0);
    row_position(0);
    redraw();
  }
  int current() {
    for (int r = 0; r < rows(); r++)
      if (row_selected(r)) return r;
    return -1;
  }
  void draw_cell(TableContext c, int r, int col, int x, int y, int w, int h) override {
    static const char *head[] = {"Name", "Size", "Modified"};
    if (c == CONTEXT_STARTPAGE) {
      fl_font(FL_HELVETICA, 13);
      return;
    }
    if (c == CONTEXT_COL_HEADER) {
      fl_push_clip(x, y, w, h);
      fl_draw_box(FL_THIN_UP_BOX, x, y, w, h, FL_BACKGROUND_COLOR);
      fl_color(FL_FOREGROUND_COLOR);
      fl_draw(head[col], x + 8, y, w - 10, h, FL_ALIGN_LEFT);
      fl_pop_clip();
      return;
    }
    if (c != CONTEXT_CELL || r >= int(items.size())) return;
    const Entry &e = items[r];
    bool sel = row_selected(r);
    fl_push_clip(x, y, w, h);
    fl_color(sel ? FL_SELECTION_COLOR : FL_WHITE);
    fl_rectf(x, y, w, h);
    int tx = x + 8;
    if (col == 0) {
      if (e.dir) {
        fl_color(fl_rgb_color(236, 178, 82));
        fl_rectf(x + 7, y + 5, 7, 3);
        fl_rectf(x + 7, y + 7, 15, 10);
      } else {
        fl_color(FL_WHITE);
        fl_rectf(x + 9, y + 4, 11, 14);
        fl_color(e.mode & 0111 ? fl_rgb_color(80, 140, 70) : fl_rgb_color(130, 136, 145));
        fl_rect(x + 9, y + 4, 11, 14);
      }
      tx = x + 28;
    }
    std::string s;
    if (col == 0) s = e.name + (e.link ? " ->" : "");
    else if (col == 1) s = e.dir ? "" : human(e.size);
    else {
      char b[32];
      strftime(b, sizeof b, "%Y-%m-%d %H:%M", localtime(&e.time));
      s = b;
    }
    fl_color(sel ? FL_WHITE : FL_FOREGROUND_COLOR);
    fl_draw(s.c_str(), tx, y, w - (tx - x) - 4, h, FL_ALIGN_LEFT);
    fl_pop_clip();
  }
};

Fl_Double_Window *win;
Fl_Input *path;
List *list;
Fl_Box *status;
std::string cwd = "/", status_text, title;

std::string full(const std::string &n) { return cwd == "/" ? "/" + n : cwd + "/" + n; }

void say(const std::string &s) {
  status_text = s;
  status->label(status_text.c_str());
}

bool enter(const std::string &where) {
  char real[PATH_MAX];
  if (!realpath(where.c_str(), real)) {
    fl_alert("%s: %s", where.c_str(), strerror(errno));
    return false;
  }
  DIR *d = opendir(real);
  if (!d) {
    fl_alert("%s: %s", real, strerror(errno));
    return false;
  }
  cwd = real;
  list->items.clear();
  while (dirent *e = readdir(d)) {
    std::string n = e->d_name;
    if (n[0] == '.') continue; // hidden files, "." and ".."
    struct stat st, l;
    if (lstat(full(n).c_str(), &l)) continue;
    if (stat(full(n).c_str(), &st)) st = l;
    list->items.push_back({n, S_ISDIR(st.st_mode), S_ISLNK(l.st_mode), st.st_mode, st.st_size, st.st_mtime});
  }
  closedir(d);
  std::sort(list->items.begin(), list->items.end(), [](const Entry &a, const Entry &b) {
    return a.dir != b.dir ? a.dir : a.name < b.name;
  });
  list->show_items();
  path->value(cwd.c_str());
  title = cwd + " - Files";
  win->label(title.c_str());
  say(std::to_string(list->items.size()) + " items");
  return true;
}
void reload() { enter(cwd); }

bool ends(const std::string &s, const char *t) {
  size_t n = strlen(t);
  return s.size() >= n && s.compare(s.size() - n, n, t) == 0;
}

void open_selected() {
  int i = list->current();
  if (i < 0) return;
  const Entry e = list->items[i];
  std::string p = full(e.name);
  if (e.dir) enter(p);
  else if (ends(e.name, ".html") || ends(e.name, ".png") || ends(e.name, ".jpg")) launch({"dillo", p});
  else if (e.mode & 0111) launch({"xterm", "-hold", "-e", p});
  else launch({"rvedit", p});
}

void selection_changed() {
  int i = list->current();
  if (i < 0) return say(std::to_string(list->items.size()) + " items");
  const Entry &e = list->items[i];
  say(e.dir ? e.name : e.name + "  " + human(e.size));
}

void new_folder(Fl_Widget *, void *) {
  const char *n = fl_input("Name of the new folder:", "New folder");
  if (!n || !*n) return;
  if (mkdir(full(n).c_str(), 0755)) fl_alert("%s: %s", n, strerror(errno));
  reload();
}
void rename_it(Fl_Widget *, void *) {
  int i = list->current();
  if (i < 0) return;
  std::string old = list->items[i].name;
  const char *n = fl_input("New name:", old.c_str());
  if (!n || !*n || old == n) return;
  struct stat st;
  if (lstat(full(n).c_str(), &st) == 0) {
    fl_alert("%s already exists.", n);
    return;
  }
  if (rename(full(old).c_str(), full(n).c_str())) fl_alert("%s: %s", n, strerror(errno));
  reload();
}
void delete_it(Fl_Widget *, void *) {
  int i = list->current();
  if (i < 0) return;
  const Entry e = list->items[i];
  if (fl_choice("Delete \"%s\"?", "Cancel", "Delete", nullptr, e.name.c_str()) != 1) return;
  std::string p = full(e.name);
  // Folders are only removed when empty: there is no undo.
  int r = e.dir && !e.link ? rmdir(p.c_str()) : unlink(p.c_str());
  if (r) fl_alert("%s: %s", e.name.c_str(), strerror(errno));
  reload();
}

} // namespace

int files_main(int argc, char **argv) {
  app_style();
  win = new Fl_Double_Window(620, 420, "Files");
  int x = 6;
  auto button = [&](const char *l, int w, Fl_Callback *cb) {
    auto *b = new Fl_Button(x, 6, w, 26, l);
    b->labelsize(13);
    b->callback(cb);
    x += w + 4;
  };
  button("Up", 44, [](Fl_Widget *, void *) { enter(cwd + "/.."); });
  button("Home", 56, [](Fl_Widget *, void *) { enter(getenv("HOME") ? getenv("HOME") : "/"); });
  button("Reload", 62, [](Fl_Widget *, void *) { reload(); });
  button("New folder", 88, new_folder);
  button("Rename", 68, rename_it);
  button("Delete", 60, delete_it);
  path = new Fl_Input(6, 38, 608, 26);
  path->textsize(13);
  path->when(FL_WHEN_ENTER_KEY | FL_WHEN_NOT_CHANGED);
  path->callback([](Fl_Widget *, void *) {
    std::string p = path->value();
    if (!enter(p)) path->value(cwd.c_str());
  });
  list = new List(6, 70, 608, 322);
  list->open = open_selected;
  list->changed = selection_changed;
  status = new Fl_Box(6, 396, 608, 20);
  status->align(FL_ALIGN_LEFT | FL_ALIGN_INSIDE);
  status->labelsize(12);
  win->resizable(list);
  win->size_range(460, 260);
  win->end();
  win->xclass("rvfiles");
  if (!enter(argc > 1 ? argv[1] : getenv("HOME") ? getenv("HOME") : "/")) enter("/");
  win->show();
  return Fl::run();
}
