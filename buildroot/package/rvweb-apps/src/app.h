// Shared by the programs in this binary.
#pragma once
#include <string>
#include <vector>

int desk_main(int argc, char **argv);
int files_main(int argc, char **argv);
int edit_main(int argc, char **argv);

// Starts a program without waiting for it.
void launch(const std::vector<std::string> &argv);
void app_style();
