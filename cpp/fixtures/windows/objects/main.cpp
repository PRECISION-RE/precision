#include "derived.hpp"
#include "guard.hpp"
#include "marker.hpp"
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <typeinfo>
#include <vector>

__declspec(noinline) std::unique_ptr<Root> make_root(int seed) {
    return std::make_unique<Derived>(seed);
}

__declspec(noinline) int virtual_value(const Root& object) {
    return object.evaluate();
}

__declspec(noinline) void throw_marker(int& destruction_count) {
    Guard guard(destruction_count);
    throw Marker{5};
}

int main(int argument_count, char** arguments) {
    if (argument_count != 2) { return 1; }
    const int seed = static_cast<int>(std::strtol(arguments[1], nullptr, 10));
    if (seed != 7) { return 1; }
    const auto object = make_root(seed);
    const int value = virtual_value(*object);
    const char* cast = "disabled";
#ifndef CORPUS_NO_RTTI
    const auto* derived = dynamic_cast<const Derived*>(object.get());
    const auto* left = dynamic_cast<const Left*>(object.get());
    const auto* right = dynamic_cast<const Right*>(object.get());
    if (!derived || !left || !right || typeid(*object) != typeid(Derived)
        || left->left() != 10 || right->right() != 14) {
        return 1;
    }
    cast = "ok";
#endif
    int destroyed = 0;
    try {
        throw_marker(destroyed);
    } catch (const Marker& marker) {
        if (marker.code != 5) { return 1; }
    }
    const std::vector<int> values{value, destroyed};
    if (values.at(0) != 24 || values.at(1) != 1) { return 1; }
    std::printf("objects: value=%d cast=%s guard=%d\n", value, cast, destroyed);
    return 0;
}
