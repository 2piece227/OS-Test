// A plain text editor.
#include "app.h"
#include <FL/Fl.H>
#include <FL/Fl_Box.H>
#include <FL/Fl_Double_Window.H>
#include <FL/Fl_File_Chooser.H>
#include <FL/Fl_Menu_Bar.H>
#include <FL/Fl_Text_Editor.H>
#include <FL/fl_ask.H>
#include <cerrno>
#include <cstring>

namespace {

Fl_Double_Window *win;
Fl_Text_Buffer *buf;
Fl_Text_Editor *ed;
Fl_Box *status;
std::string file, title, status_text, needle;
bool dirty = false, loading = false;

void refresh() {
  std::string n = file.empty() ? "Untitled" : file.substr(file.rfind('/') + 1);
  title = (dirty ? "* " : "") + n + " - Editor";
  win->label(title.c_str());
}
void say(const std::string &s) {
  status_text = s;
  status->label(status_text.c_str());
}
void changed(int, int ins, int del, int, const char *, void *) {
  if ((ins || del) && !loading && !dirty) {
    dirty = true;
    refresh();
  }
}

bool save_to(const std::string &p) {
  if (buf->savefile(p.c_str())) {
    fl_alert("%s: %s", p.c_str(), strerror(errno));
    return false;
  }
  file = p;
  dirty = false;
  refresh();
  say("Saved " + p);
  return true;
}
bool save_as() {
  const char *p = fl_file_chooser("Save as", "*", file.empty() ? "untitled.txt" : file.c_str());
  return p && save_to(p);
}
bool save() { return file.empty() ? save_as() : save_to(file); }

bool may_discard() {
  if (!dirty) return true;
  switch (fl_choice("Save changes first?", "Cancel", "Save", "Discard")) {
  case 1: return save();
  case 2: return true;
  }
  return false;
}
void open_file(const std::string &p) {
  loading = true;
  int r = buf->loadfile(p.c_str());
  loading = false;
  if (r == 1 && errno != ENOENT) {
    fl_alert("%s: %s", p.c_str(), strerror(errno));
    return;
  }
  file = p;
  dirty = false;
  ed->insert_position(0);
  ed->show_insert_position();
  refresh();
  say(r ? "New file " + p : p);
}
void find_next() {
  if (needle.empty()) return;
  int at = ed->insert_position(), pos;
  if (buf->search_forward(at, needle.c_str(), &pos) || buf->search_forward(0, needle.c_str(), &pos)) {
    buf->select(pos, pos + int(needle.size()));
    ed->insert_position(pos + int(needle.size()));
    ed->show_insert_position();
  } else say("Not found: " + needle);
}

#define CB(body) [](Fl_Widget *, void *) { body; }
void quit(Fl_Widget *, void *) {
  if (may_discard()) win->hide();
}

} // namespace

int edit_main(int argc, char **argv) {
  app_style();
  win = new Fl_Double_Window(640, 440);
  auto *bar = new Fl_Menu_Bar(0, 0, 640, 26);
  bar->textsize(13);
  bar->add("&File/&New", FL_CTRL + 'n', CB(if (may_discard()) {
             loading = true;
             buf->text("");
             loading = false;
             file.clear();
             dirty = false;
             refresh();
             say("");
           }));
  bar->add("&File/&Open...", FL_CTRL + 'o', CB(if (may_discard()) {
             const char *p = fl_file_chooser("Open", "*", file.c_str());
             if (p) open_file(p);
           }));
  bar->add("&File/&Save", FL_CTRL + 's', CB(save()));
  bar->add("&File/Save &as...", FL_CTRL + FL_SHIFT + 's', CB(save_as()));
  bar->add("&File/&Quit", FL_CTRL + 'q', quit);
  bar->add("&Edit/&Undo", FL_CTRL + 'z', CB(Fl_Text_Editor::kf_undo(0, ed)));
  bar->add("&Edit/Cu&t", FL_CTRL + 'x', CB(Fl_Text_Editor::kf_cut(0, ed)));
  bar->add("&Edit/&Copy", FL_CTRL + 'c', CB(Fl_Text_Editor::kf_copy(0, ed)));
  bar->add("&Edit/&Paste", FL_CTRL + 'v', CB(Fl_Text_Editor::kf_paste(0, ed)));
  bar->add("&Edit/Select &all", FL_CTRL + 'a', CB(Fl_Text_Editor::kf_select_all(0, ed)));
  bar->add("&Search/&Find...", FL_CTRL + 'f', CB(const char *s = fl_input("Find:", needle.c_str());
                                                 if (s) { needle = s; find_next(); }));
  bar->add("&Search/Find &next", FL_CTRL + 'g', CB(find_next()));
  buf = new Fl_Text_Buffer;
  ed = new Fl_Text_Editor(0, 26, 640, 392);
  ed->buffer(buf);
  ed->textfont(FL_COURIER);
  ed->textsize(14);
  ed->linenumber_width(40);
  ed->linenumber_size(12);
  status = new Fl_Box(6, 419, 628, 20);
  status->align(FL_ALIGN_LEFT | FL_ALIGN_INSIDE);
  status->labelsize(12);
  buf->add_modify_callback(changed, nullptr);
  win->resizable(ed);
  win->size_range(320, 200);
  win->callback(quit);
  win->end();
  win->xclass("rvedit");
  if (argc > 1) {
    std::string p = argv[1];
    open_file(p);
  }
  refresh();
  win->show();
  return Fl::run();
}
