#pragma once
#include "root.hpp"

class Left : public virtual Root {
public:
    explicit Left(int seed) : Root(seed) {}
    virtual int left() const { return value + 3; }
};
