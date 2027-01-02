#include "harness.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <print>
#include <string_view>

namespace altest {

namespace {
std::vector<Case>& cases() {
    static std::vector<Case> list;
    return list;
}
}

std::vector<Case>& registry() { return cases(); }

Registrar::Registrar(const char* name, Fn fn) { registry().push_back(Case{name, fn}); }

int checks = 0;
int failures = 0;

void fail(const char* file, int line, const std::string& message) {
    ++failures;
    std::println("FAIL {}:{}: {}", file, line, message);
}

std::string to_text(const std::string& value) { return value; }
std::string to_text(std::string_view value) { return std::string(value); }
std::string to_text(const char* value) { return value == nullptr ? "<null>" : value; }
std::string to_text(bool value) { return value ? "true" : "false"; }
std::string to_text(long long value) { return std::to_string(value); }
std::string to_text(unsigned long long value) { return std::to_string(value); }
std::string to_text(std::byte value) {
    return std::to_string(std::to_integer<unsigned>(value));
}
std::string to_text(double value) {
    std::ostringstream out;
    out.precision(17);
    out << value;
    return out.str();
}

}

int main(int argc, char** argv) {
    const std::string_view filter = argc > 1 ? argv[1] : "";
    const bool verbose = std::getenv("AL_VERBOSE") != nullptr;
    int failed_tests = 0;
    std::size_t ran = 0;
    for (const auto& test : altest::registry()) {
        if (!filter.empty() &&
            std::string_view(test.name).find(filter) == std::string_view::npos) {
            continue;
        }
        ++ran;
        if (verbose) std::println(stderr, "run {}", test.name);
        const int before = altest::failures;
        test.fn();
        if (altest::failures != before) {
            ++failed_tests;
            std::println("not ok {}", test.name);
        }
    }
    if (failed_tests != 0) {
        std::println("{} of {} tests failed, {} checks failed", failed_tests, ran,
                     altest::failures);
        return 1;
    }
    std::println("ok {} tests, {} checks", ran, altest::checks);
    return 0;
}
