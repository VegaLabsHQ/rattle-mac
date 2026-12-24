// A function of C++ that needs its library.

#include <cstddef>
#include <sstream>
#include <string>

extern "C" std::size_t count_words(const char *text) {
    std::istringstream words{text};
    std::size_t count = 0;
    for (std::string word; words >> word;) count++;
    return count;
}
