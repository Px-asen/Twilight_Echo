#include "scarletbook_fixture.h"
#include <iostream>
int main(int argc, char** argv) {
  if (argc != 2) return 2;
  const auto output = std::filesystem::absolute(argv[1]);
  twilight::test_media::writeScarletbookIsoFixture(output.string(), false, 2020, 2000, 1998);
  return std::filesystem::file_size(output) == 560 * 2048 ? 0 : 1;
}
