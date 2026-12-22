// The desktop: wallpaper and program icons. Right click opens the window
// manager's menu.
#include "app.h"
#include <FL/Fl.H>
#include <FL/Fl_Double_Window.H>
#include <FL/fl_draw.H>
#include <FL/x.H>
#include <X11/Xatom.h>
#include <X11/Xlib.h>
#include <cmath>
#include <cstdio>

namespace {

struct Icon {
  const char *label;
  std::vector<std::string> cmd;
  void (*draw)(int, int);
};

void box(int x, int y, int w, int h, Fl_Color fill, Fl_Color edge) {
  fl_color(fill);
  fl_rectf(x, y, w, h);
  fl_color(edge);
  fl_rect(x, y, w, h);
}
void draw_terminal(int x, int y) {
  box(x + 2, y + 5, 44, 36, fl_rgb_color(24, 28, 34), fl_rgb_color(10, 12, 15));
  fl_color(fl_rgb_color(70, 78, 90));
  fl_rectf(x + 3, y + 6, 42, 6);
  fl_color(fl_rgb_color(232, 163, 61));
  fl_font(FL_COURIER_BOLD, 15);
  fl_draw(">_", x + 7, y + 29);
}
void draw_files(int x, int y) {
  fl_color(fl_rgb_color(196, 134, 40));
  fl_rectf(x + 3, y + 7, 19, 8);
  box(x + 3, y + 12, 42, 29, fl_rgb_color(236, 178, 82), fl_rgb_color(176, 118, 30));
  fl_color(fl_rgb_color(248, 210, 140));
  fl_rectf(x + 4, y + 13, 40, 3);
}
void draw_edit(int x, int y) {
  box(x + 8, y + 3, 32, 40, fl_rgb_color(250, 250, 248), fl_rgb_color(130, 136, 145));
  fl_color(fl_rgb_color(150, 158, 170));
  for (int i = 0; i < 6; i++) fl_xyline(x + 13, y + 10 + 5 * i, x + (i == 5 ? 25 : 34));
  fl_color(fl_rgb_color(47, 111, 181));
  fl_polygon(x + 26, y + 38, x + 42, y + 20, x + 46, y + 24, x + 30, y + 41);
}
void draw_calc(int x, int y) {
  box(x + 8, y + 3, 32, 41, fl_rgb_color(74, 84, 98), fl_rgb_color(40, 46, 55));
  fl_color(fl_rgb_color(196, 214, 190));
  fl_rectf(x + 12, y + 7, 24, 8);
  for (int r = 0; r < 4; r++)
    for (int c = 0; c < 4; c++) {
      fl_color(c == 3 ? fl_rgb_color(232, 163, 61) : fl_rgb_color(222, 226, 232));
      fl_rectf(x + 12 + c * 6, y + 19 + r * 6, 5, 4);
    }
}
void draw_clock(int x, int y) {
  fl_color(fl_rgb_color(60, 68, 80));
  fl_pie(x + 4, y + 3, 40, 40, 0, 360);
  fl_color(fl_rgb_color(248, 248, 246));
  fl_pie(x + 7, y + 6, 34, 34, 0, 360);
  fl_color(fl_rgb_color(40, 46, 55));
  fl_line_style(FL_SOLID, 3);
  fl_line(x + 24, y + 23, x + 24, y + 12);
  fl_line(x + 24, y + 23, x + 32, y + 27);
  fl_line_style(0);
}
void draw_web(int x, int y) {
  fl_color(fl_rgb_color(47, 111, 181));
  fl_pie(x + 4, y + 3, 40, 40, 0, 360);
  fl_color(fl_rgb_color(170, 204, 238));
  fl_arc(x + 4, y + 3, 40, 40, 0, 360);
  fl_arc(x + 15, y + 3, 18, 40, 0, 360);
  fl_xyline(x + 5, y + 23, x + 43);
  fl_xyline(x + 9, y + 13, x + 39);
  fl_xyline(x + 9, y + 33, x + 39);
}

const std::vector<Icon> programs = {
    {"Terminal", {"xterm"}, draw_terminal},
    {"Files", {"rvfiles"}, draw_files},
    {"Editor", {"rvedit"}, draw_edit},
    {"Calculator", {"xcalc"}, draw_calc},
    {"Clock", {"xclock", "-geometry", "200x200"}, draw_clock},
    {"Welcome", {"dillo", "/usr/share/rvweb/welcome.html"}, draw_web},
};
constexpr int CELL_W = 92, CELL_H = 88, LEFT = 16, TOP = 16;

class Desk : public Fl_Double_Window {
  Fl_Offscreen paper = 0;
  int selected = -1; // icon under the mouse
  int pressed = -1;
  int opened = -1;
  bool busy = false;
  bool announced = false;

  // Vertical gradient with a few ridges in front.
  void paint() {
    paper = fl_create_offscreen(w(), h());
    fl_begin_offscreen(paper);
    for (int y = 0; y < h(); y++) {
      double t = double(y) / h();
      fl_color(fl_rgb_color(uchar(38 + 150 * t), uchar(62 + 100 * t), uchar(96 + 34 * t)));
      fl_xyline(0, y, w());
    }
    struct { double base, amp, f1, f2, ph; uchar r, g, b; } ridge[] = {
        {0.62, 38, 0.006, 0.017, 0.4, 92, 104, 126},
        {0.72, 44, 0.005, 0.013, 2.1, 62, 76, 98},
        {0.84, 34, 0.007, 0.021, 4.0, 38, 49, 66},
    };
    for (auto &k : ridge) {
      fl_color(fl_rgb_color(k.r, k.g, k.b));
      for (int x = 0; x < w(); x++) {
        double y = k.base * h() + k.amp * (sin(x * k.f1 + k.ph) + 0.45 * sin(x * k.f2 + 2 * k.ph));
        fl_yxline(x, int(y), h());
      }
    }
    fl_end_offscreen();
  }

  void draw() override {
    if (!paper) paint();
    fl_copy_offscreen(0, 0, w(), h(), paper, 0, 0);
    for (size_t i = 0; i < programs.size(); i++) {
      int x = LEFT, y = TOP + int(i) * CELL_H;
      programs[i].draw(x + (CELL_W - 48) / 2, y);
      fl_font(FL_HELVETICA, 13);
      int tw = int(fl_width(programs[i].label));
      int tx = x + (CELL_W - tw) / 2, ty = y + 62;
      if (int(i) == selected) {
        fl_color(FL_SELECTION_COLOR);
        fl_rectf(tx - 5, ty - 13, tw + 10, 18);
      } else {
        fl_color(fl_rgb_color(20, 26, 36));
        fl_draw(programs[i].label, tx + 1, ty + 1);
      }
      fl_color(FL_WHITE);
      fl_draw(programs[i].label, tx, ty);
    }
  }

  static int hit(int x, int y) {
    if (x < LEFT || x >= LEFT + CELL_W || y < TOP) return -1;
    int i = (y - TOP) / CELL_H;
    return i < int(programs.size()) && (y - TOP) % CELL_H < 70 ? i : -1;
  }

  void hover(int i) {
    if (i == selected) return;
    selected = i;
    show_cursor();
    redraw();
  }
  void show_cursor() {
    cursor(busy ? FL_CURSOR_WAIT : selected >= 0 ? FL_CURSOR_HAND : FL_CURSOR_DEFAULT);
  }
  static void idle_again(void *d) {
    auto *self = static_cast<Desk *>(d);
    self->busy = false;
    self->show_cursor();
  }

  // One click opens a program. While it loads the cursor shows that the click
  // was seen, and the second half of a double click must not start it again.
  void open(int i) {
    if (busy && i == opened) return;
    launch(programs[i].cmd);
    opened = i;
    busy = true;
    show_cursor();
    Fl::remove_timeout(idle_again, this);
    Fl::add_timeout(1.0, idle_again, this);
  }

  int handle(int e) override {
    int i = hit(Fl::event_x(), Fl::event_y());
    switch (e) {
    case FL_ENTER:
    case FL_MOVE:
      hover(i);
      return 1;
    case FL_LEAVE:
      hover(-1);
      return 1;
    case FL_PUSH:
      hover(i);
      pressed = Fl::event_button() == FL_LEFT_MOUSE ? i : -1;
      if (Fl::event_button() == FL_RIGHT_MOUSE) launch({"fluxbox-remote", "rootmenu"});
      return 1;
    case FL_DRAG:
      return 1;
    case FL_RELEASE:
      if (pressed >= 0 && i == pressed) open(i);
      pressed = -1;
      return 1;
    }
    return Fl_Double_Window::handle(e);
  }

public:
  Desk(int w, int h) : Fl_Double_Window(0, 0, w, h, "Desktop") {
    border(0);
    end();
  }

  void show() override {
    bool first = !shown();
    Fl_Double_Window::show();
    if (!first) return;
    Atom type = XInternAtom(fl_display, "_NET_WM_WINDOW_TYPE", False);
    Atom desk = XInternAtom(fl_display, "_NET_WM_WINDOW_TYPE_DESKTOP", False);
    XChangeProperty(fl_display, fl_xid(this), type, XA_ATOM, 32, PropModeReplace,
                    reinterpret_cast<unsigned char *>(&desk), 1);
  }

  // Tells the serial console, once, that the desktop is really on screen:
  // the X server has processed every drawing request at this point.
  void flush() override {
    Fl_Double_Window::flush();
    if (announced) return;
    announced = true;
    XSync(fl_display, False);
    if (FILE *f = fopen("/run/session", "w")) {
      fputs("ready\n", f);
      fclose(f);
    }
  }
};

} // namespace

int desk_main(int argc, char **argv) {
  app_style();
  Desk d(Fl::w(), Fl::h());
  d.show();
  return Fl::run();
}
