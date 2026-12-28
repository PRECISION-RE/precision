#pragma once
#include "root.hpp"

class Right : public virtual Root {
public:
    explicit Right(int seed) : Root(seed) {}
    virtual int right() const { return value * 2; }
};
