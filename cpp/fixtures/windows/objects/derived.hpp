#pragma once
#include "left.hpp"
#include "right.hpp"

class Derived final : public Left, public Right {
public:
    explicit Derived(int seed) : Root(seed), Left(seed), Right(seed) {}
    int evaluate() const override { return left() + right(); }
};
